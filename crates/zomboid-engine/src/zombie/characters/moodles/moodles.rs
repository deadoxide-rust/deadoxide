//! zombie.characters.Moodles.Moodles: the moodles of a character, updated each tick.
use super::moodle::{Moodle, MoodleCtx};
use crate::zombie::scripting::objects::moodle_type::{MoodleType, ALL_MOODLE_TYPES};

/// zombie.characters.Moodles.Moodles. The original keeps its moodles in a `HashMap` keyed by identity-hashed
/// `MoodleType` objects, so its update order is arbitrary; no moodle reads another's level during `Update`, so the
/// registry order is used.
#[derive(Clone, Debug, PartialEq)]
pub struct Moodles {
    pub moodles_state_changed: bool,
    pub moodles: Vec<Moodle>,
    /// How often MoodlesUI.wiggle was asked for each moodle: the UI, which has a copy of this, shakes the ones that moved
    pub wiggles: [std::cell::Cell<u8>; 26],
}

impl Default for Moodles {
    fn default() -> Self {
        Self::new()
    }
}

impl Moodles {
    /// `new Moodles(parent)`: a moodle per registered type.
    pub fn new() -> Self {
        Moodles {
            moodles_state_changed: false,
            moodles: ALL_MOODLE_TYPES.iter().map(|t| Moodle::new(*t)).collect(),
            wiggles: Default::default(),
        }
    }

    /// `Moodles.getMoodleLevel`
    pub fn get_moodle_level(&self, t: MoodleType) -> i32 {
        self.moodles[t as usize].level
    }

    /// zombie.ui.MoodlesUI.wiggle(IsoGameCharacter, MoodleType) of this character
    pub fn wiggle(&self, t: MoodleType) {
        let n = &self.wiggles[t as usize];
        n.set(n.get().wrapping_add(1));
    }

    /// The wiggles of zombie.CombatManager.getDamage and getHitDamage for a weapon that is not ranged, `pain` being the
    /// arms' (the legs' for a stomp).
    pub fn wiggle_for_hit(&self, pain: f32) {
        if pain > 10.0 {
            self.wiggle(MoodleType::Pain);
            self.wiggle(MoodleType::Injured);
        }
        for (t, above) in [
            (MoodleType::Panic, 1),
            (MoodleType::Stress, 1),
            (MoodleType::Endurance, 0),
            (MoodleType::Tired, 0),
        ] {
            if self.get_moodle_level(t) > above {
                self.wiggle(t);
            }
        }
    }

    /// zombie.characters.Moodles.Moodles.Update
    pub fn update(&mut self, c: &mut MoodleCtx) -> Result<(), String> {
        if c.ch.moodle_cant_sprint {
            self.wiggle(MoodleType::CantSprint);
        }
        for m in &mut self.moodles {
            if m.update(c)? {
                self.moodles_state_changed = true;
            }
        }
        Ok(())
    }

    /// zombie.characters.Moodles.Moodles.Update: the endurance-only slice of
    /// the live player update; other moodles still require their body lifecycle.
    pub fn update_endurance(
        &mut self,
        stats: &super::super::stats::Stats,
        body: &super::super::body_damage::body_damage::BodyDamage,
        dead: bool,
    ) -> Result<(), String> {
        if self.moodles[MoodleType::Endurance as usize].update_endurance(stats, body, dead)? {
            self.moodles_state_changed = true;
        }
        Ok(())
    }

    /// zombie.characters.Moodles.Moodles.Update: live awake needs slice.
    pub fn update_awake_needs(
        &mut self,
        stats: &super::super::stats::Stats,
        body: &super::super::body_damage::body_damage::BodyDamage,
        dead: bool,
    ) -> Result<(), String> {
        for t in [MoodleType::Hungry, MoodleType::Thirst, MoodleType::Tired] {
            if self.moodles[t as usize].update_awake_need(stats, body, dead)? {
                self.moodles_state_changed = true;
            }
        }
        Ok(())
    }

    /// Moodle.Update for the live window injury fields.
    pub fn update_injuries(
        &mut self,
        stats: &super::super::stats::Stats,
        body: &super::super::body_damage::body_damage::BodyDamage,
        dead: bool,
    ) -> Result<(), String> {
        for t in [MoodleType::Bleeding, MoodleType::Injured, MoodleType::Pain] {
            if self.moodles[t as usize].update_injury(stats, body, dead)? {
                self.moodles_state_changed = true;
            }
        }
        Ok(())
    }

    /// FoodEaten is sampled before BodyDamage.Update advances the timer.
    pub fn update_food_eaten(
        &mut self,
        body: &super::super::body_damage::body_damage::BodyDamage,
        dead: bool,
    ) {
        if self.moodles[MoodleType::FoodEaten as usize].update_food_eaten(body, dead) {
            self.moodles_state_changed = true;
        }
    }

    /// zombie.characters.Moodles.Moodles.Update: the carried-weight slice.
    pub fn update_heavy_load(
        &mut self,
        carried: f32,
        max_weight: i32,
        body: &super::super::body_damage::body_damage::BodyDamage,
        dead: bool,
    ) -> Result<(), String> {
        if self.moodles[MoodleType::HeavyLoad as usize]
            .update_heavy_load(carried, max_weight, body, dead)?
        {
            self.moodles_state_changed = true;
        }
        Ok(())
    }
}
