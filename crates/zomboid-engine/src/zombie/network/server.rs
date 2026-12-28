//! zombie.network.Server and zombie.network.Account: the part AccountDBHelper.getServerList fills (the fields it sets;
//! the rest keep the constructor's defaults, which nothing ported reads).

/// java.time.LocalDateTime as AccountDBHelper's `yyyy-MM-dd HH:mm:ss` gives it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LocalDateTime {
    pub year: i32,
    pub month: u32,
    pub day: u32,
    pub hour: u32,
    pub minute: u32,
    pub second: u32,
}

impl LocalDateTime {
    /// LocalDateTime.format(AccountDBHelper.formatter): `yyyy-MM-dd HH:mm:ss` (four-digit years only).
    pub fn format(&self) -> String {
        format!(
            "{:04}-{:02}-{:02} {:02}:{:02}:{:02}",
            self.year, self.month, self.day, self.hour, self.minute, self.second
        )
    }
}

/// zombie.network.Account
#[derive(Clone, Debug, PartialEq)]
pub struct Account {
    pub id: i32,
    pub user_name: Option<String>,
    pub pwd: Option<String>,
    pub auth_type: i32,
    pub use_steam_relay: bool,
    pub save_pwd: bool,
    pub player_first_and_last_name: Option<String>,
    pub time_played: i32,
    pub last_logon: Option<LocalDateTime>,
}

impl Account {
    /// zombie.network.Account.getLastLogon: the formatted time, or null.
    pub fn get_last_logon(&self) -> Option<String> {
        self.last_logon.map(|t| t.format())
    }
}

/// zombie.network.Server
#[derive(Clone, Debug, PartialEq)]
pub struct Server {
    pub id: i32,
    pub name: Option<String>,
    /// `ip` is null after `setIp`; the value is kept in `host` (getIp resolves it).
    pub host: Option<String>,
    pub port: i32,
    pub serverpwd: String,
    pub description: Option<String>,
    pub last_online: Option<LocalDateTime>,
    pub last_data_update: Option<LocalDateTime>,
    pub accounts: Vec<Account>,
}

impl Server {
    /// zombie.network.Server.setServerPassword: `pwd == null ? "" : pwd`
    pub fn set_server_password(&mut self, pwd: Option<String>) {
        self.serverpwd = pwd.unwrap_or_default();
    }
}
