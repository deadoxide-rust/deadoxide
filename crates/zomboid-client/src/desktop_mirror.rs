//! The weapon of the session's player in the simulated player's hands (`held_items`), and the asking for its attacks:
//! IsoLivingCharacter.AttemptAttack runs the game's Lua, which is the session's, and that asks for the attack.
use super::DesktopPlayer;
use zomboid_engine::zombie::characters::held_items::{CombatEvent, HeldHands};
use zomboid_scene::scene::Scene;
use zomboid_scene::sim::GameClock;

/// ticks an asked attack has to come back before it is asked again
const ANSWER_TICKS: u8 = 15;

#[derive(Default)]
pub(super) struct Mirror {
    hands: HeldHands,
    waiting: u8,
    attacking: bool,
    /// SwipeStatePlayer.ATTACKED
    attacked: bool,
}

impl DesktopPlayer {
    pub(super) fn follow_hands(
        &mut self,
        scene: &Scene,
        clock: Option<&GameClock>,
    ) -> Result<(), String> {
        if self.controller.player.hands == self.mirror.hands {
            return Ok(());
        }
        let scripts = self.inventory_ui.scripts(scene)?;
        let hands = self.controller.player.hands.clone();
        let failed = self.controller.player.inventory.mirror_hands(
            &scripts,
            self.assets.inventory_sandbox(),
            &Self::inventory_clock(clock),
            self.assets.equipped_encumbrance_multiplier(),
            &hands,
        )?;
        for e in failed {
            log::warn!("the item in the session player's hand: {e}");
        }
        self.mirror.hands = hands;
        Ok(())
    }

    /// Whether the attack begins this tick. The session's weapon asks first and begins when the script does.
    pub(super) fn ask_attack(&mut self, scene: &Scene, wanted: bool, by_script: bool) -> bool {
        self.mirror.waiting = self.mirror.waiting.saturating_sub(1);
        if self.controller.player.mirrored_weapon().is_none() {
            return wanted;
        }
        if by_script {
            self.mirror.waiting = 0;
            return wanted;
        }
        // NOT PORTED: the throwing weapons
        if wanted
            && self.mirror.waiting == 0
            && self.controller.attack_ready()
            && self.controller.melee_delay() <= 0.0
            && self.recoil_delay() <= 0.0
            && (self.equipped_firearm().is_some() || self.equipped_melee(scene).is_some())
        {
            let p = &mut self.controller.player;
            p.tell_combat(CombatEvent::Attack(p.charge_time));
            self.mirror.waiting = ANSWER_TICKS;
        }
        false
    }

    /// SwipeStatePlayer.enter's event of an attack that began
    pub(super) fn tell_swing(&mut self) {
        if self.weapon_attack_active() && !self.mirror.attacking {
            self.mirror.attacking = true;
            self.mirror.attacked = false;
            self.controller.player.tell_combat(CombatEvent::Swing);
        }
    }

    pub(super) fn tell_hit_point(&mut self) {
        self.mirror.attacked = true;
        self.controller.player.tell_combat(CombatEvent::HitPoint);
    }

    /// SwipeStatePlayer.exit's event
    pub(super) fn tell_finished(&mut self) {
        if self.mirror.attacking && !self.weapon_attack_active() {
            self.mirror.attacking = false;
            self.end_empty_shot();
            if self.mirror.attacked {
                self.controller.player.tell_combat(CombatEvent::Finished);
            }
        }
    }

    fn weapon_attack_active(&self) -> bool {
        self.controller.melee_active() || self.controller.firearm_active()
    }
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;
    use zomboid_engine::zombie::characters::held_items::HeldItem;
    use zomboid_engine::zombie::inventory::types::hand_weapon::HandWeaponSave;
    use zomboid_engine::zombie::iso::vector2::Vector2;
    use zomboid_engine::zombie::scripting::item::Value;
    use zomboid_scene::sim::{Player, Zombie};

    /// The item as the session tells it: a new one, loaded.
    pub(in super::super) fn held(scene: &Scene, id: i32, name: &str) -> HeldItem {
        let scripts = &scene.state.as_ref().unwrap().world.scripts;
        let script = scripts.items.iter().find(|i| i.full_name() == name);
        let script = script.expect("the item's script");
        let f = |key: &str| match script.get(key) {
            Some(Value::F32(v)) => *v,
            Some(Value::I32(v)) => *v as f32,
            _ => 0.0,
        };
        HeldItem {
            id,
            full_type: name.into(),
            condition: 10,
            condition_max: 10,
            current_ammo_count: 5,
            sharpness: None,
            head: None,
            weapon: Some(Box::new(HandWeaponSave {
                max_range: f("maxRange"),
                min_range_ranged: 0.0,
                clip_size: 0,
                min_damage: f("minDamage"),
                max_damage: f("maxDamage"),
                recoil_delay: f("recoilDelay") as i32,
                aiming_time: f("aimingTime") as i32,
                reload_time: 0,
                hit_chance: f("hitChance") as i32,
                min_angle: f("minAngle"),
                parts: Vec::new(),
                part_bytes: Vec::new(),
                fire_mode: None,
                cyclic_rate_multiplier: None,
                explosion_timer: 0,
                max_angle: 1.0,
                blood_level: 0.0,
                contains_clip: true,
                round_chambered: true,
                is_jammed: false,
                spent_round_chambered: false,
                spent_round_count: 0,
                weapon_sprite: None,
                min_sight_range: None,
                max_sight_range: None,
            })),
        }
    }

    /// Each kind of the session's melee weapons asks for its attack, strikes when the script does, and tells the wear.
    #[test]
    #[ignore = "requires the installed game (PZ_ROOT)"]
    fn the_session_s_weapon_strikes() {
        let root = std::path::PathBuf::from(std::env::var_os("PZ_ROOT").expect("PZ_ROOT"));
        let (x, y) = (8282.5, 11670.5);
        let scene = zomboid_scene::scene::load_streaming(&root, None, x, y, 2, false).unwrap();
        for (name, both, kind) in [
            ("Base.Axe", true, "2handed"),
            ("Base.BaseballBat", false, "1handed"),
            ("Base.Sledgehammer", true, "heavy"),
            ("Base.SpearCrafted", true, "spear"),
            ("Base.KitchenKnife", false, "knife"),
        ] {
            let mut p = DesktopPlayer::new(&root, &scene, Player { x, y, z: 0 }, None).unwrap();
            let item = held(&scene, 77, name);
            p.controller.player.hands = [Some(item.clone()), both.then_some(item)];
            let mut zombies = [Zombie::new(x - 1.0, y, 0, 0.0)];
            p.init_live_zombies(&scene, &mut zombies, None, None)
                .unwrap();
            p.combat.climate = None;
            let mut told = 0;
            let mut events = Vec::new();
            for tick in 0..400 {
                let z = &zombies[0];
                let mut aim = Vector2::new(z.x - p.position().x, z.y - p.position().y);
                aim.normalize();
                p.tick_with_combat(
                    &scene,
                    [false; 4],
                    false,
                    false,
                    false,
                    Some(aim),
                    false,
                    tick > 30,
                    None,
                    &mut zombies,
                    |_, _| {},
                )
                .unwrap();
                let news = &p.controller.player.combat_news;
                for n in news.iter().filter(|n| n.number > told) {
                    assert_eq!(n.item, 77);
                    // the session's Lua answers with DoAttack
                    p.script_attack |= matches!(n.event, CombatEvent::Attack(_));
                    events.push(n.event);
                }
                told = news.last().map_or(0, |n| n.number);
                if events.contains(&CombatEvent::MeleeWear)
                    && events.last() == Some(&CombatEvent::Finished)
                {
                    break;
                }
            }
            println!("{name}: {events:?}");
            let inv = &p.controller.player.inventory;
            let primary = inv.equipment().primary().expect("the copy in the hand");
            assert_eq!(inv.equipment().secondary(), both.then_some(primary));
            let world = scene.state.as_ref().unwrap();
            let weapon = (inv.equipment())
                .weapon_type_for_items(&world.world.scripts.items, inv.items())
                .unwrap();
            assert_eq!(weapon.weapon, kind, "{name}");
            assert!(matches!(
                events[..3],
                [
                    CombatEvent::Attack(_),
                    CombatEvent::Swing,
                    CombatEvent::HitPoint
                ]
            ));
            assert!(events.contains(&CombatEvent::MeleeWear), "{name}: no hit");
            assert_eq!(events.last(), Some(&CombatEvent::Finished), "{name}");
            // the session put it away
            p.controller.player.hands = [None, None];
            p.follow_hands(&scene, None).unwrap();
            let inv = &p.controller.player.inventory;
            assert_eq!(inv.equipment().primary(), None);
            assert!(inv.containers()[inv.root].items.is_empty());
        }
    }
}
