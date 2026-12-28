//! Local single-player detachable-magazine firearm action adapter. Inventory mutations are
//! committed only by original animation contacts, with stable item identity.
use super::DesktopPlayer;
use std::{cell::RefCell, collections::HashMap};
use zomboid_engine::zombie::{
    characters::{
        held_items::CombatEvent,
        iso_zombie_shot::BODYPART_COUNT,
        player_ballistics::{BallisticRay, BallisticsGeometry, BodyPart},
        player_controller::{
            FirearmActionContact, FirearmActionContactKind, FirearmActionKind,
            FirearmActionRequest, FirearmContact, FirearmContactKind, FirearmRequest,
            MagazineActionKind, MagazineActionRequest,
        },
        player_firearm::{self, JamContext},
        player_firearm_hit::{DetachableFirearmFamily, PistolShot},
    },
    combat::{RangeTargetComparator, TargetCandidate},
    core::physics::{
        ballistics::{BallisticsController, BallisticsTarget, TargetPose},
        ragdoll_builder::skeleton_bones,
    },
    inventory::runtime::item::{is_detachable_semiauto, LiveItem},
    iso::vector2::Vector2,
    sandbox_options::Value,
    scripting::item::{Item, Value as ItemValue},
    scripting::objects::moodle_type::MoodleType,
    zomboid_file_system::ZomboidFileSystem,
};
use zomboid_scene::{
    scene::Scene,
    sim::{GameClock, Zombie},
};

#[derive(Clone, Copy, Debug)]
pub(super) enum ReloadIntent {
    Reload,
    ReloadAfterEject,
    InsertLoadedMagazine,
    Rack,
}
/// Whom a shot meets, the part of the body under the reticle and where the bullet ends
type RayTarget = (usize, Option<BodyPart>, [f32; 3]);
/// IsoGameCharacter.getBallisticsController of the player, getBallisticsTarget of the zombies
struct Library {
    controller: BallisticsController,
    targets: HashMap<usize, BallisticsTarget>,
}
#[derive(Default)]
pub(super) struct DesktopFirearm {
    intent: Option<ReloadIntent>,
    magazine: Option<(usize, i32)>,
    next: Option<ReloadIntent>,
    gun: Option<(usize, i32)>,
    finishing: bool,
    loading_loose: bool,
    pub(super) reticle: Option<[f32; 3]>,
    geometry: Option<BallisticsGeometry>,
    /// The game's own library, once it works; without it `geometry` answers
    library: RefCell<Option<Library>>,
    aiming_delay: f32,
    recoil_delay: f32,
    aim_identity: Option<(usize, i32)>,
    pitch: f32,
    pending_broken: Option<(usize, i32)>,
    /// IsoGameCharacter.rangedWeaponEmpty, as a script set it for the next shot
    pub(super) empty: bool,
    /// the shot of a script, which makes the noise itself
    by_script: bool,
    /// the shot under way is one of an empty weapon
    empty_shot: bool,
}

fn script_int(script: &Item, key: &str) -> i32 {
    match script.get(key) {
        Some(ItemValue::I32(n)) => *n,
        _ => 0,
    }
}

/// zombie.CombatManager.calculateHitListWeapon of a firearm, isHittableBallisticsTarget: who is in the range of the
/// muzzle and near the aim (on the ground floor) or the line of fire. The threshold is
/// CombatConfigKey.BALLISTICS_CONTROLLER_DISTANCE_THRESHOLD
fn is_hittable(
    start: [f32; 3],
    direction: [f32; 3],
    aim: [f32; 2],
    range: f32,
    target: [f32; 3],
) -> bool {
    const THRESHOLD: f32 = 2.75;
    let distance = |from: [f32; 3]| {
        let squared = |i: usize| f64::from(target[i] - from[i]).powi(2);
        (squared(0) + squared(1) + squared(2)).sqrt() as f32
    };
    if distance(start) > range {
        return false;
    }
    if distance([aim[0], aim[1], 0.0]) < THRESHOLD {
        return true;
    }
    // isPointWithinDistance
    let ab = [0, 1, 2].map(|i| start[i] + direction[i] * range - start[i]);
    let ap = [0, 1, 2].map(|i| target[i] - start[i]);
    let cross = [
        ap[1] * ab[2] - ap[2] * ab[1],
        ap[2] * ab[0] - ap[0] * ab[2],
        ap[0] * ab[1] - ap[1] * ab[0],
    ];
    let dot = |a: [f32; 3], b: [f32; 3]| a[0] * b[0] + a[1] * b[1] + a[2] * b[2];
    dot(cross, cross) <= THRESHOLD * THRESHOLD * dot(ab, ab) && dot(ab, ap) > 0.0
}

/// zombie.CombatManager.calculateHitInfoList of a weapon with PiercingBullets: who stands a degree or more off the first
fn keep_in_line(
    from: [f32; 2],
    targets: &mut Vec<(usize, f32, TargetCandidate)>,
    at: impl Fn(usize) -> [f32; 2],
) {
    let mut reference = -1.0f64;
    targets.retain(|(id, ..)| {
        let [x, y] = at(*id);
        let angle = f64::from(from[1] - y)
            .atan2(f64::from(x - from[0]))
            .to_degrees();
        if reference < 0.0 {
            reference = angle;
            return true;
        }
        (reference - angle).abs() < 1.0
    });
}

/// The weapon's numbers: the session's item has its own.
fn shot_of(script: &Item, item: &LiveItem) -> Result<PistolShot, String> {
    match item.mirror.as_ref().and_then(|m| m.weapon.as_ref()) {
        Some(held) => PistolShot::of_held(script, held),
        None => PistolShot::from_item(script),
    }
}

/// zombie.CombatManager.filterTargetsByZ: who stands more than half a floor from the one nearest in height is out
fn filter_targets_by_z(owner_z: f32, targets: &mut Vec<(usize, f32, TargetCandidate)>) {
    let mut min_delta_z = f32::MAX;
    let mut nearest = None;
    for (id, z, _) in targets.iter() {
        let delta_z = (z - owner_z).abs();
        if delta_z < min_delta_z {
            min_delta_z = delta_z;
            nearest = Some((*id, *z));
        }
    }
    if let Some((id, at)) = nearest {
        targets.retain(|t| t.0 == id || (t.1 - at).abs() <= 0.5);
    }
}

impl DesktopPlayer {
    /// IsoGameCharacter.aimingDelay, as the session reads and sets it
    pub fn aiming_delay(&self) -> f32 {
        self.firearm.aiming_delay
    }

    pub(super) fn recoil_delay(&self) -> f32 {
        self.firearm.recoil_delay
    }

    /// SwipeStatePlayer.exit: isRangedWeaponEmpty
    pub(super) fn end_empty_shot(&mut self) {
        if std::mem::take(&mut self.firearm.empty_shot) {
            self.firearm.recoil_delay = 10.0;
        }
    }

    /// IsoPlayer.isAttackStarted and isDoShove (a stomp is a shove)
    pub fn attack_started(&self) -> (bool, bool) {
        let c = &self.controller;
        let shove = c.shove_active() || c.stomp_active();
        (shove || c.melee_active() || c.firearm_active(), shove)
    }

    pub(super) fn set_aiming_delay(&mut self, v: f32) {
        self.firearm.aiming_delay = v;
    }

    /// Explicit test/demo supplies only actual script-created items.
    pub fn seed_firearm_demo(
        &mut self,
        scene: &Scene,
        clock: Option<&GameClock>,
    ) -> Result<(), String> {
        let scripts = self.inventory_ui.scripts(scene)?;
        let inv = &mut self.controller.player.inventory;
        let root = inv.root;
        inv.with_world_rng(
            &scripts,
            self.assets.inventory_sandbox(),
            &Self::inventory_clock(clock),
            self.assets.equipped_encumbrance_multiplier(),
            &mut self.rng,
            |w| {
                for name in [
                    "Base.Pistol",
                    "Base.9mmClip",
                    "Base.Bullets9mm",
                    "Base.Bullets9mm",
                    "Base.Bullets9mm",
                ] {
                    w.add_item_type(root, name)?
                        .ok_or_else(|| format!("missing firearm demo {name}"))?;
                }
                Ok(())
            },
        )?;
        self.equip_demo_weapon(scene, clock, "Base.Pistol")
    }

    pub(super) fn equipped_firearm(&self) -> Option<(usize, &LiveItem)> {
        let inv = &self.controller.player.inventory;
        let id = inv.equipment().primary()?;
        let it = inv.items().get(id)?;
        if it.mirror.is_some() {
            return (it.firearm.is_some() && it.condition > 0).then_some((id, it));
        }
        (is_detachable_semiauto(&it.full_type)
            && (!matches!(
                it.full_type.as_str(),
                "Base.AssaultRifle2" | "Base.JS14_Rifle" | "Base.TrapperCarbine"
            ) || inv.equipment().secondary() == Some(id))
            && it.container == Some(inv.root)
            && !it.broken
            && it.condition > 0
            && it.firearm.is_some())
        .then_some((id, it))
    }

    pub fn set_firearm_reticle(&mut self, target: Option<[f32; 3]>) {
        self.firearm.reticle = target;
    }
    pub fn firearm_key(&mut self, rack: bool) -> bool {
        // the session's weapon has the session's own keys
        if (self.equipped_firearm()).is_none_or(|(_, it)| it.mirror.is_some()) {
            return false;
        }
        if !self.controller.firearm_active() && !self.controller.firearm_action_active() {
            self.firearm.intent = Some(if rack {
                ReloadIntent::Rack
            } else {
                ReloadIntent::Reload
            });
        }
        true
    }

    fn jam_context(&self) -> Result<JamContext, String> {
        let p = &self.controller.player;
        let m = |kind| p.moodles.get_moodle_level(kind);
        let Some(Value::Double(multiplier)) =
            self.assets.inventory_sandbox().get("FirearmJamMultiplier")
        else {
            return Err("missing FirearmJamMultiplier".into());
        };
        Ok(JamContext {
            multiplier: *multiplier as f32,
            aiming: p.perk_level("Aiming"),
            strength: p.perk_level("Strength"),
            panic: m(MoodleType::Panic),
            stress: m(MoodleType::Stress),
            drunk: m(MoodleType::Drunk),
            dextrous: p.has_trait("Dextrous"),
            all_thumbs: p.has_trait("AllThumbs"),
        })
    }

    fn ensure_ballistics(&mut self) -> Result<(), String> {
        if self.firearm.geometry.is_none() {
            let fs = ZomboidFileSystem::init_again(&self.equipment_root)?;
            self.firearm.geometry = Some(BallisticsGeometry::load(&fs, &self.assets.clips)?);
        }
        Ok(())
    }

    /// CombatManager.processBallisticsTargets: whom the shot meets and where.
    /// `muzzle`: its place and direction; without one, who stands under the reticle (the aim). The part is None for one
    /// who is not under the reticle. Without the library the port's own geometry answers.
    fn firearm_ray_target(
        &self,
        scene: &Scene,
        zombies: &[Zombie],
        muzzle: Option<([f32; 3], [f32; 3])>,
        range: f32,
        shot: PistolShot,
    ) -> Result<Vec<RayTarget>, String> {
        let Some(geometry) = self.firearm.geometry.as_ref() else {
            return Ok(Vec::new());
        };
        let pos = self.collision.position();
        let from = (
            pos.x.floor() as i32,
            pos.y.floor() as i32,
            pos.z.floor() as i32,
        );
        let reticle = self.firearm.reticle.map(|r| [r[0], r[1]]);
        let ray = match (muzzle, reticle) {
            (Some((at, direction)), _) => {
                BallisticRay::from_muzzle(at, direction, [pos.x, pos.y, pos.z], range)?
            }
            (None, Some([x, y])) => BallisticRay::from_camera_reticle_iso(x, y),
            (None, None) => return Ok(Vec::new()),
        };
        let mut library = self.library();
        let bones = skeleton_bones(self.assets.skinning());
        let mut candidates = Vec::new();
        let mut closest: Option<(usize, BodyPart, [f32; 3], f64)> = None;
        for (id, actor) in self.live_zombie_actors() {
            let Some(z) = zombies.get(id) else {
                continue;
            };
            if z.population_inactive
                || !z.native_owned
                || actor.is_dead()
                || actor.sp.population_virtualization_pending
                || !actor.sp.shootable
                || self.combat.suspended.contains(&id)
                || match muzzle {
                    Some((at, direction)) => {
                        let target = [z.x, z.y, actor.character.moving.z];
                        let aim = reticle.unwrap_or([pos.x, pos.y]);
                        !is_hittable(at, direction, aim, range, target)
                    }
                    None => (z.x - pos.x).hypot(z.y - pos.y) > range,
                }
            {
                continue;
            }
            if !scene.ordinary_firearm_path(from, (z.x.floor() as i32, z.y.floor() as i32, z.z)) {
                continue;
            }
            let (Some(pose), Some(angle)) = (actor.live_visual_pose(), actor.live_visual_angle())
            else {
                continue;
            };
            // the squared distance counts three tiles a floor
            let (dx, dy) = (pos.x - z.x, pos.y - z.y);
            let dz = (from.2 as f32 * 3.0) - (z.z as f32 * 3.0);
            candidates.push((
                id,
                actor.character.moving.z,
                TargetCandidate {
                    dist_sq: dx * dx + dy * dy + dz * dz,
                    is_zombie: true,
                    prone: actor.is_prone(),
                    getting_up: actor.is_getting_up(),
                    crawling: actor.crawling,
                },
            ));
            // a target a blast left is kept by the zombie itself
            if actor.sp.ballistics_target.is_some() {
                if let Some(l) = library.as_mut() {
                    l.targets.remove(&id);
                }
            } else if let Some(l) = library.as_mut() {
                let physics = l.controller.physics();
                let pose = TargetPose {
                    position: [z.x, z.y, actor.character.moving.z],
                    direction_angle: actor.direction_angle(),
                    // getAngle, not getRenderedAngle
                    anim_angle: actor.sp.anim_player.as_ref().map_or(0.0, |p| p.angle),
                    bones: pose,
                    skeleton: &bones,
                };
                let known = l.targets.entry(id);
                let known =
                    known.or_insert_with(|| BallisticsTarget::alloc(physics, id as i32 + 1));
                known.add(&pose);
                known.update(Some(&pose), false);
            }
            let target = geometry.target(
                pose,
                [z.x, z.y, actor.character.moving.z],
                angle - std::f32::consts::FRAC_PI_2,
            )?;
            let hit = if muzzle.is_none() {
                target.raycast_all(ray).into_iter().min_by(|a, b| {
                    a.part
                        .camera_priority()
                        .cmp(&b.part.camera_priority())
                        .then(a.fraction.total_cmp(&b.fraction))
                })
            } else {
                target.raycast(ray)
            };
            if let Some(hit) = hit {
                if closest
                    .as_ref()
                    .is_none_or(|(_, _, _, old)| hit.fraction < *old)
                {
                    closest = Some((id, hit.part, hit.iso_position(), hit.fraction));
                }
            }
        }
        let closest = closest.map(|(id, part, at, _)| (id, Some(part), at));
        let Some(l) = library.as_mut() else {
            return Ok(closest.into_iter().collect());
        };
        l.targets
            .retain(|id, _| candidates.iter().any(|c| c.0 == *id));
        let c = &mut l.controller;
        let here = [pos.x, pos.y, pos.z];
        c.set_range(range);
        let mut spread_scale = 1.0;
        if let Some((at, direction)) = muzzle {
            // getMuzzlePositionAtCharacterPlane
            let along = (0..3)
                .map(|i| (at[i] - here[i]) * direction[i])
                .sum::<f32>();
            let length = direction.iter().map(|v| v * v).sum::<f32>();
            // CombatManager.fireWeapon: ballisticsSpreadAngleScale. DIFFERENT: the original's list of hits uses the scale
            // of the shot before this one
            spread_scale = 1.0 / (1.0 + along / length.sqrt());
            let on_plane = [0, 1, 2].map(|i| at[i] - direction[i] * (along / length));
            c.update(on_plane, direction, reticle.unwrap_or([pos.x, pos.y]));
        } else if let Some(reticle) = reticle {
            c.update_reticle(reticle);
        }
        c.get_camera_targets(range + 0.5, true);
        let mut found = c.camera_targets.clone();
        if muzzle.is_some() {
            if let Some((angle, center, bullets)) = shot.spread {
                c.get_spread_data(range, angle * spread_scale, center, bullets);
                found.extend(&c.spread);
            } else {
                c.get_targets(range);
                found.extend(&c.targets);
            }
            // the hit list: whom the library names, on the floor of the nearest in height, in the comparator's order;
            // one more hit for each further pellet
            candidates.retain(|c| found.iter().any(|h| h.id == c.0 as i32 + 1));
            if shot.spread.is_some() {
                let pellets = |t: &(usize, f32, TargetCandidate)| {
                    vec![*t; c.spread_count(t.0 as i32 + 1).max(1)]
                };
                candidates = candidates.iter().flat_map(pellets).collect();
            } else {
                filter_targets_by_z(pos.z, &mut candidates);
            }
            candidates.sort_by(|a, b| RangeTargetComparator.compare(&a.2, &b.2));
            if shot.piercing_bullets {
                keep_in_line([pos.x, pos.y], &mut candidates, |id| {
                    [zombies[id].x, zombies[id].y]
                });
            }
            candidates.truncate(shot.max_hits);
        }
        if !c.works() {
            return Ok(closest.into_iter().collect());
        }
        let target = |id: usize| {
            let h = found.iter().find(|h| h.id == id as i32 + 1)?;
            let named = c
                .targeted_body_part(h.id)
                .and_then(|n| BodyPart::ALL.get(n as usize).copied());
            Some((id, named, h.at))
        };
        if muzzle.is_none() {
            // under the reticle: the first the library names
            let first = found.iter().find_map(|h| {
                let id = usize::try_from(h.id - 1).ok()?;
                candidates.iter().any(|c| c.0 == id).then_some(id)
            });
            return Ok(first.and_then(target).into_iter().collect());
        }
        Ok(candidates.iter().filter_map(|c| target(c.0)).collect())
    }

    /// The library's side of the player's aim, made when the physics works.
    fn library(&self) -> std::cell::RefMut<'_, Option<Library>> {
        let mut library = self.firearm.library.borrow_mut();
        match self.ragdolls().filter(|p| p.works()) {
            None => *library = None,
            Some(p) if library.is_none() => {
                *library = Some(Library {
                    // the zombies' ids begin at 1
                    controller: BallisticsController::alloc(p, 0),
                    targets: HashMap::new(),
                });
            }
            Some(_) => {}
        }
        library
    }

    pub(super) fn adjust_firearm_aim(
        &mut self,
        scene: &Scene,
        zombies: &[Zombie],
        aim: Option<Vector2>,
        clock: Option<&GameClock>,
    ) -> Result<Option<Vector2>, String> {
        let Some((gun, item)) = self.equipped_firearm() else {
            if self.firearm.pending_broken.is_none() {
                self.controller.set_firearm_aim_angle(0.0);
            }
            return Ok(aim);
        };
        let identity = (gun, item.id);
        let script = &scene
            .state
            .as_ref()
            .ok_or("no firearm scene")?
            .world
            .scripts
            .items[item.script];
        let shot = shot_of(script, item)?;
        let p = &self.controller.player;
        let aiming = p.perk_level("Aiming");
        let strength = p.perk_level("Strength");
        let other = p
            .inventory
            .equipment()
            .secondary()
            .is_some_and(|i| i != gun);
        let reset = shot.aiming_time
            * if p.has_trait("Dextrous") {
                0.8
            } else if p.has_trait("AllThumbs") {
                1.2
            } else {
                1.0
            };
        let marksman = p.has_trait("Marksman");
        let multiplier = Self::inventory_clock(clock).get_multiplier();
        if self.firearm.aim_identity != Some(identity) || aim.is_none() {
            self.firearm.aim_identity = Some(identity);
            self.firearm.aiming_delay = reset;
        }
        self.firearm.recoil_delay = (self.firearm.recoil_delay - 0.625 * multiplier).max(0.0);
        if aim.is_some()
            && !self.controller.firearm_action_active()
            && self.firearm.recoil_delay
                <= shot.recoil_delay(aiming, strength, other) * aiming as f32 / 30.0
        {
            self.firearm.aiming_delay = (self.firearm.aiming_delay
                - 0.625
                    * multiplier
                    * (1.0 + 0.05 * aiming as f32 + if marksman { 0.1 } else { 0.0 }))
            .max(0.0);
        }
        let mut adjusted = aim;
        let mut target_pitch = 0.0;
        if aim.is_some() && !zombies.is_empty() {
            self.ensure_ballistics()?;
            if self.firearm.reticle.is_some() {
                let range = shot.effective_range(aiming);
                if let Some((_, _, [x, y, z])) = (self
                    .firearm_ray_target(scene, zombies, None, range, shot)?)
                .first()
                .copied()
                {
                    let pos = self.collision.position();
                    let mut dir = Vector2::new(x - pos.x, y - pos.y);
                    let horizontal = dir.get_length();
                    if horizontal > 0.0 {
                        dir.normalize();
                        adjusted = Some(dir);
                        let pitch = (z - pos.z - 0.495).atan2(horizontal).to_degrees() * 2.44949;
                        let pitch = (pitch + 180.0).rem_euclid(360.0) - 180.0;
                        target_pitch = if pitch > 90.0 {
                            180.0 - pitch
                        } else if pitch < -90.0 {
                            -180.0 - pitch
                        } else {
                            pitch
                        };
                    }
                }
            }
        }
        let diff = (target_pitch - self.firearm.pitch).to_radians();
        if diff.abs() > 0.01 {
            let step = (0.08 * multiplier).min(diff.abs()) * diff.signum();
            self.firearm.pitch += step.to_degrees();
        }
        self.controller.set_firearm_aim_angle(self.firearm.pitch);
        Ok(adjusted)
    }

    pub(super) fn prepare_firearm(
        &mut self,
        scene: &Scene,
        clock: Option<&GameClock>,
        attack: bool,
        by_script: bool,
        aim: bool,
    ) -> Result<(), String> {
        // SwipeStatePlayer.exit removes the broken weapon from the hands,
        // not inventory. Keep its action variables until the current shot ends.
        if let Some((gun, native_id)) = self.firearm.pending_broken {
            if self.controller.firearm_active() {
                return Ok(());
            }
            let scripts = self.inventory_ui.scripts(scene)?;
            let inv = &mut self.controller.player.inventory;
            let root = inv.root;
            inv.with_equipment_world_rng(
                &scripts,
                self.assets.inventory_sandbox(),
                &Self::inventory_clock(clock),
                self.assets.equipped_encumbrance_multiplier(),
                &mut self.rng,
                |w, e| {
                    if w.items
                        .get(gun)
                        .is_some_and(|i| i.id == native_id && i.container == Some(root) && i.broken)
                    {
                        e.remove_from_hands(w, root, gun)?;
                    }
                    Ok(())
                },
            )?;
            self.firearm.pending_broken = None;
        }
        let Some((gun, it)) = self.equipped_firearm() else {
            self.controller.cancel_firearm_action();
            self.controller.set_firearm_mode("");
            self.firearm = DesktopFirearm::default();
            return Ok(());
        };
        let native_id = it.id;
        let mirrored = it.mirror.clone();
        let ammo_type = match &it.ammo_item {
            Some(ammo) => ammo.clone(),
            None if mirrored.is_some() => String::new(),
            None => return Err("missing firearm ammunition type".into()),
        };
        let state = it.firearm.clone().unwrap();
        let ammo = it.current_ammo_count;
        let max = it.max_ammo;
        let script = &scene
            .state
            .as_ref()
            .ok_or("no firearm scene")?
            .world
            .scripts
            .items[it.script];
        let shot = shot_of(script, it)?;
        let family = shot.family;
        let reload_type = family.reload_type();
        self.controller.set_firearm_mode(family.fire_mode());
        if self.firearm.gun.is_some_and(|g| g != (gun, native_id)) {
            self.controller.cancel_firearm_action();
            self.firearm = DesktopFirearm::default();
        }
        if !self.controller.firearm_action_active() {
            if self.firearm.finishing {
                self.firearm.intent = self.firearm.next.take();
            }
            self.firearm.finishing = false;
            self.firearm.magazine = None;
            self.firearm.gun = None;
            self.firearm.loading_loose = false;
            self.firearm.next = None;
        }
        if attack
            && aim
            && !self.controller.firearm_active()
            && !self.controller.firearm_action_active()
        {
            let p = &self.controller.player;
            let recoil = shot.recoil as i32;
            if recoil <= 0 {
                return Err("invalid firearm recoil".into());
            }
            let other = p
                .inventory
                .equipment()
                .secondary()
                .is_some_and(|i| i != gun);
            let delay = (recoil as f32
                * (1.0 - p.perk_level("Aiming") as f32 / 40.0)
                * (1.0 - (-10.0 + p.perk_level("Strength") as f32 * 2.0) / 40.0)
                * if other { 1.3 } else { 1.0 }) as i32;
            let speed = (0.8f32 + 1.0 - delay.max(0) as f32 / recoil as f32).max(0.5);
            self.firearm.by_script = by_script;
            let empty = std::mem::take(&mut self.firearm.empty);
            // ISReloadWeaponAction.canShoot answered for the session's weapon
            let empty = empty || mirrored.is_none() && (state.jammed || !state.round_chambered);
            self.firearm.empty_shot = empty && mirrored.is_some();
            // SwipeStatePlayer.enter: `autoShootSpeed`
            let cycle = (mirrored.as_ref())
                .and_then(|m| m.weapon.as_ref()?.cyclic_rate_multiplier)
                .filter(|v| *v > 0.0);
            self.controller.set_firearm_request(Some(FirearmRequest {
                item: gun,
                native_id,
                empty,
                by_script,
                single_shoot_speed: speed,
                auto_shoot_speed: cycle.unwrap_or(1.0),
                vertical_aim_angle: self.firearm.pitch,
                recoil_var_y: 0.0,
            }));
            return Ok(());
        }
        if self.controller.firearm_action_active() || self.controller.firearm_active() {
            return Ok(());
        }
        let Some(intent) = self.firearm.intent.take().filter(|_| mirrored.is_none()) else {
            return Ok(());
        };
        let inv = &self.controller.player.inventory;
        let mag =
            inv.containers()[inv.root]
                .items
                .iter()
                .copied()
                .filter_map(|i| {
                    let it = inv.items().get(i)?;
                    (it.full_type == state.magazine_type && it.container == Some(inv.root))
                        .then_some((i, it.id, it.current_ammo_count))
                })
                .reduce(|best, candidate| {
                    if candidate.2 > best.2 {
                        candidate
                    } else {
                        best
                    }
                });
        let kind = match intent {
            ReloadIntent::Rack
                if state.jammed
                    || state.round_chambered
                    || state.spent_round_chambered
                    || ammo > 0 =>
            {
                FirearmActionKind::Rack
            }
            ReloadIntent::Rack => return Ok(()),
            ReloadIntent::Reload if ammo >= max => return Ok(()),
            ReloadIntent::Reload if state.contains_clip => {
                self.firearm.next = Some(if mag.is_some_and(|(_, _, n)| n > 0) {
                    ReloadIntent::InsertLoadedMagazine
                } else {
                    ReloadIntent::ReloadAfterEject
                });
                FirearmActionKind::EjectMagazine
            }
            ReloadIntent::Reload
            | ReloadIntent::ReloadAfterEject
            | ReloadIntent::InsertLoadedMagazine => {
                let Some((i, id, n)) = mag else {
                    return Ok(());
                };
                let fill = matches!(intent, ReloadIntent::ReloadAfterEject)
                    || (matches!(intent, ReloadIntent::Reload) && n == 0);
                let loose = inv.containers()[inv.root]
                    .items
                    .iter()
                    .filter(|&&i| inv.items()[i].full_type == ammo_type)
                    .count() as i32;
                let remaining = (inv.items()[i].max_ammo - n).min(loose).max(0) as u32;
                if fill && remaining > 0 {
                    let p = &self.controller.player;
                    let speed = 0.8 + p.perk_level("Reloading") as f32 * 0.10
                        - p.moodles.get_moodle_level(MoodleType::Panic) as f32 * 0.05;
                    if let Err(e) = self
                        .controller
                        .request_magazine_action(MagazineActionRequest {
                            item: i,
                            native_id: id,
                            kind: MagazineActionKind::Load,
                            reload_speed: speed,
                            remaining,
                        })
                    {
                        log::debug!("magazine load denied: {e}");
                        return Ok(());
                    }
                    self.firearm.gun = Some((gun, native_id));
                    self.firearm.magazine = Some((i, id));
                    self.firearm.loading_loose = true;
                    self.firearm.next = Some(ReloadIntent::InsertLoadedMagazine);
                    return Ok(());
                }
                if matches!(intent, ReloadIntent::ReloadAfterEject) && n == 0 {
                    return Ok(());
                }
                self.firearm.magazine = Some((i, id));
                FirearmActionKind::InsertMagazine
            }
        };
        let p = &self.controller.player;
        let level = p.perk_level("Reloading") as f32;
        let speed = if kind == FirearmActionKind::Rack {
            0.8 + level * 0.04
        } else {
            0.8 + level * 0.10 - p.moodles.get_moodle_level(MoodleType::Panic) as f32 * 0.05
        };
        if let Err(e) = self
            .controller
            .request_firearm_action(FirearmActionRequest {
                item: gun,
                native_id,
                kind,
                reload_type,
                reload_speed: speed,
            })
        {
            self.firearm.intent = None;
            self.firearm.next = None;
            log::debug!("firearm action denied: {e}");
            return Ok(());
        }
        self.firearm.gun = Some((gun, native_id));
        if kind == FirearmActionKind::Rack {
            let scripts = self.inventory_ui.scripts(scene)?;
            let inv = &mut self.controller.player.inventory;
            let root = inv.root;
            inv.with_world_rng(
                &scripts,
                self.assets.inventory_sandbox(),
                &Self::inventory_clock(clock),
                self.assets.equipped_encumbrance_multiplier(),
                &mut self.rng,
                |w| player_firearm::begin_rack(w, root, gun),
            )?;
        }
        Ok(())
    }

    pub(super) fn resolve_firearm_action(
        &mut self,
        scene: &Scene,
        clock: Option<&GameClock>,
        contact: FirearmActionContact,
    ) -> Result<(), String> {
        let Some((gun, it)) = self.equipped_firearm() else {
            return Ok(());
        };
        if self.firearm.gun != Some((gun, it.id)) {
            return Ok(());
        }
        let ammo_type = it
            .ammo_item
            .clone()
            .ok_or("missing firearm ammunition type")?;
        if self.firearm.loading_loose {
            if self.firearm.magazine != Some((contact.item, contact.native_id)) {
                return Ok(());
            }
            if contact.kind == FirearmActionContactKind::Finished {
                self.firearm.finishing = true;
                return Ok(());
            }
            if contact.kind != FirearmActionContactKind::InsertBullet {
                return Ok(());
            }
            let scripts = self.inventory_ui.scripts(scene)?;
            let p = &mut self.controller.player;
            let inv = &mut p.inventory;
            let root = inv.root;
            let mag = contact.item;
            let remaining = inv.with_world_rng(
                &scripts,
                self.assets.inventory_sandbox(),
                &Self::inventory_clock(clock),
                self.assets.equipped_encumbrance_multiplier(),
                &mut self.rng,
                |w| {
                    let item = w.items.get(mag).ok_or("magazine disappeared")?;
                    if item.id != contact.native_id || item.container != Some(root) {
                        return Err("magazine changed".into());
                    }
                    if item.current_ammo_count < item.max_ammo {
                        if let Some(round) = w.containers[root]
                            .items
                            .iter()
                            .copied()
                            .find(|&i| w.items[i].full_type == ammo_type)
                        {
                            player_firearm::load_magazine_round(w, root, mag, round)?;
                        }
                    }
                    let item = &w.items[mag];
                    let loose = w.containers[root]
                        .items
                        .iter()
                        .filter(|&&i| w.items[i].full_type == ammo_type)
                        .count() as i32;
                    Ok((item.max_ammo - item.current_ammo_count).min(loose).max(0) as u32)
                },
            )?;
            let low = p.perk_level("Reloading") < 5;
            if self.rng.next(if low { 2 } else { 5 }) == 0 {
                p.award_combat_xp(
                    "Reloading",
                    if low { 4.0 } else { 1.0 },
                    self.assets.inventory_sandbox(),
                )?;
            }
            self.controller.set_magazine_remaining(remaining);
            return Ok(());
        }
        if (gun, it.id) != (contact.item, contact.native_id) {
            return Ok(());
        }
        if contact.kind == FirearmActionContactKind::Finished {
            self.firearm.finishing = true;
            return Ok(());
        }
        let jam = self.jam_context()?;
        let scripts = self.inventory_ui.scripts(scene)?;
        let inv = &mut self.controller.player.inventory;
        let root = inv.root;
        let mag = self.firearm.magazine;
        let auto_rack = inv.with_world_rng(
            &scripts,
            self.assets.inventory_sandbox(),
            &Self::inventory_clock(clock),
            self.assets.equipped_encumbrance_multiplier(),
            &mut self.rng,
            |w| match contact.kind {
                FirearmActionContactKind::InsertMagazine => {
                    let (i, id) = mag.ok_or("missing selected magazine")?;
                    if w.items
                        .get(i)
                        .is_none_or(|m| m.id != id || m.container != Some(root))
                    {
                        return Err("selected magazine changed".into());
                    }
                    player_firearm::insert_magazine(w, root, gun, i)?;
                    let state = player_firearm::state(w, gun)?;
                    Ok(!state.round_chambered && w.items[gun].current_ammo_count > 0)
                }
                FirearmActionContactKind::EjectMagazine => {
                    player_firearm::eject_magazine(w, root, gun)?;
                    Ok(false)
                }
                FirearmActionContactKind::Rack => {
                    player_firearm::rack_with_context(w, root, gun, jam)?;
                    Ok(false)
                }
                FirearmActionContactKind::Finished => Ok(false),
                FirearmActionContactKind::InsertBullet | FirearmActionContactKind::RemoveBullet => {
                    Err("magazine contact outside loose round action".into())
                }
            },
        )?;
        if contact.kind == FirearmActionContactKind::InsertMagazine {
            let p = &mut self.controller.player;
            let low = p.perk_level("Reloading") < 5;
            if self.rng.next(if low { 1 } else { 3 }) == 0 {
                p.award_combat_xp(
                    "Reloading",
                    if low { 4.0 } else { 1.0 },
                    self.assets.inventory_sandbox(),
                )?;
            }
            if auto_rack {
                self.firearm.next = Some(ReloadIntent::Rack);
            }
        }
        Ok(())
    }

    pub(super) fn resolve_firearm_contact(
        &mut self,
        scene: &Scene,
        zombies: &mut [Zombie],
        clock: Option<&GameClock>,
        contact: FirearmContact,
    ) -> Result<(), String> {
        let Some((gun, it)) = self.equipped_firearm() else {
            return Ok(());
        };
        if (gun, it.id) != (contact.item, contact.native_id) {
            return Ok(());
        }
        if contact.kind == FirearmContactKind::DryFire {
            return Ok(());
        }
        let mirrored = it.mirror.is_some();
        if mirrored {
            self.tell_hit_point();
        }
        let (gun, it) = self.equipped_firearm().ok_or("firearm disappeared")?;
        let jam = self.jam_context()?;
        let script = &scene
            .state
            .as_ref()
            .ok_or("no firearm scene")?
            .world
            .scripts
            .items[it.script];
        let volume = script_int(script, "soundVolume");
        let radius = script_int(script, "soundRadius");
        let shot = shot_of(script, it)?;
        let recoil = shot.recoil_delay(
            self.controller.player.perk_level("Aiming"),
            self.controller.player.perk_level("Strength"),
            self.controller
                .player
                .inventory
                .equipment()
                .secondary()
                .is_some_and(|i| i != gun),
        );
        let range = shot.effective_range(self.controller.player.perk_level("Aiming"));
        let targets = if zombies.is_empty() {
            Vec::new()
        } else {
            self.ensure_ballistics()?;
            let (_, item) = self.equipped_firearm().ok_or("firearm disappeared")?;
            let pos = self.collision.position();
            let xyz = [pos.x, pos.y, pos.z];
            let muzzle = {
                let mut loader = self.equipment_loader.borrow_mut();
                if loader.is_none() {
                    *loader = Some(
                        crate::character_renderer::equipment_visual::EquipmentAssetLoader::new(
                            &self.equipment_root,
                            false,
                        )?,
                    );
                }
                loader.as_ref().unwrap().live_muzzle(
                    &scene.state.as_ref().unwrap().world.scripts,
                    item,
                    self.controller.pose().ok_or("missing firearm pose")?,
                    self.assets.skinning(),
                    xyz,
                    self.controller.rendered_angle(),
                )?
            };
            self.firearm_ray_target(scene, zombies, Some(muzzle), range, shot)?
        };
        let Some(Value::Double(noise)) = self
            .assets
            .inventory_sandbox()
            .get("FirearmNoiseMultiplier")
        else {
            return Err("missing FirearmNoiseMultiplier".into());
        };
        let scripts = self.inventory_ui.scripts(scene)?;
        let inv = &mut self.controller.player.inventory;
        let root = inv.root;
        // the session's Lua takes the round of its own weapon (ISReloadWeaponAction.onShoot)
        let fired = mirrored
            || inv.with_world_rng(
                &scripts,
                self.assets.inventory_sandbox(),
                &Self::inventory_clock(clock),
                self.assets.equipped_encumbrance_multiplier(),
                &mut self.rng,
                |w| player_firearm::fire_round_with_context(w, root, gun, jam),
            )?;
        if fired {
            let pos = self.collision.position();
            let at = [
                pos.x.floor() as i32,
                pos.y.floor() as i32,
                pos.z.floor() as i32,
            ];
            let outside = scene
                .player_terrain((at[0], at[1], at[2]))
                .is_some_and(|t| t.outside);
            let radius = (radius as f64 * noise * if outside { 1.0 } else { 0.5 }) as i32;
            self.init_combat_world(scene)?;
            if let Some(world) = (self.combat.world.as_ref()).filter(|_| !self.firearm.by_script) {
                self.combat
                    .sounds
                    .add_player_sound(1, at, radius, volume, world.lore.hearing);
            }
            let mut processed = false;
            let mut awarded = false;
            for (id, part, _) in targets {
                let hit = self.resolve_native_firearm_hit(
                    scene,
                    zombies,
                    id,
                    part.map_or(BODYPART_COUNT, |p| p as u8),
                    shot,
                    script,
                    self.firearm.aiming_delay,
                    !awarded,
                )?;
                processed |= hit.is_some();
                // the experience of a shotgun's shot comes once
                awarded |= shot.spread.is_some() && hit == Some(true);
            }
            if mirrored && processed {
                (self.controller.player).tell_combat(CombatEvent::FirearmWear);
            }
            // Ordinary empty animations emit click events, not AttackCollisionCheck.
            // A real shot with no processed contact does not request condition loss.
            let broken = !mirrored
                && self.controller.player.inventory.with_world_rng(
                    &scripts,
                    self.assets.inventory_sandbox(),
                    &Self::inventory_clock(clock),
                    self.assets.equipped_encumbrance_multiplier(),
                    &mut self.rng,
                    |w| {
                        player_firearm::firearm_condition_loss(w, root, gun, processed, false)?;
                        Ok(w.items[gun].broken)
                    },
                )?;
            if broken {
                self.firearm.pending_broken = Some((gun, contact.native_id));
            }
            self.firearm.aiming_delay =
                (self.firearm.aiming_delay + recoil * 0.25 + shot.aiming_time * 0.05)
                    .clamp(0.0, shot.aiming_time);
            // calculateAttackVars
            self.firearm.recoil_delay = if shot.family == DetachableFirearmFamily::RifleAuto {
                0.0
            } else {
                recoil
            };
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::rc::Rc;
    use zomboid_engine::native::bullet_bridge::BulletBridge;
    use zomboid_engine::zombie::core::physics::ragdoll_builder::RagdollPhysics;
    use zomboid_engine::zombie::iso::chunk_physics::update_physics_for_level;
    use zomboid_engine::zombie::iso::vector2::Vector2;
    use zomboid_engine::zombie::zomboid_file_system::ZomboidFileSystem;
    use zomboid_scene::sim::{Player, Zombie};

    #[test]
    fn who_stands_far_from_the_line_of_fire_is_not_a_target() {
        let hit = |target| is_hittable([0.0, 0.0, 0.3], [1.0, 0.0, 0.0], [8.0, 0.0], 10.0, target);
        assert!(hit([5.0, 2.7, 0.0]));
        assert!(!hit([4.0, 2.8, 0.0]));
        // behind the muzzle, past the range
        assert!(!hit([-1.0, 0.0, 0.0]));
        assert!(!hit([11.0, 0.0, 0.0]));
        // off the line, near the reticle
        assert!(is_hittable(
            [0.0; 3],
            [1.0, 0.0, 0.0],
            [5.0, 5.0],
            10.0,
            [5.0, 6.0, 0.0]
        ));
    }

    /// Actual installed item family fixtures. Only tests use these additional kits.
    const FAMILIES: [(&str, &str, &str, bool); 6] = [
        ("Base.Pistol", "Base.9mmClip", "Base.Bullets9mm", false),
        ("Base.Pistol2", "Base.45Clip", "Base.Bullets45", false),
        ("Base.Pistol3", "Base.44Clip", "Base.Bullets44", false),
        (
            "Base.AssaultRifle2",
            "Base.M14Clip",
            "Base.308Bullets",
            true,
        ),
        ("Base.JS14_Rifle", "Base.JS14_Clip", "Base.556Bullets", true),
        ("Base.TrapperCarbine", "Base.45Clip", "Base.Bullets45", true),
    ];

    fn seed_family(
        p: &mut DesktopPlayer,
        scene: &Scene,
        (gun, mag, ammo, both): (&str, &str, &str, bool),
    ) {
        use zomboid_engine::zombie::{
            characters::worn_items::body_locations::BodyLocationGroup,
            lua::inventory_ui::EquipmentAction,
        };
        let scripts = p.inventory_ui.scripts(scene).unwrap();
        let inv = &mut p.controller.player.inventory;
        let root = inv.root;
        let id = inv
            .with_world_rng(
                &scripts,
                p.assets.inventory_sandbox(),
                &DesktopPlayer::inventory_clock(None),
                p.assets.equipped_encumbrance_multiplier(),
                &mut p.rng,
                |w| {
                    let id = w
                        .add_item_type(root, gun)?
                        .ok_or("missing firearm fixture")?;
                    for name in [mag, ammo, ammo, ammo] {
                        w.add_item_type(root, name)?.ok_or("missing ammo fixture")?;
                    }
                    Ok(id)
                },
            )
            .unwrap();
        p.complete_equipment(
            scene,
            None,
            &BodyLocationGroup::new("Human").unwrap(),
            id,
            if both {
                EquipmentAction::Both
            } else {
                EquipmentAction::Primary
            },
        )
        .unwrap();
        assert_eq!(p.equipped_firearm().unwrap().1.full_type, gun);
    }

    #[test]
    #[ignore = "requires installed Project Zomboid 42.21 (PZ_ROOT)"]
    fn real_desktop_pistol_hits_live_zombie() {
        exercise_live_hit(FAMILIES[0], None, false);
    }

    /// A shot that kills, with the game's own physics library: the zombie falls as a ragdoll and ends as a corpse.
    #[test]
    #[ignore = "requires installed Project Zomboid (PZ_ROOT) and its natives"]
    fn real_desktop_shot_zombie_falls_as_a_ragdoll() {
        exercise_live_hit(FAMILIES[0], Some(0.01), false);
    }

    /// The library with the floors around the player, as the vehicles' host makes it
    fn physics(
        root: &std::path::Path,
        scene: &Scene,
        p: &DesktopPlayer,
    ) -> std::io::Result<(Rc<RefCell<BulletBridge>>, Rc<RagdollPhysics>)> {
        let fs = ZomboidFileSystem::init_again(root).map_err(std::io::Error::other)?;
        let (scripts, reactions) = RagdollPhysics::read_scripts(&fs)?;
        let mut b = BulletBridge::start(root)?;
        scripts.to_bullet(&mut b, false)?;
        b.init_world([32, 45, 33, 46], [32 * 256, 45 * 256])?;
        b.activate_chunk_map(0, 1035 - 6, 1458 - 6, 13)?;
        let st = scene.state.as_ref().unwrap();
        for c in &st.chunks {
            let (min, max) = (c.get_min_level(), c.get_max_level());
            b.set_chunk_min_max_level(c.wx, c.wy, min, max)?;
            for level in min..=max {
                let (sprites, alias) = (&st.world.sprites, &st.world.alias);
                let none = Default::default();
                let shapes = update_physics_for_level(c, level, sprites, alias, &none, None);
                b.level_changed(c.wx, c.wy, level, &shapes.0)?;
            }
        }
        let bridge = Rc::new(RefCell::new(b));
        let clips = &p.assets.clips;
        let made = RagdollPhysics::initialize(bridge.clone(), &scripts, reactions, clips)?;
        Ok((bridge, Rc::new(made)))
    }

    #[test]
    #[ignore = "requires installed Project Zomboid 42.21 (PZ_ROOT)"]
    fn real_desktop_additional_firearms_hit_live_zombie() {
        for (i, family) in FAMILIES.into_iter().enumerate().skip(1) {
            eprintln!("live firearm hit {}", family.0);
            // every other one by a script's DoAttack instead of the button
            exercise_live_hit(family, None, i % 2 == 1);
        }
    }

    /// The session's guns, of every family: each shot is asked of its Lua, which here answers at once.
    #[test]
    #[ignore = "requires the installed game (PZ_ROOT)"]
    fn the_session_s_guns_hit_live_zombie() {
        for (name, both) in [
            ("Base.Pistol", false),
            ("Base.Revolver", false),
            ("Base.Shotgun", true),
            ("Base.AssaultRifle", true),
            ("Base.MSR7T_Rifle", true),
        ] {
            eprintln!("the session's {name}");
            exercise_live_hit((name, "", "", both), None, false);
        }
    }

    /// `health`: what the zombie has left, with the physics library around it. A family without a magazine is the
    /// session's gun.
    fn exercise_live_hit(family: (&str, &str, &str, bool), health: Option<f32>, by_script: bool) {
        use zomboid_engine::zombie::characters::player_ballistics::{native_to_iso, BodyPart};
        let _ = env_logger::builder()
            .is_test(true)
            .filter_level(log::LevelFilter::Info)
            .try_init();
        let root = std::path::PathBuf::from(std::env::var_os("PZ_ROOT").expect("PZ_ROOT"));
        let scene =
            zomboid_scene::scene::load_streaming(&root, None, 8282.5, 11670.5, 2, false).unwrap();
        let mut p = DesktopPlayer::new(
            &root,
            &scene,
            Player {
                x: 8282.5,
                y: 11670.5,
                z: 0,
            },
            None,
        )
        .unwrap();
        let session = family.1.is_empty();
        if session {
            let gun = super::super::desktop_mirror::tests::held(&scene, 9, family.0);
            p.controller.player.hands = [Some(gun.clone()), family.3.then_some(gun)];
            p.follow_hands(&scene, None).unwrap();
        } else if family.0 == "Base.Pistol" {
            p.seed_firearm_demo(&scene, None).unwrap();
        } else {
            seed_family(&mut p, &scene, family);
        }
        let mut no_targets: [Zombie; 0] = [];
        p.firearm_key(false);
        for _ in 0..1200 {
            p.tick_with_combat(
                &scene,
                [false; 4],
                false,
                false,
                false,
                None,
                false,
                false,
                None,
                &mut no_targets,
                |_, _| {},
            )
            .unwrap();
            if p.equipped_firearm()
                .unwrap()
                .1
                .firearm
                .as_ref()
                .unwrap()
                .round_chambered
                && !p.controller.firearm_action_active()
            {
                break;
            }
        }
        assert!(
            p.equipped_firearm()
                .unwrap()
                .1
                .firearm
                .as_ref()
                .unwrap()
                .round_chambered
        );
        let mut zombies = [Zombie::new(8280.5, 11670.5, 0, 0.0)];
        assert!(scene.ordinary_firearm_path((8282, 11670, 0), (8280, 11670, 0)));
        p.init_live_zombies(&scene, &mut zombies, None, None)
            .unwrap();
        p.combat.climate = None;
        p.ensure_ballistics().unwrap();
        let library = health.map(|health| {
            p.combat.actors[0].as_mut().unwrap().character.health = health;
            let (bridge, ragdolls) = physics(&root, &scene, &p).unwrap();
            p.set_ragdolls(Some(ragdolls.clone()), &[]);
            (bridge, ragdolls)
        });
        let step = || {
            if let Some((bridge, ragdolls)) = &library {
                bridge.borrow_mut().step().unwrap();
                ragdolls
                    .bullet_frame_no
                    .set(ragdolls.bullet_frame_no.get() + 1);
            }
        };
        let initial = p.combat.actors[0].as_ref().unwrap().character.health;
        for tick in 0..160 {
            step();
            let actor = p.combat.actors[0].as_ref().unwrap();
            let (Some(pose), Some(angle)) = (actor.live_visual_pose(), actor.live_visual_angle())
            else {
                p.tick_with_combat(
                    &scene,
                    [false; 4],
                    false,
                    false,
                    false,
                    None,
                    false,
                    false,
                    None,
                    &mut zombies,
                    |_, _| {},
                )
                .unwrap();
                continue;
            };
            let g = p
                .firearm
                .geometry
                .as_ref()
                .unwrap()
                .target(
                    pose,
                    [zombies[0].x, zombies[0].y, 0.0],
                    angle - std::f32::consts::FRAC_PI_2,
                )
                .unwrap();
            let center = native_to_iso(g.parts()[BodyPart::Spine.ordinal()].center());
            // Project the actual animated collider to the camera ground plane.
            let ray = BallisticRay::from_camera_reticle_iso(0.0, 0.0);
            let d = native_to_iso(std::array::from_fn(|i| ray.end[i] - ray.start[i]));
            let reticle = [
                center[0] - d[0] * center[2] / d[2],
                center[1] - d[1] * center[2] / d[2],
                0.0,
            ];
            p.set_firearm_reticle(Some(reticle));
            let mut aim = Vector2::new(center[0] - p.position().x, center[1] - p.position().y);
            aim.normalize();
            let press = [60, 100, 140].contains(&tick);
            p.script_attack = by_script && press
                || session
                    && (p.controller.player.combat_news.last())
                        .is_some_and(|n| matches!(n.event, CombatEvent::Attack(_)));
            if p.script_attack {
                // the script makes the noise
                let hearing = p.combat.world.as_ref().unwrap().lore.hearing;
                let at = [8282, 11670, 0];
                p.combat.sounds.add_player_sound(1, at, 50, 50, hearing);
            }
            p.tick_with_combat(
                &scene,
                [false; 4],
                false,
                false,
                false,
                Some(aim),
                false,
                !by_script && press,
                None,
                &mut zombies,
                |_, _| {},
            )
            .unwrap();
            let actor = p.combat.actors[0].as_ref().unwrap();
            if actor.character.health < initial {
                assert!(zombies[0].combat_health.unwrap() < initial);
                if session {
                    let news = &p.controller.player.combat_news;
                    let told: Vec<_> = news.iter().rev().take(3).map(|n| n.event).collect();
                    use CombatEvent::*;
                    assert_eq!(told, [FirearmWear, HitPoint, Swing]);
                }
                let reaction = actor.sp.hit_reaction.clone();
                assert!(!reaction.is_empty(), "missing original shot reaction");
                let (mut fell, mut dead) = (0, false);
                for _ in 0..if library.is_some() { 1200 } else { 45 } {
                    step();
                    if let Some(a) = p.combat.actors[0].as_ref() {
                        fell += u32::from(a.is_ragdoll() && a.sp.ragdoll_fall);
                        dead |= a.sp.died_body;
                    }
                    if dead {
                        break;
                    }
                    p.tick_with_combat(
                        &scene,
                        [false; 4],
                        false,
                        false,
                        false,
                        Some(aim),
                        false,
                        false,
                        None,
                        &mut zombies,
                        |_, _| {},
                    )
                    .unwrap();
                }
                assert!(
                    !p.combat.suspended.contains(&0),
                    "shot reaction suspended actor: {reaction}"
                );
                if library.is_some() {
                    let first = p.firearm.library.borrow();
                    assert!(first.is_some(), "the library did not answer the shot");
                    eprintln!("{fell} ticks as a ragdoll");
                    assert!(fell > 10 && dead, "ragdoll for {fell} ticks, corpse {dead}");
                }
                return;
            }
        }
        panic!(
            "pistol never damaged the live target; health={}, chamber={:?}, suspended={:?}",
            p.combat.actors[0].as_ref().unwrap().character.health,
            p.equipped_firearm().unwrap().1.firearm,
            p.combat.suspended
        );
    }

    #[test]
    #[ignore = "requires installed Project Zomboid 42.21 (PZ_ROOT)"]
    fn real_desktop_pistol_reload_rack_fire_dry() {
        exercise_reload(FAMILIES[0]);
    }

    #[test]
    #[ignore = "requires installed Project Zomboid 42.21 (PZ_ROOT)"]
    fn real_desktop_additional_firearms_reload_rack_fire_dry() {
        for family in FAMILIES.into_iter().skip(1) {
            eprintln!("live firearm reload {}", family.0);
            exercise_reload(family);
        }
    }

    fn exercise_reload(family: (&str, &str, &str, bool)) {
        let root = std::path::PathBuf::from(std::env::var_os("PZ_ROOT").expect("PZ_ROOT"));
        let scene =
            zomboid_scene::scene::load_streaming(&root, None, 8282.5, 11670.5, 2, false).unwrap();
        let mut p = DesktopPlayer::new(
            &root,
            &scene,
            Player {
                x: 8282.5,
                y: 11670.5,
                z: 0,
            },
            None,
        )
        .unwrap();
        if family.0 == "Base.Pistol" {
            p.seed_firearm_demo(&scene, None).unwrap();
        } else {
            seed_family(&mut p, &scene, family);
        }
        let mut zombies: [Zombie; 0] = [];
        let mut tick = |p: &mut DesktopPlayer, aim: bool, attack: bool| {
            p.tick_with_combat(
                &scene,
                [false; 4],
                false,
                false,
                false,
                aim.then(|| Vector2::new(-1.0, 0.0)),
                false,
                attack,
                None,
                &mut zombies,
                |_, _| {},
            )
            .unwrap()
        };
        for _ in 0..5 {
            tick(&mut p, false, false);
        }
        assert!(p.firearm_key(false));
        for _ in 0..1200 {
            tick(&mut p, false, false);
            if p.equipped_firearm()
                .unwrap()
                .1
                .firearm
                .as_ref()
                .unwrap()
                .round_chambered
                && !p.controller.firearm_action_active()
            {
                break;
            }
        }
        let (_, it) = p.equipped_firearm().unwrap();
        assert_eq!(it.current_ammo_count, 2);
        assert!(it.firearm.as_ref().unwrap().contains_clip);
        assert!(it.firearm.as_ref().unwrap().round_chambered);
        assert_eq!(
            p.controller.player.inventory.containers()[p.controller.player.inventory.root]
                .items
                .len(),
            1
        );
        for _ in 0..30 {
            tick(&mut p, true, false);
        }
        for remaining in [1, 0, 0, 0] {
            tick(&mut p, true, true);
            for _ in 0..100 {
                tick(&mut p, true, false);
            }
            let (_, it) = p.equipped_firearm().unwrap();
            assert_eq!(it.current_ammo_count, remaining);
        }
        assert!(
            !p.equipped_firearm()
                .unwrap()
                .1
                .firearm
                .as_ref()
                .unwrap()
                .round_chambered
        );
        assert!(!p.controller.firearm_active());
        // A fixture at the exit of a condition-zero attack: the broken
        // firearm remains in the inventory and both hand references clear.
        let (gun, it) = p.equipped_firearm().unwrap();
        let native_id = it.id;
        let scripts = p.inventory_ui.scripts(&scene).unwrap();
        let inv = &mut p.controller.player.inventory;
        let root_id = inv.root;
        inv.with_world_rng(
            &scripts,
            p.assets.inventory_sandbox(),
            &DesktopPlayer::inventory_clock(None),
            p.assets.equipped_encumbrance_multiplier(),
            &mut p.rng,
            |w| {
                w.items[gun].set_condition_no_sound(0);
                Ok(())
            },
        )
        .unwrap();
        p.firearm.pending_broken = Some((gun, native_id));
        tick(&mut p, false, false);
        assert_ne!(
            p.controller.player.inventory.equipment().primary(),
            Some(gun)
        );
        assert_ne!(
            p.controller.player.inventory.equipment().secondary(),
            Some(gun)
        );
        let retained = &p.controller.player.inventory.items()[gun];
        assert_eq!(retained.container, Some(root_id));
        assert_eq!(retained.id, native_id);
        assert!(retained.broken);
    }
}
