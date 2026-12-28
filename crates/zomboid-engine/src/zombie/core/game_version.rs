//! zombie.core.GameVersion: a `major.minor.patch[suffix]` game version, compared by `major * 1000000 + minor * 1000 + patch`.
use std::fmt;

use crate::zombie::core::math::pz_math;

/// zombie.core.Core.gameVersion: the version of the game this port follows (42.23).
pub fn core_game_version() -> GameVersion {
    GameVersion::plain(42, 23)
}

/// zombie.core.GameVersion
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GameVersion {
    major: i32,
    minor: i32,
    patch: i32,
    string: String,
}

impl GameVersion {
    /// zombie.core.GameVersion.<init>: `Err` is the IllegalArgumentException's message (a negative major, a minor
    /// outside 0..999).
    pub fn new(major: i32, minor: i32, patch: i32, suffix: &str) -> Result<GameVersion, String> {
        if major < 0 {
            return Err("major version must be greater than zero".into());
        }
        if !(0..=999).contains(&minor) {
            return Err("minor version must be from 0 to 999".into());
        }
        if !(0..=999).contains(&patch) {
            return Err("patch version must be from 0 to 999".into());
        }
        if !valid_suffix(suffix) {
            return Err("suffix must be empty or match [A-Za-z_+-][A-Za-z0-9_+.-]*".into());
        }
        Ok(GameVersion {
            patch,
            major,
            minor,
            string: format!("{major}.{minor}.{patch}{suffix}"),
        })
    }

    /// `new GameVersion(major, minor, 0, "")` for the original's constants (`minor` within 0..999; not checked).
    pub fn plain(major: u16, minor: u16) -> GameVersion {
        GameVersion {
            major: i32::from(major),
            minor: i32::from(minor),
            patch: 0,
            string: format!("{major}.{minor}.0"),
        }
    }

    /// zombie.core.GameVersion.getMajor
    pub fn get_major(&self) -> i32 {
        self.major
    }

    /// zombie.core.GameVersion.getMinor
    pub fn get_minor(&self) -> i32 {
        self.minor
    }

    /// zombie.core.GameVersion.getInt: `major * 1000000 + minor * 1000 + patch` (int arithmetic).
    pub fn get_int(&self) -> i32 {
        self.major
            .wrapping_mul(1000)
            .wrapping_add(self.minor)
            .wrapping_mul(1000)
            .wrapping_add(self.patch)
    }

    /// zombie.core.GameVersion.isGreaterThan
    pub fn is_greater_than(&self, rhs: &GameVersion) -> bool {
        self.get_int() > rhs.get_int()
    }

    /// zombie.core.GameVersion.isLessThan
    pub fn is_less_than(&self, rhs: &GameVersion) -> bool {
        self.get_int() < rhs.get_int()
    }

    /// zombie.core.GameVersion.parse(String)
    pub fn parse(s: &str) -> Result<GameVersion, String> {
        Self::parse_with_default(s, 0)
    }

    /// zombie.core.GameVersion.parse(String, int): an omitted patch uses the caller's default.
    pub fn parse_with_default(s: &str, default_patch: i32) -> Result<GameVersion, String> {
        let invalid = || format!("invalid game version \"{s}\"");
        let digits = |t: &str| t.bytes().take_while(u8::is_ascii_digit).count();
        let n1 = digits(s);
        if n1 == 0 || !s[n1..].starts_with('.') {
            return Err(invalid());
        }
        let after = &s[n1 + 1..];
        let n2 = digits(after);
        if n2 == 0 {
            return Err(invalid());
        }
        let mut suffix = &after[n2..];
        let mut patch = default_patch;
        if let Some(rest) = suffix.strip_prefix('.') {
            let n = digits(rest);
            if n == 0 {
                return Err(invalid());
            }
            patch = pz_math::try_parse_int(Some(&rest[..n]), 0);
            suffix = &rest[n..];
        }
        if !valid_suffix(suffix) {
            return Err(invalid());
        }
        let major = pz_math::try_parse_int(Some(&s[..n1]), 0);
        let minor = pz_math::try_parse_int(Some(&after[..n2]), 0);
        GameVersion::new(major, minor, patch, suffix)
    }
}

impl fmt::Display for GameVersion {
    /// zombie.core.GameVersion.toString
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.string)
    }
}

/// zombie.core.GameVersion.SUFFIX_PATTERN
fn valid_suffix(s: &str) -> bool {
    s.bytes().enumerate().all(|(i, c)| {
        c.is_ascii_alphabetic()
            || b"_+-".contains(&c)
            || (i > 0 && (c.is_ascii_digit() || c == b'.'))
    })
}
