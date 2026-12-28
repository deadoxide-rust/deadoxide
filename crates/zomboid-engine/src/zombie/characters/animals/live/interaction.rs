//! What a player does to an animal, as the Lua actions call it on IsoAnimal: feeding by hand, petting, luring,
//! milking, shearing, and the debug menu's calls.
use super::ground::{Cx, Effect, ItemFacts, ItemKey, ItemKind, Key, Square, Who};
use super::LiveAnimals;
use crate::zombie::core::math::pz_math;

/// The shears of `shearAnimal`
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Shears {
    /// `isBroken()`
    pub broken: bool,
    /// `getCurrentUsesFloat()` of a DrainableComboItem, `None` for any other item
    pub uses: Option<f32>,
    /// `(int) getConditionLowerNormal()`
    pub condition_lower: i32,
}

/// What shearing did to the shears
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Shorn {
    /// `setCondition(getCondition() - 1)`
    pub condition_lost: bool,
    /// `Use()` of a DrainableComboItem
    pub used: bool,
}

const HUSBANDRY: &str = "Husbandry";

/// The translation keys of `getStressTxt`
fn stress_key(stress: f32, skill: i32) -> &'static str {
    if skill < 4 {
        return if stress > 40.0 {
            "IGUI_Animal_Stressed"
        } else {
            "IGUI_Animal_Calm"
        };
    }
    if stress > 80.0 {
        "IGUI_Animal_Agitated"
    } else if stress > 60.0 {
        "IGUI_Animal_Stressed"
    } else if stress > 40.0 {
        "IGUI_Animal_Unnerved"
    } else {
        "IGUI_Animal_Calm"
    }
}

impl LiveAnimals {
    /// The online id and the husbandry level of a player
    fn keeper(&self, player: i32, cx: &Cx) -> Result<(i16, i32), String> {
        let p = cx.ground.person(Who::Player(player));
        let p = p.ok_or("java.lang.NullPointerException: IsoPlayer")?;
        Ok((p.online_id, p.perks.husbandry))
    }

    fn husbandry_xp(&mut self, player: i32, (from, to): (i32, i32), cx: &mut Cx) {
        let amount = cx.rand.next_range(from, to) as f32;
        self.effects.push(Effect::Xp {
            player,
            perk: HUSBANDRY,
            amount,
        });
    }

    /// `setDebugAcceptance(chr, Math.min(100, getAcceptanceLevel(chr) + Rand.Next(from, to)))`
    fn raise_acceptance(&mut self, id: Key, online_id: i16, (from, to): (i32, i32), cx: &mut Cx) {
        let a = &mut self.m(id).animal;
        let level = a.get_acceptance_level(online_id, cx.rand);
        let level = level + cx.rand.next_range(from, to) as f32;
        a.set_debug_acceptance(online_id, level.min(100.0));
    }

    /// zombie.characters.animals.IsoAnimal.feedFromHand
    pub fn feed_from_hand(
        &mut self,
        id: Key,
        player: i32,
        food: ItemKey,
        cx: &mut Cx,
    ) -> Result<(), String> {
        let (online_id, husbandry) = self.keeper(player, cx)?;
        self.eat_item(id, food, false, cx)?;
        self.husbandry_xp(player, (4, 10), cx);
        let stress = cx.rand.next_range(-4, -1) as f32 - husbandry as f32 / 5.0;
        self.m(id).animal.change_stress(stress);
        self.raise_acceptance(id, online_id, (1, 4), cx);
        Ok(())
    }

    /// zombie.characters.animals.IsoAnimal.petAnimal; the player's own `petAnimal()` (its animation) is the caller's
    pub fn pet_animal(&mut self, id: Key, player: i32, cx: &mut Cx) -> Result<(), String> {
        if self.a(id).animal.pet_timer != 0.0 {
            return Ok(());
        }
        let (online_id, husbandry) = self.keeper(player, cx)?;
        let stress = (cx.rand.next_range(-11, -7) - husbandry) as f32;
        self.m(id).animal.change_stress(stress);
        self.raise_acceptance(id, online_id, (2, 7), cx);
        let timer = cx.rand.next_range(15000, 25000) - husbandry * 200;
        self.m(id).animal.pet_timer = timer as f32;
        self.husbandry_xp(player, (5, 10), cx);
        Ok(())
    }

    /// zombie.characters.animals.IsoAnimal.getStressTxt: the key of the text and what a cheat adds to it
    pub fn get_stress_txt(&self, id: Key, cheat: bool, skill: i32) -> (&'static str, String) {
        let stress = self.a(id).animal.stress_level;
        let debug = if cheat {
            let rounded = pz_math::round_float(stress, 2);
            format!(" ({})", crate::java::float_to_string(rounded))
        } else {
            String::new()
        };
        (stress_key(stress, skill), debug)
    }

    /// zombie.characters.animals.IsoAnimal.fleeTo
    pub fn flee_to_square(&mut self, id: Key, sq: Square, cx: &mut Cx) {
        if let Some(player) = self.a(id).attached_player {
            self.effects.push(Effect::Detached { player, animal: id });
            self.set_attached_player(id, None);
        }
        self.set_attached_tree(id, None);
        self.m(id).set_running(true);
        self.path_to_location(id, sq, cx);
    }

    /// The test of an item in zombie.characters.animals.IsoAnimal.getAllPossibleFoodFromInv; `milk_type` is
    /// Food.getMilkType
    pub fn can_be_fed_with(&self, id: Key, item: &ItemFacts, milk_type: Option<&str>) -> bool {
        let list = self.a(id).animal.get_eat_type_possible_from_hand();
        let has = |kind: &str| list.iter().any(|l| l == kind);
        let mut kind = item.full_type.as_str();
        let mut food_kind = None;
        if let ItemKind::Food { food_type, .. } = &item.kind {
            kind = milk_type.unwrap_or(kind);
            food_kind = food_type.as_deref();
        }
        if let Some(feed) = item.feed_type.as_deref().filter(|f| !f.is_empty()) {
            kind = feed;
        }
        has(kind) || food_kind.is_some_and(has)
    }

    /// zombie.characters.animals.IsoAnimal.tryLure: true when the player now lures it (`chr.luredAnimals.add`).
    /// `possible` is whether the item is one of `getPossibleLuringItems`.
    pub fn try_lure(
        &mut self,
        id: Key,
        player: i32,
        possible: bool,
        cx: &mut Cx,
    ) -> Result<bool, String> {
        let a = self.a(id);
        let from = (a.animal.x, a.animal.y, a.animal.z);
        if a.lured_by.is_some() || !cx.ground.can_see(from, Who::Player(player)) || !possible {
            return Ok(false);
        }
        let (online_id, husbandry) = self.keeper(player, cx)?;
        let a = self.m(id);
        let level = a.animal.get_acceptance_level(online_id, cx.rand);
        let acceptance = (100.0 - (level + 20.0)) * (1.0 + husbandry as f32 / 10.0);
        if cx.rand.next(100) as f32 <= acceptance {
            return Ok(false);
        }
        let stress = a.animal.stress_level;
        if stress > 40.0 && cx.rand.next_bool(5)
            || stress > 60.0 && cx.rand.next_bool(3)
            || stress > 80.0
        {
            return Ok(false);
        }
        a.lured_by = Some(player);
        a.lured_start_timer = cx.rand.next_range(100, 200) as f32;
        self.husbandry_xp(player, (5, 10), cx);
        Ok(true)
    }

    /// zombie.characters.animals.IsoAnimal.eatFromLured
    pub fn eat_from_lured(
        &mut self,
        id: Key,
        player: i32,
        item: Option<ItemKey>,
        cx: &mut Cx,
    ) -> Result<(), String> {
        self.cancel_luring(id, cx);
        let Some(item) = item else {
            return Ok(());
        };
        self.eat_item(id, item, false, cx)?;
        self.m(id).set_str("idleAction", "eat");
        if let Some(p) = cx.ground.person(Who::Player(player)) {
            self.m(id).face((p.x, p.y));
            let husbandry = p.perks.husbandry;
            (self.m(id).animal).add_acceptance(p.online_id, husbandry, 5.0, cx.rand);
        }
        Ok(())
    }

    /// The stress a clumsy keeper gives when milking or shearing
    fn clumsy_hands(&mut self, id: Key, husbandry: i32, cx: &mut Cx) {
        if husbandry <= 5 && cx.rand.next_bool(husbandry + 3) {
            let (from, to) = (6.0 - husbandry as f32 * 2.0, (6 - husbandry * 6) as f32);
            let stress = cx.rand.next_float(from, to) / 8.0;
            self.m(id).animal.change_stress(stress);
        }
    }

    /// zombie.characters.animals.IsoAnimal.shearAnimal; `None` when nothing was shorn
    pub fn shear_animal(
        &mut self,
        id: Key,
        player: i32,
        shears: Shears,
        cx: &mut Cx,
    ) -> Result<Option<Shorn>, String> {
        let wool = self.a(id).animal.data.wool_qty;
        if wool < 1.0 || shears.broken || shears.uses.is_some_and(|u| u <= 0.0) {
            return Ok(None);
        }
        let (_, husbandry) = self.keeper(player, cx)?;
        let a = self.m(id);
        a.animal.set_wool_quantity(wool - 1.0, false);
        let kind = a.animal.data.breed.wool_type.clone();
        let kind = kind.ok_or("java.lang.NullPointerException: AnimalBreed.woolType")?;
        let sq = a.current;
        let sq = sq.ok_or("java.lang.NullPointerException: IsoAnimal.getCurrentSquare")?;
        let at = (cx.rand.next_float(0.0, 0.8), cx.rand.next_float(0.0, 0.8));
        cx.ground.drop_item(&kind, None, sq, at)?;
        let condition_lost = cx.rand.next_bool(shears.condition_lower);
        self.husbandry_xp(player, (2, 5), cx);
        self.clumsy_hands(id, husbandry, cx);
        Ok(Some(Shorn {
            condition_lost,
            used: shears.uses.is_some(),
        }))
    }

    /// zombie.characters.animals.IsoAnimal.milkAnimal. `capacity` is `getFreeInventoryCapacity()`, divided by the
    /// worn multiplier for a bucket in hand; `full` is the bucket's; `fill` adds a fluid to it and gives how much went
    /// in. False when nothing was milked.
    pub fn milk_animal(
        &mut self,
        id: Key,
        player: i32,
        (capacity, full): (f32, bool),
        fill: &mut dyn FnMut(&str, f32) -> Result<f32, String>,
        cx: &mut Cx,
    ) -> Result<bool, String> {
        let min_qty = capacity.min(0.1);
        let milk = self.a(id).animal.data.milk_qty;
        if milk < min_qty || full || min_qty <= 0.0 {
            return Ok(false);
        }
        let (_, husbandry) = self.keeper(player, cx)?;
        let env = cx.tick.env;
        let a = &mut self.m(id).animal;
        a.data.last_milk_timer = env.calendar_millis;
        a.data.can_have_milk = true;
        let milk_type = a.data.breed.milk_type.clone().unwrap_or_default();
        let taken = fill(&milk_type, min_qty)?;
        a.set_milk_quantity(&env, milk - taken, cx.rand);
        a.milk_removed += 1;
        self.husbandry_xp(player, (2, 5), cx);
        self.clumsy_hands(id, husbandry, cx);
        let a = &mut self.m(id).animal;
        if a.milk_removed >= 50 {
            a.milk_removed = 0;
            let max = a.get_max_milk();
            a.data.max_milk_actual = (a.data.max_milk_actual + max * 0.001).min(max * 1.3);
        }
        Ok(true)
    }

    /// zombie.characters.animals.IsoAnimal.carCrash
    pub fn car_crash(&mut self, id: Key, delta: f32, front: bool) {
        let a = &mut self.m(id).animal;
        if a.health < 0.0 || delta < 2.0 {
            return;
        }
        let divide = if front { 15.0 } else { 30.0 };
        let health = a.health - delta * a.get_health_loss(Some(divide));
        a.set_health(health);
    }

    /// zombie.characters.animals.IsoAnimal.debugRandomIdleAnim
    pub fn debug_random_idle_anim(&mut self, id: Key, cx: &mut Cx) {
        let sitting = self.a(id).is_animal_sitting();
        let a = self.m(id);
        let (sits, idles) = (a.animal.adef.sitting_type_nbr, a.animal.adef.idle_type_nbr);
        if sitting && sits > 0 {
            let n = cx.rand.next_range(1, sits + 1);
            a.set_str("sittingAnim", &format!("sit{n}"));
        } else {
            let n = cx.rand.next_range(1, idles + 1);
            a.set_str("idleAction", &format!("idle{n}"));
        }
    }

    /// zombie.characters.animals.IsoAnimal.debugRandomHappyAnim
    pub fn debug_random_happy_anim(&mut self, id: Key, cx: &mut Cx) {
        let a = self.m(id);
        let n = cx.rand.next_range(1, a.animal.adef.happy_anim + 1);
        a.set_str("idleAction", &format!("happy{n}"));
    }

    /// zombie.characters.animals.IsoAnimal.debugForceEgg
    pub fn debug_force_egg(&mut self, id: Key, cx: &mut Cx) -> Result<(), String> {
        let env = cx.tick.env;
        let data = &mut self.m(id).animal.data;
        data.eggs_today = 0;
        data.egg_time = i64::from(((env.calendar_millis / 1000) as i32).wrapping_sub(10));
        self.check_eggs(id, env.calendar_millis, env.month, false, cx)
    }

    /// zombie.characters.animals.IsoAnimal.debugForceSit
    pub fn debug_force_sit(&mut self, id: Key, cx: &mut Cx) {
        let sitting = self.a(id).is_animal_sitting();
        let past = ((cx.tick.env.calendar_millis / 1000) as i32).wrapping_sub(10);
        let b = &mut self.m(id).behavior;
        if sitting {
            b.sit_out_time = past;
            b.sit_in_time = 0;
        } else {
            b.sit_in_time = past;
            b.sit_out_time = past.wrapping_add(36000);
        }
        self.check_sit(id, cx);
    }

    /// zombie.characters.animals.IsoAnimal.playStressedSound: the next sound of its voice is the breed's `stressed`
    pub fn play_stressed_sound(&mut self, id: Key) {
        self.effects.push(Effect::StressedSound { animal: id });
    }
}

#[cfg(test)]
mod tests {
    use super::stress_key;

    #[test]
    fn a_poor_keeper_reads_only_two_moods() {
        assert_eq!(stress_key(41.0, 3), "IGUI_Animal_Stressed");
        assert_eq!(stress_key(41.0, 4), "IGUI_Animal_Unnerved");
        assert_eq!(stress_key(81.0, 4), "IGUI_Animal_Agitated");
        assert_eq!(stress_key(81.0, 0), "IGUI_Animal_Stressed");
        assert_eq!(stress_key(40.0, 10), "IGUI_Animal_Calm");
    }
}
