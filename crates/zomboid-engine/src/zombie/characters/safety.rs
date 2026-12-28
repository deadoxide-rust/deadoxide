//! zombie.characters.Safety: a character's PvP safety (enabled, last, cooldown, toggle).

/// zombie.characters.Safety (its `character` is the IsoGameCharacter that holds it).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Safety {
    pub enabled: bool,
    pub last: bool,
    pub cooldown: f32,
    pub toggle: f32,
}

impl Safety {
    /// zombie.characters.Safety.<init>(IsoGameCharacter): enabled, last, no cooldown, no toggle.
    pub fn new() -> Safety {
        Safety {
            enabled: true,
            last: true,
            cooldown: 0.0,
            toggle: 0.0,
        }
    }

    /// zombie.characters.Safety.getDescription
    pub fn get_description(&self) -> String {
        format!(
            "enabled={} last={} cooldown={} toggle={}",
            self.enabled,
            self.last,
            crate::java::float_to_string(self.cooldown),
            crate::java::float_to_string(self.toggle)
        )
    }
}

impl Default for Safety {
    fn default() -> Self {
        Safety::new()
    }
}
