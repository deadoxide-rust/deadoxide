//! pz-dump ingame: moved out of pz-dump.rs unchanged (see `route` for the arms).

use std::path::Path;

/// A cell's buildings with their rooms.
type CellBuildings = Vec<(
    zomboid_engine::zombie::iso::building_def::BuildingDef,
    Vec<zomboid_engine::zombie::iso::room_def::RoomDef>,
)>;

/// `pz-dump ingame <game> <cases>`: IngameProbe's commands over zombie::game_states::ingame_state, its host logging
/// every call.
pub fn ingame(cases: &Path) -> Result<String, String> {
    use std::collections::{HashMap, HashSet};
    use zomboid_engine::java::float_to_string as fs;
    use zomboid_engine::zombie::game_states::ingame_state::{
        render_debug_overhead, DebugSquare, IngameHost, IngameState, UiElement,
    };
    use zomboid_engine::zombie::iso::building_def::BuildingDef;
    use zomboid_engine::zombie::iso::room_def::{RoomDef, RoomRect};
    use zomboid_engine::zombie::iso::sprite_details::iso_flag_type::IsoFlagType;

    #[derive(Default)]
    struct Host {
        out: String,
        flags: HashSet<String>,
        ints: HashMap<String, i32>,
        floats: HashMap<String, f32>,
        strings: HashMap<String, String>,
        dir: String,
        fail: String,
        ui: Vec<UiElement>,
        start_frame_ui_false: bool,
        squares: HashMap<(i32, i32, i32), (DebugSquare, bool)>,
        cells: HashMap<(i32, i32), Option<CellBuildings>>,
        building: Option<BuildingDef>,
        last_cell: (i32, i32),
        clock: i64,
        clock_step: i64,
        updates_to_id: i32,
        busy: i32,
        current: usize,
        online_id: [i32; 4],
        players: [bool; 4],
        chunk_maps: usize,
        grid: HashMap<(usize, i32, i32), usize>,
        refs: std::cell::RefCell<HashMap<usize, Vec<i32>>>,
    }
    impl Host {
        fn emit(&mut self, line: &str) {
            self.out.push_str(&line.replace(&self.dir, "<dir>"));
            self.out.push('\n');
        }
    }
    impl IngameHost for Host {
        fn call(&mut self, member: &str) -> Result<(), String> {
            self.emit(member);
            if member == "network.GameClient.update" {
                self.updates_to_id -= 1;
                if self.updates_to_id <= 0 && self.players[self.current] {
                    self.online_id[self.current] = 7;
                }
            }
            if !member.contains('(') {
                match member.split_once('=') {
                    Some((name, "true")) => {
                        self.flags.insert(name.into());
                    }
                    Some((name, "false")) => {
                        self.flags.remove(name);
                    }
                    Some((name, value)) => {
                        if let Some(n) = self.ints.get_mut(name) {
                            *n = value.parse().unwrap_or(*n);
                        }
                        if let Some(text) = self.strings.get_mut(name) {
                            *text = value.into();
                        }
                    }
                    None => {}
                }
            }
            if self.fail == member {
                Err(member.into())
            } else {
                Ok(())
            }
        }
        fn flag(&mut self, member: &str) -> bool {
            if member == "iso.WorldStreamer.isBusy" {
                self.busy -= 1;
                return self.busy >= 0;
            }
            match member {
                "characters.IsoPlayer.getInstance" => self.players[self.current],
                "characters.IsoPlayer.isAsleep" => {
                    self.flags.contains(&format!("players[{}].isAsleep", self.current))
                }
                "iso.IsoCamera.getCameraCharacter" => self.players[0],
                _ => self.flags.contains(member),
            }
        }
        fn int(&mut self, member: &str) -> i32 {
            if member == "characters.IsoPlayer.onlineId" {
                return self.online_id[self.current];
            }
            self.ints.get(member).copied().unwrap_or(0)
        }
        fn float(&mut self, member: &str) -> f32 {
            self.floats.get(member).copied().unwrap_or(0.0)
        }
        fn string(&mut self, member: &str) -> String {
            self.strings.get(member).cloned().unwrap_or_default()
        }
        fn log_exception(&mut self, error: &str) {
            let error = if error.starts_with("java.io.") {
                "io"
            } else {
                error
            };
            self.emit(&format!("exception {error}"));
        }
        fn current_time_millis(&mut self) -> i64 {
            self.clock
        }
        fn sleep(&mut self, millis: i64) {
            self.emit(&format!("sleep {millis}"));
            self.clock += millis.max(self.clock_step);
        }
        fn render_fader(&mut self, alpha: f32) {
            self.emit(&format!(
                "renderi null 0 0 1280 720 0.0 0.0 0.0 {}",
                fs(alpha)
            ));
        }
        fn grid_square(&mut self, x: i32, y: i32, z: i32) -> Option<DebugSquare> {
            self.squares.get(&(x, y, z)).map(|s| s.0.clone())
        }
        fn meta_cell(&mut self, x: i32, y: i32) -> Option<Vec<(BuildingDef, Vec<RoomDef>)>> {
            self.cells.get(&(x, y)).cloned().flatten()
        }
        fn building_at(&mut self, x: i32, y: i32) -> Option<BuildingDef> {
            let (_, built) = self.squares.get(&(x, y, 0))?;
            built.then(|| self.building.clone()).flatten()
        }
        fn ui_elements(&mut self) -> Vec<UiElement> {
            self.ui.clone()
        }
        fn has_player(&mut self, i: usize) -> bool {
            self.players[i]
        }
        fn set_player_instance(&mut self, i: usize) {
            self.current = i;
            self.emit(&format!("setInstance {i}"));
        }
        fn set_camera_character(&mut self, i: usize) {
            self.emit(&format!("camera {i}"));
        }
        fn start_frame(&mut self, n: i32, clear: bool) {
            self.emit(&format!("StartFrame {n} {clear}"));
        }
        fn start_frame_ui(&mut self) -> bool {
            self.emit("StartFrameUI");
            !self.start_frame_ui_false
        }
        fn rich_presence(&mut self, status: &str, connect: &str) {
            self.emit(&format!("richPresence [{status}] [{connect}]"));
        }
        fn chunk_maps(&mut self) -> usize {
            self.chunk_maps
        }
        fn get_chunk(&mut self, map: usize, x: i32, y: i32) -> Option<usize> {
            self.grid.get(&(map, x, y)).copied()
        }
        fn chunk_refs(&mut self, chunk: usize) -> std::cell::RefMut<'_, Vec<i32>> {
            std::cell::RefMut::map(self.refs.borrow_mut(), |r| r.entry(chunk).or_default())
        }
    }

    let dir = std::env::temp_dir().join(format!("pz-ingame-rs-{}", std::process::id()));
    let io = |e: std::io::Error| e.to_string();
    let fresh = |out: String| -> Result<Host, String> {
        if dir.exists() {
            std::fs::remove_dir_all(&dir).map_err(io)?;
        }
        std::fs::create_dir_all(&dir).map_err(io)?;
        let dir = dir.to_string_lossy().into_owned();
        let strings = [
            ("core.Core.getGameMode", "Apocalypse"),
            ("core.Core.gameSaveWorld", "save"),
            ("network.GameClient.ip", "127.0.0.1"),
            ("network.GameClient.username", "user"),
            ("core.raknet.UdpConnection.getIP", "10.0.0.1"),
            ("ZomboidFileSystem.getGameModeCacheDir", &dir),
        ];
        let strings = strings.map(|(k, v)| (k.to_string(), v.to_string())).into();
        let ints = [
            ("characters.IsoPlayer.numPlayers", 1),
            ("iso.IsoChunkMap.chunkGridWidth", 0),
            ("network.GameClient.port", 16261),
            ("core.Core.getScreenWidth", 1280),
            ("core.Core.getScreenHeight", 720),
        ];
        Ok(Host {
            out,
            ints: ints.map(|(k, v)| (k.to_string(), v)).into(),
            strings,
            dir,
            clock: 1000,
            chunk_maps: 1,
            ..Default::default()
        })
    };
    /// every entry under `dir`, relative, sorted
    fn tree(dir: &Path, under: &str, out: &mut Vec<String>) {
        let Ok(entries) = std::fs::read_dir(dir) else {
            return;
        };
        for entry in entries.flatten() {
            let name = format!("{under}{}", entry.file_name().to_string_lossy());
            if entry.path().is_dir() {
                tree(&entry.path(), &format!("{name}/"), out);
                out.push(format!("{name}/"));
            } else {
                let size = entry.metadata().map_or(0, |m| m.len());
                out.push(format!("{name} {size}"));
            }
        }
    }
    let text = std::fs::read_to_string(cases).map_err(|e| format!("{}: {e}", cases.display()))?;
    let mut h = fresh(String::new())?;
    let mut s = IngameState::default();
    for line in text
        .lines()
        .filter(|l| !l.is_empty() && !l.starts_with('#'))
    {
        let (command, arg) = line.split_once(' ').unwrap_or((line, ""));
        let w: Vec<&str> = arg.split(' ').collect();
        h.emit(&format!("> {line}"));
        let num = |i: usize| -> Result<i64, String> {
            w.get(i)
                .and_then(|v| v.parse().ok())
                .ok_or_else(|| format!("bad number: {line}"))
        };
        let done = match command {
            "reset" => {
                h = fresh(std::mem::take(&mut h.out))?;
                s = IngameState::new(&mut h)?;
                Ok(())
            }
            "flag" => {
                if w.get(1) == Some(&"true") {
                    h.flags.insert(w[0].into());
                } else {
                    h.flags.remove(w[0]);
                }
                Ok(())
            }
            "fail" => {
                h.fail = arg.into();
                Ok(())
            }
            "int" => {
                h.ints.insert(w[0].into(), num(1)? as i32);
                Ok(())
            }
            "float" => {
                let v = w.get(1).and_then(|v| v.parse().ok());
                h.floats
                    .insert(w[0].into(), v.ok_or_else(|| format!("bad float: {line}"))?);
                Ok(())
            }
            "string" => {
                h.strings
                    .insert(w[0].into(), w.get(1).copied().unwrap_or("").into());
                Ok(())
            }
            "file" => {
                let path = Path::new(&h.dir).join(w[0]);
                if let Some(parent) = path.parent() {
                    std::fs::create_dir_all(parent).map_err(io)?;
                }
                std::fs::write(path, "x".repeat(num(1)? as usize)).map_err(io)?;
                Ok(())
            }
            "tree" => {
                let mut entries = Vec::new();
                tree(Path::new(&h.dir), "", &mut entries);
                entries.sort();
                for e in entries {
                    h.emit(&e);
                }
                Ok(())
            }
            "set" => {
                let value = w.get(1).copied().unwrap_or("");
                let on = value == "true";
                let script = (value != "null").then(|| value.replace('_', " "));
                match w[0] {
                    "paused" => s.paused = on,
                    "tickCount" => s.tick_count = num(1)? as i32,
                    "numberTicks" => s.number_ticks = num(1)?,
                    "saveDelay" => s.save_delay = num(1)? as f32,
                    "showAnimationViewer" => s.show_animation_viewer = on,
                    "showAttachmentEditor" => s.show_attachment_editor = on,
                    "showChunkDebugger" => s.show_chunk_debugger = on,
                    "showSpriteModelEditor" => s.show_sprite_model_editor = on,
                    "showTileGeometryEditor" => s.show_tile_geometry_editor = on,
                    "showGlobalObjectDebugger" => s.show_global_object_debugger = on,
                    "showSeamEditor" => s.show_seam_editor = on,
                    "showVehicleEditor" => s.show_vehicle_editor = script,
                    "showWorldMapEditor" => s.show_world_map_editor = script,
                    _ => return Err(format!("unknown field: {line}")),
                }
                Ok(())
            }
            "clockStep" => {
                h.clock_step = num(0)?;
                Ok(())
            }
            "idAfter" => {
                h.updates_to_id = num(0)? as i32;
                Ok(())
            }
            "busy" => {
                h.busy = num(0)? as i32;
                Ok(())
            }
            "player" => {
                let i = num(0)? as usize;
                h.players[i] = true;
                h.online_id[i] = -1;
                Ok(())
            }
            "chunkMaps" => {
                h.chunk_maps = num(0)? as usize;
                h.ints
                    .insert("iso.IsoChunkMap.chunkGridWidth".into(), num(1)? as i32);
                Ok(())
            }
            "chunk" => {
                let id = num(3)? as usize;
                let refs = match w.get(4) {
                    Some(&"-") | None => Vec::new(),
                    Some(list) => list.split(',').filter_map(|r| r.parse().ok()).collect(),
                };
                h.refs.borrow_mut().entry(id).or_insert(refs);
                h.grid
                    .insert((num(0)? as usize, num(1)? as i32, num(2)? as i32), id);
                Ok(())
            }
            "update" => s.update(&mut h).map(|a| {
                h.emit(&format!("action {}", a.name()));
            }),
            // ui <progress bar> <visible> <follows the world> <this player only>
            "ui" => {
                h.ui.push(UiElement {
                    id: h.ui.len(),
                    progress_bar: w[0] == "true",
                    visible: w.get(1) == Some(&"true"),
                    follow_game_world: w.get(2) == Some(&"true"),
                    render_this_player_only: num(3)? as i32,
                });
                Ok(())
            }
            // square <x> <y> <z> <flags|-> <type bits> <built>
            "square" => {
                let flags = match w.get(3) {
                    Some(&"-") | None => Vec::new(),
                    Some(list) => list.split(',').map(IsoFlagType::from_string).collect(),
                };
                let square = DebugSquare {
                    flags,
                    types: num(4)? as u64,
                };
                let key = (num(0)? as i32, num(1)? as i32, num(2)? as i32);
                h.squares.insert(key, (square, w.get(5) == Some(&"true")));
                Ok(())
            }
            "noCell" => {
                h.cells.insert((num(0)? as i32, num(1)? as i32), None);
                h.flags
                    .insert(format!("iso.IsoMetaGrid.hasCell({}, {})", w[0], w[1]));
                Ok(())
            }
            // building <cell x> <cell y> <alarmed> <x> <y> <x2> <y2>
            "building" => {
                h.last_cell = (num(0)? as i32, num(1)? as i32);
                h.flags
                    .insert(format!("iso.IsoMetaGrid.hasCell({}, {})", w[0], w[1]));
                let b = BuildingDef {
                    alarmed: w.get(2) == Some(&"true"),
                    x: num(3)? as i32,
                    y: num(4)? as i32,
                    x2: num(5)? as i32,
                    y2: num(6)? as i32,
                    ..Default::default()
                };
                h.building = Some(b.clone());
                let cell = h.cells.entry(h.last_cell).or_default();
                cell.get_or_insert_default().push((b, Vec::new()));
                Ok(())
            }
            // room <level> <x> <y> <w> <h>, in the last building
            "room" => {
                let mut room = RoomDef::new(0, "room".to_string());
                room.level = num(0)? as i32;
                room.rects.push(RoomRect {
                    x: num(1)? as i32,
                    y: num(2)? as i32,
                    w: num(3)? as i32,
                    h: num(4)? as i32,
                });
                let cell = h.cells.get_mut(&h.last_cell).and_then(Option::as_mut);
                let last = cell.and_then(|c| c.last_mut());
                last.ok_or("room without building")?.1.push(room);
                Ok(())
            }
            // overlap <chunk x> <chunk y>, of the last building
            "overlap" => {
                let b = h.building.as_mut().ok_or("overlap without building")?;
                b.overlapped_chunks.push(num(0)? as i16);
                b.overlapped_chunks.push(num(1)? as i16);
                Ok(())
            }
            // overhead <floor> <tile> <off x> <off y>
            "overhead" => render_debug_overhead(
                &mut h,
                num(0)? as i32,
                num(1)? as i32,
                num(2)? as i32,
                num(3)? as i32,
            ),
            // overhead2 <floor> <zoom> <off x> <off y> <x> <y> <width> <height>
            "overhead2" => {
                let f = |i: usize| -> Result<f32, String> {
                    w.get(i)
                        .and_then(|v| v.parse().ok())
                        .ok_or_else(|| format!("bad float: {line}"))
                };
                s.render_debug_overhead2(
                    &mut h,
                    num(0)? as i32,
                    f(1)?,
                    num(2)? as i32,
                    num(3)? as i32,
                    f(4)?,
                    f(5)?,
                    num(6)? as i32,
                    num(7)? as i32,
                )
            }
            "streamed" => s.debug_fully_streamed_in(&mut h, num(0)? as i32, num(1)? as i32),
            // translate <value> <camera> <zoom> <offset>
            "translate" => {
                let f: Vec<f32> = w.iter().filter_map(|v| v.parse().ok()).collect();
                let [v, cam, zoom, off] = f[..] else {
                    return Err(format!("bad line: {line}"));
                };
                let d = s.debug_view;
                h.emit(&format!(
                    "{} {} {} {}",
                    fs(d.translate_point_x(v, cam, zoom, off)),
                    fs(d.translate_point_y(v, cam, zoom, off)),
                    fs(d.inv_translate_point_x(v, cam, zoom, off)),
                    fs(d.inv_translate_point_y(v, cam, zoom, off))
                ));
                Ok(())
            }
            "noFrameUi" => {
                h.start_frame_ui_false = true;
                Ok(())
            }
            "render" => s.render(&mut h),
            "renderframe" => s.render_frame(&mut h, num(0)? as i32),
            "renderframetext" => s.render_frame_text(&mut h, num(0)? as i32),
            "renderframeui" => s.render_frame_ui(&mut h),
            "enter" => s.enter(&mut h),
            "exit" => s.exit(&mut h),
            "yield" => s.yield_(&mut h),
            "reenter" => s.reenter(&mut h),
            "focusGained" => s.on_display_focus_gained(&mut h),
            "focusLost" => s.on_display_focus_lost(&mut h),
            "redirect" => {
                let next = s.redirect_state();
                // `new` of the answered state, as the original makes it
                if next
                    == zomboid_engine::zombie::game_states::ingame_state::IngameRedirect::MainScreen
                {
                    h.emit("new gameStates.MainScreenState");
                }
                h.emit(&format!("redirect {}", next.class_name()));
                Ok(())
            }
            _ => return Err(format!("unknown command: {line}")),
        };
        if let Err(e) = done {
            h.emit(&format!("threw {e}"));
        }
        let text = |v: &Option<String>| v.clone().unwrap_or_else(|| "null".into());
        let fields = [
            s.wait_mul.to_string(),
            s.number_ticks.to_string(),
            s.paused.to_string(),
            fs(s.save_delay),
            s.redirect
                .as_ref()
                .map_or("null", |r| r.class_name())
                .to_string(),
            s.did_server_disconnect_state.to_string(),
            s.fps_key_down.to_string(),
            s.tick_count.to_string(),
            s.show_animation_viewer.to_string(),
            s.show_attachment_editor.to_string(),
            s.show_chunk_debugger.to_string(),
            s.show_sprite_model_editor.to_string(),
            s.show_tile_geometry_editor.to_string(),
            s.show_global_object_debugger.to_string(),
            text(&s.show_vehicle_editor),
            text(&s.show_world_map_editor),
            s.show_seam_editor.to_string(),
            s.loading.to_string(),
        ];
        h.emit(&format!("= {}", fields.join(" ")));
    }
    std::fs::remove_dir_all(&dir).map_err(io)?;
    Ok(h.out)
}

pub fn route(a: &[String]) -> Option<Result<String, String>> {
    Some(match a.get(1).map(String::as_str) {
        Some("ingame") if a.len() == 4 => ingame(Path::new(&a[3])),
        _ => return None,
    })
}
