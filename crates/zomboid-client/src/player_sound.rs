//! The sounds of the simulated player: what IsoPlayer.updateInternal2 reads of it for `PlayerSounds`, and the notes
//! its animation events left (`SoundCue`).
use zomboid_engine::zombie::audio::player_sounds::{Baggage, FenceObject, PlayerSoundState};
use zomboid_engine::zombie::audio::zombie_sounds::{Listener, ZombieFrame, ZombieSoundState};
use zomboid_engine::zombie::characters::body_damage::zombie_attack::ZombieAttackOutcome;
use zomboid_engine::zombie::characters::player_controller::{PlayerFootstep, PlayerFrameTime};
use zomboid_engine::zombie::characters::player_sound_cues::SoundCue;
use zomboid_engine::zombie::characters::player_window::WindowMutation;
use zomboid_engine::zombie::characters::stats::CharacterStat;
use zomboid_engine::zombie::inventory::runtime::item::ItemId;
use zomboid_engine::zombie::iso::iso_grid_square::GetSquare as _;
use zomboid_engine::zombie::scripting::objects::moodle_type::ALL_MOODLE_TYPES;
use zomboid_engine::zombie::scripting::objects::resource_location::ResourceLocation;
use zomboid_scene::scene::{DoorTarget, Scene, WindowTarget};

use crate::desktop_player::DesktopPlayer;

/// The object of a fence sound: ClimbOverFenceState.getFence / ClimbOverWallState.getFence.
fn fence_of(
    scene: &Scene,
    start: (i32, i32, i32),
    end: (i32, i32, i32),
    wall: bool,
) -> Option<FenceObject> {
    let st = scene.state.as_ref()?;
    // the edge belongs to the southern or eastern square
    let (at, north) = if start.1 != end.1 {
        ((start.0, start.1.max(end.1), start.2), true)
    } else {
        ((start.0.max(end.0), start.1, start.2), false)
    };
    let sq = st.get_grid_square(at.0, at.1, at.2)?;
    FenceObject::find(sq, north, wall, &st.world.sprites, &st.world.alias)
}

/// The sounds of a toggled, locked or blocked door (`DoorTarget::sounds`), on the player's emitter.
pub fn door(scene: &Scene, target: DoorTarget, result: &Result<bool, String>) {
    if result.is_err() {
        return;
    }
    let Some(prefix) = scene.sound_prefix(target.square, target.object_index) else {
        return;
    };
    for suffix in target.sounds() {
        crate::sound::play_player(&format!("{prefix}{suffix}"));
        // IsoDoor.ToggleDoorActual
        match suffix {
            "Open" => super::ambience::music_event("DoorOpen"),
            "Close" => super::ambience::music_event("DoorClose"),
            _ => {}
        }
    }
}

/// The sound a finished window action makes that no animation event asks for: the smashed glass
/// (IsoWindow.smashWindow) and the curtain (IsoCurtain.ToggleDoor).
pub fn window(scene: &Scene, target: WindowTarget, mutation: WindowMutation) {
    match mutation {
        WindowMutation::Smash { .. } => {
            crate::sound::play_square("SmashWindow", target.square);
            super::ambience::window_alarm(scene, target);
        }
        WindowMutation::Toggle { open } => {
            if open {
                super::ambience::window_alarm(scene, target);
            }
            super::ambience::music_event(if open { "WindowOpen" } else { "WindowClose" });
        }
        WindowMutation::ToggleCurtain => {
            let Some(c) = target.curtain else { return };
            if let Some(prefix) = scene.sound_prefix(c.square, c.object_index) {
                let suffix = if c.open { "Close" } else { "Open" };
                crate::sound::play_player(&format!("{prefix}{suffix}"));
            }
        }
        _ => {}
    }
}

impl DesktopPlayer {
    /// CombatManager.playHitSound of a melee contact; `weapon` None: the bare hands
    pub(crate) fn melee_hit_sound(&self, scene: &Scene, weapon: Option<usize>, floor: bool) {
        let Some(st) = scene.state.as_ref() else {
            return;
        };
        let items = &st.world.scripts.items;
        let script = match weapon {
            Some(i) => self
                .controller
                .player
                .inventory
                .items()
                .get(i)
                .and_then(|i| items.get(i.script)),
            None => items
                .iter()
                .find(|i| i.module == "Base" && i.name == "BareHands"),
        };
        if let Some(script) = script {
            crate::sound::with_player(|s, a| {
                s.melee_hit_sound(a, script, floor, true);
            });
        }
    }

    /// BodyDamage.AddRandomDamageFromZombie's sounds. PLACEHOLDER: "ZombieRipClothing" (addHole) is not heard, the
    /// port's attack does not say whether the hole is a garment's.
    pub(crate) fn wound_sounds(&mut self, id: usize, out: &ZombieAttackOutcome, dead: bool) {
        use zomboid_engine::zombie::audio::zombie_sounds::ZombieState as Voice;
        use zomboid_engine::zombie::characters::body_damage::zombie_attack::ZombieWoundKind as K;
        let (state, voice) = match out.kind {
            K::Scratch => (Voice::AttackScratch, "PainFromScratch"),
            K::Laceration => (Voice::AttackLacerate, "PainFromLacerate"),
            K::Bite => (Voice::AttackBite, "PainFromBite"),
            K::Miss | K::Thump | K::Blocked => return,
        };
        let Some(actor) = self.combat.actors.get_mut(id).and_then(Option::as_mut) else {
            return;
        };
        actor.sp.notes.state = state;
        if crate::sound::host().is_none() {
            return;
        }
        if !dead {
            let neck = zomboid_engine::zombie::characters::body_damage::body_part_type::NECK;
            let file = match out.kind {
                K::Bite => {
                    let name = actor.voice_name(&mut self.rng, "Bite");
                    if out.part == Some(neck) {
                        "NeckBite".to_string()
                    } else {
                        name
                    }
                }
                _ => "ZombieScratch".to_string(),
            };
            crate::sound::play_player(&file);
        }
        let p = &self.controller.player.base.descriptor;
        let prefix = p.as_ref().map_or("", |d| d.voice_prefix.as_str());
        crate::sound::with_player(|s, a| s.player_voice_sound(a, prefix, voice));
    }

    /// The zombies' emitters, voices, footsteps and thumps of this tick. PLACEHOLDER: `on_fire` (no zombie burns).
    fn update_zombie_sounds(&mut self, scene: &Scene, s: &PlayerSoundState) {
        let Self { combat, rng, .. } = self;
        let mut frames = Vec::new();
        for (id, actor) in combat.actors.iter_mut().enumerate() {
            let suspended = combat.suspended.contains(&id);
            let Some(actor) = actor.as_mut().filter(|a| {
                !suspended && !a.sp.died_body && !a.sp.population_virtualization_pending
            }) else {
                continue;
            };
            let (x, y, z) = {
                let m = &actor.character.moving;
                (m.x, m.y, m.z)
            };
            let near = (x - s.x).hypot(y - s.y) < 70.0;
            let square = scene.current_square(x, y, z);
            let shoe = actor
                .sp
                .live_outfit
                .as_ref()
                .and_then(|o| o.garments.iter().find(|g| g.location == "shoes"))
                .map(|g| {
                    let t = &g.visual.full_type;
                    t.rsplit('.').next().unwrap_or(t).to_string()
                });
            let shoe = zomboid_engine::zombie::audio::footstep::shoe_type(shoe.as_deref());
            let step = square
                .filter(|_| near)
                .map(|q| crate::sound::FootstepParams::at(scene, q.0, q.1, q.2, s.z, shoe));
            let head = if actor.is_prone() {
                actor
                    .live_bone_world("Bip01_Head", 0.0)
                    .map(|h| (h[0], h[1]))
            } else {
                None
            };
            let distance = actor.sp.target.then(|| {
                // IsoMovingObject.DistToProper
                (x - s.x).hypot(y - s.y)
            });
            let state = ZombieSoundState {
                x,
                y,
                z,
                has_square: square.is_some(),
                target_distance: distance,
                inside: square
                    .and_then(|q| scene.player_terrain(q))
                    .is_some_and(|t| t.in_room),
                dead: actor.is_dead() || actor.sp.dragged.is_some(),
                fake_dead: actor.sp.landing.fake_dead,
                prone_head: head,
                footstep_material: step.map_or(0, |p| p.material.label()),
                footstep_material2: step.map_or(0, |p| p.material2.label()),
                shoe_type: shoe.label(),
                ..ZombieSoundState::default()
            };
            frames.push((id, state, std::mem::take(&mut actor.sp.notes)));
        }
        let mut list: Vec<ZombieFrame> = frames
            .iter_mut()
            .map(|(id, state, notes)| ZombieFrame {
                id: *id,
                state: state.clone(),
                notes,
            })
            .collect();
        let listener = Listener {
            x: s.x,
            y: s.y,
            z: s.z,
            deaf: s.deaf,
        };
        let actors = &mut combat.actors;
        crate::sound::with_zombies(|z, a| {
            z.update(a, crate::sound::now_ms(), listener, &mut list, |id| {
                actors
                    .get_mut(id)
                    .and_then(Option::as_mut)
                    .map(|z| z.voice_name(rng, "Voice"))
                    .unwrap_or_default()
            });
        });
        drop(list);
        for (id, _, notes) in frames {
            if let Some(actor) = actors.get_mut(id).and_then(Option::as_mut) {
                actor.sp.notes = notes;
            }
        }
    }

    /// PLACEHOLDER: `on_stash_tile` (no hidden stash on the scene's squares), a player-made room's size,
    /// `isWeaponReady` (only the aim is read), `attack_held` (automatic weapons cannot be fired yet) and a dragged
    /// corpse are not in the port.
    fn sound_state(
        &self,
        scene: &Scene,
        time: PlayerFrameTime,
        steps: &[PlayerFootstep],
    ) -> PlayerSoundState {
        let p = &self.controller.player;
        let m = &p.base.moving;
        let equipment = p.inventory.equipment();
        let scripts = scene.state.as_ref().map(|s| &s.world.scripts);
        let script = |id: ItemId| {
            let it = p.inventory.items().get(id)?;
            scripts?.items.get(it.script)
        };
        let worn = |location: &str| {
            ResourceLocation::of(location)
                .ok()
                .and_then(|l| equipment.worn_item(&l))
        };
        let sound = |id: Option<ItemId>, field: &str| {
            id.and_then(script)
                .and_then(|i| zomboid_engine::zombie::audio::player_sounds::item_sound(i, field))
                .map(str::to_string)
        };
        // ParameterShoeType.getShoeType reads the script item of the worn shoes
        let shoe = zomboid_engine::zombie::audio::footstep::shoe_type(
            worn("Shoes")
                .and_then(|i| p.inventory.items().get(i))
                .map(|i| i.type_name.as_str()),
        );
        let (x, y, z) = steps.last().map_or(
            (m.x.floor() as i32, m.y.floor() as i32, m.z.floor() as i32),
            |s| s.position,
        );
        let params = crate::sound::FootstepParams::at(scene, x, y, z, m.z, shoe);
        let square = p.current_square.unwrap_or((x, y, z));
        let terrain = scene.player_terrain(square);
        let baggage = [worn("Back"), equipment.secondary(), equipment.primary()]
            .into_iter()
            .flatten()
            .find(|&i| {
                p.inventory
                    .items()
                    .get(i)
                    .is_some_and(|i| i.container.is_some())
            })
            .map_or(Baggage::None, |i| {
                Baggage::Container(script(i).and_then(|s| {
                    s.sound_parameters
                        .iter()
                        .find(|(k, _)| k == "EquippedBaggageContainer")
                        .map(|(_, v)| v.clone())
                }))
            });
        // IsoPlayer.updateDraggingCorpseSounds
        let g = self.controller.grapple();
        let drags = g.is_dragging_corpse() && !g.picking_up_body && !g.putting_down_body;
        PlayerSoundState {
            corpse_drag: drags && p.player_moving && p.been_moving_for > 20.0,
            corpse_turn: drags && self.controller.is_turning(),
            x: m.x,
            y: m.y,
            z: m.z,
            is_player_moving: p.player_moving,
            voice_type: p.voice_type,
            voice_pitch: p.voice_pitch,
            deaf: p.has_trait("Deaf"),
            dead: p.is_dead(),
            room_size: scene.room_area(square),
            footstep_material: params.material.label(),
            footstep_material2: params.material2.label(),
            in_foliage: terrain.is_some_and(|t| t.in_trees),
            health: p.base.health,
            shoe_type: params.shoe.label(),
            panic: p.stats.get(CharacterStat::Panic),
            asleep: p.asleep,
            true_multiplier: 1.0,
            thirty_fps_multiplier: time.thirty_fps_multiplier,
            voice_prefix: p
                .base
                .descriptor
                .as_ref()
                .map(|d| d.voice_prefix.clone())
                .unwrap_or_default(),
            moodles: Some(
                ALL_MOODLE_TYPES
                    .iter()
                    .map(|&t| p.moodles.get_moodle_level(t))
                    .collect(),
            ),
            weapon_to_bear: p.aiming,
            bring_to_bear_sound: sound(equipment.primary(), "bringToBearSound"),
            aim_release_sound: sound(equipment.primary(), "aimReleaseSound"),
            baggage,
            ..PlayerSoundState::default()
        }
    }

    /// The sounds of this tick: the animation events' (footsteps too), then IsoPlayer.updateInternal2's.
    pub(crate) fn update_sounds(
        &mut self,
        scene: &Scene,
        time: PlayerFrameTime,
        steps: &[PlayerFootstep],
    ) {
        let cues = self.controller.take_sound_cues();
        if crate::sound::host().is_none() {
            return;
        }
        let state = self.sound_state(scene, time, steps);
        let p = &self.controller.player;
        let weapon = p
            .inventory
            .equipment()
            .primary()
            .and_then(|i| p.inventory.items().get(i))
            .filter(|i| i.weapon_script_info || i.firearm.is_some());
        let script = weapon.and_then(|i| scene.state.as_ref()?.world.scripts.items.get(i.script));
        let bare_hands = scene.state.as_ref().and_then(|s| {
            s.world
                .scripts
                .items
                .iter()
                .find(|i| i.module == "Base" && i.name == "BareHands")
        });
        for cue in &cues {
            if let SoundCue::Music(event) = cue {
                super::ambience::music_event(event);
            }
        }
        crate::sound::with_player(|sounds, a| {
            for cue in &cues {
                let fence = match cue {
                    SoundCue::FenceLow { start, end, .. } | SoundCue::Trip { start, end, .. } => {
                        fence_of(scene, *start, *end, false)
                    }
                    SoundCue::FenceHigh { start, end, .. } => fence_of(scene, *start, *end, true),
                    _ => None,
                };
                // CombatManager.getWeapon: the bare hands without a HandWeapon
                let weapon = match cue {
                    SoundCue::SmashSwing => script,
                    _ => script.or(bare_hands),
                };
                if let SoundCue::Square { file, at } = cue {
                    a.play_world_sound(file, *at);
                    continue;
                }
                sounds.play_cue(a, cue, &state, weapon, false, fence.as_ref());
            }
        });
        for step in steps {
            crate::sound::player_footstep(&step.kind);
        }
        let has_square = scene.current_square(state.x, state.y, state.z).is_some();
        crate::sound::player_update(&state, has_square);
        self.update_zombie_sounds(scene, &state);
        self.update_ambience(scene, &state, time.thirty_fps_multiplier);
        crate::sound::world_frame();
    }
}
