//! zombie.savefile.PlayerDBHelper: the players of a save (`players.db`), read for the menu. `Core.noSave` is false
//! there, so its checks are left out.
use std::path::Path;

use rusqlite::{Connection, OptionalExtension};

use crate::zombie::vehicles::vehicle_db_helper;

/// `SELECT isDead FROM localPlayers WHERE id=?` (`ResultSet.getBoolean`: null reads false); a missing file, no row
/// or an error is not alive.
pub(crate) fn alive_in(db_file: &Path, id: i32) -> bool {
    if !db_file.exists() {
        return false;
    }
    let query = || -> rusqlite::Result<Option<bool>> {
        Connection::open(db_file)?
            .query_row("SELECT isDead FROM localPlayers WHERE id=?", [id], |r| {
                Ok(r.get::<_, Option<i64>>(0)?.unwrap_or(0) != 0)
            })
            .optional()
    };
    matches!(query(), Ok(Some(false)))
}

/// zombie.savefile.PlayerDBHelper.isPlayerAlive: `map_p.bin`, then `vehicles.db`, then `players.db`.
pub fn is_player_alive(save_dir: &str, player_sql_id: i32) -> bool {
    let dir = Path::new(save_dir);
    if dir.join("map_p.bin").exists() || vehicle_db_helper::is_player_alive(save_dir, player_sql_id)
    {
        return true;
    }
    player_sql_id != -1 && alive_in(&dir.join("players.db"), player_sql_id)
}

/// zombie.savefile.PlayerDBHelper.setPlayer1: the chosen row changes places with row 1; an id of 0 or less only sends
/// row 1 to the end, so that the next game starts a new character.
pub fn set_player1(save_dir: &str, sql_id: i32) -> rusqlite::Result<()> {
    let db_file = Path::new(save_dir).join("players.db");
    if sql_id == 1 || !db_file.exists() {
        return Ok(());
    }
    let connection = Connection::open(db_file)?;
    let ids: Vec<i32> = connection
        .prepare("SELECT id FROM localPlayers")?
        .query_map([], |r| r.get(0))?
        .collect::<rusqlite::Result<_>>()?;
    let max_id = ids.iter().copied().fold(-1, i32::max);
    let has_player1 = ids.contains(&1);
    let rename = |to: i32, from: i32| {
        let sql = "UPDATE localPlayers SET id=? WHERE id=?";
        connection.execute(sql, [to, from]).map(|_| ())
    };
    if sql_id <= 0 {
        return if has_player1 {
            rename(max_id + 1, 1)
        } else {
            Ok(())
        };
    }
    if !ids.contains(&sql_id) {
        return Ok(());
    }
    if has_player1 {
        rename(max_id + 1, 1)?;
        rename(1, sql_id)?;
        rename(sql_id, max_id + 1)
    } else {
        rename(1, sql_id)
    }
}

/// zombie.savefile.PlayerDBHelper.getPlayers: (id, name, isDead) of every `localPlayers` row; none without
/// `players.db`.
pub fn get_players(save_dir: &str) -> rusqlite::Result<Vec<(i32, Option<String>, bool)>> {
    let db_file = Path::new(save_dir).join("players.db");
    if !db_file.exists() {
        return Ok(Vec::new());
    }
    let connection = Connection::open(db_file)?;
    let mut statement = connection.prepare("SELECT id, name, isDead FROM localPlayers")?;
    let rows = statement.query_map([], |r| {
        Ok((
            r.get::<_, Option<i32>>(0)?.unwrap_or(0),
            r.get(1)?,
            r.get::<_, Option<i64>>(2)?.unwrap_or(0) != 0,
        ))
    })?;
    rows.collect()
}

#[cfg(test)]
mod tests {
    use rusqlite::Connection;

    /// The chosen character becomes the first one and the first takes its number; -1 leaves no first character
    #[test]
    fn the_chosen_player_becomes_the_first() {
        let dir = std::env::temp_dir().join(format!("pz-player1-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("players.db");
        let db = Connection::open(&file).unwrap();
        db.execute_batch(
            "CREATE TABLE localPlayers (id INTEGER PRIMARY KEY, name TEXT, isDead BOOLEAN);
             INSERT INTO localPlayers VALUES (1, 'Ann', 1), (2, 'Bob', 0), (3, 'Cid', 0);",
        )
        .unwrap();
        drop(db);
        let names = || {
            let mut v: Vec<_> = super::get_players(dir.to_str().unwrap())
                .unwrap()
                .into_iter()
                .map(|(id, name, _)| format!("{id} {}", name.unwrap()))
                .collect();
            v.sort();
            v
        };
        super::set_player1(dir.to_str().unwrap(), 3).unwrap();
        assert_eq!(names(), ["1 Cid", "2 Bob", "3 Ann"]);
        super::set_player1(dir.to_str().unwrap(), 9).unwrap();
        assert_eq!(names(), ["1 Cid", "2 Bob", "3 Ann"]);
        super::set_player1(dir.to_str().unwrap(), -1).unwrap();
        assert_eq!(names(), ["2 Bob", "3 Ann", "4 Cid"]);
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
