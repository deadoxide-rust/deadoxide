//! Live interactive bridge between the native desktop client (`DesktopPlayer`, `GameClock`,
//! save files) and the 1:1 `zomboid-ui` HUD (`ClockAssets`, `Moodles/64`, `Sidebar/48`, BMFont)
//! + `zomboid-audio` (`BankIndex`, 3,490 FMOD events + 2D `SpatialMix`).
use crate::desktop_player::DesktopPlayer;
use std::path::Path;
use zomboid_audio::{AudioEngine, ResolvedSound};
use zomboid_engine::zombie::{
    characters::stats::CharacterStat, scripting::objects::moodle_type::ALL_MOODLE_TYPES,
};
use zomboid_game::{GameSession, GameSnapshot, ItemSnapshot, MoodleSnapshot, SoundEventSnapshot};
use zomboid_scene::sim::GameClock;
use zomboid_ui::input::{handle_click_with_action, UiHitAction};
use zomboid_ui::{CraftRecipeSummary, MinimapBuilding, MinimapData, UiRenderer, UiState};

#[derive(Clone, Copy, Debug, Default)]
pub struct HudOptions {
    pub enabled: bool,
    pub show_inventory: bool,
    pub show_health: bool,
    pub show_main_menu: bool,
    pub show_options: bool,
    pub show_title_screen: bool,
    pub show_load_screen: bool,
    pub show_newgame_screen: bool,
    pub show_sandbox_screen: bool,
    pub show_char_creation: bool,
    pub show_worldmap: bool,
    pub show_crafting: bool,
    pub show_minimap: bool,
    pub char_tab: usize,
    pub audio_trace: bool,
}

/// Persistent 1:1 HUD renderer + FMOD spatial audio dispatcher for the interactive desktop
/// window loop and offscreen renders. Loads all 46 PNG UI assets, `zomboidMedium.fnt`, and
/// 3,490 FMOD event paths once on startup.
pub struct LiveHud {
    ui: UiRenderer,
    pub state: UiState,
    pub audio: AudioEngine,
    base_session: GameSession,
    pub enabled: bool,
    pub speed: u8,
    pub paused: bool,
    pub audio_trace: bool,
    last_step_pos: Option<(f32, f32)>,
}

impl LiveHud {
    pub fn new(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        format: wgpu::TextureFormat,
        root: &Path,
        save_dir: Option<&Path>,
        opts: HudOptions,
    ) -> Self {
        let base_session = save_dir
            .and_then(|d| GameSession::from_save(d, root).ok())
            .unwrap_or_else(|| GameSession::new(0.0, 0.0, 0));

        let mut audio = AudioEngine::default();
        if let Ok(n) = audio.load_banks(root) {
            println!("audio: indexed {n} FMOD events");
        }

        let mut ui = UiRenderer::new(device, format);
        if let Ok(n) = ui.load_game_assets(device, queue, root) {
            println!("ui: loaded {n} original PZ UI/BMFont assets");
        }

        let state = UiState {
            show_inventory: opts.show_inventory,
            show_health: opts.show_health,
            show_main_menu: opts.show_main_menu,
            show_options: opts.show_options,
            show_title_screen: opts.show_title_screen,
            show_load_screen: opts.show_load_screen,
            show_newgame_screen: opts.show_newgame_screen,
            show_sandbox_screen: opts.show_sandbox_screen,
            show_char_creation: opts.show_char_creation,
            show_worldmap: opts.show_worldmap,
            show_crafting: opts.show_crafting,
            show_minimap: opts.show_minimap,
            selected_playstyle: 0,
            sandbox_category: 0,
            selected_occupation: 0,
            char_tab: opts.char_tab,
            options_tab: 1,
            toast_message: None,
            minimap: MinimapData::default(),
            craft_recipes: Vec::new(),
            char_info: zomboid_ui::CharacterInfoData::default(),
            save_slots: Vec::new(),
        };

        Self {
            ui,
            state,
            audio,
            base_session,
            enabled: opts.enabled,
            speed: 1,
            paused: false,
            audio_trace: opts.audio_trace,
            last_step_pos: None,
        }
    }

    /// Dispatch a gameplay/UI sound event through the indexed FMOD banks and 2D spatial mixer.
    pub fn dispatch_sound(
        &mut self,
        listener: (f32, f32, i32),
        event: &str,
        pos: (f32, f32, i32),
        volume: f32,
    ) -> Option<ResolvedSound> {
        let ev = SoundEventSnapshot {
            event: event.to_string(),
            x: pos.0,
            y: pos.1,
            z: pos.2,
            volume,
        };
        let resolved = self
            .audio
            .process_spatial(listener, &[ev])
            .into_iter()
            .next();
        if self.audio_trace {
            if let Some(r) = &resolved {
                println!(
                    "audio-trace: event={} bank_hit={} len_ms={:?} L={:.2} R={:.2} dist={:.1} played={}",
                    r.event, r.bank_hit, r.length_ms, r.mix.gain_left, r.mix.gain_right, r.mix.distance, self.audio.played_count
                );
            }
        }
        resolved
    }

    /// Simulation time scale driven by the HUD digital watch speed strip & pause menu.
    pub fn sim_time_scale(&self) -> f32 {
        if !self.enabled {
            return 1.0;
        }
        if self.paused || self.state.show_main_menu || self.speed == 0 {
            0.0
        } else {
            f32::from(self.speed)
        }
    }

    /// Dispatch FMOD door open/close sound (`event:/Object/Door/Unlock`).
    pub fn on_door_toggle(&mut self, pos: (f32, f32, i32)) -> Option<ResolvedSound> {
        self.dispatch_sound(pos, "Object/Door/Unlock", pos, 0.85)
    }

    /// Dispatch FMOD door lock/unlock sound (`event:/Object/Door/Lock` or `Unlock`).
    #[allow(dead_code)]
    pub fn on_door_lock(&mut self, pos: (f32, f32, i32), locked: bool) -> Option<ResolvedSound> {
        let ev = if locked {
            "Object/Door/Lock"
        } else {
            "Object/Door/Unlock"
        };
        self.dispatch_sound(pos, ev, pos, 0.8)
    }

    /// Dispatch FMOD melee weapon swing sound (`event:/Weapon/Melee/BluntShort/Hammer/Swing`).
    pub fn on_melee_swing(&mut self, pos: (f32, f32, i32)) -> Option<ResolvedSound> {
        self.dispatch_sound(pos, "Weapon/Melee/BluntShort/Hammer/Swing", pos, 0.9)
    }

    /// Dispatch FMOD item transfer/pickup sound (`event:/Character/Foley/Containers/Bag/StoreItem`).
    pub fn on_item_transfer(&mut self, pos: (f32, f32, i32)) -> Option<ResolvedSound> {
        self.dispatch_sound(pos, "Character/Foley/Containers/Bag/StoreItem", pos, 0.75)
    }

    /// Dispatch spatial FMOD zombie vocal groan (`event:/Zombie/Voice/FemaleA`).
    pub fn on_zombie_groan(
        &mut self,
        listener: (f32, f32, i32),
        zombie_pos: (f32, f32, i32),
    ) -> Option<ResolvedSound> {
        self.dispatch_sound(listener, "Zombie/Voice/FemaleA", zombie_pos, 0.85)
    }

    /// Dispatch spatial FMOD vehicle door/trunk open sound (`event:/Vehicle/Van/Door/Open`).
    pub fn on_vehicle_door(
        &mut self,
        listener: (f32, f32, i32),
        veh_pos: (f32, f32, i32),
    ) -> Option<ResolvedSound> {
        self.dispatch_sound(listener, "Vehicle/Van/Door/Open", veh_pos, 0.9)
    }

    /// Dispatch FMOD B42 crafting sound (`event:/Character/Survival/Crafting/Tailoring/RipCloth`).
    pub fn on_craft_complete(&mut self, pos: (f32, f32, i32)) -> Option<ResolvedSound> {
        self.dispatch_sound(
            pos,
            "Character/Survival/Crafting/Tailoring/RipCloth",
            pos,
            0.85,
        )
    }

    /// Dispatch FMOD WorldMap open/close sound (`event:/Character/Survival/Map/Open` or `Close`).
    pub fn on_map_toggle(&mut self, pos: (f32, f32, i32), open: bool) -> Option<ResolvedSound> {
        let ev = if open {
            "Character/Survival/Map/Open"
        } else {
            "Character/Survival/Map/Close"
        };
        self.dispatch_sound(pos, ev, pos, 0.8)
    }

    /// Populate `self.state.minimap` from real `IsoMetaGrid` buildings, saved `vehicles.db`,
    /// and live 3D `IsoZombie` actors within +/- 120 tiles of `(px, py)`.
    pub fn populate_minimap(
        &mut self,
        scene: &zomboid_scene::scene::Scene,
        real_player: Option<&DesktopPlayer>,
        px: f32,
        py: f32,
    ) {
        self.state.minimap.buildings.clear();
        self.state.minimap.vehicles.clear();
        self.state.minimap.zombies.clear();
        let radius = if self.state.show_worldmap {
            280.0f32
        } else {
            120.0f32
        };
        if let Some(st) = scene.state.as_ref() {
            for &b_ref in &st.world.meta_grid.buildings {
                let b = st.world.meta_grid.building(b_ref);
                let bw = (b.x2 - b.x).max(1);
                let bh = (b.y2 - b.y).max(1);
                let cx = b.x as f32 + bw as f32 * 0.5;
                let cy = b.y as f32 + bh as f32 * 0.5;
                if (cx - px).abs() <= radius && (cy - py).abs() <= radius {
                    self.state.minimap.buildings.push(MinimapBuilding {
                        x: b.x,
                        y: b.y,
                        w: bw,
                        h: bh,
                        visited: b.has_been_visited,
                    });
                }
            }
            for (_, v) in &st.vehicles {
                let vx = v.moving.x;
                let vy = v.moving.y;
                if (vx - px).abs() <= radius && (vy - py).abs() <= radius {
                    self.state.minimap.vehicles.push((vx, vy));
                }
            }
        }
        if let Some(p) = real_player {
            for (_, z) in p.live_zombie_actors() {
                let zx = z.character.moving.x;
                let zy = z.character.moving.y;
                if (zx - px).abs() <= radius && (zy - py).abs() <= radius {
                    self.state.minimap.zombies.push((zx, zy));
                }
            }
        }
    }

    /// Populate `self.state.craft_recipes` from real B42 `ScriptManager::craft_recipes`.
    pub fn populate_crafting(
        &mut self,
        scene: &zomboid_scene::scene::Scene,
        real_player: Option<&DesktopPlayer>,
    ) {
        self.state.craft_recipes.clear();
        let Some(p) = real_player else { return };
        let names = p.available_craft_recipes(scene);
        for name in names {
            self.state.craft_recipes.push(CraftRecipeSummary {
                detail: "Ready".into(),
                name,
            });
        }
    }

    /// Poll `DesktopPlayer` locomotion and emit spatial FMOD footstep events every 0.75 tiles.
    pub fn poll_player_audio(&mut self, real_player: &DesktopPlayer) -> Option<ResolvedSound> {
        let p = &real_player.controller.player;
        let x = p.base.moving.x;
        let y = p.base.moving.y;
        let z = p.base.moving.z.floor() as i32;
        let step_dist_sq = match self.last_step_pos {
            Some((lx, ly)) => (x - lx).hypot(y - ly),
            None => {
                self.last_step_pos = Some((x, y));
                return None;
            }
        };
        if step_dist_sq >= 0.75 {
            self.last_step_pos = Some((x, y));
            let vol = if p.sprinting {
                1.0
            } else if p.sneaking {
                0.35
            } else {
                0.65
            };
            return self.dispatch_sound((x, y, z), "Character/Foley/Footsteps", (x, y, z), vol);
        }
        None
    }

    /// Project real-time `DesktopPlayer`, `GameClock`, and `LiveClimate` onto the HUD `GameSnapshot`.
    pub fn snapshot_from_desktop(
        &self,
        real_player: Option<&DesktopPlayer>,
        clock: Option<&GameClock>,
        climate: Option<&zomboid_engine::zombie::iso::weather::climate_live::LiveClimate>,
    ) -> GameSnapshot {
        use zomboid_engine::zombie::iso::weather::climate_manager::{
            FLOAT_AMBIENT, FLOAT_FOG_INTENSITY, FLOAT_PRECIPITATION_INTENSITY, FLOAT_WIND_INTENSITY,
        };
        let mut snap = self.base_session.snapshot();
        snap.speed = self.speed;
        snap.paused = self.paused || self.state.show_main_menu;

        if let Some(c) = clock {
            snap.time.time_of_day = c.time;
            snap.time.day = i32::from(c.day);
            snap.time.month = i32::from(c.month);
            snap.time.year = c.year;
            snap.time.nights_survived = c.nights_survived;
        }
        if let Some(cl) = climate {
            let cm = &cl.manager;
            snap.climate.temperature_c = cm.get_temperature();
            snap.climate.ambient_light = cm.get_climate_float(FLOAT_AMBIENT).get_final_value();
            snap.climate.rain_intensity = cm
                .get_climate_float(FLOAT_PRECIPITATION_INTENSITY)
                .get_final_value();
            snap.climate.fog_intensity =
                cm.get_climate_float(FLOAT_FOG_INTENSITY).get_final_value();
            snap.climate.wind_intensity =
                cm.get_climate_float(FLOAT_WIND_INTENSITY).get_final_value();
        }

        if let Some(dp) = real_player {
            let p = &dp.controller.player;
            snap.player.x = p.base.moving.x;
            snap.player.y = p.base.moving.y;
            snap.player.z = p.base.moving.z.floor() as i32;
            snap.player.moving = p.moving || p.player_moving;
            snap.player.sprinting = p.sprinting;
            snap.player.sneaking = p.sneaking;
            snap.player.aiming = p.aiming;

            snap.player.health = p.body_damage.overall_body_health.clamp(0.0, 100.0);
            snap.player.dead = snap.player.health <= 0.0;
            snap.player.endurance = p.stats.get(CharacterStat::Endurance).clamp(0.0, 1.0);
            snap.player.fatigue = p.stats.get(CharacterStat::Fatigue).clamp(0.0, 1.0);
            snap.player.hunger = p.stats.get(CharacterStat::Hunger).clamp(0.0, 1.0);
            snap.player.thirst = p.stats.get(CharacterStat::Thirst).clamp(0.0, 1.0);
            snap.player.panic = p.stats.get(CharacterStat::Panic).clamp(0.0, 100.0);
            snap.player.stress = p.stats.get(CharacterStat::Stress).clamp(0.0, 1.0);
            if let Some(temp) = p
                .body_damage
                .thermoregulator
                .as_ref()
                .map(|t| t.get_core_temperature())
            {
                if temp > 20.0 && temp < 50.0 {
                    snap.player.body_temp_c = temp;
                }
            }

            // Live moodles from `LocalPlayer.moodles`.
            let mut live_moodles = Vec::new();
            for mt in ALL_MOODLE_TYPES {
                let lvl = p.moodles.get_moodle_level(mt);
                if lvl > 0 {
                    live_moodles.push(MoodleSnapshot {
                        id: mt.translation_name().to_string(),
                        level: lvl,
                    });
                }
            }
            if !live_moodles.is_empty() || snap.player.moodles.is_empty() {
                snap.player.moodles = live_moodles;
            }

            // Live inventory items when `LocalPlayer.inventory` has populated runtime items;
            // otherwise preserve the saved `players.db` inventory loaded by `base_session`.
            let live_items = p.inventory.items();
            // copies of the session's items are no inventory of their own
            if live_items.iter().any(|i| i.mirror.is_none()) {
                let primary_id = p.inventory.equipment().primary();
                let mut items = Vec::with_capacity(live_items.len());
                for (idx, it) in live_items.iter().enumerate() {
                    let is_primary = primary_id == Some(idx);
                    if is_primary {
                        snap.player.equipped_primary = Some(it.name.clone());
                    }
                    items.push(ItemSnapshot {
                        id: it.id,
                        full_type: it.full_type.clone(),
                        name: it.name.clone(),
                        category: it.category().to_string(),
                        weight: it.actual_weight,
                        condition: it.condition,
                        condition_max: it.condition_max.max(1),
                        count: it.count.max(1),
                        equipped: is_primary,
                    });
                }
                if let Ok(w) = p.inventory.current_carry_weight() {
                    snap.player.inventory.weight = w;
                }
                snap.player.inventory.capacity = f32::from(p.max_weight as i16).max(8.0);
                snap.player.inventory.items = items;
            }
        }

        snap
    }

    /// Handle a pointer click against the active 1:1 HUD. Returns the hit action so the
    /// window loop knows whether the click was consumed by the HUD. When
    /// `delegate_inventory_to_lua` is true, clicking the sidebar inventory button returns
    /// `UiHitAction::ToggleInventory` without opening the fallback `zomboid-ui` inventory panel.
    pub fn handle_click(
        &mut self,
        viewport: (u32, u32),
        snap: &GameSnapshot,
        x: f32,
        y: f32,
        right_button: bool,
        delegate_inventory_to_lua: bool,
    ) -> UiHitAction {
        if !self.enabled {
            return UiHitAction::None;
        }
        let prev_inv = self.state.show_inventory;
        let (action, _cmds) =
            handle_click_with_action(viewport, snap, &mut self.state, x, y, right_button);
        if delegate_inventory_to_lua && action == UiHitAction::ToggleInventory {
            self.state.show_inventory = prev_inv;
        }
        if action != UiHitAction::None {
            let listener = (snap.player.x, snap.player.y, snap.player.z);
            self.dispatch_sound(listener, "UI/Click", listener, 0.8);
        }
        if action == UiHitAction::CycleSpeed {
            self.speed = match self.speed {
                0 => 1,
                1 => 2,
                2 => 3,
                _ => 0,
            };
            self.paused = self.speed == 0;
        }
        action
    }

    /// Draw the 1:1 HUD overlay on top of an already-rendered world frame (`LoadOp::Load`).
    pub fn draw(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        view: &wgpu::TextureView,
        size: (u32, u32),
        snap: &GameSnapshot,
    ) {
        if !self.enabled {
            return;
        }
        let mut enc = device.create_command_encoder(&Default::default());
        {
            let mut pass = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("zomboid_ui_hud_overlay"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Load,
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            self.ui
                .draw(device, queue, &mut pass, size, snap, &self.state);
        }
        queue.submit([enc.finish()]);
    }
}

/// Convenience one-shot overlay helper for offscreen screenshots.
#[allow(clippy::too_many_arguments)]
pub fn draw_hud_overlay(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    view: &wgpu::TextureView,
    format: wgpu::TextureFormat,
    size: (u32, u32),
    root: &Path,
    save_dir: Option<&Path>,
    opts: HudOptions,
    scene: &zomboid_scene::scene::Scene,
    real_player: Option<&DesktopPlayer>,
    clock: Option<&GameClock>,
    climate: Option<&zomboid_engine::zombie::iso::weather::climate_live::LiveClimate>,
) -> anyhow::Result<()> {
    let mut hud = LiveHud::new(device, queue, format, root, save_dir, opts);
    let snap = hud.snapshot_from_desktop(real_player, clock, climate);
    // zombie.ui.Clock (the original's, not an imitation) over the scene, only with a worn watch
    crate::clock_overlay::draw(
        device,
        queue,
        view,
        size,
        root,
        &ingame_status(real_player, clock, climate),
    );
    if opts.show_minimap || opts.show_worldmap {
        hud.populate_minimap(scene, real_player, snap.player.x, snap.player.y);
    }
    if opts.show_load_screen {
        if let Some(dir) = save_dir {
            let parent = dir.parent().unwrap_or(dir);
            if let Ok(rd) = std::fs::read_dir(parent) {
                let mut entries: Vec<_> = rd.flatten().filter(|e| e.path().is_dir()).collect();
                entries.sort_by_key(|e| e.file_name());
                for e in entries.into_iter().rev() {
                    let folder = e.file_name().to_string_lossy().to_string();
                    hud.state.save_slots.push(zomboid_ui::SaveSlotSummary {
                        folder,
                        mode: parent
                            .file_name()
                            .map_or_else(|| "Sandbox".into(), |s| s.to_string_lossy().to_string()),
                        survivor_name: "Taylor Stallworth".into(),
                        map_name: "Muldraugh, KY (Rosewood)".into(),
                        version: "42.23.0".into(),
                    });
                }
            }
        }
    }
    if opts.show_crafting {
        hud.populate_crafting(scene, real_player);
    }
    if opts.audio_trace {
        use zomboid_engine::zombie::audio::parameters::{
            AudioParameterContext, AudioParameterKind,
        };
        let pos = (snap.player.x, snap.player.y, snap.player.z);
        hud.dispatch_sound(
            pos,
            "Character/Foley/Footsteps",
            pos,
            if snap.player.sprinting { 1.0 } else { 0.65 },
        );
        hud.dispatch_sound(pos, "UI/Click", pos, 0.8);
        hud.on_door_toggle(pos);
        hud.on_melee_swing(pos);
        hud.on_item_transfer(pos);
        hud.on_zombie_groan(pos, (pos.0 + 3.0, pos.1, pos.2));
        hud.on_vehicle_door(pos, (pos.0 - 2.0, pos.1, pos.2));
        hud.on_craft_complete(pos);
        hud.on_map_toggle(pos, true);
        let pctx = AudioParameterContext {
            player_health: snap.player.health,
            rain_intensity: snap.climate.rain_intensity,
            wind_intensity: snap.climate.wind_intensity,
            fog_intensity: snap.climate.fog_intensity,
            time_of_day: snap.time.time_of_day,
            temperature_c: snap.climate.temperature_c,
            ..Default::default()
        };
        println!(
            "climate-audio-params: TimeOfDay={:.2} Temp={:.1}C Rain={:.2} Wind={:.2} Fog={:.2} Health={:.2}",
            AudioParameterKind::ParameterTimeOfDay.calculate_current_value(&pctx),
            AudioParameterKind::ParameterTemperature.calculate_current_value(&pctx),
            AudioParameterKind::ParameterRainIntensity.calculate_current_value(&pctx),
            AudioParameterKind::ParameterWindIntensity.calculate_current_value(&pctx),
            AudioParameterKind::ParameterFogIntensity.calculate_current_value(&pctx),
            AudioParameterKind::ParameterPlayerHealth.calculate_current_value(&pctx),
        );
    }
    hud.draw(device, queue, view, size, &snap);
    Ok(())
}

/// What zombie.ui.Clock reads each frame, from the world scene: `GameTime` (time of day, 0-based day and month),
/// `ClimateManager` (PLACEHOLDER: the outdoor temperature `getTemperature()`, not `getAirTemperatureForCharacter`'s
/// room and vehicle branches) and `Clock.resize`'s search of the player's worn items for an AlarmClock /
/// AlarmClockClothing (the worn entries of the player's equipment; `Clock.resize`'s second loop over the inventory's
/// `isWorn() || isEquipped()` items finds the same ones).
pub fn ingame_status(
    real_player: Option<&DesktopPlayer>,
    clock: Option<&GameClock>,
    climate: Option<&zomboid_engine::zombie::iso::weather::climate_live::LiveClimate>,
) -> crate::session_ui::IngameStatus {
    use crate::session_ui::{IngameStatus, WornClock};
    let (Some(p), Some(c)) = (real_player, clock) else {
        return IngameStatus::default();
    };
    let inv = &p.controller.player.inventory;
    let mut worn_clock = None;
    for w in inv.equipment().worn() {
        if let Some(a) = inv.items().get(w.item).and_then(|it| it.alarm_data()) {
            let prev: Option<WornClock> = worn_clock;
            worn_clock = Some(WornClock {
                // `this.digital | item.hasTag(ItemTag.DIGITAL)` over every worn clock
                digital: prev.is_some_and(|w| w.digital) || a.is_digital,
                alarm_set: prev.is_some_and(|w| w.alarm_set) || a.alarm_set,
                ringing: prev.is_some_and(|w| w.ringing) || a.is_ringing(),
            });
        }
    }
    IngameStatus {
        valid: true,
        ui_visible: !crate::session_ui::input().menu_open,
        time_of_day: c.time,
        day: i32::from(c.day),
        month: i32::from(c.month),
        air_temperature: climate.map_or(0.0, |cl| cl.manager.get_temperature()),
        worn_clock,
        climate: climate.map_or_else(Default::default, |cl| {
            zomboid_engine::zombie::lua::exposed_game_time::ClimateReading::of(&cl.manager)
        }),
    }
}
