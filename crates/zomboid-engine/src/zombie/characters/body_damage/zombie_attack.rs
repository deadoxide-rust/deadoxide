//! Local zombie contact: Java AttackState.triggerPlayerReaction and
//! BodyDamage.AddRandomDamageFromZombie. Clothing protection values are
//! supplied by the owner; visual holes, sounds, spikes and their random
//! draws are outside this bounded injury path.
use super::super::stats::{CharacterStat, Stats};
use super::{body_damage::BodyDamage, body_part::BodySandbox, body_part_type as part};
use crate::{
    java::JavaRandom,
    zombie::{core::random::rand_abstract::RandAbstract, iso::vector2::Vector2},
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AttackSide {
    Front,
    Behind,
    Left,
    Right,
}

/// IsoGameCharacter.testDotSideEnum, including its strict thresholds.
pub fn attack_side(player: [f32; 2], look: [f32; 2], zombie: [f32; 2]) -> AttackSide {
    let dx = zombie[0] - player[0];
    let dy = zombie[1] - player[1];
    let mut v = Vector2::new(dx, dy);
    v.normalize();
    let dot = v.x * look[0] + v.y * look[1];
    if dot > 0.7 {
        AttackSide::Front
    } else if dot < -0.5 {
        AttackSide::Behind
    } else if dx * ((player[1] + look[1]) - player[1]) - dy * ((player[0] + look[0]) - player[0])
        > 0.0
    {
        AttackSide::Right
    } else {
        AttackSide::Left
    }
}

/// IsoGameCharacter.getMeleeCombatMod.
pub fn melee_combat_modifier(weapon_level: i32) -> i32 {
    match weapon_level {
        1 => -2,
        2 => 0,
        3 => 1,
        4 => 2,
        5 => 3,
        6 => 4,
        7 | 8 => 5,
        9 => 6,
        n if n >= 10 => 7,
        _ => -5,
    }
}

/// AttackState.animEvent/triggerPlayerReaction: ordinary living target, no
/// special knife death, fake-dead, animal or corpse-eating transitions.
/// Geometry and the attack flags are sampled by the owner at the contact.
#[derive(Clone, Copy, Debug)]
pub struct ZombieContactFacts {
    pub player_position: [f32; 3],
    pub zombie_position: [f32; 3],
    pub side: AttackSide,
    pub crawling: bool,
    pub player_dead: bool,
    pub player_on_floor: bool,
    pub attack_type_active: bool,
    pub aim_at_floor: bool,
    pub do_shove: bool,
    pub blocked: bool,
}

pub fn attack_contact_admitted<R: JavaRandom>(
    rand: &mut RandAbstract<R>,
    f: ZombieContactFacts,
) -> bool {
    let front = f.side == AttackSide::Front;
    let behind = f.side == AttackSide::Behind;
    if front && !f.aim_at_floor && f.attack_type_active {
        return false;
    }
    let dx = f.zombie_position[0] - f.player_position[0];
    let dy = f.zombie_position[1] - f.player_position[1];
    // IsoMovingObject.DistTo uses DistanceManhatten, not DistToProper.
    let dist = dx.abs() + dy.abs();
    if dist > (if f.crawling { 1.3 } else { 1.0 }) || f.player_dead || f.player_on_floor {
        return false;
    }
    if f.do_shove && front && !f.aim_at_floor {
        return false;
    }
    if f.do_shove && !front && !behind && rand.next(100) > 75 {
        return false;
    }
    (f.zombie_position[2] - f.player_position[2]).abs() < 0.2 && !f.blocked
}

/// IsoGameCharacter.testDefense: the pre-contact roll, once per AttackState
/// entry when PlayerHitReaction becomes nonempty. The player animation owner
/// applies the returned defended reaction rather than treating it as armor.
#[derive(Clone, Copy, Debug)]
pub struct ZombieDefenseFacts {
    pub side: AttackSide,
    pub crawling: bool,
    pub surrounding_attackers: i32,
    pub knife_death: bool,
    pub weapon_level: i32,
    pub fitness: i32,
    pub strength: i32,
    pub endurance: i32,
    pub heavy_load: i32,
    pub tired: i32,
    pub drunk: i32,
    pub lore_strength: i32,
}
pub fn test_zombie_defense<R: JavaRandom>(
    rand: &mut RandAbstract<R>,
    f: ZombieDefenseFacts,
) -> bool {
    if f.side != AttackSide::Front || f.crawling || f.surrounding_attackers > 3 {
        return false;
    }
    let mut chance = if f.knife_death { 30 } else { 0 };
    chance += f.weapon_level * 3 + f.fitness * 2 + f.strength * 2;
    chance -= f.surrounding_attackers * 5
        + f.endurance * 2
        + f.heavy_load * 2
        + f.tired * 3
        + f.drunk * 2;
    if f.lore_strength == 1 {
        chance -= 7;
    } else if f.lore_strength == 3 {
        chance += 7;
    }
    rand.next(100) < chance
}

#[derive(Clone, Copy, Debug)]
pub struct ZombieAttackFacts {
    pub side: AttackSide,
    pub weapon_level: i32,
    pub surrounding_attackers: i32,
    pub drag_down_attackers: i32,
    pub lore_strength: i32,
    pub rear_vulnerability: i32,
    pub drag_down_enabled: bool,
    pub sitting: bool,
    pub thick_skinned: bool,
    pub thin_skinned: bool,
    pub fast_healer: bool,
    pub slow_healer: bool,
    pub body_sandbox: BodySandbox,
    pub crawling: bool,
    pub inactive: bool,
    pub cant_bite: bool,
    pub part_index: Option<usize>,
    pub scratch_defense: [f32; 17],
    pub bite_defense: [f32; 17],
}
impl Default for ZombieAttackFacts {
    fn default() -> Self {
        Self {
            side: AttackSide::Front,
            weapon_level: 0,
            surrounding_attackers: 1,
            drag_down_attackers: 1,
            lore_strength: 2,
            rear_vulnerability: 3,
            drag_down_enabled: true,
            sitting: false,
            thick_skinned: false,
            thin_skinned: false,
            fast_healer: false,
            slow_healer: false,
            body_sandbox: BodySandbox {
                transmission: 1,
                mortality: 5,
                injury_severity: 2,
            },
            crawling: false,
            inactive: false,
            cant_bite: false,
            part_index: None,
            scratch_defense: [0.0; 17],
            bite_defense: [0.0; 17],
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ZombieWoundKind {
    Miss,
    Thump,
    Blocked,
    Scratch,
    Laceration,
    Bite,
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ZombieAttackOutcome {
    pub part: Option<usize>,
    pub kind: ZombieWoundKind,
    pub damage: f32,
    /// Original method's return value; true includes a harmless thump.
    pub attack_did_damage: bool,
    pub drag_down: bool,
}

impl BodyDamage {
    /// BodyDamage.AddRandomDamageFromZombie, the single-player body injury
    /// and pain branches. The caller runs BodyDamage.Update and player hit
    /// reaction, and owns clothing mutation, blood/audio and drag-down death.
    pub fn apply_zombie_attack<R: JavaRandom>(
        &mut self,
        stats: &mut Stats,
        rand: &mut RandAbstract<R>,
        f: ZombieAttackFacts,
    ) -> Result<ZombieAttackOutcome, String> {
        if self.body_parts.len() != part::MAX || f.part_index.is_some_and(|i| i >= part::MAX) {
            return Err("invalid zombie attack body part".into());
        }
        let count = f.surrounding_attackers.max(1);
        let behind = f.side == AttackSide::Behind;
        let side = matches!(f.side, AttackSide::Left | AttackSide::Right);
        let mut chance = 15 + melee_combat_modifier(f.weapon_level) - (count - 1) * 10;
        let mut bite = 85 - (count - 1) * 30;
        let mut cut = 65 - (count - 1) * 15;
        if f.thick_skinned {
            chance = (f64::from(chance) * 1.3) as i32;
        }
        if f.thin_skinned {
            chance = (f64::from(chance) / 1.3) as i32;
        }
        let needed = match f.lore_strength {
            1 => 2,
            3 => 6,
            _ => 3,
        };
        let drag_down = f.drag_down_enabled && f.drag_down_attackers >= needed && !f.sitting;
        if drag_down {
            chance = 0;
            bite = 0;
            cut = 0;
        }
        if behind {
            chance -= 15;
            bite -= 25;
            cut -= 35;
            match f.rear_vulnerability {
                1 => {
                    chance += 15;
                    bite += 25;
                    cut += 35;
                }
                2 => {
                    chance += 7;
                    bite += 17;
                    cut += 23;
                }
                _ => {}
            }
            if count > 2 {
                bite -= 15;
                cut -= 15;
            }
        }
        if side {
            chance -= 30;
            bite -= 7;
            cut -= 27;
            match f.rear_vulnerability {
                1 => {
                    chance += 30;
                    bite += 7;
                    cut += 27;
                }
                2 => {
                    chance += 15;
                    bite += 4;
                    cut += 15;
                }
                _ => {}
            }
        }
        let index = if let Some(index) = f.part_index {
            index
        } else if f.crawling {
            if rand.next(2) != 0 {
                return Ok(ZombieAttackOutcome {
                    part: None,
                    kind: ZombieWoundKind::Miss,
                    damage: 0.0,
                    attack_did_damage: false,
                    drag_down,
                });
            }
            let low = if rand.next(10) == 0 { 10 } else { 11 };
            rand.next_range(low, part::MAX as i32) as usize
        } else {
            let max = if rand.next(10) == 0 { 11 } else { 10 };
            let mut i = rand.next_range(0, max) as usize;
            let neck_chance = 10.0 * count as f32
                + if behind {
                    5.0
                } else if side {
                    2.0
                } else {
                    0.0
                };
            if behind && (rand.next(100) as f32) < neck_chance {
                i = part::NECK;
            }
            if i == part::HEAD || i == part::NECK {
                let percent = if behind {
                    90
                } else if side {
                    80
                } else {
                    70
                };
                if rand.next(100) > percent {
                    i = rand.next((part::TORSO_LOWER + 1) as i32) as usize;
                }
            }
            i
        };
        if f.inactive {
            chance += 20;
            bite += 20;
            cut += 20;
        }
        let mut damage = rand.next(1000) as f32 / 1000.0;
        damage *= (rand.next(10) + 10) as f32;
        let kind = if rand.next(100) > chance {
            let laceration = rand.next(100) > cut;
            let bitten = rand.next(100) > bite && !f.cant_bite;
            let defense = if bitten {
                f.bite_defense[index]
            } else {
                f.scratch_defense[index]
            };
            if (rand.next(100) as f32) < defense {
                return Ok(ZombieAttackOutcome {
                    part: Some(index),
                    kind: ZombieWoundKind::Blocked,
                    damage: 0.0,
                    attack_did_damage: false,
                    drag_down,
                });
            }
            let p = &mut self.body_parts[index];
            p.reduce_health(damage);
            if bitten {
                p.zombie_bite(rand, f.fast_healer, f.slow_healer, f.body_sandbox);
                ZombieWoundKind::Bite
            } else if laceration {
                p.zombie_laceration(rand, f.fast_healer, f.slow_healer, f.body_sandbox);
                ZombieWoundKind::Laceration
            } else {
                p.zombie_scratch(rand, f.fast_healer, f.slow_healer, f.body_sandbox);
                ZombieWoundKind::Scratch
            }
        } else {
            damage = 0.0;
            ZombieWoundKind::Thump
        };
        let pain = match kind {
            ZombieWoundKind::Bite => self.initial_bite_pain,
            ZombieWoundKind::Thump => self.initial_thump_pain,
            _ => self.initial_scratch_pain,
        };
        stats.add(
            CharacterStat::Pain,
            pain * part::get_pain_modifyer(index as i32),
        );
        self.refresh_local_injury_health();
        Ok(ZombieAttackOutcome {
            part: Some(index),
            kind,
            damage,
            attack_did_damage: true,
            drag_down,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::VecDeque;
    struct Scripted {
        ints: VecDeque<(i32, i32)>,
        floats: VecDeque<f32>,
    }
    impl JavaRandom for Scripted {
        fn next_int_bound(&mut self, bound: i32) -> i32 {
            let (b, v) = self.ints.pop_front().expect("unexpected int");
            assert_eq!(b, bound);
            v
        }
        fn next_float(&mut self) -> f32 {
            self.floats.pop_front().expect("unexpected float")
        }
    }
    fn run(
        f: ZombieAttackFacts,
        ints: &[(i32, i32)],
        floats: &[f32],
    ) -> (BodyDamage, Stats, ZombieAttackOutcome) {
        let mut body = BodyDamage::new(true);
        let mut stats = Stats::default();
        let mut r = RandAbstract::new(Scripted {
            ints: ints.iter().copied().collect(),
            floats: floats.iter().copied().collect(),
        });
        let out = body.apply_zombie_attack(&mut stats, &mut r, f).unwrap();
        assert!(r.rand.ints.is_empty() && r.rand.floats.is_empty());
        (body, stats, out)
    }
    #[test]
    fn original_unarmored_scratch_laceration_bite_and_thump() {
        let f = ZombieAttackFacts {
            part_index: Some(part::HAND_L),
            ..Default::default()
        };
        let (b, s, o) = run(
            f,
            &[
                (1000, 500),
                (10, 0),
                (100, 11),
                (100, 65),
                (100, 85),
                (100, 0),
                (100, 6),
            ],
            &[0.5],
        );
        assert_eq!(o.kind, ZombieWoundKind::Scratch);
        assert_eq!(o.damage, 5.0);
        assert_eq!(b.body_parts[0].health, 95.0);
        assert_eq!(b.body_parts[0].scratch_time, 11.0);
        assert!(b.body_parts[0].is_infected);
        assert!(!b.body_parts[0].bleeding);
        assert_eq!(s.get(CharacterStat::Pain), 9.0);
        let (b, _, o) = run(
            f,
            &[
                (1000, 500),
                (10, 0),
                (100, 11),
                (100, 66),
                (100, 85),
                (100, 0),
                (100, 24),
            ],
            &[0.5, 0.5],
        );
        assert_eq!(o.kind, ZombieWoundKind::Laceration);
        assert!(b.body_parts[0].cut && b.body_parts[0].is_infected && b.body_parts[0].bleeding);
        assert_eq!(b.body_parts[0].cut_time, 15.0);
        assert!((b.body_parts[0].bleeding_time - 2.55).abs() < 1e-5);
        let (b, s, o) = run(
            f,
            &[
                (1000, 500),
                (10, 0),
                (100, 11),
                (100, 0),
                (100, 86),
                (100, 0),
            ],
            &[0.5, 0.5],
        );
        assert_eq!(o.kind, ZombieWoundKind::Bite);
        assert!(
            b.body_parts[0].bitten && b.body_parts[0].is_infected && b.body_parts[0].infected_wound
        );
        assert_eq!(b.body_parts[0].bite_time, 65.0);
        assert_eq!(s.get(CharacterStat::Pain), 12.5);
        let (b, s, o) = run(f, &[(1000, 500), (10, 0), (100, 10)], &[]);
        assert_eq!(o.kind, ZombieWoundKind::Thump);
        assert!(o.attack_did_damage);
        assert_eq!(b.body_parts[0].health, 100.0);
        assert_eq!(s.get(CharacterStat::Pain), b.initial_thump_pain * 0.5);
    }
    #[test]
    fn defense_prevents_injury_and_saliva_only_preserves_draw() {
        let mut f = ZombieAttackFacts {
            part_index: Some(part::HAND_L),
            ..Default::default()
        };
        f.scratch_defense[0] = 100.0;
        let (b, s, o) = run(
            f,
            &[
                (1000, 500),
                (10, 0),
                (100, 11),
                (100, 0),
                (100, 0),
                (100, 99),
            ],
            &[],
        );
        assert_eq!(o.kind, ZombieWoundKind::Blocked);
        assert!(!o.attack_did_damage);
        assert_eq!(b.body_parts[0].health, 100.0);
        assert_eq!(s.get(CharacterStat::Pain), 0.0);
        f.scratch_defense[0] = 0.0;
        f.body_sandbox.transmission = 2;
        let (b, _, o) = run(
            f,
            &[
                (1000, 500),
                (10, 0),
                (100, 11),
                (100, 0),
                (100, 0),
                (100, 0),
                (100, 0),
            ],
            &[0.5],
        );
        assert_eq!(o.kind, ZombieWoundKind::Scratch);
        assert!(!b.body_parts[0].is_infected);
    }
    #[test]
    fn selection_and_geometry_reject_invalid_contact_before_wounds() {
        let (b, _, o) = run(
            ZombieAttackFacts {
                crawling: true,
                ..Default::default()
            },
            &[(2, 1)],
            &[],
        );
        assert_eq!(o.kind, ZombieWoundKind::Miss);
        assert!(b.body_parts.iter().all(|p| p.health == 100.0));
        let f = ZombieContactFacts {
            player_position: [0.0; 3],
            zombie_position: [0.99, 0.0, 0.0],
            side: AttackSide::Front,
            crawling: false,
            player_dead: false,
            player_on_floor: false,
            attack_type_active: false,
            aim_at_floor: false,
            do_shove: false,
            blocked: false,
        };
        let mut r = RandAbstract::new(Scripted {
            ints: VecDeque::new(),
            floats: VecDeque::new(),
        });
        assert!(attack_contact_admitted(&mut r, f));
        assert!(!attack_contact_admitted(
            &mut r,
            ZombieContactFacts { blocked: true, ..f }
        ));
        assert!(!attack_contact_admitted(
            &mut r,
            ZombieContactFacts {
                attack_type_active: true,
                ..f
            }
        ));
        assert!(!attack_contact_admitted(
            &mut r,
            ZombieContactFacts {
                zombie_position: [1.01, 0.0, 0.0],
                ..f
            }
        ));
        assert!(!attack_contact_admitted(
            &mut r,
            ZombieContactFacts {
                zombie_position: [0.6, 0.6, 0.0],
                ..f
            }
        ));
        assert_eq!(
            attack_side([0.0, 0.0], [1.0, 0.0], [-1.0, 0.0]),
            AttackSide::Behind
        );
        assert_eq!(
            attack_side([0.0, 0.0], [1.0, 0.0], [0.0, -1.0]),
            AttackSide::Right
        );
    }
    #[test]
    fn rear_neck_selection_redirect_and_infection_boundary() {
        let f = ZombieAttackFacts {
            side: AttackSide::Behind,
            ..Default::default()
        };
        let (b, _, o) = run(
            f,
            &[
                (10, 1),
                (10, 2),
                (100, 0),
                (100, 91),
                (8, 6),
                (1000, 500),
                (10, 0),
                (100, 0),
                (100, 30),
                (100, 60),
                (100, 0),
                (100, 7),
            ],
            &[0.5],
        );
        assert_eq!(o.part, Some(part::TORSO_UPPER));
        assert_eq!(o.kind, ZombieWoundKind::Scratch);
        assert_eq!(b.body_parts[part::TORSO_UPPER].health, 95.0);
        assert!(!b.body_parts[part::TORSO_UPPER].is_infected);
    }
}
