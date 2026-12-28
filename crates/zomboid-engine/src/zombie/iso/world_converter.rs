//! zombie.iso.WorldConverter: a save of an older version is copied to `<world>_backup` before it is played. The
//! conversions of the versions below 14 (convertchunks, loadconversionmap) are NOT PORTED.
use std::path::Path;

/// What `convert` found.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Conversion {
    /// No `map_ver.bin`, or the current version
    None,
    /// GameLoadingState.worldVersionError: older than any version the game reads
    WorldVersionError,
    /// The save of this version was copied to its backup
    BackedUp(i32),
}

/// WorldConverter.convert(String, IsoSpriteManager) with ZomboidFileSystem.getGameModeCacheDir(). The error is what
/// leaves `convert`; what the original logs and goes on goes to `logged`.
pub fn convert(
    game_mode_cache_dir: &Path,
    world_name: &str,
    logged: &mut Vec<String>,
) -> Result<Conversion, String> {
    let world = game_mode_cache_dir.join(world_name);
    let Ok(data) = std::fs::read(world.join("map_ver.bin")) else {
        return Ok(Conversion::None);
    };
    let Some(version) = data.first_chunk::<4>() else {
        return Err("java.io.EOFException".to_string());
    };
    let version = i32::from_be_bytes(*version);
    if version >= 253 {
        return Ok(Conversion::None);
    }
    if version < 1 {
        return Ok(Conversion::WorldVersionError);
    }
    // IngameState.createWorld: the name without blanks
    let backup = format!("{world_name}_backup").replace(' ', "_");
    let backup = game_mode_cache_dir.join(backup.trim());
    let copied = std::fs::create_dir_all(&backup).and_then(|()| copy_directory(&world, &backup));
    logged.extend(copied.err().map(|e| format!("IngameState.copyWorld: {e}")));
    if version < 14 {
        logged.push(format!(
            "not ported: WorldConverter.convertchunks (a save of version {version})"
        ));
    }
    Ok(Conversion::BackedUp(version))
}

/// zombie.gameStates.IngameState.copyDirectory
fn copy_directory(from: &Path, to: &Path) -> std::io::Result<()> {
    if !from.is_dir() {
        return std::fs::copy(from, to).map(|_| ());
    }
    if !to.exists() {
        std::fs::create_dir(to)?;
    }
    for child in std::fs::read_dir(from)? {
        let child = child?;
        copy_directory(&child.path(), &to.join(child.file_name()))?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_old_save_is_copied_before_it_is_played() -> std::io::Result<()> {
        let dir = std::env::temp_dir().join(format!("world_converter_{}", std::process::id()));
        let world = dir.join("My World");
        std::fs::create_dir_all(world.join("map/3"))?;
        std::fs::write(world.join("map/3/4.bin"), b"chunk")?;
        let mut logged = Vec::new();
        for (version, want) in [
            (253, Conversion::None),
            (0, Conversion::WorldVersionError),
            (249, Conversion::BackedUp(249)),
        ] {
            std::fs::write(world.join("map_ver.bin"), i32::to_be_bytes(version))?;
            assert_eq!(convert(&dir, "My World", &mut logged), Ok(want));
            assert_eq!(dir.join("My_World_backup").exists(), version == 249);
        }
        assert_eq!(
            std::fs::read(dir.join("My_World_backup/map/3/4.bin"))?,
            b"chunk"
        );
        assert!(logged.is_empty());
        std::fs::remove_dir_all(dir)
    }
}
