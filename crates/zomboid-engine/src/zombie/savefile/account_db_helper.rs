//! zombie.savefile.AccountDBHelper: the server list database (`<cache>/db/ServerList.db`, SQLite) the multiplayer
//! screen reads. The original talks to it through the xerial JDBC driver (PZSQLUtils.getConnection); the port uses
//! rusqlite on the same file with the same SQL.
use std::path::{Path, PathBuf};

use rusqlite::types::ValueRef;
use rusqlite::{Connection, Row};

use crate::zombie::network::server::{Account, LocalDateTime, Server};

/// zombie.core.znet.SteamUtils.isSteamModeEnabled: the port runs without Steam.
const STEAM_MODE_ENABLED: bool = false;

const CREATE_SERVER: &str = "CREATE TABLE IF NOT EXISTS server (\n id INTEGER PRIMARY KEY AUTOINCREMENT,\n name TEXT NOT NULL,\n ip TEXT NOT NULL,\n port INTEGER NOT NULL,\n serverPassword TEXT,\n description TEXT,\n mods TEXT,\n icon BLOB,\n banner BLOB,\n panelBackground BLOB,\n screenBackground BLOB,\n lastOnline TEXT,\n lastDataUpdate TEXT\n);";
const CREATE_ACCOUNT: &str = "CREATE TABLE IF NOT EXISTS account (\n id INTEGER PRIMARY KEY AUTOINCREMENT,\n serverId INTEGER NOT NULL,\n playerFirstAndLastName  TEXT,\n username TEXT NOT NULL,\n password TEXT,\n isSavePassword INTEGER DEFAULT 0,\n isUseSteamRelay INTEGER DEFAULT 0,\n authType INTEGER DEFAULT 1,\n icon BLOB,\n timePlayed INTEGER DEFAULT 0,\n lastLogon TEXT,\n FOREIGN KEY (serverId) REFERENCES server (id)\n);";
const SERVER_SQL: &str = "SELECT s.* FROM server s LEFT JOIN account a ON s.id = a.serverId GROUP BY s.id ORDER BY MAX(a.lastLogon) DESC NULLS LAST;";
const ACCOUNT_SQL: &str = "SELECT * FROM account WHERE serverId = ?";

/// zombie.savefile.AccountDBHelper (the instance getInstance makes).
#[derive(Default)]
pub struct AccountDBHelper {
    conn: Option<Connection>,
}

impl AccountDBHelper {
    /// zombie.savefile.AccountDBHelper.create: opens `<cache>/db/ServerList.db` (the folder made with mkdirs), making
    /// its two tables when the file is new, then `PRAGMA JOURNAL_MODE=TRUNCATE` and `setAutoCommit(false)` (the
    /// driver's `begin;`). `Err` is a path where the original logs and calls `System.exit(1)`, or one not ported:
    /// the import of an old `<cache>/Lua/ServerList.txt` (parseInputFile).
    pub fn create(&mut self, cache_dir: &Path) -> Result<(), String> {
        if self.conn.is_some() {
            return Ok(());
        }
        let db_dir = cache_dir.join("db");
        if !db_dir.exists() {
            let _ = std::fs::create_dir_all(&db_dir);
        }
        let db_file = db_dir.join(if STEAM_MODE_ENABLED {
            "ServerListSteam.db"
        } else {
            "ServerList.db"
        });
        if !db_file.exists() {
            let made = std::fs::File::create(&db_file)
                .map_err(|e| e.to_string())
                .and_then(|_| Connection::open(&db_file).map_err(|e| e.to_string()))
                .and_then(|conn| {
                    conn.execute_batch(CREATE_SERVER)
                        .and_then(|_| conn.execute_batch(CREATE_ACCOUNT))
                        .map_err(|e| e.to_string())?;
                    Ok(conn)
                });
            match made {
                Ok(conn) => self.conn = Some(conn),
                Err(e) => return Err(format!("failed to create accounts database: {e}")),
            }
        }
        if self.conn.is_none() {
            match Connection::open(&db_file) {
                Ok(conn) => self.conn = Some(conn),
                Err(e) => return Err(format!("failed to create ServerList database: {e}")),
            }
        }
        let Some(conn) = self.conn.as_ref() else {
            return Err("failed to create ServerList database".into());
        };
        // `stat.executeQuery("PRAGMA JOURNAL_MODE=TRUNCATE;")`: the pragma answers with one row
        conn.query_row("PRAGMA JOURNAL_MODE=TRUNCATE;", [], |_| Ok(()))
            .map_err(|e| format!("failed to config ServerList.db: {e}"))?;
        // setAutoCommit(false): a failure is only logged
        let _ = conn.execute_batch("begin;");
        let old = lua_cache_dir(cache_dir).join(if STEAM_MODE_ENABLED {
            "ServerListSteam.txt"
        } else {
            "ServerList.txt"
        });
        if old.exists() {
            return Err(format!(
                "not ported: AccountDBHelper.parseInputFile ({})",
                old.display()
            ));
        }
        Ok(())
    }

    /// zombie.savefile.AccountDBHelper.getServerList: `create()`, then every server row (most recent account logon
    /// first) with its accounts; the connection is closed at the end. An SQLException is printed and the servers
    /// read so far are returned (the connection stays open); `Err` is what leaves the method (a RuntimeException
    /// from loadAccountsForServer, or create's exit paths).
    pub fn get_server_list(&mut self, cache_dir: &Path) -> Result<Vec<Server>, String> {
        self.create(cache_dir)?;
        let mut servers = Vec::new();
        let Some(conn) = self.conn.as_ref() else {
            return Ok(servers);
        };
        match read_servers(conn, &mut servers) {
            Ok(Ok(())) => {
                // conn.close(); conn = null (the open transaction is rolled back)
                self.conn = None;
            }
            Ok(Err(e)) => return Err(e),
            Err(e) => eprintln!("Error retrieving server list: {e}"),
        }
        Ok(servers)
    }
}

/// zombie.Lua.LuaManager.getLuaCacheDir: `<cache dir>/Lua`, made (mkdir) when missing.
fn lua_cache_dir(cache_dir: &Path) -> PathBuf {
    let dir = cache_dir.join("Lua");
    if !dir.exists() {
        let _ = std::fs::create_dir(&dir);
    }
    dir
}

/// getServerList's query loop. The outer `Err` is an SQLException; the inner one a RuntimeException.
fn read_servers(
    conn: &Connection,
    servers: &mut Vec<Server>,
) -> rusqlite::Result<Result<(), String>> {
    let mut stmt = conn.prepare(SERVER_SQL)?;
    let mut rows = stmt.query([])?;
    while let Some(rs) = rows.next()? {
        let mut server = Server {
            id: get_int(rs, "id")?,
            name: get_string(rs, "name")?,
            host: get_string(rs, "ip")?,
            port: get_int(rs, "port")?,
            serverpwd: String::new(),
            description: None,
            last_online: None,
            last_data_update: None,
            accounts: Vec::new(),
        };
        server.set_server_password(get_string(rs, "serverPassword")?);
        server.description = get_string(rs, "description")?;
        server.last_online = parse_date_time(get_string(rs, "lastOnline")?.as_deref());
        server.last_data_update = parse_date_time(get_string(rs, "lastDataUpdate")?.as_deref());
        if let Err(e) = load_accounts_for_server(conn, &mut server)? {
            return Ok(Err(e));
        }
        servers.push(server);
    }
    Ok(Ok(()))
}

/// zombie.savefile.AccountDBHelper.loadAccountsForServer: an exception while reading the rows becomes a
/// RuntimeException (the inner `Err`); an account icon (a Texture made from the BLOB) is not ported.
fn load_accounts_for_server(
    conn: &Connection,
    server: &mut Server,
) -> rusqlite::Result<Result<(), String>> {
    let mut pstmt = conn.prepare(ACCOUNT_SQL)?;
    let read = (|| -> rusqlite::Result<Result<(), String>> {
        let mut rows = pstmt.query([server.id])?;
        while let Some(rs) = rows.next()? {
            let mut account = Account {
                id: get_int(rs, "id")?,
                user_name: get_string(rs, "username")?,
                pwd: get_string(rs, "password")?,
                auth_type: 1,
                use_steam_relay: false,
                save_pwd: true,
                player_first_and_last_name: None,
                time_played: 0,
                last_logon: None,
            };
            account.save_pwd = get_int(rs, "isSavePassword")? != 0;
            account.use_steam_relay = get_int(rs, "isUseSteamRelay")? != 0;
            account.auth_type = get_int(rs, "authType")?;
            account.player_first_and_last_name = get_string(rs, "playerFirstAndLastName")?;
            if !matches!(rs.get_ref("icon")?, ValueRef::Null) {
                return Ok(Err(format!(
                    "not ported: Texture(\"accountIcon{}\", InputStream, false)",
                    account.id
                )));
            }
            account.time_played = get_int(rs, "timePlayed")?;
            account.last_logon = parse_date_time(get_string(rs, "lastLogon")?.as_deref());
            server.accounts.push(account);
        }
        Ok(Ok(()))
    })();
    Ok(match read {
        Ok(r) => r,
        Err(e) => Err(format!("java.lang.RuntimeException: {e}")),
    })
}

/// ResultSet.getString: the column as text, or null.
fn get_string(rs: &Row, column: &str) -> rusqlite::Result<Option<String>> {
    Ok(match rs.get_ref(column)? {
        ValueRef::Null => None,
        ValueRef::Integer(i) => Some(i.to_string()),
        ValueRef::Real(f) => Some(f.to_string()),
        ValueRef::Text(t) | ValueRef::Blob(t) => Some(String::from_utf8_lossy(t).into_owned()),
    })
}

/// ResultSet.getInt / getBoolean (`!= 0`): sqlite3_column_int (null is 0, a 64-bit value keeps its low 32 bits, a
/// text its leading integer).
fn get_int(rs: &Row, column: &str) -> rusqlite::Result<i32> {
    Ok(match rs.get_ref(column)? {
        ValueRef::Null => 0,
        ValueRef::Integer(i) => i as i32,
        ValueRef::Real(f) => f as i64 as i32,
        ValueRef::Text(t) | ValueRef::Blob(t) => leading_int(&String::from_utf8_lossy(t)) as i32,
    })
}

fn leading_int(s: &str) -> i64 {
    let s = s.trim_start();
    let (neg, digits) = match s.as_bytes().first() {
        Some(b'-') => (true, &s[1..]),
        Some(b'+') => (false, &s[1..]),
        _ => (false, s),
    };
    let mut v: i64 = 0;
    for b in digits.bytes().take_while(u8::is_ascii_digit) {
        v = v.wrapping_mul(10).wrapping_add(i64::from(b - b'0'));
    }
    if neg {
        v.wrapping_neg()
    } else {
        v
    }
}

/// zombie.savefile.AccountDBHelper.parseDateTime: null for null or empty; `LocalDateTime.parse(s, formatter)` with
/// `yyyy-MM-dd HH:mm:ss` (SMART resolving: a day past the month's end becomes its last day); a failure is printed
/// and gives null. Only four-digit years are read (UNKNOWN: the other forms the formatter accepts).
fn parse_date_time(s: Option<&str>) -> Option<LocalDateTime> {
    let s = s.filter(|s| !s.is_empty())?;
    let t = parse_strict(s);
    if t.is_none() {
        eprintln!("Error parsing datetime: {s}");
    }
    t
}

fn parse_strict(s: &str) -> Option<LocalDateTime> {
    let b = s.as_bytes();
    if b.len() != 19
        || b[4] != b'-'
        || b[7] != b'-'
        || b[10] != b' '
        || b[13] != b':'
        || b[16] != b':'
    {
        return None;
    }
    let num = |r: std::ops::Range<usize>| -> Option<u32> {
        let p = s.get(r)?;
        p.bytes()
            .all(|c| c.is_ascii_digit())
            .then(|| p.parse().ok())?
    };
    let year = num(0..4)? as i32;
    let (month, day, hour, minute, second) = (
        num(5..7)?,
        num(8..10)?,
        num(11..13)?,
        num(14..16)?,
        num(17..19)?,
    );
    if !(1..=12).contains(&month)
        || !(1..=31).contains(&day)
        || hour > 23
        || minute > 59
        || second > 59
    {
        return None;
    }
    let leap = (year % 4 == 0 && year % 100 != 0) || year % 400 == 0;
    let last = match month {
        2 if leap => 29,
        2 => 28,
        4 | 6 | 9 | 11 => 30,
        _ => 31,
    };
    Some(LocalDateTime {
        year,
        month,
        day: day.min(last),
        hour,
        minute,
        second,
    })
}
