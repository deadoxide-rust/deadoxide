//! The window client's host of zombie.gameStates.IngameState (`game_states::ingame_state`), made when the loading
//! screen is clicked through: GameLoadingState.exit, then `new IngameState()` and its `enter`, then its `update` and
//! `render` each frame, on the world `IsoWorld.init` loaded (`MenuSession::world_load`).
//!
//! What it really does: the chunk maps and chunks of IsoWorld.currentCell (`get_chunk`, the refs exit drops),
//! `IsoChunkMap.processAllLoadGridSquare`, the Lua events (`LuaEventManager.triggerEvent`, with their number
//! arguments, through the session's Lua: OnGameStart, OnLoad, OnTick, ...), `UIManager.render` over the session's UI,
//! the debug lines, System.currentTimeMillis and Thread.sleep (the session's clock), and the ScreenFader quad.
//! `IsoWorld.render` is the window client's: the call is recorded in `IngameFrame::world_render` and the client draws
//! its world scene under the UI.
//!
//! Everything else the state reads or calls is answered as single player without a server, a client, a debug mode
//! or an option set (false, 0, "") and named once in `Loading::not_ported` (`flag <member>` for a read). The player:
//! `IsoPlayer.players[0]` is taken to exist when `LoadPlayerForInfo` read one (PLACEHOLDER: the port makes no
//! IsoPlayer; `setInstance` and `setCameraCharacter` are not ported).
use crate::se::krka::kahlua::j2se::kahlua_table_impl::KahluaTableImpl;
use crate::se::krka::kahlua::vm::object::Object;
use crate::zombie::game_states::game_state_machine::StateAction;
use crate::zombie::game_states::ingame_state::{DebugSquare, IngameHost, IngameState, UiElement};
use crate::zombie::iso::building_def::BuildingDef;
use crate::zombie::iso::room_def::RoomDef;

use super::client_boot::MenuSession;

/// What the IngameState's frame asked of the window host.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct IngameFrame {
    /// The players whose `IsoWorld.render` ran in the last render, in order
    pub world_render: Vec<i32>,
    /// The player IsoPlayer.setInstance last named (the index; the port has no IsoPlayer)
    pub player: i32,
    /// The `IngameState.update`s and `render`s so far
    pub updates: u64,
    pub renders: u64,
}

/// GameStateMachine's `enter` of the IngameState: `new IngameState()` and `enter`.
pub(super) fn enter(s: &mut MenuSession) -> Result<(), String> {
    let mut state = IngameState::new(s)?;
    let r = state.enter(s);
    s.ingame = Some(state);
    r
}

/// The IngameState's `update`.
pub(super) fn update(s: &mut MenuSession) -> Result<StateAction, String> {
    let Some(mut state) = s.ingame.take() else {
        return Ok(StateAction::Remain);
    };
    s.ingame_frame.updates += 1;
    let r = state.update(s);
    s.ingame = Some(state);
    r
}

/// The IngameState's `render`.
pub(super) fn render(s: &mut MenuSession) -> Result<(), String> {
    let Some(mut state) = s.ingame.take() else {
        return Ok(());
    };
    s.ingame_frame.world_render.clear();
    s.ingame_frame.renders += 1;
    let r = state.render(s);
    s.ingame = Some(state);
    r
}

/// The IngameState's `exit` (leaving the world for the main menu).
pub(super) fn exit(s: &mut MenuSession) -> Result<(), String> {
    let Some(mut state) = s.ingame.take() else {
        return Ok(());
    };
    let r = state.exit(s);
    s.ingame = Some(state);
    r
}

/// `name(a, b)` → ("name", ["a", "b"]); `name` → ("name", []).
fn split_call(member: &str) -> (&str, Vec<&str>) {
    match member.find('(') {
        Some(i) if member.ends_with(')') => {
            let args = &member[i + 1..member.len() - 1];
            let args = if args.is_empty() {
                Vec::new()
            } else {
                args.split(", ").collect()
            };
            (&member[..i], args)
        }
        _ => (member, Vec::new()),
    }
}

impl MenuSession {
    /// The window lost the keyboard or got it back (Display's focus listeners, which IngameState.enter adds)
    pub fn display_focus(&mut self, gained: bool) -> Result<(), String> {
        let Some(state) = self.ingame.take() else {
            return Ok(());
        };
        let r = if gained {
            state.on_display_focus_gained(self)
        } else {
            state.on_display_focus_lost(self)
        };
        self.ingame = Some(state);
        r
    }

    fn hours_for_loot_respawn(&mut self) -> i32 {
        super::exposed_methods::sandbox_options_instance(&self.lm.statics, &mut self.lm.thread)
            .ok()
            .and_then(|o| o.0.borrow().get_int("HoursForLootRespawn"))
            .unwrap_or(0)
    }

    fn num_players(&self) -> i32 {
        i32::from(self.world_load.player.is_some())
    }

    /// LuaEventManager.triggerEvent with the call's arguments (numbers as Lua numbers); a callback's failure goes to
    /// `ingame_errors` once.
    pub(super) fn ingame_event(&mut self, args: &[&str]) -> Result<(), String> {
        let Some((name, rest)) = args.split_first() else {
            return Ok(());
        };
        let params: Vec<Object> = rest
            .iter()
            .map(|a| match a.parse::<f64>() {
                Ok(n) => Object::Number(n),
                Err(_) => Object::Nil,
            })
            .collect();
        let before = self.boot_errors.len();
        let r = self.fire(name, &params);
        for e in self.boot_errors.drain(before..) {
            self.ingame_errors.insert(e);
        }
        if let Err(e) = r {
            self.ingame_errors.insert(e);
        }
        Ok(())
    }
}

impl IngameHost for MenuSession {
    fn call(&mut self, member: &str) -> Result<(), String> {
        if let Some(id) = member.strip_prefix("ui.UIElementInterface.render ") {
            return self.render_world_element(id);
        }
        let (name, args) = split_call(member);
        match name {
            "Lua.LuaEventManager.triggerEvent" => return self.ingame_event(&args),
            "debug.DebugType.debugln" | "debug.DebugLog.log" => {
                println!("{}", args.join(", "));
                return Ok(());
            }
            "iso.IsoChunkMap.processAllLoadGridSquare" => {
                let n = self.num_players();
                super::world_init_host::process_all_load_grid_square(self, n);
                return Ok(());
            }
            "iso.IsoWorld.update" => {
                // updateInternal: ClimateManager before updateWorld's characters; both draw from Rand
                self.climate_update()?;
                self.update_character_actions()?;
                self.update_appliances();
                // calculateStats ran in the simulated player's update
                self.process_waking_up();
                self.update_overhead_text();
                self.helicopter_update();
                self.ingame_sound(name, &args);
                return Ok(());
            }
            "iso.weather.ClimateManager.update" => return self.climate_update(),
            "GameTime.update" => {
                self.game_time_update();
                return Ok(());
            }
            "GameTime.setLastTimeOfDay" => {
                let v = args.first().and_then(|a| a.parse().ok()).unwrap_or(0.0);
                super::exposed_game_time::with_game_time(&self.lm.statics, |g| {
                    g.last_time_of_day = v;
                });
                return Ok(());
            }
            "ui.SpeedControls.SetCurrentGameSpeed" => {
                let v = args.first().and_then(|a| a.parse().ok()).unwrap_or(0);
                super::exposed_game_time::set_current_game_speed(&self.lm.statics, v);
                return Ok(());
            }
            // LootRespawn.update: nothing without the sandbox option (its default); with it NOT PORTED
            "LootRespawn.update" if self.hours_for_loot_respawn() <= 0 => return Ok(()),
            // the mods' and the game's own Lua function of that name
            "Lua.LuaManager.call" => {
                let name = args.first().copied().unwrap_or_default();
                let f = KahluaTableImpl::rawget(&self.lm.env, &Object::str(name))
                    .map_err(|e| format!("{name}: {e:?}"))?;
                if !matches!(f, Object::Nil) {
                    super::exposed_ui::call_void(&mut self.lm.thread, &f, &[])
                        .map_err(|e| format!("{name}: {e:?}"))?;
                }
                return Ok(());
            }
            "worldMap.WorldMapVisited.update" => return self.update_map_visited(),
            "worldMap.WorldMap.Reset" => {
                super::exposed_map_windows::reset(&self.lm.statics);
                super::exposed_map_visited::reset(&self.lm.statics);
                self.lm.statics.state.world_map_images.borrow_mut().reset();
                return Ok(());
            }
            "core.Core.EndFrameUI" => {
                let multiplier = self.game_time().get_thirty_fps_multiplier();
                self.lm.statics.state.blink.borrow_mut().update(multiplier);
                return Ok(());
            }
            "iso.SearchMode.update" => {
                let time_delta = self.game_time().get_time_delta();
                let sm = super::exposed_search_mode::instance(&self.lm.statics);
                sm.sm.borrow_mut().update(time_delta);
                return Ok(());
            }
            "radio.ZomboidRadio.update" => {
                self.radio_update();
                return Ok(());
            }
            "iso.IsoWorld.render" => {
                let p = self.ingame_frame.player;
                self.ingame_frame.world_render.push(p);
                // IsoCell.renderInternal: DoBuilding(0, true), after the frame's player update
                super::building::update_button(&self.lm.statics);
                // FBORenderCell.renderInternal: the world's own event, then DoBuilding
                let (s, thread) = (&self.lm.statics, &mut self.lm.thread);
                let r = [
                    super::building::opaque_objects_event(s, thread),
                    super::building::do_building(s, thread, true),
                ];
                for e in r.into_iter().filter_map(Result::err) {
                    self.ingame_errors.insert(format!("{e:?}"));
                }
                self.render_last_overhead();
                return Ok(());
            }
            "ui.UIManager.setbFadeBeforeUI" => {
                let m = super::exposed_ui::ui_manager(&self.lm.statics);
                m.borrow_mut().fades.fade_before_ui = args.first() == Some(&"true");
                return Ok(());
            }
            "ui.UIManager.FadeIn" => {
                let v = args.first().and_then(|a| a.parse().ok()).unwrap_or(0.0);
                let fps = self.frame_rate().0;
                let m = super::exposed_ui::ui_manager(&self.lm.statics);
                m.borrow_mut().fades.fade(v, false, fps);
                return Ok(());
            }
            "ui.ActionProgressBar.update" => {
                self.update_progress_bar();
                return Ok(());
            }
            "ui.ActionProgressBar.render" => {
                self.render_progress_bar();
                return Ok(());
            }
            "iso.WorldMarkers.render" => {
                self.render_world_markers();
                return Ok(());
            }
            "iso.IsoMarkers.render" => {
                self.render_iso_markers();
                return Ok(());
            }
            "iso.IsoMarkers.reset" => {
                self.reset_markers();
                return Ok(());
            }
            "ui.TextDrawObject.RenderBatch" => {
                self.render_halo_batch();
                return Ok(());
            }
            "chat.ChatElement.RenderBatch" => {
                self.render_chat_batch();
                return Ok(());
            }
            "characters.IsoPlayer.updateUsername" => {
                self.update_username();
                return Ok(());
            }
            "ui.UIManager.render" => {
                let env = self.lm.env.clone();
                return super::exposed_ui::ui_manager_render(
                    &self.lm.statics,
                    &env,
                    &mut self.lm.thread,
                )
                .map_err(|e| format!("UIManager.render: {e:?}"));
            }
            // IngameState.exit's resets of what this port keeps
            "core.stash.StashSystem.Reset" => {
                let state = &self.lm.statics.state;
                state.world_state.borrow_mut().stash.reset();
                return Ok(());
            }
            "text.templating.TemplateText.Reset" => {
                let state = &self.lm.statics.state;
                state.world_state.borrow_mut().template_text.reset();
                return Ok(());
            }
            // both sides at once: the messages between them go too
            "radio.ZomboidRadio.Reset" => {
                super::exposed_radio::reset(&self.lm.statics);
                return Ok(());
            }
            "VirtualZombieManager.Reset" | "new VirtualZombieManager" => {
                let state = &self.lm.statics.state;
                state.virtual_zombies.borrow_mut().reset();
                return Ok(());
            }
            "GameWindow.save" => return self.game_window_save(),
            "entity.GameEntityManager.Reset" => {
                self.world_load.systems.entities.reset();
                return Ok(());
            }
            // the only watched file whose reader is ported
            "DebugFileWatcher.update" => {
                let recorder = &mut self.world_load.systems.animation_recorder;
                if let Err(e) = recorder.update(std::time::Instant::now()) {
                    println!("{e}");
                }
                return Ok(());
            }
            // both modification times stay -1, "nothing to refresh": the live reload of edited AnimSets and action groups
            // (their DebugFileWatcher entries) is NOT PORTED
            "core.skinnedmodel.advancedanimation.AdvancedAnimator.checkModifiedFiles" => {
                return Ok(());
            }
            // the client builds each model from the character's current state every frame, so the reset and remove queues
            // of the first half do not exist; the second half is not there
            "core.skinnedmodel.ModelManager.update" => {
                self.not_ported(
                    "core.skinnedmodel.ModelManager.update: the lights of the vehicle models",
                );
                return Ok(());
            }
            "characters.animals.AnimalDefinitions.Reset" => {
                super::exposed_animals::reset(&self.lm.statics);
                return Ok(());
            }
            "globalObjects.CGlobalObjects.Reset" => {
                super::exposed_global_objects::reset(&self.lm.statics);
                return Ok(());
            }
            "globalObjects.SGlobalObjects.Reset" => return Ok(()),
            "vehicles.VehicleIDMap.Reset" => {
                self.world_load.vehicle_ids.reset();
                return Ok(());
            }
            // PlayerDB.close clears it with the rest
            "savefile.PlayerDB.close" => self.world_load.player_db_allow = false,
            _ if self.ingame_sound(name, &args) => return Ok(()),
            _ => {}
        }
        if let Some(v) = member.strip_prefix("GameTime.lastLastTimeOfDay=") {
            let v = v.parse().unwrap_or(0.0);
            super::exposed_game_time::with_game_time(&self.lm.statics, |g| {
                g.last_last_time_of_day = v;
            });
            return Ok(());
        }
        // a static write `a.b=c` or a call with arguments: named without its value
        let key = member.split('=').next().unwrap_or(member);
        let key = if key.len() < member.len() {
            format!("{key}=")
        } else {
            name.to_string()
        };
        self.not_ported(&key);
        Ok(())
    }

    fn flag(&mut self, member: &str) -> bool {
        match member {
            "core.Core.isTutorial" => self.lm.statics.state.game.borrow().game_mode == "Tutorial",
            "characters.IsoPlayer.getInstance" | "iso.IsoCamera.getCameraCharacter" => {
                self.world_load.player.is_some()
            }
            "savefile.PlayerDB.isAllow" | "savefile.PlayerDB.isAvailable" => {
                self.world_load.player_db_allow
            }
            "characters.IsoPlayer.allPlayersAsleep"
            | "characters.IsoPlayer.isAsleep"
            | "players[0].isAsleep" => self.all_players_asleep(),
            "characters.IsoPlayer.allPlayersDead" | "players[0].isDead" => self.all_players_dead(),
            "ui.UIManager.getProgressBar(0)" => self
                .lm
                .statics
                .state
                .overhead
                .borrow()
                .progress_bar
                .is_some(),
            "ui.ActionProgressBar.isVisible" => self.progress_bar_visible(),
            "input.GameKeyboard.isKeyDown(DISPLAY_FPS)" => {
                super::exposed_input::binding_down(&self.lm.statics, "Display FPS")
            }
            "ui.UIManager.getSpeedControls" => {
                super::exposed_ui::ui_manager(&self.lm.statics)
                    .borrow()
                    .speed
                    .exists
            }
            "characters.IsoPlayer.hasInstance" => self.world_load.player.is_some(),
            "GameWindow.isIngameState"
            | "core.Core.getUseShaders"
            | "core.Core.supportsFBO"
            | "DebugOptions.offscreenBuffer.render" => true,
            "core.Core.getOptionUIFBO" => self.core_option_bool("optionUiFbo"),
            "core.Core.getOptionPauseOnFocusloss" => self.core_option_bool("optionFocusloss"),
            "ui.SpeedControls.isReallyVisible" => {
                let m = super::exposed_ui::ui_manager(&self.lm.statics).borrow();
                m.speed.exists && m.visible_all_ui
            }
            // single player, no server: answered as the original's statics are in a local game
            "network.GameServer.server"
            | "network.GameClient.client"
            | "core.Core.debug"
            | "core.Core.exiting"
            | "GameWindow.serverDisconnected" => false,
            _ => {
                self.not_ported(&format!("flag {member}"));
                false
            }
        }
    }

    fn int(&mut self, member: &str) -> i32 {
        match member {
            "characters.IsoPlayer.numPlayers" => self.num_players(),
            "iso.IsoChunkMap.chunkGridWidth" => {
                self.world_load.grid.borrow().chunks.chunk_grid_width
            }
            "ui.SpeedControls.getCurrentGameSpeed" => {
                super::exposed_ui::ui_manager(&self.lm.statics)
                    .borrow()
                    .speed
                    .current_speed
            }
            _ => {
                self.not_ported(&format!("int {member}"));
                0
            }
        }
    }

    fn float(&mut self, member: &str) -> f32 {
        match member {
            "GameTime.getMultiplier" => self.game_multiplier(),
            "GameTime.getTimeOfDay" => self.game_time().time_of_day,
            "GameTime.getLastTimeOfDay" => self.game_time().last_time_of_day,
            "ui.UIManager.getFadeAlpha" => {
                let ui = super::exposed_ui::ui_manager(&self.lm.statics).borrow();
                ui.fades.fade_alpha
            }
            _ => {
                self.not_ported(&format!("float {member}"));
                0.0
            }
        }
    }

    fn string(&mut self, member: &str) -> String {
        match member {
            "core.Core.getGameMode" => self.lm.statics.state.game.borrow().game_mode.clone(),
            "core.Core.gameSaveWorld" => {
                self.lm.statics.state.game.borrow().game_save_world.clone()
            }
            _ => {
                self.not_ported(&format!("string {member}"));
                String::new()
            }
        }
    }

    fn log_exception(&mut self, error: &str) {
        self.ingame_errors.insert(error.to_string());
    }

    fn current_time_millis(&mut self) -> i64 {
        self.lm.platform.current_time_millis.get()
    }

    fn sleep(&mut self, millis: i64) {
        self.sleep_ms(millis);
    }

    fn render_fader(&mut self, alpha: f32) {
        let (width, height) = super::exposed_methods::core_size(&self.lm.statics);
        self.lm
            .statics
            .state
            .sprite_renderer
            .borrow_mut()
            .renderi(None, 0, 0, width, height, 0.0, 0.0, 0.0, alpha);
    }

    fn ui_elements(&mut self) -> Vec<UiElement> {
        // the progress bar is not in the port's list
        let ui = super::exposed_ui::ui_manager(&self.lm.statics).borrow();
        let elements = ui.ui.iter().enumerate();
        elements
            .filter_map(|(id, u)| {
                let e = crate::zombie::ui::ui_element::ui_element(u)?.0.borrow();
                Some(UiElement {
                    id,
                    progress_bar: false,
                    visible: e.visible,
                    follow_game_world: e.follow_game_world,
                    render_this_player_only: e.render_this_player_only,
                })
            })
            .collect()
    }

    fn grid_square(&mut self, _x: i32, _y: i32, _z: i32) -> Option<DebugSquare> {
        None
    }

    fn meta_cell(&mut self, _x: i32, _y: i32) -> Option<Vec<(BuildingDef, Vec<RoomDef>)>> {
        None
    }

    fn building_at(&mut self, _x: i32, _y: i32) -> Option<BuildingDef> {
        None
    }

    fn has_player(&mut self, i: usize) -> bool {
        i == 0 && self.world_load.player.is_some()
    }

    fn set_player_instance(&mut self, i: usize) {
        self.ingame_frame.player = i as i32;
        self.not_ported("characters.IsoPlayer.setInstance");
    }

    fn set_camera_character(&mut self, _i: usize) {
        self.not_ported("iso.IsoCamera.setCameraCharacter");
    }

    /// Core.StartFrame: a GL pass; the window host's frame is one pass.
    fn start_frame(&mut self, _n: i32, _clear: bool) {}

    /// Core.StartFrameUI with IngameState.enter's `UIManager.useUiFbo = getOptionUIFBO()`: the UI is drawn again
    /// `uiRenderFPS` times a second at most (`uiRenderThisFrame`), else its last picture stays. EndFrameUI's
    /// `uiRenderAccumulator %= 30 / uiRenderFPS` runs here, nothing between them reads it.
    fn start_frame_ui(&mut self) -> bool {
        self.ui_render_this_frame = true;
        if self.core_option_bool("optionUiFbo") {
            super::exposed_game_time::with_game_time(&self.lm.statics, |g| {
                self.ui_render_accumulator += g.get_thirty_fps_multiplier();
            });
            let every = 30.0 / self.core_option_int("optionUiRenderFps") as f32;
            self.ui_render_this_frame = self.ui_render_accumulator >= every;
            if self.ui_render_this_frame {
                self.ui_render_accumulator %= every;
            }
        }
        self.ui_render_this_frame
    }

    fn rich_presence(&mut self, _status: &str, _connect: &str) {}

    fn chunk_maps(&mut self) -> usize {
        self.world_load
            .grid
            .borrow()
            .cell
            .as_ref()
            .map_or(0, |c| c.chunk_map.len())
    }

    fn get_chunk(&mut self, map: usize, x: i32, y: i32) -> Option<usize> {
        let g = self.world_load.grid.borrow();
        let cell = g.cell.as_ref()?;
        cell.chunk_map
            .get(map)?
            .get_chunk(&g.chunks, x, y)
            .ok()
            .flatten()
    }

    fn chunk_refs(&mut self, chunk: usize) -> std::cell::RefMut<'_, Vec<i32>> {
        std::cell::RefMut::map(self.world_load.grid.borrow_mut(), |g| {
            &mut g.chunks.chunks[chunk].refs
        })
    }
}

#[cfg(test)]
mod tests {
    use super::split_call;

    #[test]
    fn splits_a_call_and_its_arguments() {
        assert_eq!(
            split_call("Lua.LuaEventManager.triggerEvent(OnTick, 3.0)"),
            ("Lua.LuaEventManager.triggerEvent", vec!["OnTick", "3.0"])
        );
        assert_eq!(
            split_call("iso.IsoWorld.update"),
            ("iso.IsoWorld.update", vec![])
        );
        assert_eq!(split_call("a.b()"), ("a.b", vec![]));
    }
}
