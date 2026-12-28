//! `zombie.commands`: server admin command metadata, capability checks, and
//! command-line parser (`CommandBase`, `PlayerType`, and all 68 server commands).
pub mod registry;

pub use registry::{
    find_server_command, CommandSupportClass, ServerCommandKind, ServerCommandSpec, SERVER_COMMANDS,
};

/// Legacy access-level bitmask helper for server command dispatch.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct PlayerType;

impl PlayerType {
    pub const DEPRECATED: u8 = 0;
    pub const PLAYER: u8 = 1;
    pub const OBSERVER: u8 = 2;
    pub const GM: u8 = 4;
    pub const OVERSEER: u8 = 8;
    pub const MODERATOR: u8 = 16;
    pub const ADMIN: u8 = 32;
    pub const ALL: u8 = 63;

    pub fn to_str(access_level: u8) -> &'static str {
        match access_level {
            Self::PLAYER => "player",
            Self::OBSERVER => "observer",
            Self::GM => "gm",
            Self::OVERSEER => "overseer",
            Self::MODERATOR => "moderator",
            Self::ADMIN => "admin",
            _ => "",
        }
    }
}

/// Parsed server command invocation (`CommandBase`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ParsedCommand {
    pub spec: &'static ServerCommandSpec,
    pub args: Vec<String>,
}

/// Split a server command line respecting double-quoted arguments (as in `CommandBase.parse`).
pub fn parse_command_line(input: &str) -> Option<ParsedCommand> {
    let trimmed = input.trim().trim_start_matches('/');
    if trimmed.is_empty() {
        return None;
    }
    let mut tokens = Vec::new();
    let mut cur = String::new();
    let mut in_quotes = false;
    for ch in trimmed.chars() {
        match ch {
            '"' => in_quotes = !in_quotes,
            c if c.is_whitespace() && !in_quotes => {
                if !cur.is_empty() {
                    tokens.push(std::mem::take(&mut cur));
                }
            }
            c => cur.push(c),
        }
    }
    if !cur.is_empty() {
        tokens.push(cur);
    }
    let name = tokens.first()?;
    let spec = find_server_command(name)?;
    Some(ParsedCommand {
        spec,
        args: tokens.into_iter().skip(1).collect(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_real_server_commands_and_capabilities() {
        assert_eq!(SERVER_COMMANDS.len(), 68);
        let parsed = parse_command_line(r#"/additem "Taylor Stallworth" Base.Hammer 2"#).unwrap();
        assert_eq!(parsed.spec.kind, ServerCommandKind::AddItemCommand);
        assert_eq!(parsed.args, vec!["Taylor Stallworth", "Base.Hammer", "2"]);
        assert!(!parsed.spec.disabled);

        let wl = find_server_command("addalltowhitelist").unwrap();
        assert!(wl.disabled);
        assert_eq!(wl.required_capability, Some("ManipulateWhitelist"));
        assert_eq!(PlayerType::to_str(PlayerType::ADMIN), "admin");
    }
}
