//! Host bridge for the original inventory Lua scripts. The Lua state owns UI
//! layout/selection; the player arena is the sole authority for item ownership.
use crate::desktop_player::{DesktopPlayer, WindowMenuAction};
use std::{path::Path, rc::Rc};
use zomboid_engine::zombie::{
    game_window::ClientStartup,
    lua::{
        exposed_game,
        inventory_ui::{InventoryRect, InventorySnapshot, InventoryUi, TimedInventoryRequest},
        lua_manager::LuaManager,
        ui_runtime::{self, DrawCommand, MouseEvent},
    },
    scripting::script_manager::ScriptManager,
};
use zomboid_scene::{
    scene::{DoorTarget, FloorGlassTarget, Scene, WindowTarget},
    sim::GameClock,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WorldMenuSelection {
    Window(WindowTarget, WindowMenuAction),
    FloorGlass(FloorGlassTarget),
    Door(DoorTarget),
    DoorMetal(
        zomboid_scene::scene::metal_barricade::DoorMetalTarget,
        WindowMenuAction,
    ),
    Lock(
        zomboid_scene::scene::locks::LockTarget,
        zomboid_scene::scene::locks::LockAction,
    ),
    Code(zomboid_scene::scene::locks::LockTarget, Option<usize>),
}

pub struct LuaInventory {
    loot_focus: bool,
    rows: [i32; 2],
    manager: LuaManager,
    ui: InventoryUi,
    viewport: (u32, u32),
    square: Option<(i32, i32, i32)>,
    keys: Option<Vec<i32>>,
    food_eaten: i32,
    max_weight: i32,
    carried_weight: f32,
    window_menu: Option<Vec<WorldMenuSelection>>,
    code_dialog: Option<(
        zomboid_scene::scene::locks::LockTarget,
        Option<usize>,
        [f32; 3],
    )>,
}

fn lua_error(e: impl std::fmt::Debug) -> String {
    format!("original inventory Lua: {e:?}")
}

/// ISPlayerDataObject.placeInventoryScreens, single-player mouse branch.
/// The full PlayerDataObject also creates unrelated HUD and vehicle panels.
fn inventory_rects(width: u32, height: u32) -> [InventoryRect; 2] {
    let (w, h) = (f64::from(width), f64::from(height));
    let divwid = (w / 3.0).round().max(288.0);
    let divhei = if w < h { h / 4.0 } else { h / 3.0 };
    let x = w / 2.0 - divwid;
    [
        InventoryRect {
            x,
            y: 0.0,
            width: divwid,
            height: divhei,
        },
        InventoryRect {
            x: x + divwid,
            y: 0.0,
            width: divwid,
            height: divhei,
        },
    ]
}

impl Drop for LuaInventory {
    fn drop(&mut self) {
        self.manager.release();
    }
}

/// The first half of a `LuaInventory`: the Lua VM with its exposed classes, over the scripts the scene already loaded.
/// The loading screen draws a frame between the two.
pub struct LuaInventoryStart {
    manager: LuaManager,
    ui: InventoryUi,
    viewport: (u32, u32),
}

impl LuaInventoryStart {
    pub fn new(
        root: &Path,
        viewport: (u32, u32),
        scripts: Option<std::sync::Arc<ScriptManager>>,
    ) -> Result<Self, String> {
        let startup = Rc::new(ClientStartup::init(root)?);
        if let Some(s) = scripts {
            let _ = startup.loaded_scripts.set(s);
        }
        let mut manager = LuaManager::init_after(root, Some(startup)).map_err(lua_error)?;
        exposed_game::init_shared(&manager.statics)?;
        ui_runtime::set_viewport(&manager, viewport.0, viewport.1);
        let ui = InventoryUi::install(&mut manager).map_err(lua_error)?;
        Ok(Self {
            manager,
            ui,
            viewport,
        })
    }

    pub fn finish(self, snapshot: InventorySnapshot) -> Result<LuaInventory, String> {
        let Self {
            mut manager,
            ui,
            viewport,
        } = self;
        manager.load_dir_base("shared").map_err(lua_error)?;
        manager.load_dir_base("client").map_err(lua_error)?;
        // A reachable keyring belongs to an inventory page, not a newly
        // discovered world container. Don't auto-select it over the player's
        // root inventory when the original pages first open.
        let external = snapshot.accessible.iter().copied().find(|&h| {
            h != snapshot.player && !snapshot.items.iter().any(|item| item.key_ring == Some(h))
        });
        let square = snapshot.square;
        let (food_eaten, max_weight) = (snapshot.context.food_eaten, snapshot.max_weight);
        let carried_weight = snapshot
            .containers
            .iter()
            .find(|c| c.handle == snapshot.player)
            .map_or(0.0, |c| c.weight);
        ui.set_snapshot(snapshot)?;
        ui.boot(&mut manager, inventory_rects(viewport.0, viewport.1))
            .map_err(lua_error)?;
        if let Some(handle) = external {
            ui.select_container(&mut manager, handle)
                .map_err(lua_error)?;
        }
        Ok(LuaInventory {
            loot_focus: false,
            rows: [0; 2],
            manager,
            ui,
            viewport,
            square,
            food_eaten,
            max_weight,
            carried_weight,
            window_menu: None,
            code_dialog: None,
            keys: None,
        })
    }
}

impl LuaInventory {
    pub fn set_modifiers(&self, shift: bool, ctrl: bool, alt: bool) {
        self.ui.set_modifiers(shift, ctrl, alt);
    }
    pub fn set_select_all_key(&self, pressed: bool) {
        self.ui.set_select_all_key(pressed);
    }
    pub fn new(
        root: &Path,
        viewport: (u32, u32),
        snapshot: InventorySnapshot,
    ) -> Result<Self, String> {
        LuaInventoryStart::new(root, viewport, None)?.finish(snapshot)
    }

    pub fn select_container(&mut self, handle: usize) -> Result<(), String> {
        self.ui
            .select_container(&mut self.manager, handle)
            .map_err(lua_error)
    }

    pub fn refresh(&mut self, snapshot: InventorySnapshot) -> Result<(), String> {
        let square = snapshot.square;
        self.food_eaten = snapshot.context.food_eaten;
        self.max_weight = snapshot.max_weight;
        self.carried_weight = snapshot
            .containers
            .iter()
            .find(|c| c.handle == snapshot.player)
            .map_or(0.0, |c| c.weight);
        self.ui.set_snapshot(snapshot)?;
        self.ui.refresh(&mut self.manager).map_err(lua_error)?;
        self.square = square;
        Ok(())
    }

    pub fn sync_world(
        &mut self,
        player: &mut DesktopPlayer,
        scene: &Scene,
        clock: Option<&GameClock>,
        force: bool,
    ) -> Result<(), String> {
        let p = player.position();
        self.update_code_position([p.x, p.y, p.z])?;
        let keys = player.controller.player.inventory.key_ids();
        if force
            || self.square != player.controller.player.current_square
            || self.keys.as_ref() != Some(&keys)
        {
            player.refresh_inventory(scene, clock)?;
            self.refresh(player.inventory_snapshot(scene, clock)?)?;
            self.keys = Some(keys);
        }
        Ok(())
    }

    pub fn window_menu_open(&self) -> bool {
        self.window_menu.is_some() || self.code_dialog.is_some()
    }
    pub fn open_window_menu(
        &mut self,
        p: &DesktopPlayer,
        scene: &Scene,
        target: WindowTarget,
        x: f64,
        y: f64,
    ) -> Result<(), String> {
        if self.timed_action_active() || p.window_action_busy() {
            return Err("player is busy".into());
        }
        let options = p.window_menu_options(scene, target);
        if options.is_empty() {
            return Ok(());
        }
        let labels: Vec<_> = options
            .iter()
            .map(|(_, label, enabled)| (*label, *enabled))
            .collect();
        self.ui
            .set_inventory_pages_visible(&mut self.manager, p.inventory_ui.open)
            .map_err(lua_error)?;
        self.ui
            .open_window_menu(&mut self.manager, x, y, &labels)
            .map_err(lua_error)?;
        self.window_menu = Some(
            options
                .into_iter()
                .map(|(action, _, _)| WorldMenuSelection::Window(target, action))
                .collect(),
        );
        Ok(())
    }
    pub fn open_door_menu(
        &mut self,
        p: &DesktopPlayer,
        scene: &Scene,
        target: DoorTarget,
        x: f64,
        y: f64,
    ) -> Result<(), String> {
        if self.timed_action_active() {
            return Err("player is busy".into());
        }
        if p.window_action_busy() {
            return Err("player busy".into());
        }
        scene.revalidate_context_door(target, &p.controller.player.inventory.key_ids())?;
        let start = p
            .controller
            .player
            .current_square
            .ok_or("no approach square")?;
        if start != target.approach() {
            scene.context_path(start, target.approach())?;
        }
        self.ui
            .set_inventory_pages_visible(&mut self.manager, p.inventory_ui.open)
            .map_err(lua_error)?;
        let mut labels = vec![(
            if target.open {
                "Close Door"
            } else {
                "Open Door"
            },
            true,
        )];
        let mut actions = vec![WorldMenuSelection::Door(target)];
        {
            if let Ok(t) = scene.door_metal_target(
                target.square,
                target.object_index,
                target.approach(),
                &p.controller.player.inventory.key_ids(),
            ) {
                for (action, label, enabled) in p.door_metal_options(scene, t) {
                    labels.push((label, enabled));
                    actions.push(WorldMenuSelection::DoorMetal(t, action));
                }
            }
        }
        self.ui
            .open_window_menu(&mut self.manager, x, y, &labels)
            .map_err(lua_error)?;
        self.window_menu = Some(actions);
        Ok(())
    }
    pub fn open_context_metal_door_menu(
        &mut self,
        p: &DesktopPlayer,
        scene: &Scene,
        target: zomboid_scene::scene::metal_barricade::DoorMetalTarget,
        x: f64,
        y: f64,
    ) -> Result<(), String> {
        if self.timed_action_active() || p.window_action_busy() {
            return Err("player busy".into());
        }
        let options = p.door_metal_options(scene, target);
        if options.is_empty() {
            return Ok(());
        }
        let labels = options
            .iter()
            .map(|(_, label, enabled)| (*label, *enabled))
            .collect::<Vec<_>>();
        self.ui
            .set_inventory_pages_visible(&mut self.manager, p.inventory_ui.open)
            .map_err(lua_error)?;
        self.ui
            .open_window_menu(&mut self.manager, x, y, &labels)
            .map_err(lua_error)?;
        self.window_menu = Some(
            options
                .into_iter()
                .map(|(a, _, _)| WorldMenuSelection::DoorMetal(target, a))
                .collect(),
        );
        Ok(())
    }
    pub fn open_lock_menu(
        &mut self,
        p: &DesktopPlayer,
        target: zomboid_scene::scene::locks::LockTarget,
        x: f64,
        y: f64,
    ) -> Result<(), String> {
        if self.timed_action_active() || p.window_action_busy() {
            return Err("player busy".into());
        }
        let mut options: Vec<_> = p
            .keyed_lock_menu_options(target)
            .into_iter()
            .map(|(action, label)| (WorldMenuSelection::Lock(target, action), label))
            .collect();
        let inv = &p.controller.player.inventory;
        if target.code != 0 && !target.padlock {
            options.push((
                WorldMenuSelection::Code(target, None),
                "Remove Combination Padlock",
            ));
        } else if !target.padlock && target.code == 0 {
            for &item in &inv.containers()[inv.root].items {
                let i = &inv.items()[item];
                if i.full_type == "Base.CombinationPadlock"
                    && i.container == Some(inv.root)
                    && !inv.equipment().is_equipped(item)
                {
                    options.push((
                        WorldMenuSelection::Code(target, Some(item)),
                        "Use Combination Padlock",
                    ));
                }
            }
        }
        if options.is_empty() {
            return Ok(());
        }
        let pos = p.position();
        self.ui.set_character_position([pos.x, pos.y, pos.z]);
        let labels: Vec<_> = options.iter().map(|(_, label)| (*label, true)).collect();
        self.ui
            .set_inventory_pages_visible(&mut self.manager, p.inventory_ui.open)
            .map_err(lua_error)?;
        self.ui
            .open_window_menu(&mut self.manager, x, y, &labels)
            .map_err(lua_error)?;
        self.window_menu = Some(options.into_iter().map(|(action, _)| action).collect());
        Ok(())
    }
    pub fn open_floor_glass_menu(
        &mut self,
        p: &DesktopPlayer,
        scene: &Scene,
        target: FloorGlassTarget,
        x: f64,
        y: f64,
    ) -> Result<(), String> {
        if self.timed_action_active() || p.window_action_busy() {
            return Err("player is busy".into());
        }
        scene.floor_glass_pickup_context(p.position(), target)?;
        self.ui
            .set_inventory_pages_visible(&mut self.manager, p.inventory_ui.open)
            .map_err(lua_error)?;
        self.ui
            .open_window_menu(&mut self.manager, x, y, &[("Pick up broken glass", true)])
            .map_err(lua_error)?;
        self.window_menu = Some(vec![WorldMenuSelection::FloorGlass(target)]);
        Ok(())
    }
    pub fn close_window_menu(&mut self) -> Result<(), String> {
        self.window_menu = None;
        self.code_dialog = None;
        self.ui
            .close_digital_code(&mut self.manager)
            .map_err(lua_error)?;
        self.ui
            .close_context_menu(&mut self.manager)
            .map_err(lua_error)
    }
    pub fn open_context_code_dialog(
        &mut self,
        target: zomboid_scene::scene::locks::LockTarget,
        item: Option<usize>,
        pos: [f32; 3],
    ) -> Result<(), String> {
        self.ui.set_character_position(pos);
        self.ui
            .open_digital_code(&mut self.manager)
            .map_err(lua_error)?;
        self.code_dialog = Some((target, item, pos));
        Ok(())
    }
    pub fn code_dialog_open(&self) -> bool {
        self.code_dialog.is_some()
    }
    pub fn code_digit(&mut self, digit: u8) -> Result<(), String> {
        self.ui
            .digital_code_digit(&mut self.manager, digit)
            .map_err(lua_error)
    }
    pub fn update_code_position(&mut self, position: [f32; 3]) -> Result<(), String> {
        self.ui.set_character_position(position);
        if self
            .code_dialog
            .is_some_and(|(_, _, start)| start != position)
        {
            self.close_window_menu()?;
        }
        Ok(())
    }
    pub fn window_menu_mouse(
        &mut self,
        event: MouseEvent,
    ) -> Result<Option<WorldMenuSelection>, String> {
        ui_runtime::mouse(&mut self.manager, event)?;
        if let Some((target, item, _)) = self.code_dialog {
            let code = self.ui.take_digital_code();
            if !self
                .ui
                .digital_code_visible(&mut self.manager)
                .map_err(lua_error)?
            {
                self.code_dialog = None;
                self.ui
                    .close_digital_code(&mut self.manager)
                    .map_err(lua_error)?;
            }
            if let Some(code) = code {
                use zomboid_scene::scene::locks::LockAction;
                let action = match item {
                    Some(item) if code != 0 => LockAction::InstallCode { item, code },
                    None if target.code == code => LockAction::RemoveCode(code),
                    _ => return Ok(None),
                };
                return Ok(Some(WorldMenuSelection::Lock(target, action)));
            }
            return Ok(None);
        }
        if let Some(index) = self.ui.take_window_menu_selection() {
            let actions = self.window_menu.take().ok_or("window context expired")?;
            let selected = *actions.get(index).ok_or("unknown window action")?;
            if let WorldMenuSelection::Code(target, item) = selected {
                let pos = self
                    .ui
                    .character_position()
                    .ok_or("code dialog requires player coordinates")?;
                self.ui
                    .close_context_menu(&mut self.manager)
                    .map_err(lua_error)?;
                let square = (
                    pos[0].floor() as i32,
                    pos[1].floor() as i32,
                    pos[2].floor() as i32,
                );
                if square != target.approach {
                    return Ok(Some(selected));
                }
                self.open_context_code_dialog(target, item, pos)?;
                return Ok(None);
            }
            return Ok(Some(selected));
        }
        if !self
            .ui
            .window_menu_visible(&mut self.manager)
            .map_err(lua_error)?
        {
            self.window_menu = None;
        }
        Ok(None)
    }
    /// ISInventoryPage.ensureVisible: navigate the active page and keep the row on screen.
    pub fn navigate(&mut self, loot: Option<bool>, delta: i32) -> Result<i32, String> {
        if let Some(side) = loot {
            self.loot_focus = side;
        }
        let row = &mut self.rows[usize::from(self.loot_focus)];
        *row = self
            .ui
            .navigate_row(
                &mut self.manager,
                self.loot_focus,
                *row,
                if delta == 0 && *row == 0 { 1 } else { delta },
            )
            .map_err(lua_error)?;
        Ok(*row)
    }

    pub fn set_inventory_visible(&mut self, visible: bool) -> Result<(), String> {
        self.ui
            .set_inventory_pages_visible(&mut self.manager, visible)
            .map_err(lua_error)
    }

    pub fn queue_context_equip(
        &mut self,
        player: &mut DesktopPlayer,
        scene: &Scene,
        clock: Option<&GameClock>,
        item: usize,
        primary: bool,
    ) -> Result<(), String> {
        self.sync_world(player, scene, clock, true)?;
        self.ui
            .queue_context_equip(&mut self.manager, item, primary)
            .map_err(lua_error)?;
        if !self.ui.timed_action_active() {
            return Err("original equip queue did not start".into());
        }
        Ok(())
    }
    pub fn queue_context_transfer(
        &mut self,
        player: &mut DesktopPlayer,
        scene: &Scene,
        clock: Option<&GameClock>,
        item: usize,
        source: usize,
    ) -> Result<(), String> {
        self.sync_world(player, scene, clock, true)?;
        self.ui
            .queue_context_transfer(&mut self.manager, item, source)
            .map_err(lua_error)?;
        if !self.ui.timed_action_active() {
            return Err("original transfer queue did not start".into());
        }
        Ok(())
    }
    pub fn cancel_context_transfer(&mut self, item: usize, source: usize) -> Result<(), String> {
        self.ui
            .cancel_context_transfer(&mut self.manager, item, source)
            .map_err(lua_error)
    }
    pub fn cancel_context_equip(&mut self) -> Result<(), String> {
        self.ui
            .cancel_context_equip(&mut self.manager)
            .map_err(lua_error)
    }
    pub fn equipment_animation(&self) -> Option<(&'static str, &'static str)> {
        self.ui.equipment_animation()
    }
    pub fn timed_action_active(&self) -> bool {
        self.ui.timed_action_active()
    }
    pub fn display_cursor(&self) -> bool {
        self.ui.display_cursor()
    }
    pub fn mouse_over_inventory(&self, pointer: [f64; 2]) -> bool {
        ui_runtime::is_mouse_over_inventory(&self.manager.statics, pointer)
    }

    pub fn tick(
        &mut self,
        player: &mut DesktopPlayer,
        scene: &Scene,
        clock: Option<&GameClock>,
        moving: bool,
    ) -> Result<(), String> {
        self.sync_world(player, scene, clock, false)?;
        let runtime = &player.controller.player;
        let food_eaten = runtime.moodles.get_moodle_level(
            zomboid_engine::zombie::scripting::objects::moodle_type::MoodleType::FoodEaten,
        );
        let running =
            runtime.current_speed > 0.0 && (runtime.is_running() || runtime.is_sprinting());
        let thirst = runtime
            .stats
            .get(zomboid_engine::zombie::characters::stats::CharacterStat::Thirst);
        self.ui.set_thirst(thirst);
        self.ui.set_aiming(runtime.aiming);
        let carried_weight = runtime.inventory.current_carry_weight()?;
        if self.food_eaten != food_eaten
            || self.max_weight != runtime.max_weight
            || self.carried_weight != carried_weight
        {
            self.refresh(player.inventory_snapshot(scene, clock)?)?;
        } else if self.ui.timed_action_active() {
            self.ui
                .set_snapshot(player.inventory_snapshot(scene, clock)?)?;
        }
        let body_group = self
            .manager
            .statics
            .state
            .body_locations
            .borrow()
            .get_all_groups()
            .iter()
            .find(|g| g.id == "Human")
            .cloned();
        self.ui.tick_timed_actions(
            &mut self.manager,
            DesktopPlayer::inventory_clock(clock).get_multiplier(),
            moving,
            running,
            |request| {
                match request {
                    TimedInventoryRequest::Transfer(r) => {
                        player.transfer_inventory_handle(
                            scene,
                            clock,
                            r.item,
                            r.source,
                            r.destination,
                        )?;
                    }
                    TimedInventoryRequest::Consume { item, portion } => {
                        player.consume_food_handle(scene, clock, item, portion)?;
                    }
                    TimedInventoryRequest::Drink { item, portion } => {
                        player.drink_water_handle(scene, clock, item, portion)?;
                    }
                    TimedInventoryRequest::Equipment { item, action } => {
                        player.complete_equipment(
                            scene,
                            clock,
                            body_group
                                .as_deref()
                                .ok_or("original Human body locations unavailable")?,
                            item,
                            action,
                        )?;
                    }
                }
                let snapshot = player.inventory_snapshot(scene, clock)?;
                self.carried_weight = snapshot
                    .containers
                    .iter()
                    .find(|c| c.handle == snapshot.player)
                    .map_or(0.0, |c| c.weight);
                Ok(snapshot)
            },
        )
    }

    pub fn draw_commands(&mut self, viewport: (u32, u32)) -> Result<Vec<DrawCommand>, String> {
        if viewport != self.viewport {
            ui_runtime::set_viewport(&self.manager, viewport.0, viewport.1);
            self.ui
                .resize(&mut self.manager, inventory_rects(viewport.0, viewport.1))
                .map_err(lua_error)?;
            self.viewport = viewport;
        }
        ui_runtime::render(&mut self.manager, viewport.0, viewport.1)
    }

    pub fn mouse(
        &mut self,
        event: MouseEvent,
        player: &mut DesktopPlayer,
        scene: &Scene,
        clock: Option<&GameClock>,
    ) -> Result<bool, String> {
        let handled = match ui_runtime::mouse(&mut self.manager, event) {
            Ok(handled) => handled,
            Err(error) => {
                // The original createMenu exposes the menu before running
                // item-specific code. Close a failed partial menu, without
                // swallowing the missing API or closing the inventory.
                if matches!(event, MouseEvent::Up { button: 1, .. }) {
                    if let Err(cleanup) = self.ui.close_context_menu(&mut self.manager) {
                        return Err(format!("{error}; context cleanup: {cleanup:?}"));
                    }
                }
                return Err(error);
            }
        };
        self.apply_requests(player, scene, clock)?;
        Ok(handled)
    }

    pub fn transfer_selected(
        &mut self,
        from_player: bool,
        player: &mut DesktopPlayer,
        scene: &Scene,
        clock: Option<&GameClock>,
    ) -> Result<(), String> {
        self.ui
            .request_selected(&mut self.manager, from_player)
            .map_err(lua_error)?;
        self.apply_requests(player, scene, clock)
    }

    fn apply_requests(
        &mut self,
        player: &mut DesktopPlayer,
        scene: &Scene,
        clock: Option<&GameClock>,
    ) -> Result<(), String> {
        self.apply_aim_request(player);
        let requests = self.ui.take_transfer_requests();
        if !requests.is_empty() {
            let mut failure = None;
            for request in requests {
                match player.transfer_inventory_handle(
                    scene,
                    clock,
                    request.item,
                    request.source,
                    request.destination,
                ) {
                    Ok(outcome) => log::debug!("Lua inventory transfer: {outcome:?}"),
                    Err(error) => {
                        failure = Some(error);
                        break;
                    }
                }
            }
            // A preceding request may have succeeded even if a later one failed.
            self.refresh(player.inventory_snapshot(scene, clock)?)?;
            if let Some(error) = failure {
                return Err(error);
            }
        }
        Ok(())
    }

    pub fn apply_aim_request(&self, player: &mut DesktopPlayer) {
        if self.ui.take_nullify_aiming() {
            let p = &mut player.controller.player;
            p.force_aim = false;
            p.charging = false;
            p.aiming = false;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn original_mouse_layout() {
        let [player, loot] = inventory_rects(1280, 720);
        assert_eq!(
            (player.x, player.width, player.height),
            (213.0, 427.0, 240.0)
        );
        assert_eq!(loot.x, 640.0);
        let [player, _] = inventory_rects(600, 800);
        assert_eq!(
            (player.x, player.width, player.height),
            (12.0, 288.0, 200.0)
        );
    }
}
