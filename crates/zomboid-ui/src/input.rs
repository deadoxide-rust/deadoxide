//! Clickable 2D HUD hit-testing and gameplay command dispatch.
use crate::hud::{
    char_tab_rect, charcreate_back_rect, charcreate_occupation_rect, charcreate_play_rect,
    charcreate_random_rect, craft_action_button_rect, craft_button_rect, health_button_rect,
    inventory_button_rect, inventory_item_rect, load_back_rect, load_play_rect, loot_item_rect,
    map_button_rect, newgame_back_rect, newgame_next_rect, newgame_playstyle_rect,
    options_back_rect, options_tab_rect, sandbox_category_rect, title_continue_rect,
    title_load_rect, title_options_rect, title_solo_rect, watch_speed_rect, worldmap_close_rect,
    INV_MAX_ROWS, PANEL_X,
};
use crate::UiState;
use zomboid_game::{GameCommand, GameSnapshot};

/// Result of hit-testing a screen-space pointer coordinate `(x, y)` against the active HUD.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum UiHitAction {
    None,
    ToggleHealth,
    ToggleInventory,
    ToggleCrafting,
    ToggleMap,
    SelectCharTab(usize),
    SelectOptionsTab(usize),
    CraftSelected,
    TitleContinue,
    TitleLoad,
    TitleSolo,
    TitleOptions,
    SelectPlaystyle(usize),
    NewGameBack,
    NewGameNext,
    SelectSandboxCategory(usize),
    SandboxBack,
    SandboxNext,
    SelectOccupation(usize),
    CharCreateRandom,
    CharCreateBack,
    CharCreatePlay,
    LoadBack,
    LoadPlay,
    CloseWorldMap,
    CycleSpeed,
    InventoryItem {
        slot: usize,
    },
    LootItem {
        container_id: String,
        item_index: usize,
    },
    OptionsBack,
}

/// Hit-test a screen-space coordinate `(x, y)` against the current HUD layout.
pub fn hit_test(
    viewport: (u32, u32),
    snap: &GameSnapshot,
    state: &UiState,
    x: f32,
    y: f32,
) -> UiHitAction {
    let vw = viewport.0.max(320) as f32;
    let vh = viewport.1.max(240) as f32;

    // Character Creation screen intercepts all clicks while visible.
    if state.show_char_creation {
        for idx in 0..10 {
            if charcreate_occupation_rect(vw, vh, idx).contains(x, y) {
                return UiHitAction::SelectOccupation(idx);
            }
        }
        if charcreate_random_rect(vw, vh).contains(x, y) {
            return UiHitAction::CharCreateRandom;
        }
        if charcreate_back_rect(vw, vh).contains(x, y) {
            return UiHitAction::CharCreateBack;
        }
        if charcreate_play_rect(vw, vh).contains(x, y) {
            return UiHitAction::CharCreatePlay;
        }
        return UiHitAction::None;
    }

    // Sandbox Options screen intercepts all clicks while visible.
    if state.show_sandbox_screen {
        for idx in 0..8 {
            if sandbox_category_rect(vw, vh, idx).contains(x, y) {
                return UiHitAction::SelectSandboxCategory(idx);
            }
        }
        if load_back_rect(vw, vh).contains(x, y) {
            return UiHitAction::SandboxBack;
        }
        if load_play_rect(vw, vh).contains(x, y) {
            return UiHitAction::SandboxNext;
        }
        return UiHitAction::None;
    }

    // New Game playstyle screen intercepts all clicks while visible.
    if state.show_newgame_screen {
        for idx in 0..4 {
            if newgame_playstyle_rect(vw, vh, idx).contains(x, y) {
                return UiHitAction::SelectPlaystyle(idx);
            }
        }
        if newgame_back_rect(vw, vh).contains(x, y) {
            return UiHitAction::NewGameBack;
        }
        if newgame_next_rect(vw, vh).contains(x, y) {
            return UiHitAction::NewGameNext;
        }
        return UiHitAction::None;
    }

    // Load Game screen intercepts all clicks while visible.
    if state.show_load_screen {
        if load_back_rect(vw, vh).contains(x, y) {
            return UiHitAction::LoadBack;
        }
        if load_play_rect(vw, vh).contains(x, y) {
            return UiHitAction::LoadPlay;
        }
        return UiHitAction::None;
    }

    // Fullscreen WorldMap intercepts all clicks while visible.
    if state.show_worldmap {
        if worldmap_close_rect(vw, vh).contains(x, y) {
            return UiHitAction::CloseWorldMap;
        }
        return UiHitAction::None;
    }

    // Title screen intercepts all clicks while visible.
    if state.show_title_screen {
        if title_continue_rect().contains(x, y) {
            return UiHitAction::TitleContinue;
        }
        if title_load_rect().contains(x, y) {
            return UiHitAction::TitleLoad;
        }
        if title_solo_rect().contains(x, y) {
            return UiHitAction::TitleSolo;
        }
        if title_options_rect().contains(x, y) {
            return UiHitAction::TitleOptions;
        }
        return UiHitAction::None;
    }

    // Options modal intercepts all clicks while visible.
    if state.show_options {
        for idx in 0..6 {
            if options_tab_rect(vw, vh, idx).contains(x, y) {
                return UiHitAction::SelectOptionsTab(idx);
            }
        }
        if options_back_rect(vw, vh).contains(x, y) {
            return UiHitAction::OptionsBack;
        }
        return UiHitAction::None;
    }

    // Left rail buttons (ISEquippedItem.lua)
    if health_button_rect().contains(x, y) {
        return UiHitAction::ToggleHealth;
    }
    if inventory_button_rect().contains(x, y) {
        return UiHitAction::ToggleInventory;
    }
    if craft_button_rect().contains(x, y) {
        return UiHitAction::ToggleCrafting;
    }
    if map_button_rect().contains(x, y) {
        return UiHitAction::ToggleMap;
    }

    // Digital watch speed strip
    if watch_speed_rect(vw).contains(x, y) {
        return UiHitAction::CycleSpeed;
    }

    // ISCharacterInfoWindow tabs (Info | Health | Skills | Protection)
    if state.show_health && !state.show_inventory {
        for idx in 0..4 {
            if char_tab_rect(PANEL_X, 256.0, idx).contains(x, y) {
                return UiHitAction::SelectCharTab(idx);
            }
        }
    }

    // ISHandCraftWindow CRAFT (B) button
    if state.show_crafting && craft_action_button_rect(state).contains(x, y) {
        return UiHitAction::CraftSelected;
    }

    // Inventory & nearby Loot container item rows
    if state.show_inventory {
        let inv_count = snap.player.inventory.items.len().min(INV_MAX_ROWS);
        for row in 0..inv_count {
            if inventory_item_rect(row).contains(x, y) {
                return UiHitAction::InventoryItem { slot: row };
            }
        }
        if let Some(loot) = snap.containers.first() {
            let loot_count = loot.items.len().min(INV_MAX_ROWS);
            for row in 0..loot_count {
                if loot_item_rect(row).contains(x, y) {
                    return UiHitAction::LootItem {
                        container_id: loot.id.clone(),
                        item_index: row,
                    };
                }
            }
        }
    }

    UiHitAction::None
}

/// Handle a pointer click at `(x, y)`, mutating `state` for UI toggles and returning any
/// [`GameCommand`]s to dispatch to the simulation.
pub fn handle_click(
    viewport: (u32, u32),
    snap: &GameSnapshot,
    state: &mut UiState,
    x: f32,
    y: f32,
    right_button: bool,
) -> Vec<GameCommand> {
    handle_click_with_action(viewport, snap, state, x, y, right_button).1
}

/// Same as [`handle_click`], also returning the matched [`UiHitAction`] (useful for shell-level
/// actions).
pub fn handle_click_with_action(
    viewport: (u32, u32),
    snap: &GameSnapshot,
    state: &mut UiState,
    x: f32,
    y: f32,
    right_button: bool,
) -> (UiHitAction, Vec<GameCommand>) {
    let action = hit_test(viewport, snap, state, x, y);
    let mut cmds = Vec::new();

    match &action {
        UiHitAction::None => {}
        UiHitAction::ToggleHealth => {
            state.show_health = !state.show_health;
        }
        UiHitAction::ToggleInventory => {
            state.show_inventory = !state.show_inventory;
        }
        UiHitAction::ToggleCrafting => {
            state.show_crafting = !state.show_crafting;
        }
        UiHitAction::ToggleMap => {
            state.show_minimap = !state.show_minimap;
        }
        UiHitAction::SelectCharTab(idx) => {
            state.char_tab = (*idx).min(3);
        }
        UiHitAction::SelectOptionsTab(idx) => {
            state.options_tab = (*idx).min(5);
        }
        UiHitAction::TitleContinue => {
            state.show_title_screen = false;
        }
        UiHitAction::TitleLoad => {
            state.show_title_screen = false;
            state.show_load_screen = true;
        }
        UiHitAction::TitleSolo => {
            state.show_title_screen = false;
            state.show_newgame_screen = true;
        }
        UiHitAction::SelectPlaystyle(idx) => {
            state.selected_playstyle = (*idx).min(3);
        }
        UiHitAction::NewGameBack => {
            state.show_newgame_screen = false;
            state.show_title_screen = true;
        }
        UiHitAction::NewGameNext => {
            state.show_newgame_screen = false;
            if state.selected_playstyle == 3 {
                state.show_sandbox_screen = true;
            } else {
                state.show_char_creation = true;
            }
        }
        UiHitAction::SelectSandboxCategory(idx) => {
            state.sandbox_category = (*idx).min(7);
        }
        UiHitAction::SandboxBack => {
            state.show_sandbox_screen = false;
            state.show_newgame_screen = true;
        }
        UiHitAction::SandboxNext => {
            state.show_sandbox_screen = false;
            state.show_char_creation = true;
        }
        UiHitAction::SelectOccupation(idx) => {
            state.apply_occupation(*idx);
        }
        UiHitAction::CharCreateRandom => {
            let next = (state.selected_occupation + 3) % 10;
            state.apply_occupation(next);
            let names = [
                "Taylor Stallworth",
                "Alex Mercer",
                "Kate Baldspot",
                "Bob Smith",
                "Morgan Reed",
            ];
            state.char_info.name = names[next % names.len()].into();
        }
        UiHitAction::CharCreateBack => {
            state.show_char_creation = false;
            state.show_newgame_screen = true;
        }
        UiHitAction::CharCreatePlay => {
            state.show_char_creation = false;
            state.show_title_screen = false;
        }
        UiHitAction::TitleOptions => {
            state.show_title_screen = false;
            state.show_options = true;
        }
        UiHitAction::LoadBack => {
            state.show_load_screen = false;
            state.show_title_screen = true;
        }
        UiHitAction::LoadPlay => {
            state.show_load_screen = false;
            state.show_title_screen = false;
        }
        UiHitAction::CloseWorldMap => {
            state.show_worldmap = false;
        }
        UiHitAction::CraftSelected => {}
        UiHitAction::CycleSpeed => {
            let next_speed = if snap.paused || snap.speed == 0 {
                1
            } else if snap.speed >= 3 {
                0
            } else {
                snap.speed + 1
            };
            cmds.push(GameCommand::SetSpeed { speed: next_speed });
        }
        UiHitAction::InventoryItem { slot } => {
            if let Some(item) = snap.player.inventory.items.get(*slot) {
                let cat = item.category.to_ascii_lowercase();
                if cat.contains("weapon") {
                    if right_button && item.equipped {
                        cmds.push(GameCommand::EquipPrimary { slot: None });
                    } else {
                        cmds.push(GameCommand::EquipPrimary { slot: Some(*slot) });
                    }
                } else if cat.contains("food")
                    || cat.contains("firstaid")
                    || cat.contains("first aid")
                    || cat.contains("medical")
                {
                    cmds.push(GameCommand::UseItem { slot: *slot });
                }
            }
        }
        UiHitAction::LootItem {
            container_id,
            item_index,
        } => {
            cmds.push(GameCommand::TransferItem {
                from_container: container_id.clone(),
                to_container: "player".to_string(),
                item_index: *item_index,
            });
        }
        UiHitAction::OptionsBack => {
            state.show_options = false;
        }
    }

    (action, cmds)
}
