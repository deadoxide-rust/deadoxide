//! Isolated, restartable copy of an offline save. All changes are staged on the
//! destination filesystem; publication never overwrites another directory.
use std::{
    collections::BTreeMap,
    fs,
    io::{self, Write},
    path::{Path, PathBuf},
};
use zomboid_engine::zombie::characters::iso_player::PlayerData;

#[derive(Debug)]
pub struct NativePlayerUpdate {
    pub source_db: PathBuf,
    pub expected: PlayerData,
    pub replacement: PlayerData,
}

#[derive(Debug, PartialEq, Eq)]
pub(super) struct Stamp {
    len: u64,
    modified: std::time::SystemTime,
    directory: bool,
    #[cfg(unix)]
    identity: (u64, u64, i64, i64),
}

fn stamp(meta: &fs::Metadata) -> io::Result<Stamp> {
    #[cfg(unix)]
    use std::os::unix::fs::MetadataExt;
    Ok(Stamp {
        len: meta.len(),
        modified: meta.modified()?,
        directory: meta.is_dir(),
        #[cfg(unix)]
        identity: (meta.dev(), meta.ino(), meta.ctime(), meta.ctime_nsec()),
    })
}

pub(super) fn scan(root: &Path) -> Result<BTreeMap<PathBuf, Stamp>, String> {
    fn walk(root: &Path, rel: &Path, out: &mut BTreeMap<PathBuf, Stamp>) -> Result<(), String> {
        let path = root.join(rel);
        let meta = fs::symlink_metadata(&path).map_err(|e| format!("{}: {e}", path.display()))?;
        if meta.file_type().is_symlink() || (!meta.is_file() && !meta.is_dir()) {
            return Err(format!("unsupported save entry {}", path.display()));
        }
        if !rel.as_os_str().is_empty() {
            let name = rel.file_name().unwrap().to_string_lossy();
            if ["-wal", "-shm", "-journal"]
                .iter()
                .any(|suffix| name.ends_with(suffix))
            {
                return Err(format!(
                    "save must be offline with no SQLite sidecars: {}",
                    path.display()
                ));
            }
            out.insert(rel.to_path_buf(), stamp(&meta).map_err(|e| e.to_string())?);
        }
        if meta.is_dir() {
            for entry in fs::read_dir(&path).map_err(|e| e.to_string())? {
                walk(
                    root,
                    &rel.join(entry.map_err(|e| e.to_string())?.file_name()),
                    out,
                )?;
            }
        }
        Ok(())
    }
    let mut result = BTreeMap::new();
    walk(root, Path::new(""), &mut result)?;
    Ok(result)
}

fn write_file(path: &Path, data: &[u8]) -> Result<(), String> {
    let mut file = fs::File::create_new(path).map_err(|e| format!("{}: {e}", path.display()))?;
    file.write_all(data)
        .and_then(|_| file.sync_all())
        .map_err(|e| e.to_string())
}

fn sync_dir(path: &Path) -> Result<(), String> {
    fs::File::open(path)
        .and_then(|f| f.sync_all())
        .map_err(|e| format!("{}: {e}", path.display()))
}

struct Staging(PathBuf);
impl Drop for Staging {
    fn drop(&mut self) {
        if !self.0.as_os_str().is_empty() {
            let _ = fs::remove_dir_all(&self.0);
        }
    }
}

#[cfg(target_os = "linux")]
fn publish(stage: &Path, dest: &Path) -> Result<(), String> {
    use std::{ffi::CString, os::unix::ffi::OsStrExt};
    let a = CString::new(stage.as_os_str().as_bytes()).map_err(|e| e.to_string())?;
    let b = CString::new(dest.as_os_str().as_bytes()).map_err(|e| e.to_string())?;
    // RENAME_NOREPLACE is mandatory: ordinary Unix rename can replace an empty
    // directory created concurrently by another program.
    let rc = unsafe {
        libc::renameat2(
            libc::AT_FDCWD,
            a.as_ptr(),
            libc::AT_FDCWD,
            b.as_ptr(),
            libc::RENAME_NOREPLACE,
        )
    };
    if rc != 0 {
        return Err(format!(
            "atomic save publication: {}",
            io::Error::last_os_error()
        ));
    }
    Ok(())
}

#[cfg(not(target_os = "linux"))]
fn publish(_stage: &Path, _dest: &Path) -> Result<(), String> {
    Err("atomic no-replace native save publication currently requires Linux".into())
}

/// A private staged copy allows replacing its copied chunks, not original ones.
/// The source must be closed by other writers. Directory inventories and file
/// identity/size/timestamps are checked again before publication. A crash before
/// rename leaves only a clearly named staging directory, never a visible save.
pub(super) fn commit_snapshot(
    source: &Path,
    destination: &Path,
    chunks: &[(i32, i32, Vec<u8>)],
    player: &NativePlayerUpdate,
    baseline: &BTreeMap<PathBuf, Stamp>,
    zone_bytes: Option<&[u8]>,
) -> Result<(), String> {
    #[cfg(target_arch = "wasm32")]
    {
        let _ = (source, destination, chunks, player, baseline, zone_bytes);
        return Err("native save requires SQLite".into());
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        let source = source.canonicalize().map_err(|e| e.to_string())?;
        let parent = destination
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .unwrap_or(Path::new("."))
            .canonicalize()
            .map_err(|e| e.to_string())?;
        let dest = parent.join(destination.file_name().ok_or("invalid save destination")?);
        if parent.starts_with(&source) || fs::symlink_metadata(&dest).is_ok() {
            return Err("destination must be new and outside source".into());
        }
        let db = player.source_db.canonicalize().map_err(|e| e.to_string())?;
        let rel = db
            .strip_prefix(&source)
            .map_err(|_| "player DB is not in source save")?;
        if rel.components().count() != 1 {
            return Err("expected local player database directly in save folder".into());
        }
        let original = scan(&source)?;
        if original.contains_key(Path::new("map_p.bin")) {
            return Err("legacy map_p.bin alongside database is not admitted".into());
        }
        if &original != baseline {
            return Err(
                "source save changed since scene initialization; refusing stale snapshot".into(),
            );
        }
        if !original.get(rel).is_some_and(|s| !s.directory) {
            return Err("source player DB missing".into());
        }
        if rel != Path::new("players.db") && original.contains_key(Path::new("players.db")) {
            // A fixture may use a separate SQL envelope. Don't silently replace
            // another genuine players.db, even if it has no local player.
            return Err("alternate player DB conflicts with source players.db; prepare an isolated fixture first".into());
        }
        let stage = parent.join(format!(
            ".deadoxide-stage-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_err(|e| e.to_string())?
                .as_nanos()
        ));
        fs::create_dir(&stage).map_err(|e| e.to_string())?;
        let mut guard = Staging(stage.clone());
        for (path, info) in &original {
            let from = source.join(path);
            let to = stage.join(path);
            if info.directory {
                fs::create_dir(&to).map_err(|e| e.to_string())?;
            } else {
                let mut input = fs::File::open(&from).map_err(|e| e.to_string())?;
                if stamp(&input.metadata().map_err(|e| e.to_string())?)
                    .map_err(|e| e.to_string())?
                    != *info
                {
                    return Err("source changed before copy".into());
                }
                let mut output = fs::File::create_new(&to).map_err(|e| e.to_string())?;
                let copied = io::copy(&mut input, &mut output).map_err(|e| e.to_string())?;
                output.sync_all().map_err(|e| e.to_string())?;
                if copied != info.len
                    || stamp(&input.metadata().map_err(|e| e.to_string())?)
                        .map_err(|e| e.to_string())?
                        != *info
                {
                    return Err("source changed during copy".into());
                }
            }
        }
        if rel != Path::new("players.db") {
            fs::rename(stage.join(rel), stage.join("players.db")).map_err(|e| e.to_string())?;
        }
        zomboid_engine::zombie::characters::iso_player::player_db::update_staged_player(
            &stage.join("players.db"),
            &player.expected,
            &player.replacement,
        )?;
        fs::File::open(stage.join("players.db"))
            .and_then(|f| f.sync_all())
            .map_err(|e| e.to_string())?;
        for (wx, wy, bytes) in chunks {
            let dir = stage.join("map").join(wx.to_string());
            fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
            let path = dir.join(format!("{wy}.bin"));
            // This file belongs exclusively to our private staging tree.
            if path.exists() {
                fs::remove_file(&path).map_err(|e| e.to_string())?;
            }
            write_file(&path, bytes)?;
            sync_dir(&dir)?;
        }
        if let Some(bytes) = zone_bytes {
            let path = stage.join("map_zone.bin");
            if !original
                .get(Path::new("map_zone.bin"))
                .is_some_and(|s| !s.directory && s.len == bytes.len() as u64)
            {
                return Err("construction zone source missing or length changed".into());
            }
            let old = fs::read(&path).map_err(|e| e.to_string())?;
            if old
                .iter()
                .zip(bytes)
                .any(|(&a, &b)| a != b && (a != 0 || b != 1))
            {
                return Err("construction zone rewrite changed nonflag bytes".into());
            }
            fs::remove_file(&path).map_err(|e| e.to_string())?;
            write_file(&path, bytes)?;
        }
        let marker = stage.join("DEADOXIDE_NATIVE_SAVE.txt");
        if marker.exists() {
            fs::remove_file(&marker).map_err(|e| e.to_string())?;
        }
        write_file(&marker,format!("Native v249 save copy; {} changed chunks; local player {}\nUnported player/world fields preserved, not simulated.\n",chunks.len(),player.replacement.sql_id).as_bytes())?;
        let staged = scan(&stage)?;
        for (path, info) in staged.iter().rev() {
            if info.directory {
                sync_dir(&stage.join(path))?;
            }
        }
        sync_dir(&stage)?;
        if scan(&source)? != original {
            return Err("source save changed during snapshot; close all other writers".into());
        }
        publish(&stage, &dest)?;
        // Stage path no longer exists; the guard cannot touch the published save.
        guard.0.clear();
        drop(guard);
        sync_dir(&parent).map_err(|e| {
            format!(
                "save published at {} but parent durability not confirmed: {e}",
                dest.display()
            )
        })?;
        Ok(())
    }
}
