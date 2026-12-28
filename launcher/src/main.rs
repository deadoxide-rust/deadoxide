#![cfg_attr(windows, windows_subsystem = "windows")]
#![recursion_limit = "1024"]
//! DeadOxide launcher on GPUI Fast, laid out like Horizon's: an instance sidebar, a top nav (Home / Mods / Progress / Patch notes),
//! a hero with Play, and an overview with screenshots and the patch log.
//! Play starts the Rust client (read-only over the player's own install) or the original game with an isolated `-cachedir`.
use deadoxide_launcher::*;
use gpui::{prelude::*, *};
use std::path::PathBuf;
use std::process::{Child, Command};
use std::sync::{mpsc, Arc};
use std::time::Duration;

const BG: u32 = 0x0b0908;
const SIDE: u32 = 0x120d0b;
const CARD: u32 = 0x18110e;
const LINE: u32 = 0x2b1f18;
const TEXT: u32 = 0xf0e8df;
const MUTED: u32 = 0x9d8f82;
const RUST: u32 = 0xe8692a;
const RUST2: u32 = 0xff9a55;
const BAD: u32 = 0xe07070;
const OK: u32 = 0x6fcf85;
const VERSION: &str = env!("CARGO_PKG_VERSION");

const ICON: &[u8] = include_bytes!("../../assets/icon-256.png");
const SHOTS: [(&str, &[u8]); 3] = [
    (
        "Real game: the living room at spawn",
        include_bytes!("../../site/assets/gallery/game_clean2.png"),
    ),
    (
        "DeadOxide: the same place",
        include_bytes!("../../site/assets/gallery/port_lit_room.png"),
    ),
    (
        "DeadOxide: a neighborhood",
        include_bytes!("../../site/assets/gallery/port_gpu_cell41_39.png"),
    ),
];

enum Msg {
    Registry(Result<Vec<Mod>, String>),
    Progress(Result<Progress, String>),
    Changelog(Result<Vec<Release>, String>),
    Installed(String, Result<PathBuf, String>),
    Update(Result<Option<Update>, String>),
    Updated(Result<(), String>),
}

#[derive(Clone, Copy, PartialEq)]
enum Page {
    Home,
    Mods,
    Progress,
    Notes,
}
#[derive(Clone, Copy, PartialEq)]
enum Mode {
    Port,
    Original,
}

struct Launcher {
    page: Page,
    mode: Mode,
    game: Option<PathBuf>,
    /// the version read from the game, when it could be read
    version: Option<String>,
    profile: PathBuf,
    client: Option<PathBuf>,
    child: Option<Child>,
    status: String,
    mods: Vec<Mod>,
    mods_err: Option<String>,
    progress: Option<Progress>,
    prog_err: Option<String>,
    notes: Vec<Release>,
    busy: Vec<String>,
    /// the newer release, once found
    update: Option<Update>,
    update_err: Option<String>,
    updating: bool,
    /// this launcher's file, asked before an update renames it
    exe: Option<PathBuf>,
    base: String,
    icon: Arc<Image>,
    shots: Vec<Arc<Image>>,
    tx: mpsc::Sender<Msg>,
    rx: mpsc::Receiver<Msg>,
}

impl Launcher {
    fn new(cx: &mut Context<Self>) -> Self {
        let (tx, rx) = mpsc::channel();
        let base = std::env::var("DEADOXIDE_SITE").unwrap_or_else(|_| SITE.to_string());
        let game = find_game();
        let version = game.as_deref().and_then(game_version);
        let profile = profile_dir(game.as_deref());
        let page = match std::env::var("DEADOXIDE_TAB").ok().as_deref() {
            Some("1") => Page::Mods,
            Some("2") => Page::Progress,
            Some("3") => Page::Notes,
            _ => Page::Home,
        };
        let me = Launcher {
            page,
            mode: Mode::Port,
            game,
            version,
            profile,
            client: find_client(),
            child: None,
            status: String::new(),
            mods: vec![],
            mods_err: None,
            progress: None,
            prog_err: None,
            notes: vec![],
            busy: vec![],
            update: None,
            update_err: None,
            updating: false,
            exe: std::env::current_exe().ok(),
            base,
            icon: Arc::new(Image::from_bytes(ImageFormat::Png, ICON.to_vec())),
            shots: SHOTS
                .iter()
                .map(|(_, b)| Arc::new(Image::from_bytes(ImageFormat::Png, b.to_vec())))
                .collect(),
            tx,
            rx,
        };
        me.fetch();
        // Worker threads report over a channel; this loop moves the results into the view.
        cx.spawn(async move |this, cx| loop {
            cx.background_executor()
                .timer(Duration::from_millis(200))
                .await;
            if this.update(cx, |t, cx| t.poll(cx)).is_err() {
                break;
            }
        })
        .detach();
        me
    }
    fn fetch(&self) {
        let (tx, base) = (self.tx.clone(), self.base.clone());
        std::thread::spawn(move || {
            let reg = get_bytes(&format!("{base}registry.json"))
                .and_then(|b| serde_json::from_slice::<Registry>(&b).map_err(|e| e.to_string()))
                .map(|r| r.mods);
            let _ = tx.send(Msg::Registry(reg));
            let p = get_bytes(&format!("{base}progress.json"))
                .and_then(|b| serde_json::from_slice::<Progress>(&b).map_err(|e| e.to_string()));
            let _ = tx.send(Msg::Progress(p));
            let c = get_bytes(&format!("{base}changelog.json"))
                .and_then(|b| serde_json::from_slice::<Changelog>(&b).map_err(|e| e.to_string()))
                .map(|c| c.releases);
            let _ = tx.send(Msg::Changelog(c));
            if let Some(dir) = package_dir() {
                clean_update(&dir);
                let latest = std::env::var("DEADOXIDE_LATEST").unwrap_or_else(|_| LATEST.into());
                let _ = tx.send(Msg::Update(check_update(&latest, VERSION)));
            }
        });
    }
    fn poll(&mut self, cx: &mut Context<Self>) {
        let mut changed = false;
        while let Ok(m) = self.rx.try_recv() {
            changed = true;
            match m {
                Msg::Registry(Ok(v)) => {
                    self.mods = v;
                    self.mods_err = None;
                }
                Msg::Registry(Err(e)) => self.mods_err = Some(e),
                Msg::Progress(Ok(p)) => self.progress = Some(p),
                Msg::Progress(Err(e)) => self.prog_err = Some(e),
                Msg::Changelog(Ok(v)) => self.notes = v,
                Msg::Changelog(Err(_)) => {}
                Msg::Update(Ok(u)) => self.update = u,
                Msg::Update(Err(e)) => self.update_err = Some(e),
                Msg::Updated(Ok(())) => {
                    let started = self.exe.as_ref().map(|e| Command::new(e).spawn());
                    match started {
                        Some(Ok(_)) => cx.quit(),
                        _ => self.status = "Updated: open the launcher again".into(),
                    }
                }
                Msg::Updated(Err(e)) => {
                    self.updating = false;
                    self.status = format!("The update failed: {e}");
                }
                Msg::Installed(id, r) => {
                    self.busy.retain(|b| *b != id);
                    self.status = match r {
                        Ok(p) => format!("Mod {id} installed: {}", p.display()),
                        Err(e) => format!("Mod {id}: error: {e}"),
                    };
                }
            }
        }
        if let Some(c) = &mut self.child {
            if matches!(c.try_wait(), Ok(Some(_))) {
                self.child = None;
                changed = true;
            }
        }
        if changed {
            cx.notify();
        }
    }
    fn mods_dir(&self) -> PathBuf {
        self.profile.join("mods")
    }
    fn can_play(&self) -> bool {
        self.child.is_none()
            && !self.updating
            && self.game.is_some()
            && match self.mode {
                Mode::Port => self.client.is_some() && !self.other_version(),
                Mode::Original => true,
            }
    }
    fn start_update(&mut self) {
        let (Some(u), Some(dir), false) = (self.update.clone(), package_dir(), self.updating)
        else {
            return;
        };
        self.updating = true;
        self.status = format!("Downloading {}...", u.version);
        let tx = self.tx.clone();
        std::thread::spawn(move || {
            let _ = tx.send(Msg::Updated(apply_update(&u, &dir)));
        });
    }
    /// The game is known to be another version than the one the port reproduces.
    fn other_version(&self) -> bool {
        (self.version.as_deref()).is_some_and(|v| v != port_version())
    }
    /// The saves of the chosen edition: the port writes into its own folder, next to the original's isolated profile.
    fn saves(&self) -> PathBuf {
        match self.mode {
            Mode::Port => self.profile.with_file_name("profile-port"),
            Mode::Original => self.profile.clone(),
        }
    }
    fn choose_game(&mut self, cx: &mut Context<Self>) {
        let picked = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some("Use this folder".into()),
        });
        cx.spawn(async move |this, cx| {
            let picked = picked.await;
            let _ = this.update(cx, |t, cx| {
                match picked {
                    Ok(Ok(Some(dirs))) => {
                        if let Some(dir) = dirs.first() {
                            t.set_game(dir);
                        }
                    }
                    Ok(Err(e)) => t.status = format!("Could not open the folder picker: {e}"),
                    // cancelled
                    _ => {}
                }
                cx.notify();
            });
        })
        .detach();
    }
    fn set_game(&mut self, dir: &std::path::Path) {
        let Some(game) = game_in(dir) else {
            self.status = format!("No Project Zomboid in {}", dir.display());
            return;
        };
        self.status = match save_choice(&game) {
            Ok(()) => "Game folder saved".into(),
            Err(e) => format!("Using this folder now, but it could not be saved: {e}"),
        };
        self.version = game_version(&game);
        self.profile = profile_dir(Some(&game));
        self.game = Some(game);
    }
    fn play(&mut self) {
        if !self.can_play() {
            return;
        }
        match self.mode {
            Mode::Port => self.play_port(),
            Mode::Original => self.play_original(),
        }
    }
    fn play_port(&mut self) {
        let (Some(g), Some(c)) = (&self.game, &self.client) else {
            return;
        };
        // The ported main menu (its Lua writes options and Lua/ files into its own cache, next to the original's
        // isolated profile). The experimental map stays reachable as `zomboid-client <game> 32_45`.
        let mut cmd = Command::new(c);
        cmd.arg(g).arg("--menu").arg("--cachedir").arg(self.saves());
        self.status = match no_console(&mut cmd).spawn() {
            Ok(ch) => {
                self.child = Some(ch);
                "DeadOxide started".into()
            }
            Err(e) => format!("Could not start DeadOxide: {e}"),
        };
    }
    fn play_original(&mut self) {
        let Some(g) = &self.game else { return };
        let _ = std::fs::create_dir_all(&self.profile);
        // Same JVM settings as the game's own ProjectZomboid64.json for each platform.
        let (java, library_path, classpath) = if cfg!(windows) {
            (
                "jre64/bin/java.exe",
                "-Djava.library.path=win64/;.",
                ".;projectzomboid.jar",
            )
        } else {
            (
                "jre64/bin/java",
                "-Djava.library.path=natives/",
                ".:projectzomboid.jar",
            )
        };
        let mut cmd = Command::new(g.join(java));
        cmd.current_dir(g)
            .args([
                "-Djava.awt.headless=true",
                "--enable-native-access=ALL-UNNAMED",
                "--add-exports=java.base/jdk.internal.misc=ALL-UNNAMED",
                "-Xmx3072m",
                library_path,
                "-Djava.security.egd=file:/dev/./urandom",
                "-XX:+UseZGC",
                "-XX:-OmitStackTraceInFastThrow",
                "-cp",
                classpath,
                "zombie.gameStates.MainScreenState",
                "-nosteam",
            ])
            .arg(format!("-cachedir={}", self.profile.display()));
        self.status = match no_console(&mut cmd).spawn() {
            Ok(ch) => {
                self.child = Some(ch);
                "Original game started".into()
            }
            Err(e) => format!("Could not start the game: {e}"),
        };
    }
    fn stop(&mut self) {
        if let Some(mut c) = self.child.take() {
            let _ = c.kill();
            let _ = c.wait();
        }
    }
    fn open_profile(&mut self) {
        let saves = self.saves();
        let _ = std::fs::create_dir_all(&saves);
        let files = if cfg!(windows) {
            "explorer"
        } else {
            "xdg-open"
        };
        self.status = match Command::new(files).arg(&saves).spawn() {
            Ok(_) => format!("Opened {}", saves.display()),
            Err(e) => format!("Could not open the folder: {e}"),
        };
    }
}

fn button(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    primary: bool,
    enabled: bool,
) -> Stateful<Div> {
    let (bg, fg) = if !enabled {
        (0x1c1410, 0x6b5f54)
    } else if primary {
        (RUST, 0x1a0e07)
    } else {
        (CARD, TEXT)
    };
    let b = div()
        .id(id)
        .px_5()
        .py_3()
        .rounded_full()
        .border_1()
        .border_color(rgb(if primary && enabled { RUST2 } else { LINE }))
        .bg(rgb(bg))
        .text_color(rgb(fg))
        .child(label.into());
    if enabled {
        b.cursor_pointer().hover(|s| s.opacity(0.85))
    } else {
        b
    }
}

fn bar(pct: f32) -> impl IntoElement {
    div().h(px(8.)).w_full().rounded_full().bg(rgb(LINE)).child(
        div()
            .h_full()
            .w(relative((pct / 100.0).clamp(0.0, 1.0)))
            .rounded_full()
            .bg(rgb(RUST)),
    )
}

/// Both games are console programs: without this Windows opens a terminal beside them.
fn no_console(cmd: &mut Command) -> &mut Command {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    cmd
}

fn panel() -> Div {
    div()
        .rounded_xl()
        .border_1()
        .border_color(rgb(LINE))
        .bg(rgb(CARD))
}

impl Render for Launcher {
    fn render(&mut self, _w: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let port = self.mode == Mode::Port;
        let (dot, state) = match (&self.game, &self.client) {
            (None, _) => (BAD, "Game not found"),
            _ if port && self.other_version() => (BAD, "Other game version"),
            (Some(_), None) if port => (BAD, "A file is missing"),
            _ if self.child.is_some() => (OK, "Running"),
            _ => (OK, "Ready"),
        };

        // ---- sidebar: instances, like Horizon's ----
        let sidebar = div()
            .w(px(250.))
            .h_full()
            .flex_none()
            .flex()
            .flex_col()
            .gap_3()
            .p_4()
            .bg(rgb(SIDE))
            .border_r_1()
            .border_color(rgb(LINE))
            .child(
                div()
                    .flex()
                    .justify_between()
                    .child(div().text_color(rgb(MUTED)).child("Instances")),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_3()
                    .p_3()
                    .rounded_lg()
                    .bg(rgb(CARD))
                    .border_1()
                    .border_color(rgb(LINE))
                    .child(img(self.icon.clone()).size(px(38.)).rounded_lg())
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .child(div().font_weight(FontWeight::BOLD).child("Project Zomboid"))
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap_1()
                                    .text_sm()
                                    .text_color(rgb(MUTED))
                                    .child(div().size(px(8.)).rounded_full().bg(rgb(dot)))
                                    .child(state),
                            ),
                    ),
            )
            .child(div().flex_1())
            .child(
                panel()
                    .p_4()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child(
                        div()
                            .text_lg()
                            .font_weight(FontWeight::BOLD)
                            .child("Own your copy"),
                    )
                    .child(div().text_sm().text_color(rgb(MUTED)).child(
                        "DeadOxide reads your Project Zomboid install. No game files are shipped.",
                    )),
            )
            .child(
                div()
                    .text_color(rgb(MUTED))
                    .child("Source: github.com/deadoxide-rust/deadoxide"),
            )
            .child(
                div()
                    .text_sm()
                    .text_color(rgb(MUTED))
                    .child(match &self.update_err {
                        Some(_) => format!("Launcher {VERSION} (could not check for updates)"),
                        None => format!("Launcher {VERSION}"),
                    }),
            )
            .children(self.update.as_ref().map(|u| {
                let ready = !self.updating && self.child.is_none();
                let label = format!("Update to {}", u.version);
                button("update", label, true, ready).on_click(cx.listener(|t, _, _, cx| {
                    if t.child.is_none() {
                        t.start_update();
                        cx.notify();
                    }
                }))
            }));

        // ---- top nav ----
        let nav = [
            (Page::Home, "Home"),
            (Page::Mods, "Mods"),
            (Page::Progress, "Progress"),
            (Page::Notes, "Patch notes"),
        ]
        .into_iter()
        .enumerate()
        .map(|(i, (p, n))| {
            let on = self.page == p;
            div()
                .id(("nav", i))
                .px_4()
                .py_2()
                .rounded_lg()
                .cursor_pointer()
                .text_color(rgb(if on { TEXT } else { MUTED }))
                .bg(rgb(if on { LINE } else { CARD }))
                .child(n)
                .on_click(cx.listener(move |t, _, _, cx| {
                    t.page = p;
                    cx.notify();
                }))
        });
        let topbar = div()
            .flex()
            .items_center()
            .gap_1()
            .p_1()
            .rounded_xl()
            .bg(rgb(CARD))
            .children(nav);

        // ---- pages ----
        let body: AnyElement = match self.page {
            Page::Home => {
                let mut steps = vec![
                    (
                        "Project Zomboid",
                        match &self.game {
                            Some(g) => g.display().to_string(),
                            None => "Not found. Use \"Choose game folder\".".into(),
                        },
                        self.game.is_some(),
                    ),
                    (
                        "Game version",
                        match (&self.version, &self.game) {
                            (Some(v), _) if port && self.other_version() => format!(
                                "Your game is {v}, DeadOxide needs {}. The Java Edition still starts.",
                                port_version()
                            ),
                            (Some(v), _) => v.clone(),
                            (None, Some(_)) => "Could not be read.".into(),
                            (None, None) => format!("DeadOxide needs {}.", port_version()),
                        },
                        self.version.is_some() && !(port && self.other_version()),
                    ),
                    (
                        "Saves",
                        format!("{} (apart from your own saves)", self.saves().display()),
                        true,
                    ),
                ];
                if port && self.client.is_none() {
                    steps.push((
                        "A file is missing",
                        format!(
                            "zomboid-client{} is not beside the launcher. Extract the whole download into one folder, or download it again.",
                            std::env::consts::EXE_SUFFIX
                        ),
                        false,
                    ));
                }
                let rows = steps.into_iter().enumerate().map(|(i, (t, d, ok))| {
                    div()
                        .flex()
                        .items_center()
                        .gap_4()
                        .py_3()
                        .border_t_1()
                        .border_color(rgb(LINE))
                        .child(
                            div()
                                .w(px(28.))
                                .text_color(rgb(MUTED))
                                .child(format!("{:02}", i + 1)),
                        )
                        .child(
                            div()
                                .flex_1()
                                .flex()
                                .flex_col()
                                .child(div().font_weight(FontWeight::SEMIBOLD).child(t))
                                .child(
                                    div()
                                        .text_sm()
                                        .text_color(rgb(if ok { MUTED } else { BAD }))
                                        .child(d),
                                ),
                        )
                });
                let edition =
                    |id: &'static str, label: &'static str, m: Mode, cx: &mut Context<Self>| {
                        let on = self.mode == m;
                        div()
                            .id(id)
                            .px_3()
                            .py_1()
                            .rounded_lg()
                            .cursor_pointer()
                            .border_1()
                            .border_color(rgb(if on { LINE } else { BG }))
                            .bg(rgb(if on { CARD } else { BG }))
                            .text_color(rgb(if on { TEXT } else { MUTED }))
                            .child(label)
                            .on_click(cx.listener(move |t, _, _, cx| {
                                t.mode = m;
                                cx.notify();
                            }))
                    };
                let play_label = if self.child.is_some() { "Stop" } else { "Play" };
                let hero = div()
                    .flex()
                    .flex_col()
                    .gap_3()
                    .child(
                        div()
                            .flex()
                            .gap_2()
                            .child(edition("rust", "Rust Edition", Mode::Port, cx))
                            .child(edition("java", "Java Edition", Mode::Original, cx)),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_4()
                            .child(img(self.icon.clone()).size(px(64.)).rounded_xl())
                            .child(
                                div()
                                    .text_size(px(54.))
                                    .font_weight(FontWeight::BOLD)
                                    .child("DeadOxide"),
                            ),
                    )
                    .child(
                        div().text_color(rgb(MUTED)).child(
                            match (self.mode, self.progress.as_ref()) {
                                (Mode::Original, _) => {
                                    "The original game, as you bought it, with saves of its own."
                                        .to_string()
                                }
                                (_, Some(p)) => format!(
                                    "Project Zomboid in Rust. {:.1}% ported; an early test.",
                                    p.overall
                                ),
                                _ => "Project Zomboid in Rust.".to_string(),
                            },
                        ),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_3()
                            .mt_2()
                            .child(
                                button(
                                    "play",
                                    play_label,
                                    true,
                                    self.can_play() || self.child.is_some(),
                                )
                                .px_8()
                                .on_click(cx.listener(
                                    |t, _, _, cx| {
                                        if t.child.is_some() {
                                            t.stop();
                                            t.status = "Stopped".into();
                                        } else {
                                            t.play();
                                        }
                                        cx.notify();
                                    },
                                )),
                            )
                            .child(
                                button("choose", "Choose game folder", false, self.child.is_none())
                                    .on_click(cx.listener(|t, _, _, cx| {
                                        if t.child.is_none() {
                                            t.choose_game(cx);
                                        }
                                    })),
                            )
                            .child(button("folder", "Open saves folder", false, true).on_click(
                                cx.listener(|t, _, _, cx| {
                                    t.open_profile();
                                    cx.notify();
                                }),
                            )),
                    );
                let shots =
                    div()
                        .flex()
                        .w_full()
                        .gap_3()
                        .children(self.shots.iter().enumerate().map(|(i, s)| {
                            div()
                                .flex_1()
                                .min_w_0()
                                .overflow_hidden()
                                .flex()
                                .flex_col()
                                .gap_1()
                                .child(
                                    img(s.clone())
                                        .w_full()
                                        .h(px(150.))
                                        .object_fit(ObjectFit::Cover)
                                        .rounded_lg(),
                                )
                                .child(div().text_sm().text_color(rgb(MUTED)).child(SHOTS[i].0))
                        }));
                let latest = self.notes.first().cloned();
                let log = panel()
                    .w(px(300.))
                    .flex_none()
                    .p_4()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child(
                        div()
                            .flex()
                            .justify_between()
                            .child(
                                div()
                                    .text_lg()
                                    .font_weight(FontWeight::BOLD)
                                    .child("Patch log"),
                            )
                            .child(div().text_sm().text_color(rgb(MUTED)).child("All notes")),
                    )
                    .children(latest.into_iter().flat_map(|r| {
                        let mut v: Vec<AnyElement> = vec![div()
                            .text_sm()
                            .text_color(rgb(MUTED))
                            .child(format!("v{} · {}", r.version, r.date))
                            .into_any_element()];
                        if !r.new.is_empty() {
                            v.push(
                                div()
                                    .mt_1()
                                    .text_sm()
                                    .text_color(rgb(MUTED))
                                    .child("New")
                                    .into_any_element(),
                            );
                            v.extend(r.new.iter().map(|s| {
                                div().text_sm().child(format!("• {s}")).into_any_element()
                            }));
                        }
                        if !r.fixed.is_empty() {
                            v.push(
                                div()
                                    .mt_1()
                                    .text_sm()
                                    .text_color(rgb(MUTED))
                                    .child("Fixed")
                                    .into_any_element(),
                            );
                            v.extend(r.fixed.iter().map(|s| {
                                div().text_sm().child(format!("• {s}")).into_any_element()
                            }));
                        }
                        v
                    }));
                div()
                    .flex()
                    .flex_col()
                    .gap_5()
                    .child(hero)
                    .child(
                        panel()
                            .px_5()
                            .pb_2()
                            .child(div().flex().flex_col().children(rows)),
                    )
                    .child(
                        div()
                            .flex()
                            .gap_4()
                            .child(
                                panel()
                                    .flex_1()
                                    .min_w_0()
                                    .overflow_hidden()
                                    .p_4()
                                    .flex()
                                    .flex_col()
                                    .gap_3()
                                    .child(
                                        div()
                                            .text_lg()
                                            .font_weight(FontWeight::BOLD)
                                            .child("Screenshots"),
                                    )
                                    .child(shots),
                            )
                            .child(log),
                    )
                    .into_any_element()
            }
            Page::Mods => {
                let mut col = div().flex().flex_col().gap_3();
                col = col.child(
                    div()
                        .flex()
                        .justify_between()
                        .items_center()
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .child(div().text_2xl().font_weight(FontWeight::BOLD).child("Mods"))
                                .child(div().text_sm().text_color(rgb(MUTED)).child(format!(
                                    "Installed into {}",
                                    self.mods_dir().display()
                                ))),
                        )
                        .child(
                            button("refresh", "Refresh", false, true).on_click(cx.listener(
                                |t, _, _, cx| {
                                    t.mods_err = None;
                                    t.fetch();
                                    cx.notify();
                                },
                            )),
                        ),
                );
                if let Some(e) = &self.mods_err {
                    col = col.child(
                        div()
                            .text_color(rgb(BAD))
                            .child(format!("Catalog unavailable: {e}")),
                    );
                }
                for (i, m) in self.mods.iter().enumerate() {
                    let busy = self.busy.contains(&m.id);
                    let done = self.mods_dir().join(&m.id).exists();
                    let label = if busy {
                        "Downloading…"
                    } else if done {
                        "Reinstall"
                    } else {
                        "Install"
                    };
                    let mm = m.clone();
                    col = col.child(
                        panel()
                            .p_4()
                            .flex()
                            .items_center()
                            .gap_4()
                            .child(
                                div()
                                    .size(px(48.))
                                    .rounded_lg()
                                    .bg(rgb(LINE))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .text_color(rgb(RUST2))
                                    .font_weight(FontWeight::BOLD)
                                    .child(m.name.chars().next().unwrap_or('M').to_string()),
                            )
                            .child(
                                div()
                                    .flex_1()
                                    .flex()
                                    .flex_col()
                                    .child(
                                        div()
                                            .flex()
                                            .gap_2()
                                            .child(
                                                div()
                                                    .font_weight(FontWeight::BOLD)
                                                    .child(m.name.clone()),
                                            )
                                            .child(
                                                div().text_color(rgb(MUTED)).child(format!(
                                                    "v{} · {}",
                                                    m.version, m.author
                                                )),
                                            ),
                                    )
                                    .child(
                                        div()
                                            .text_sm()
                                            .text_color(rgb(MUTED))
                                            .child(m.description.clone()),
                                    ),
                            )
                            .child(button(("install", i), label, true, !busy).on_click(
                                cx.listener(move |t, _, _, cx| {
                                    if t.busy.contains(&mm.id) {
                                        return;
                                    }
                                    t.busy.push(mm.id.clone());
                                    let (tx, base, dir, m) =
                                        (t.tx.clone(), t.base.clone(), t.mods_dir(), mm.clone());
                                    std::thread::spawn(move || {
                                        let r = install(&m, &base, &dir);
                                        let _ = tx.send(Msg::Installed(m.id, r));
                                    });
                                    cx.notify();
                                }),
                            )),
                    );
                }
                col.into_any_element()
            }
            Page::Progress => {
                let mut col = div().flex().flex_col().gap_2();
                if let Some(p) = &self.progress {
                    col = col
                        .child(
                            div()
                                .text_2xl()
                                .font_weight(FontWeight::BOLD)
                                .child("Progress"),
                        )
                        .child(
                            div()
                                .text_size(px(48.))
                                .font_weight(FontWeight::BOLD)
                                .text_color(rgb(RUST2))
                                .child(format!("{:.1}% ported", p.overall)),
                        )
                        .child(bar(p.overall))
                        .child(
                            div()
                                .text_sm()
                                .text_color(rgb(MUTED))
                                .child(format!("data from {}", p.generated)),
                        );
                    for a in &p.areas {
                        col = col
                            .child(
                                div()
                                    .mt_2()
                                    .flex()
                                    .justify_between()
                                    .child(format!(
                                        "{} ({})",
                                        a.name,
                                        if a.measured {
                                            "measured"
                                        } else {
                                            "author estimate"
                                        }
                                    ))
                                    .child(format!("{:.1}%", a.percent)),
                            )
                            .child(bar(a.percent));
                    }
                } else if let Some(e) = &self.prog_err {
                    col = col.child(
                        div()
                            .text_color(rgb(BAD))
                            .child(format!("Could not load progress: {e}")),
                    );
                } else {
                    col = col.child("Loading…");
                }
                col.into_any_element()
            }
            Page::Notes => {
                let mut col = div().flex().flex_col().gap_3().child(
                    div()
                        .text_2xl()
                        .font_weight(FontWeight::BOLD)
                        .child("Patch notes"),
                );
                for r in &self.notes {
                    let mut p = panel().p_4().flex().flex_col().gap_1().child(
                        div()
                            .font_weight(FontWeight::BOLD)
                            .child(format!("v{} · {}", r.version, r.date)),
                    );
                    for s in &r.new {
                        p = p.child(div().child(format!("New: {s}")));
                    }
                    for s in &r.fixed {
                        p = p.child(div().text_color(rgb(MUTED)).child(format!("Fixed: {s}")));
                    }
                    col = col.child(p);
                }
                col.into_any_element()
            }
        };

        let status = if self.status.is_empty() {
            "Ready".to_string()
        } else {
            self.status.clone()
        };
        div()
            .size_full()
            .bg(rgb(BG))
            .text_color(rgb(TEXT))
            .flex()
            .child(sidebar)
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .flex()
                    .flex_col()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_3()
                            .px_6()
                            .py_4()
                            .child(topbar)
                            // GNOME on Wayland gives GPUI windows no title bar: drag, minimize and close live here.
                            .child(
                                div()
                                    .id("drag")
                                    .flex_1()
                                    .self_stretch()
                                    .on_mouse_down(MouseButton::Left, |_, w, _| {
                                        w.start_window_move()
                                    }),
                            )
                            .child(div().text_sm().text_color(rgb(MUTED)).child(status))
                            .child(
                                button("min", "–", false, true)
                                    .on_click(|_, w, _| w.minimize_window()),
                            )
                            .child(
                                button("close", "✕", false, true).on_click(|_, _, cx| cx.quit()),
                            ),
                    )
                    .child(
                        div()
                            .id("scroll")
                            .flex_1()
                            .min_w_0()
                            .w_full()
                            .overflow_y_scroll()
                            .px_6()
                            .pb_6()
                            .child(div().w_full().child(body)),
                    ),
            )
    }
}

fn main() {
    gpui_platform::application().run(|cx: &mut App| {
        let bounds = Bounds::centered(None, size(px(1180.), px(780.)), cx);
        cx.open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                titlebar: Some(TitlebarOptions {
                    title: Some("DeadOxide".into()),
                    ..Default::default()
                }),
                ..Default::default()
            },
            |_, cx| cx.new(Launcher::new),
        )
        .expect("open window");
        cx.activate(true);
    });
}
