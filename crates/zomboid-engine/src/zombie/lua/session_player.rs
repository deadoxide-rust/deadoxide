//! The game's one IsoPlayer. The client's simulated player (`characters::player_runtime::LocalPlayer`, which runs the
//! port of IsoPlayer.update: movement, stats, body damage, moodles) owns the character's state; the menu session's
//! `players[0]` (`IsoPlayerObject`, which the Lua UI reads) takes it over once per frame, before the session's
//! UIManager.update and render, where the original's UI reads the IsoPlayer its update just changed.
//!
//! Ownership restructured, values kept: the fields are the same types on both sides (Stats, BodyDamage,
//! CharacterTraits, Xp, Moodles, Nutrition, IsoMovingObject's position and direction). What a frame of the session (a
//! finished meal, a treatment, a Lua write) changes in the stats, the nutrition, what a food does to the body, the body
//! parts, the experience and the traits goes back as `PlayerChanges`, which the simulated player takes before its next
//! update. NOT PORTED: a Lua write to any other of these fields is replaced by the simulated player's value at the next frame; the inventory stays two models (the session's ItemContainer from the save, the
//! simulated player's PlayerInventory).
use super::client_boot::MenuSession;
use super::crafting::item_ops::set_condition;
use super::exposed_doors::{BehaviorResult, WorldRequest};
use super::exposed_inventory_item::write_item;
use super::exposed_player::IsoPlayerObject;
use super::exposer::Fail;
use super::item_place::{hand as hand_item, item_of, read_item};
use super::item_uses::{current_uses, set_current_uses, use_item};
use super::item_wear::worn_values;
use crate::zombie::characters::body_damage::body_damage::BodyDamage;
use crate::zombie::characters::body_damage::body_part::BodyPart;
use crate::zombie::characters::body_damage::nutrition::Nutrition;
use crate::zombie::characters::clothing_wetness::{Worn, WornCloth};
use crate::zombie::characters::held_items::{CombatNews, HeldHands};
use crate::zombie::characters::iso_game_character::Xp;
use crate::zombie::characters::live_body::{MedicineEffects, SleepState};
use crate::zombie::characters::moodles::moodles::Moodles;
use crate::zombie::characters::player_runtime::{LocalPlayer, XpNews};
use crate::zombie::characters::stats::{Stats, ALL_STATS};
use crate::zombie::characters::traits::character_traits::CharacterTraits;
use crate::zombie::inventory::inventory_item::{InventoryItem, ItemKind};
use crate::zombie::inventory::item_picker_roll::{has_tag, script_bool, script_float, script_str};
use crate::zombie::iso::iso_object::ObjectKind;
use crate::zombie::iso::iso_object_picker::ClickObjects;
use crate::zombie::scripting::item::Item;
use crate::zombie::scripting::objects::resource_location::ResourceLocation;
use std::rc::Rc;

/// The simulated player's fields the session's IsoPlayer takes over, as of one frame.
#[derive(Clone, Debug, PartialEq)]
pub struct SimulatedPlayerState {
    pub stats: Stats,
    pub body_damage: BodyDamage,
    /// IsoGameCharacter.health
    pub health: f32,
    pub nutrition: Nutrition,
    pub action_calories_modifier: Option<f32>,
    pub effects: MedicineEffects,
    pub worn: Worn,
    /// `LocalPlayer.tissues_used`
    pub tissues_used: u32,
    pub xp_news: Vec<XpNews>,
    /// what it did with its weapon, and the items it was told its hands hold
    pub combat_news: Vec<CombatNews>,
    pub hands: HeldHands,
    pub traits: CharacterTraits,
    pub xp: Xp,
    pub moodles: Moodles,
    /// IsoMovingObject x, y, z and `dir`
    pub position: (f32, f32, f32),
    pub dir: i32,
    /// IsoGameCharacter.forwardDirection
    pub forward: (f32, f32),
    pub asleep: bool,
    pub sleep: SleepState,
    /// IsoGameCharacter.maxWeight
    pub max_weight: i32,
    /// IsoGameCharacter.aimingDelay, which the scene's shot keeps (0 from `of`: the host sets it)
    pub aiming_delay: f32,
    /// IsoPlayer.isAttackStarted and IsoLivingCharacter.isDoShove: the host sets both
    pub attack: (bool, bool),
    pub sneaking: bool,
    /// IsoPlayer.isPlayerMoving, IsoGameCharacter.isRunning and isSprinting as they answer after the update
    pub player_moving: bool,
    /// IsoPlayer.justMoved, and whether a path moves the player (IsoGameCharacter.hasPath)
    pub just_moved: bool,
    pub has_path: bool,
    pub running: bool,
    pub sprinting: bool,
    pub aiming: bool,
    /// CharacterInputComponent.isAnyAimKeyDown: the host sets it
    pub aim_key: bool,
    /// IsoPlayer.pressedMovement, and the end of the walk Lua asked for last, by its number: the host sets both
    pub pressed_movement: bool,
    pub walk: Option<(u32, BehaviorResult)>,
    /// The dead player lies (PlayerOnGroundState), or has no fall to wait for: the host sets both
    pub fallen: bool,
    /// how many of the player's blows landed on a car's window: the host sets it
    pub car_blows: u32,
    /// isDeathDragDown or isKilledByFall: no `DeathAlone`
    pub silent_death: bool,
}

impl SimulatedPlayerState {
    /// The state of the simulated player as it stands.
    pub fn of(p: &LocalPlayer) -> SimulatedPlayerState {
        let m = &p.base.moving;
        SimulatedPlayerState {
            stats: p.stats.clone(),
            body_damage: p.body_damage.clone(),
            health: p.base.health,
            nutrition: p.nutrition,
            action_calories_modifier: p.action_calories_modifier,
            effects: p.effects,
            worn: p.worn.clone(),
            tissues_used: p.tissues_used,
            xp_news: p.xp_news.clone(),
            combat_news: p.combat_news.clone(),
            hands: p.hands.clone(),
            traits: p.traits.clone(),
            xp: p.xp.clone(),
            moodles: p.moodles.clone(),
            position: (m.x, m.y, m.z),
            dir: m.dir,
            forward: (p.base.forward_direction.x, p.base.forward_direction.y),
            asleep: p.asleep,
            sleep: p.sleep.clone(),
            max_weight: p.max_weight,
            aiming_delay: 0.0,
            attack: (false, false),
            sneaking: p.sneaking,
            player_moving: p.player_moving,
            just_moved: p.just_moved,
            has_path: p.has_path,
            running: p.is_running(),
            sprinting: p.is_sprinting(),
            aiming: p.aiming,
            aim_key: p.force_aim,
            pressed_movement: false,
            walk: None,
            fallen: false,
            car_blows: 0,
            silent_death: false,
        }
    }
}

/// What the session changed in its player since `sync_player`, as differences: the world scene may have updated the
/// simulated player in between.
#[derive(Clone, Debug, PartialEq)]
pub struct PlayerChanges {
    /// in the order of `Stats::values`
    pub stats: [f32; 24],
    /// calories, carbohydrates, proteins, lipids
    pub nutrition: [f32; 4],
    /// BodyDamage.painReduction, coldReduction and healthFromFoodTimer
    pub body: [f32; 3],
    /// the first timed action's `caloriesModifier`
    pub action_calories_modifier: Option<f32>,
    /// the Thermoregulator's metabolicTarget when the session raised it
    pub metabolic_target: Option<f32>,
    /// what the player wears and holds, when it is not what the simulated player has
    pub worn: Option<Worn>,
    /// the items in the hands, the same way
    pub hands: Option<HeldHands>,
    /// the body parts that changed, by index: as they were and as they are
    pub parts: Vec<(usize, BodyPart, BodyPart)>,
    /// the experience and the skill levels, as they were and as they are
    pub xp: Option<(Xp, Xp)>,
    pub traits: Option<CharacterTraits>,
    /// the medicines, as they were and as they are
    pub effects: Option<(MedicineEffects, MedicineEffects)>,
    /// `asleep` and the rest of the sleep, when the session changed any of it
    pub sleep: Option<(bool, SleepState)>,
}

fn nutrients(n: &Nutrition) -> [f32; 4] {
    [n.calories, n.carbohydrates, n.proteins, n.lipids]
}

fn meal_body(b: &BodyDamage) -> [f32; 3] {
    [b.pain_reduction, b.cold_reduction, b.health_from_food_timer]
}

fn target(b: &BodyDamage) -> Option<f32> {
    b.thermoregulator.as_ref().map(|t| t.metabolic_target)
}

impl PlayerChanges {
    pub fn apply(&self, p: &mut LocalPlayer) {
        for (stat, by) in ALL_STATS.iter().zip(self.stats) {
            if by != 0.0 {
                p.stats.add(*stat, by);
            }
        }
        let [calories, carbohydrates, proteins, lipids] = self.nutrition;
        let n = &mut p.nutrition;
        n.set_calories(n.calories + calories);
        n.set_carbohydrates(n.carbohydrates + carbohydrates);
        n.set_proteins(n.proteins + proteins);
        n.set_lipids(n.lipids + lipids);
        if let Some((before, now)) = &self.xp {
            p.xp.take_changes(before, now);
        }
        if let Some(hands) = &self.hands {
            p.hands = hands.clone();
        }
        if let Some((before, now)) = &self.effects {
            p.effects.take_changes(before, now);
        }
        if let Some(traits) = &self.traits {
            p.traits.clone_from(traits);
        }
        if let Some((asleep, sleep)) = &self.sleep {
            p.asleep = *asleep;
            p.sleep.clone_from(sleep);
        }
        let b = &mut p.body_damage;
        for (i, before, now) in &self.parts {
            if let Some(part) = b.body_parts.get_mut(*i) {
                part.take_changes(before, now);
            }
        }
        b.pain_reduction += self.body[0];
        b.cold_reduction += self.body[1];
        b.health_from_food_timer = (b.health_from_food_timer + self.body[2]).max(0.0);
        p.action_calories_modifier = self.action_calories_modifier;
        if let (Some(target), Some(t)) = (self.metabolic_target, &mut b.thermoregulator) {
            t.set_metabolic_target(target);
        }
        if let Some(worn) = &self.worn {
            p.worn.clone_from(worn);
        }
    }
}

/// A tissue, toilet paper or something with the tag `MUFFLE_SNEEZE`
fn muffles_sneeze(item: &InventoryItem, script: &Item) -> bool {
    let name = item.full_type.rsplit('.').next().unwrap_or_default();
    name == "Tissue" || name == "ToiletPaper" || has_tag(script, "base:mufflesneeze")
}

impl MenuSession {
    /// What `players[0]` wears and holds. NOT PORTED: what a gas mask's filter or an air tank keeps out.
    fn worn(&self, p: &Rc<IsoPlayerObject>) -> Worn {
        let mut out = Worn::default();
        let statics = &self.lm.statics;
        let client = statics.state.client.borrow().clone();
        let Some(shared) = client.as_ref().and_then(|c| c.shared.get()) else {
            return out;
        };
        let mut add = |item: &InventoryItem| {
            let Some(script) = shared.scripts.item(&item.full_type) else {
                return;
            };
            match item.kind {
                ItemKind::Clothing(..) => {
                    out.discomfort += super::item_tooltip::discomfort_modifier(statics, script);
                    let defense = script_float(script, "corpseSicknessDefense");
                    if defense > out.corpse_sickness_defense {
                        out.corpse_sickness_defense = defense;
                    }
                }
                ItemKind::Container(_) => {
                    out.discomfort += script_float(script, "discomfortModifier");
                }
                _ => {}
            }
            // `getVisual()` is null without a ClothingItem
            if script_str(script, "clothingItem").is_some() {
                out.clothes.push(WornCloth::of_item(item, script));
            }
        };
        let ip = p.player.borrow();
        for (_, i) in &ip.worn_items {
            if let Some(Some(item)) = ip.character.saved_items.get(*i) {
                add(item);
            }
        }
        // IsoGameCharacter.updateDiscomfortModifiers
        let desensitized =
            ResourceLocation::of("Desensitized").is_ok_and(|t| ip.character.traits.get(&t));
        drop(ip);
        for (_, item) in &p.away.borrow().worn {
            // an item that left every container is worn no more
            let _ = read_item(item, |i| {
                add(i);
                Ok(())
            });
        }
        out.discomfort = if desensitized {
            0.0
        } else {
            crate::java::math_max_f32(out.discomfort, 0.0)
        };
        for hand in [true, false] {
            let Ok(Some(held)) = hand_item(p, hand) else {
                continue;
            };
            let _ = read_item(&held, |i| {
                if let Some(script) = shared.scripts.item(&i.full_type) {
                    out.umbrella |= script_bool(script, "protectFromRainWhenEquipped");
                    out.tissue_in_hand |= muffles_sneeze(i, script) && current_uses(i) > 0;
                }
                Ok(())
            });
        }
        out
    }

    /// The rain, the sweat and the sun on the clothes, by the simulated player's body (ClothingWetness, Clothing's
    /// `wetness` and `lastWetnessUpdate`); a garment that broke of it breaks here (`setCondition(0)`).
    fn follow_clothes(&mut self, p: &Rc<IsoPlayerObject>, live: &Worn) -> Result<(), String> {
        for (_, u) in worn_values(p).map_err(|e| format!("{e:?}"))? {
            let broke = item_of(&u).and_then(|o| {
                write_item(&o.place(), |i| {
                    let w = live.clothes.iter().find(|w| w.id == i.id)?;
                    let ItemKind::Clothing(c, _) = &mut i.kind else {
                        return None;
                    };
                    c.wetness = w.wetness;
                    c.last_wetness_update = Some(w.last_wetness_update);
                    (w.break_when_wet && w.condition == 0 && i.condition > 0).then_some(())
                })
            });
            if matches!(broke, Ok(Some(()))) {
                let statics = self.lm.statics.clone();
                set_condition(&statics, &mut self.lm.thread, &u, 0, true)
                    .map_err(|e| format!("a garment that broke: {e:?}"))?;
            }
        }
        Ok(())
    }

    /// The part of BodyDamage.TriggerSneezeCough that uses up the tissue: the first hand's, or else the second's.
    fn use_tissue(&mut self, p: &Rc<IsoPlayerObject>) -> Result<(), Fail> {
        let statics = self.lm.statics.clone();
        let client = statics.state.client.borrow().clone();
        let Some(shared) = client.as_ref().and_then(|c| c.shared.get()) else {
            return Ok(());
        };
        for hand in [true, false] {
            let Some(held) = hand_item(p, hand)? else {
                continue;
            };
            let (muffles, uses) = read_item(&held, |i| {
                let script = shared.scripts.item(&i.full_type);
                Ok((
                    script.is_some_and(|s| muffles_sneeze(i, s)),
                    current_uses(i),
                ))
            })?;
            if !muffles {
                continue;
            }
            if uses > 0 {
                set_current_uses(&statics, &held, uses - 1)?;
                if uses - 1 <= 0 {
                    use_item(&statics, &mut self.lm.thread, &held)?;
                }
            }
            return Ok(());
        }
        Ok(())
    }

    /// The world scene's list of what is under the cursor, with those of its squares the player has seen.
    pub fn follow_pick(&self, under: ClickObjects, seen: Vec<(i32, i32, i32)>) {
        let mut pick = self.lm.statics.state.pick.borrow_mut();
        pick.under = under;
        pick.seen.extend(seen);
    }

    /// Doors and windows the world scene changed by itself since the last frame: square, object index, the object as
    /// it is.
    pub fn follow_doors(&self, doors: &[((i32, i32, i32), usize, ObjectKind)]) {
        for (at, index, door) in doors {
            if super::exposed_doors::follow_door(&self.lm.statics, *at, *index, door).is_err() {
                eprintln!(
                    "the session has another object where the scene changed the door at {at:?}"
                );
            }
        }
    }

    /// The items this frame's Lua draws on the ground: under the 3D placement cursor, and the foraging finds.
    pub fn take_cursor_items(&self) -> Vec<super::placement::CursorItem> {
        let mut items = self.marker_items();
        items.extend(self.lm.statics.state.cursor_item.borrow_mut().take());
        items
    }

    /// What burns, for the world's drawing and its sounds.
    pub fn flames(&self) -> super::fire::Flames {
        super::fire::flames(&self.lm.statics)
    }

    /// What this frame's Lua changed in the world, for the world scene.
    pub fn take_world_requests(&self) -> Vec<WorldRequest> {
        super::container_follow::changed_containers(&self.lm.statics);
        std::mem::take(&mut *self.lm.statics.state.world_requests.borrow_mut())
    }

    /// What this frame changed in `players[0]` against the state it took over; None when nothing.
    pub fn player_changes(&self, taken: &SimulatedPlayerState) -> Option<PlayerChanges> {
        // NaN (the original makes one from a food eaten twice) stays in the session
        let by = |now: f32, before: f32| {
            let d = now - before;
            if d.is_finite() {
                d
            } else {
                0.0
            }
        };
        let p = self.world_load.player0.as_ref()?;
        let ip = p.player.borrow();
        let c = &ip.character;
        let (n, n0) = (nutrients(&ip.nutrition), nutrients(&taken.nutrition));
        let (b, b0) = (meal_body(&c.body_damage), meal_body(&taken.body_damage));
        let worn = self.worn(p);
        let hands = super::session_combat::held_hands(p);
        let before = &taken.body_damage.body_parts;
        let parts = (before.iter().zip(&c.body_damage.body_parts).enumerate())
            .filter(|(_, (before, now))| before != now)
            .map(|(i, (before, now))| (i, before.clone(), now.clone()));
        let effects = MedicineEffects {
            sleeping_pills: ip.sleeping_pills,
            ..MedicineEffects::of(c)
        };
        let changes = PlayerChanges {
            stats: std::array::from_fn(|i| by(c.stats.values[i], taken.stats.values[i])),
            nutrition: std::array::from_fn(|i| by(n[i], n0[i])),
            body: std::array::from_fn(|i| by(b[i], b0[i])),
            action_calories_modifier: super::timed_action::calories_modifier(p),
            metabolic_target: target(&c.body_damage)
                .filter(|now| target(&taken.body_damage).is_none_or(|before| *now > before)),
            worn: (worn != taken.worn).then_some(worn),
            hands: (hands != taken.hands).then_some(hands),
            parts: parts.collect(),
            xp: (c.xp != taken.xp).then(|| (taken.xp.clone(), c.xp.clone())),
            traits: (c.traits != taken.traits).then(|| c.traits.clone()),
            effects: (effects != taken.effects).then_some((taken.effects, effects)),
            sleep: {
                let sleep = p.sleep.state.borrow();
                (c.asleep != taken.asleep || *sleep != taken.sleep)
                    .then(|| (c.asleep, sleep.clone()))
            },
        };
        if changes.metabolic_target.is_some()
            || changes.worn.is_some()
            || changes.hands.is_some()
            || !changes.parts.is_empty()
            || changes.xp.is_some()
            || changes.traits.is_some()
            || changes.effects.is_some()
            || changes.sleep.is_some()
            || changes.action_calories_modifier != taken.action_calories_modifier
        {
            return Some(changes);
        }
        let mut all = changes
            .stats
            .iter()
            .chain(&changes.nutrition)
            .chain(&changes.body);
        all.any(|d| *d != 0.0).then_some(changes)
    }

    /// The session's `players[0]` takes over the simulated player's state, and its current square follows the new
    /// position (IsoPlayer.setCurrentSquareFromPosition over the session's loaded cell; null outside it). Nothing
    /// without a loaded player.
    pub fn sync_player(&mut self, live: &SimulatedPlayerState) -> Result<(), String> {
        let Some(p) = self.world_load.player0.clone() else {
            return Ok(());
        };
        let new_wounds;
        let died = live.health <= 0.0 || live.body_damage.overall_body_health <= 0.0;
        if died && !live.asleep && p.player.borrow().character.asleep {
            // IsoPlayer.OnDeath of someone asleep: FadeIn(index, 0.5), whose seconds are cut to an int
            let fps = self.frame_rate().0;
            let mut ui = super::exposed_ui::ui_manager(&self.lm.statics).borrow_mut();
            ui.fades.player_fade_info[0].fade(0, false, fps);
        }
        {
            let mut ip = p.player.borrow_mut();
            let c = &mut ip.character;
            let female = c.descriptor.as_ref().is_some_and(|d| d.female);
            new_wounds =
                c.body_damage.wound_models(female) != live.body_damage.wound_models(female);
            c.stats = live.stats.clone();
            c.body_damage = live.body_damage.clone();
            c.traits = live.traits.clone();
            c.xp = live.xp.clone();
            c.moving.x = live.position.0;
            c.moving.y = live.position.1;
            c.moving.z = live.position.2;
            c.moving.dir = live.dir;
            c.asleep = live.asleep;
            c.sneaking = live.sneaking;
            live.effects.give(c);
            ip.nutrition = live.nutrition;
            ip.sleeping_pills = live.effects.sleeping_pills;
        }
        p.sleep.state.replace(live.sleep.clone());
        self.follow_clothes(&p, &live.worn)?;
        for _ in p.tissues_used.replace(live.tissues_used)..live.tissues_used {
            self.use_tissue(&p)
                .map_err(|e| format!("the tissue: {e:?}"))?;
        }
        p.walk.forward.set(Some(live.forward));
        p.walk.pressed_movement.set(live.pressed_movement);
        if let Some((number, result)) = live.walk {
            if number == p.walk.number.get() {
                p.walk.result.set(result);
            }
        }
        *p.moodles.borrow_mut() = Some(live.moodles.clone());
        p.max_weight.set(live.max_weight);
        p.actions.aiming_delay.set(live.aiming_delay);
        p.actions.attack.set(live.attack);
        p.health.set(live.health);
        p.motion
            .set((live.player_moving, live.running, live.sprinting));
        p.just_moved.set((live.just_moved, live.has_path));
        p.is_aiming.set(live.aiming);
        p.aim_key.set(live.aim_key);
        let (x, y, z) = live.position;
        let current = {
            let g = self.world_load.grid.borrow();
            super::world_init_host::square_from_position(&g, x, y, z)?
        };
        let state = &self.lm.statics.state;
        p.set_current(
            current.map(|(x, y, z)| super::exposed_player::square_object(state, x, y, z)),
        );
        // the hit that made the wound fires it (addBlood, addHole); so does Bandages.update's change of clothes here
        if new_wounds {
            let me = state.iso_players.borrow().first().cloned().flatten();
            if let Some(me) = me {
                self.fire("OnClothingUpdated", &[me])?;
            }
        }
        let extra = &self.lm.statics.state.player_extra;
        if extra.car_blows.replace(live.car_blows) != live.car_blows {
            super::vehicles::smash::blow(&self.lm.statics, &mut self.lm.thread)
                .map_err(|e| format!("the car's window: {e:?}"))?;
        }
        super::window_items::follow_read_books(&p);
        super::exposed_map_symbols::follow_symbols(&self.lm.statics);
        super::exposed_xp::follow_xp(&self.lm.statics, &mut self.lm.thread, &p, &live.xp_news)
            .map_err(|e| format!("the experience: {e:?}"))?;
        let errors = super::session_combat::follow_combat(
            &self.lm.statics,
            &mut self.lm.thread,
            &p,
            &live.combat_news,
        )
        .map_err(|e| format!("the fight: {e:?}"))?;
        self.ingame_errors.extend(errors);
        self.follow_death(&p, live)
    }
}
