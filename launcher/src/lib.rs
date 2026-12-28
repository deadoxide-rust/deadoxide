//! Launcher logic without any UI: registry types, download + sha256 + safe extract, game discovery.
use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::io::Read;
use std::path::{Component, Path, PathBuf};

/// The catalog, progress and patch notes, as they are on the main branch.
pub const SITE: &str = "https://raw.githubusercontent.com/deadoxide-rust/deadoxide/main/site/";
/// The newest release that is not a draft or a pre-release (GitHub's API).
pub const LATEST: &str = "https://api.github.com/repos/deadoxide-rust/deadoxide/releases/latest";
/// The release archive of this platform (`.github/workflows/launcher.yml`), next to its `.sha256`.
const PACKAGE: &str = if cfg!(windows) {
    "deadoxide-windows-x64.zip"
} else {
    "deadoxide-linux-x64.zip"
};

#[derive(Deserialize, Clone, Debug)]
pub struct Mod {
    pub id: String,
    pub name: String,
    pub version: String,
    pub author: String,
    pub description: String,
    pub url: String,
    pub sha256: String,
}
#[derive(Deserialize)]
pub struct Registry {
    pub mods: Vec<Mod>,
}
#[derive(Deserialize, Clone)]
pub struct Area {
    pub name: String,
    pub percent: f32,
    pub measured: bool,
}
#[derive(Deserialize, Clone)]
pub struct Progress {
    pub overall: f32,
    pub generated: String,
    pub areas: Vec<Area>,
}

#[derive(Deserialize, Clone)]
pub struct Release {
    pub version: String,
    pub date: String,
    #[serde(default)]
    pub new: Vec<String>,
    #[serde(default)]
    pub fixed: Vec<String>,
}
#[derive(Deserialize)]
pub struct Changelog {
    pub releases: Vec<Release>,
}

pub fn get_bytes(url: &str) -> Result<Vec<u8>, String> {
    if let Some(p) = url.strip_prefix("file:") {
        let mut v = std::fs::read(p).map_err(|e| e.to_string())?;
        if v.starts_with(&[0xEF, 0xBB, 0xBF]) {
            v.drain(..3);
        }
        return Ok(v);
    }
    let mut r = ureq::get(url).call().map_err(|e| format!("{url}: {e}"))?;
    let mut v = Vec::new();
    r.body_mut()
        .as_reader()
        .take(64 << 20)
        .read_to_end(&mut v)
        .map_err(|e| e.to_string())?;
    if v.starts_with(&[0xEF, 0xBB, 0xBF]) {
        v.drain(..3);
    }
    Ok(v)
}

/// The rule of `zip`'s own `ZipFileData::enclosed_name` (2.6.1), applied to a
/// name whose Windows separators have been turned into `/`: the path is
/// returned only when it cannot escape the directory it is later joined to.
fn enclosed_path(name: &str) -> Option<PathBuf> {
    if name.contains('\0') {
        return None;
    }
    let path = PathBuf::from(name);
    let mut depth = 0usize;
    for component in path.components() {
        match component {
            Component::Prefix(_) | Component::RootDir => return None,
            Component::ParentDir => depth = depth.checked_sub(1)?,
            Component::Normal(_) => depth += 1,
            Component::CurDir => (),
        }
    }
    Some(path)
}

/// Verify sha256, then extract. Entries that would escape `dest` (zip-slip) are rejected.
pub fn install(m: &Mod, base: &str, mods_dir: &Path) -> Result<PathBuf, String> {
    let url = if m.url.contains("://") || m.url.starts_with("file:") {
        m.url.clone()
    } else {
        format!("{base}{}", m.url)
    };
    let dest = mods_dir.join(&m.id);
    fetch_archive(&url, &m.sha256, &dest)?;
    Ok(dest)
}

/// Download a zip, verify its sha256, then extract it into `dest`.
fn fetch_archive(url: &str, sha256: &str, dest: &Path) -> Result<(), String> {
    let data = get_bytes(url)?;
    let got: String = Sha256::digest(&data)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    if !got.eq_ignore_ascii_case(sha256) {
        return Err(format!("sha256 mismatch: expected {sha256}, got {got}"));
    }
    let mut z = zip::ZipArchive::new(std::io::Cursor::new(data)).map_err(|e| e.to_string())?;
    for i in 0..z.len() {
        let mut f = z.by_index(i).map_err(|e| e.to_string())?;
        // Archives built on Windows store `\\` as the separator, which on Linux
        // is an ordinary file name character: normalize before resolving it.
        let rel = enclosed_path(&f.name().replace('\\', "/"))
            .ok_or_else(|| format!("unsafe path in archive: {}", f.name()))?;
        let out = dest.join(rel);
        if f.is_dir() {
            std::fs::create_dir_all(&out).map_err(|e| e.to_string())?;
        } else {
            if let Some(p) = out.parent() {
                std::fs::create_dir_all(p).map_err(|e| e.to_string())?;
            }
            let mut w = std::fs::File::create(&out).map_err(|e| e.to_string())?;
            std::io::copy(&mut f, &mut w).map_err(|e| e.to_string())?;
            #[cfg(unix)]
            if let Some(mode) = f.unix_mode() {
                use std::os::unix::fs::PermissionsExt;
                std::fs::set_permissions(&out, PermissionsExt::from_mode(mode & 0o777))
                    .map_err(|e| e.to_string())?;
            }
        }
    }
    Ok(())
}

#[derive(Deserialize)]
struct Asset {
    name: String,
    browser_download_url: String,
}
#[derive(Deserialize)]
struct Published {
    tag_name: String,
    assets: Vec<Asset>,
}

/// A newer release with an archive for this platform.
#[derive(Clone, Debug)]
pub struct Update {
    pub version: String,
    url: String,
    sha256_url: String,
}

fn numbers(version: &str) -> Option<[u32; 3]> {
    let mut n = version.trim_start_matches('v').split('.').map(str::parse);
    let v = [n.next()?.ok()?, n.next()?.ok()?, n.next()?.ok()?];
    n.next().is_none().then_some(v)
}

/// Ask for the newest release; `None` when `current` is not older or the release has nothing for this platform.
pub fn check_update(latest: &str, current: &str) -> Result<Option<Update>, String> {
    let r: Published =
        serde_json::from_slice(&get_bytes(latest)?).map_err(|e| format!("{latest}: {e}"))?;
    if numbers(&r.tag_name) <= numbers(current) {
        return Ok(None);
    }
    let find = |name: &str| {
        let a = r.assets.iter().find(|a| a.name == name)?;
        Some(a.browser_download_url.clone())
    };
    let files = (find(PACKAGE), find(&format!("{PACKAGE}.sha256")));
    Ok(match files {
        (Some(url), Some(sha256_url)) => Some(Update {
            version: r.tag_name.trim_start_matches('v').into(),
            url,
            sha256_url,
        }),
        _ => None,
    })
}

/// The folder of a downloaded launcher (the archive ships LICENSE beside it), the only one an update may write to.
pub fn package_dir() -> Option<PathBuf> {
    let exe = std::env::current_exe().ok()?;
    let dir = exe.parent()?;
    dir.join("LICENSE").is_file().then(|| dir.to_path_buf())
}

/// Download the release into `dir` and put its files in place. The replaced ones stay as `.old`, since a running
/// program can be renamed but not deleted on Windows; on an error they come back.
pub fn apply_update(u: &Update, dir: &Path) -> Result<(), String> {
    let sum = String::from_utf8(get_bytes(&u.sha256_url)?).map_err(|e| e.to_string())?;
    let new = dir.join("update");
    if new.exists() {
        std::fs::remove_dir_all(&new).map_err(|e| e.to_string())?;
    }
    fetch_archive(&u.url, sum.trim(), &new)?;
    let files = std::fs::read_dir(&new).map_err(|e| e.to_string())?;
    let names: Vec<_> = files.flatten().map(|f| f.file_name()).collect();
    let mut done = vec![];
    for name in &names {
        let (file, old) = (dir.join(name), old_name(&dir.join(name)));
        let r = (|| {
            if file.exists() {
                if old.exists() {
                    std::fs::remove_file(&old)?;
                }
                std::fs::rename(&file, &old)?;
                done.push((file.clone(), Some(old)));
            } else {
                done.push((file.clone(), None));
            }
            std::fs::rename(new.join(name), &file)
        })();
        if let Err(e) = r {
            for (file, old) in done.into_iter().rev() {
                let _ = std::fs::remove_file(&file);
                if let Some(old) = old {
                    let _ = std::fs::rename(old, file);
                }
            }
            return Err(format!("{}: {e}", file.display()));
        }
    }
    let _ = std::fs::remove_dir_all(new);
    Ok(())
}

fn old_name(file: &Path) -> PathBuf {
    let mut old = file.as_os_str().to_owned();
    old.push(".old");
    old.into()
}

/// Delete what the last update replaced.
pub fn clean_update(dir: &Path) {
    for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let name = e.file_name();
        let kept = name.to_str().and_then(|n| n.strip_suffix(".old"));
        if kept.is_some_and(|n| dir.join(n).is_file()) {
            let _ = std::fs::remove_file(e.path());
        }
    }
}

/// The game folder: `PZ_ROOT`, the folder the player chose, a parent of the current one, then the Steam libraries.
pub fn find_game() -> Option<PathBuf> {
    let mut c: Vec<PathBuf> = vec![];
    if let Ok(p) = std::env::var("PZ_ROOT") {
        c.push(p.into());
    }
    if let Ok(p) = std::fs::read_to_string(chosen_file()) {
        c.push(p.trim().into());
    }
    if let Ok(d) = std::env::current_dir() {
        c.extend(d.ancestors().map(Path::to_path_buf));
    }
    if cfg!(windows) {
        let mut steam = vec![PathBuf::from("C:/Program Files (x86)/Steam")];
        #[cfg(windows)]
        if let Ok(p) = windows_registry::CURRENT_USER
            .open("Software\\Valve\\Steam")
            .and_then(|k| k.get_string("SteamPath"))
        {
            steam.insert(0, p.into());
        }
        c.extend(with_libraries(steam));
    } else if let Some(home) = std::env::var_os("HOME") {
        c.extend(linux_steam_roots(Path::new(&home)));
    }
    c.iter().find_map(|p| game_in(p))
}

/// The game folder at `dir`: the folder itself, the one inside it (Linux depot) or the game of a Steam library.
pub fn game_in(dir: &Path) -> Option<PathBuf> {
    let [linux, windows] = game_dirs(dir);
    [
        dir.to_path_buf(),
        dir.join("projectzomboid"),
        linux,
        windows,
    ]
    .into_iter()
    .find(|p| p.join("projectzomboid.jar").is_file())
}

/// The launcher's own folder: the player's choice and, outside a checkout, the port's saves.
pub fn data_dir() -> PathBuf {
    let var = |k: &str| std::env::var_os(k).filter(|v| !v.is_empty());
    let base = if cfg!(windows) {
        var("APPDATA").map(PathBuf::from)
    } else {
        (var("XDG_DATA_HOME").map(PathBuf::from))
            .or_else(|| var("HOME").map(|h| Path::new(&h).join(".local/share")))
    };
    base.unwrap_or_default().join("DeadOxide")
}

fn chosen_file() -> PathBuf {
    data_dir().join("game-folder.txt")
}

/// Remember the folder the player chose.
pub fn save_choice(game: &Path) -> Result<(), String> {
    let text = game.to_str().ok_or("the folder's name is not Unicode")?;
    std::fs::create_dir_all(data_dir())
        .and_then(|()| std::fs::write(chosen_file(), text))
        .map_err(|e| e.to_string())
}

/// The isolated profile: the checkout's inside the game folder when there is one, else the launcher's own.
pub fn profile_dir(game: Option<&Path>) -> PathBuf {
    game.map(|g| g.join("project_zomboid_rust"))
        .filter(|d| d.is_dir())
        .unwrap_or_else(data_dir)
        .join("profile")
}

/// The game version the port reproduces ("42.23.0"), from `reference.lock.json`.
pub fn port_version() -> &'static str {
    const LOCK: &str = include_str!("../../reference.lock.json");
    let value = LOCK
        .split_once("\"game_version_reported_in_ui\": \"")
        .map_or("", |(_, v)| v);
    value.split([' ', '"']).next().unwrap_or("")
}

/// The version of an installed game, read from its `zombie.core.Core`.
pub fn game_version(game: &Path) -> Option<String> {
    let jar = std::fs::File::open(game.join("projectzomboid.jar")).ok()?;
    let mut jar = zip::ZipArchive::new(jar).ok()?;
    let mut class = vec![];
    let mut core = jar.by_name("zombie/core/Core.class").ok()?;
    core.read_to_end(&mut class).ok()?;
    class_version(&class)
}

/// `new GameVersion(42, 23, 0, "")` in the class file: new, dup, three int constants, ldc, invokespecial.
fn class_version(class: &[u8]) -> Option<String> {
    let int = |b: &mut &[u8]| {
        let (n, used) = match **b {
            [op @ 0x03..=0x08, ..] => (op - 0x03, 1),
            [0x10, n, ..] => (n, 2),
            _ => return None,
        };
        *b = &b[used..];
        Some(n)
    };
    (0..class.len()).find_map(|i| {
        let [0xbb, _, _, 0x59, rest @ ..] = &class[i..] else {
            return None;
        };
        let mut b = rest;
        let (major, minor, patch) = (int(&mut b)?, int(&mut b)?, int(&mut b)?);
        matches!(b, [0x12, _, 0xb7, ..] | [0x13, _, _, 0xb7, ..])
            .then(|| format!("{major}.{minor}.{patch}"))
    })
}

/// Linux Steam installs: native (both the XDG path and the legacy `~/.steam` links) and Flatpak,
/// plus every extra library listed in each one's `libraryfolders.vdf`.
pub fn linux_steam_roots(home: &Path) -> Vec<PathBuf> {
    with_libraries(
        [
            ".local/share/Steam",
            ".steam/steam",
            ".steam/root",
            ".var/app/com.valvesoftware.Steam/.local/share/Steam",
        ]
        .map(|base| home.join(base)),
    )
}

/// Each Steam folder, followed by the libraries its `libraryfolders.vdf` lists.
fn with_libraries(steam: impl IntoIterator<Item = PathBuf>) -> Vec<PathBuf> {
    let mut roots = vec![];
    for root in steam {
        let vdf = root.join("steamapps/libraryfolders.vdf");
        roots.push(root);
        if let Ok(text) = std::fs::read_to_string(vdf) {
            roots.extend(library_paths(&text));
        }
    }
    roots
}

/// The `"path"` values of a Steam `libraryfolders.vdf`.
pub fn library_paths(vdf: &str) -> Vec<PathBuf> {
    vdf.lines()
        .filter_map(|line| {
            let mut quoted = line.split('"').skip(1).step_by(2);
            (quoted.next() == Some("path"))
                .then(|| quoted.next())
                .flatten()
                .map(|p| PathBuf::from(p.replace("\\\\", "\\")))
        })
        .collect()
}

/// Where the game lives inside a Steam library. The Linux depot puts the files one level
/// deeper, in `ProjectZomboid/projectzomboid`.
pub fn game_dirs(library: &Path) -> [PathBuf; 2] {
    let game = library.join("steamapps/common/ProjectZomboid");
    [game.join("projectzomboid"), game]
}

pub fn find_client() -> Option<PathBuf> {
    let name = if cfg!(windows) {
        "zomboid-client.exe"
    } else {
        "zomboid-client"
    };
    let mut c = vec![];
    if let Ok(e) = std::env::current_exe() {
        if let Some(d) = e.parent() {
            c.push(d.join(name));
        }
    }
    c.push(PathBuf::from("target/release").join(name));
    c.push(PathBuf::from("project_zomboid_rust/target/release").join(name));
    c.into_iter().find(|p| p.exists())
}

pub fn find_players_db(dir: &Path) -> Option<PathBuf> {
    for e in std::fs::read_dir(dir).ok()?.flatten() {
        let p = e.path();
        if p.is_dir() {
            if let Some(f) = find_players_db(&p) {
                return Some(f);
            }
        } else if p.file_name().is_some_and(|n| n == "players.db") {
            return Some(p);
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn site() -> String {
        format!(
            "file:{}/../site/",
            env!("CARGO_MANIFEST_DIR").replace(std::path::MAIN_SEPARATOR, "/")
        )
    }
    fn catalog_mod() -> Mod {
        let b = get_bytes(&format!("{}registry.json", site())).unwrap();
        serde_json::from_slice::<Registry>(&b)
            .unwrap()
            .mods
            .remove(0)
    }

    #[test]
    fn installs_the_catalog_mod_into_a_fresh_dir() {
        let dir = std::env::temp_dir().join(format!("deadoxide-test-{}", std::process::id()));
        let out = install(&catalog_mod(), &site(), &dir).unwrap();
        let lua = std::fs::read_to_string(out.join("media/lua/client/HelloDeadOxide.lua")).unwrap();
        assert!(lua.contains("mod loaded"));
        assert!(out.join("mod.info").exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    fn archive(id: &str, entries: &[(&str, &[u8])]) -> (Mod, PathBuf) {
        use std::io::Write as _;
        let dir =
            std::env::temp_dir().join(format!("deadoxide-archive-{}-{id}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let mut z = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
        for (entry, body) in entries {
            z.start_file(*entry, zip::write::SimpleFileOptions::default())
                .unwrap();
            z.write_all(body).unwrap();
        }
        let bytes = z.finish().unwrap().into_inner();
        let file = dir.join("mod.zip");
        std::fs::write(&file, &bytes).unwrap();
        let sha256 = Sha256::digest(&bytes)
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect::<String>();
        let m = Mod {
            id: id.into(),
            name: id.into(),
            version: "1.0.0".into(),
            author: "test".into(),
            description: String::new(),
            url: format!("file:{}", file.display()),
            sha256,
        };
        (m, dir.join("mods"))
    }

    #[test]
    fn windows_separators_become_directories() {
        let (m, mods) = archive(
            "backslash",
            &[
                ("media\\lua\\client\\HelloDeadOxide.lua", b"mod loaded"),
                ("mod.info", b"name=Hello"),
            ],
        );
        let out = install(&m, "file:", &mods).unwrap();
        let lua = std::fs::read_to_string(out.join("media/lua/client/HelloDeadOxide.lua")).unwrap();
        assert!(lua.contains("mod loaded"));
        // On Windows `\` is the separator, so a path check cannot tell a literal-backslash name apart; list the names.
        let literal = std::fs::read_dir(&out)
            .unwrap()
            .filter_map(|e| e.ok())
            .any(|e| e.file_name().to_string_lossy().contains('\\'));
        assert!(!literal);
        let _ = std::fs::remove_dir_all(&mods);
    }

    #[test]
    fn traversal_is_rejected() {
        let (m, mods) = archive("traversal", &[("../escape.lua", b"x")]);
        let err = install(&m, "file:", &mods).unwrap_err();
        assert!(err.contains("unsafe path"), "{err}");
        assert!(!mods.join("escape.lua").exists());
        let _ = std::fs::remove_dir_all(&mods);
    }

    #[test]
    fn parent_dir_that_stays_inside_still_resolves() {
        let (m, mods) = archive("inside", &[("media/../mod.info", b"name=Hello")]);
        let out = install(&m, "file:", &mods).unwrap();
        assert!(out.join("mod.info").is_file());
        let _ = std::fs::remove_dir_all(&mods);
    }

    #[test]
    fn wrong_sha256_installs_nothing() {
        let dir = std::env::temp_dir().join(format!("deadoxide-test-bad-{}", std::process::id()));
        let mut m = catalog_mod();
        m.sha256 = "0".repeat(64);
        assert!(install(&m, &site(), &dir).unwrap_err().contains("sha256"));
        assert!(!dir.exists());
    }

    #[test]
    fn reads_steam_library_paths() {
        let vdf = "\"libraryfolders\"\n{\n\t\"0\"\n\t{\n\t\t\"path\"\t\t\"/home/u/.local/share/Steam\"\n\t\t\"label\"\t\t\"\"\n\t\t\"apps\"\n\t\t{\n\t\t\t\"108600\"\t\t\"0\"\n\t\t}\n\t}\n\t\"1\"\n\t{\n\t\t\"path\"\t\t\"D:\\\\SteamLibrary\"\n\t}\n}\n";
        assert_eq!(
            library_paths(vdf),
            [
                PathBuf::from("/home/u/.local/share/Steam"),
                PathBuf::from("D:\\SteamLibrary")
            ]
        );
    }

    #[test]
    fn finds_the_linux_depot_in_an_extra_flatpak_library() {
        let home = std::env::temp_dir().join(format!("deadoxide-home-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&home);
        let library = home.join("games");
        let flatpak = home.join(".var/app/com.valvesoftware.Steam/.local/share/Steam/steamapps");
        std::fs::create_dir_all(&flatpak).unwrap();
        std::fs::write(
            flatpak.join("libraryfolders.vdf"),
            format!(
                "\"libraryfolders\"\n{{\n\t\"1\"\n\t{{\n\t\t\"path\"\t\t\"{}\"\n\t}}\n}}\n",
                library.display()
            ),
        )
        .unwrap();
        let game = library.join("steamapps/common/ProjectZomboid/projectzomboid");
        std::fs::create_dir_all(&game).unwrap();
        std::fs::write(game.join("projectzomboid.jar"), b"").unwrap();
        let found = linux_steam_roots(&home)
            .iter()
            .flat_map(|r| game_dirs(r))
            .find(|p| p.join("projectzomboid.jar").exists());
        assert_eq!(found, Some(game));
        let _ = std::fs::remove_dir_all(&home);
    }

    #[test]
    fn finds_the_game_from_any_folder_a_player_may_choose() {
        let lib = std::env::temp_dir().join(format!("deadoxide-choose-{}", std::process::id()));
        let game = lib.join("steamapps/common/ProjectZomboid");
        std::fs::create_dir_all(&game).unwrap();
        assert_eq!(game_in(&lib), None);
        std::fs::write(game.join("projectzomboid.jar"), "").unwrap();
        assert_eq!(game_in(&lib), Some(game.clone()));
        assert_eq!(game_in(&game), Some(game));
        std::fs::remove_dir_all(&lib).unwrap();
    }

    #[test]
    fn reads_the_version_a_core_class_builds() {
        // javap -c of 42.23.0: new, dup, bipush 42, bipush 23, iconst_0, ldc_w "", invokespecial
        let code = b"\x00\xbb\x01\x02\x59\x10\x2a\x10\x17\x03\x13\x01\x02\xb7\x00\x01";
        assert_eq!(class_version(code).as_deref(), Some("42.23.0"));
        assert_eq!(class_version(&code[..9]), None);
        assert_eq!(port_version().split('.').count(), 3);
    }

    #[test]
    #[ignore = "requires the installed game (PZ_ROOT)"]
    fn the_installed_game_has_the_ports_version() {
        let game = PathBuf::from(std::env::var_os("PZ_ROOT").unwrap());
        assert_eq!(game_version(&game).as_deref(), Some(port_version()));
    }

    /// A release folder: `latest.json` and the archive, all through `file:`. Returns the install folder and the API address.
    fn release(id: &str, tag: &str, files: &[(&str, &[u8])]) -> (PathBuf, String) {
        let (m, tmp) = archive(id, files);
        std::fs::create_dir_all(&tmp).unwrap();
        let url = |n: &str| format!("file:{}", tmp.join(n).display()).replace('\\', "/");
        std::fs::write(tmp.join("sum"), format!("{}\r\n", m.sha256)).unwrap();
        let assets = [
            (PACKAGE.to_string(), m.url.replace('\\', "/")),
            (format!("{PACKAGE}.sha256"), url("sum")),
        ]
        .map(|(name, u)| format!(r#"{{"name":"{name}","browser_download_url":"{u}"}}"#));
        let json = format!(r#"{{"tag_name":"{tag}","assets":[{}]}}"#, assets.join(","));
        std::fs::write(tmp.join("latest.json"), json).unwrap();
        let dir = tmp.join("installed");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("a.exe"), "old a").unwrap();
        std::fs::write(dir.join("b.exe"), "old b").unwrap();
        (dir, url("latest.json"))
    }

    #[test]
    fn an_update_replaces_the_files_and_cleans_up() {
        let (dir, latest) = release("update", "v0.10.0", &[("a.exe", b"new a"), ("c", b"new c")]);
        assert!(check_update(&latest, "0.10.0").unwrap().is_none());
        assert!(check_update(&latest, "0.11.0").unwrap().is_none());
        let u = check_update(&latest, "0.9.9").unwrap().unwrap();
        assert_eq!(u.version, "0.10.0");
        apply_update(&u, &dir).unwrap();
        let read = |n: &str| std::fs::read_to_string(dir.join(n)).unwrap();
        assert_eq!(
            [read("a.exe"), read("b.exe"), read("c")],
            ["new a", "old b", "new c"]
        );
        assert_eq!(read("a.exe.old"), "old a");
        clean_update(&dir);
        assert!(!dir.join("a.exe.old").exists() && !dir.join("update").exists());
    }

    #[test]
    fn a_failed_update_leaves_the_old_files() {
        // a folder that is not empty sits where `b.exe` would be set aside: the second swap cannot finish
        let (dir, latest) = release(
            "rollback",
            "v9.0.0",
            &[("a.exe", b"new a"), ("b.exe", b"new b")],
        );
        std::fs::create_dir_all(dir.join("b.exe.old/x")).unwrap();
        let u = check_update(&latest, "0.1.0").unwrap().unwrap();
        assert!(apply_update(&u, &dir).is_err());
        let read = |n: &str| std::fs::read_to_string(dir.join(n)).unwrap();
        assert_eq!([read("a.exe"), read("b.exe")], ["old a", "old b"]);
        let bad = Update {
            sha256_url: u.url.clone(),
            ..u
        };
        assert!(apply_update(&bad, &dir).is_err());
        assert_eq!(read("a.exe"), "old a");
    }
}
