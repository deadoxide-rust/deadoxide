//! zombie.network.id.ObjectIDManager: persistence of permanent object ID counters.

use std::path::Path;

/// zombie.network.id.ObjectIDManager.checkForSaveDataFile(true) and save(DataOutputStream): write the version,
/// permanent-type count and zero last IDs of a new world. The original `clear` sets all last IDs to zero first.
/// Only a server calls it (`GameServer`, `ServerMap`): a single-player save has no such file.
pub fn write_new_game_ids(save_dir: &Path) -> Result<Vec<u8>, String> {
    std::fs::create_dir_all(save_dir).map_err(|e| e.to_string())?;
    let mut bytes = Vec::with_capacity(41);
    bytes.extend_from_slice(&253_i32.to_be_bytes());
    bytes.push(4);
    for index in [2_u8, 3, 4, 5] {
        bytes.push(index);
        bytes.extend_from_slice(&0_i64.to_be_bytes());
    }
    std::fs::write(save_dir.join("id_manager_data.bin"), &bytes).map_err(|e| e.to_string())?;
    Ok(bytes)
}
