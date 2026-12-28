//! zombie.vehicles.VehicleDBHelper: whether a save's player lives, as `vehicles.db` tells it.
use std::path::Path;

/// zombie.vehicles.VehicleDBHelper.isPlayerAlive: `map_p.bin` means alive; id -1 is not; else `isDead` of the
/// `localPlayers` row in `vehicles.db` (no file, no row or any SQL error: not alive). The `setReadable` is not done.
pub fn is_player_alive(save_dir: &str, player_sql_id: i32) -> bool {
    let dir = Path::new(save_dir);
    if dir.join("map_p.bin").exists() {
        return true;
    }
    player_sql_id != -1
        && crate::zombie::savefile::player_db_helper::alive_in(
            &dir.join("vehicles.db"),
            player_sql_id,
        )
}
