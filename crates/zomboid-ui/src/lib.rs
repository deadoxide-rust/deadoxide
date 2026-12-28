//! `zomboid-ui`: 1:1 Project Zomboid HUD, moodles, inventory, health panel, context menu, and
//! `wgpu` 2D overlay renderer.
pub mod assets;
pub mod bmfont;
pub mod font;
pub mod hud;
pub mod input;
pub mod renderer;

pub use assets::{SpriteUv, UiAssets};
pub use bmfont::{BmFont, BmGlyph};
pub use hud::{build_hud, build_hud_with_assets, HudDrawList, UiQuad, UiRect};
pub use input::{handle_click, handle_click_with_action, hit_test, UiHitAction};
pub use renderer::UiRenderer;

use zomboid_game::{GameCommand, GameSnapshot};

/// Building footprint projected onto the HUD WorldMap minimap.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MinimapBuilding {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
    pub visited: bool,
}

/// Live WorldMap minimap payload sourced from `IsoMetaGrid`, `vehicles.db`, and live zombies.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct MinimapData {
    pub buildings: Vec<MinimapBuilding>,
    pub vehicles: Vec<(f32, f32)>,
    pub zombies: Vec<(f32, f32)>,
}

/// Lightweight summary of an available B42 `CraftRecipe` for `ISHandCraftWindow`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CraftRecipeSummary {
    pub name: String,
    pub detail: String,
}

/// Real survivor profile, skills, and clothing protection data for `ISCharacterInfoWindow`.
#[derive(Clone, Debug, PartialEq)]
pub struct CharacterInfoData {
    pub name: String,
    pub profession: String,
    pub weight_kg: f32,
    pub hours_survived: f32,
    pub zombie_kills: u32,
    /// `(perk_name, level 0..=10)`
    pub skills: Vec<(String, u8)>,
    /// `(body_part, bite_pct, scratch_pct)`
    pub protection: Vec<(String, u8, u8)>,
}

impl Default for CharacterInfoData {
    fn default() -> Self {
        Self {
            name: "Taylor Stallworth".into(),
            profession: "Unemployed".into(),
            weight_kg: 80.0,
            hours_survived: 2.5,
            zombie_kills: 0,
            skills: vec![
                ("Fitness".into(), 5),
                ("Strength".into(), 5),
                ("Sprinting".into(), 1),
                ("Carpentry".into(), 2),
                ("First Aid".into(), 1),
                ("Tailoring".into(), 1),
                ("Mechanics".into(), 1),
                ("Aiming".into(), 1),
            ],
            protection: vec![
                ("Head".into(), 0, 0),
                ("Neck".into(), 0, 0),
                ("Torso".into(), 10, 20),
                ("Hands".into(), 0, 0),
                ("Legs".into(), 15, 25),
                ("Feet".into(), 20, 35),
            ],
        }
    }
}

/// Summary of a saved game folder on disk for 1:1 `LoadGameScreen.lua`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SaveSlotSummary {
    pub folder: String,
    pub mode: String,
    pub survivor_name: String,
    pub map_name: String,
    pub version: String,
}

/// UI visibility state owned by the client shell.
#[derive(Clone, Debug)]
pub struct UiState {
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
    pub selected_playstyle: usize,
    pub sandbox_category: usize,
    pub selected_occupation: usize,
    /// Active tab in `ISCharacterInfoWindow`: `0=Info`, `1=Health`, `2=Skills`, `3=Protection`.
    pub char_tab: usize,
    /// Active tab in `MainOptions`: `0=Display`, `1=Audio`, `2=Key Bindings`, `3=Controller`, `4=UI`, `5=Accessibility`.
    pub options_tab: usize,
    pub toast_message: Option<String>,
    pub minimap: MinimapData,
    pub craft_recipes: Vec<CraftRecipeSummary>,
    pub char_info: CharacterInfoData,
    pub save_slots: Vec<SaveSlotSummary>,
}

impl UiState {
    /// Apply one of the 10 PZ B42 occupations (`0..10`), updating `profession` and `MAJOR SKILLS`.
    pub fn apply_occupation(&mut self, idx: usize) {
        let i = idx.min(9);
        self.selected_occupation = i;
        let (prof, fit, strg, spr, carp, fa, tail, mech, aim): (
            &str,
            u8,
            u8,
            u8,
            u8,
            u8,
            u8,
            u8,
            u8,
        ) = match i {
            1 => ("Fire Officer", 6, 6, 2, 1, 1, 1, 1, 1),
            2 => ("Police Officer", 5, 5, 1, 1, 1, 1, 1, 4),
            3 => ("Park Ranger", 5, 5, 2, 2, 1, 1, 1, 1),
            4 => ("Construction Worker", 5, 6, 1, 3, 1, 1, 1, 1),
            5 => ("Carpenter", 5, 5, 1, 5, 1, 1, 1, 1),
            6 => ("Burglar", 5, 5, 3, 1, 1, 1, 2, 1),
            7 => ("Doctor", 5, 5, 1, 1, 4, 1, 1, 1),
            8 => ("Veteran", 5, 5, 1, 1, 1, 1, 1, 3),
            9 => ("Mechanic", 5, 5, 1, 1, 1, 1, 4, 1),
            _ => ("Unemployed", 5, 5, 1, 2, 1, 1, 1, 1),
        };
        self.char_info.profession = prof.into();
        self.char_info.skills = vec![
            ("Fitness".into(), fit),
            ("Strength".into(), strg),
            ("Sprinting".into(), spr),
            ("Carpentry".into(), carp),
            ("First Aid".into(), fa),
            ("Tailoring".into(), tail),
            ("Mechanics".into(), mech),
            ("Aiming".into(), aim),
        ];
    }
}

impl Default for UiState {
    fn default() -> Self {
        Self {
            show_inventory: false,
            show_health: false,
            show_main_menu: false,
            show_options: false,
            show_title_screen: false,
            show_load_screen: false,
            show_newgame_screen: false,
            show_sandbox_screen: false,
            show_char_creation: false,
            show_worldmap: false,
            show_crafting: false,
            show_minimap: false,
            selected_playstyle: 0,
            sandbox_category: 0,
            selected_occupation: 0,
            char_tab: 1,
            options_tab: 1,
            toast_message: None,
            minimap: MinimapData::default(),
            craft_recipes: Vec::new(),
            char_info: CharacterInfoData::default(),
            save_slots: Vec::new(),
        }
    }
}

/// Format a concise status line for window title / headless overlay diagnostics.
pub fn status_summary(snap: &GameSnapshot) -> String {
    let h = snap.time.time_of_day.floor() as i32;
    let m = ((snap.time.time_of_day - h as f32) * 60.0).floor() as i32;
    let alive_z = snap
        .zombies
        .iter()
        .filter(|z| z.state != zomboid_game::ZombieStateKind::Dead)
        .count();
    format!(
        "HP {:.0} | {:02}:{:02} | Zombies {} | Items {}",
        snap.player.health,
        h,
        m,
        alive_z,
        snap.player.inventory.items.len()
    )
}

/// Placeholder hook for UI-emitted gameplay commands (inventory click, eat, bandage, menu actions).
pub fn drain_commands(_state: &mut UiState) -> Vec<GameCommand> {
    Vec::new()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;
    use zomboid_game::{
        ClimateSnapshot, ContainerSnapshot, ItemSnapshot, MoodleSnapshot, PlayerSnapshot,
        TimeSnapshot,
    };

    fn sample_snapshot() -> GameSnapshot {
        GameSnapshot {
            tick: 120,
            speed: 2,
            paused: false,
            time: TimeSnapshot {
                day: 9,
                month: 7,
                year: 1993,
                time_of_day: 9.5, // 09:30
                world_age_hours: 2.5,
                nights_survived: 0,
            },
            climate: ClimateSnapshot {
                ambient_light: 1.0,
                temperature_c: 22.4,
                rain_intensity: 0.0,
                fog_intensity: 0.0,
                wind_intensity: 0.1,
            },
            player: PlayerSnapshot {
                x: 10.0,
                y: 10.0,
                z: 0,
                facing_x: 0.0,
                facing_y: 1.0,
                moving: false,
                sprinting: false,
                sneaking: false,
                aiming: false,
                attacking: false,
                attack_cooldown: 0,
                dead: false,
                health: 86.0,
                endurance: 0.72,
                fatigue: 0.15,
                hunger: 0.45,
                thirst: 0.65,
                panic: 0.30,
                stress: 0.10,
                body_temp_c: 37.0,
                equipped_primary: Some("Baseball Bat".into()),
                moodles: vec![
                    MoodleSnapshot {
                        id: "Hungry".into(),
                        level: 2,
                    },
                    MoodleSnapshot {
                        id: "Thirst".into(),
                        level: 3,
                    },
                    MoodleSnapshot {
                        id: "Endurance".into(),
                        level: 1,
                    },
                    MoodleSnapshot {
                        id: "Panic".into(),
                        level: 4,
                    },
                ],
                inventory: ContainerSnapshot {
                    id: "player".into(),
                    label: "Inventory".into(),
                    x: 10,
                    y: 10,
                    z: 0,
                    capacity: 15.0,
                    weight: 3.4,
                    items: vec![
                        ItemSnapshot {
                            id: 1,
                            full_type: "Base.BaseballBat".into(),
                            name: "Baseball Bat".into(),
                            category: "Weapon".into(),
                            weight: 2.0,
                            condition: 12,
                            condition_max: 15,
                            count: 1,
                            equipped: true,
                        },
                        ItemSnapshot {
                            id: 2,
                            full_type: "Base.Bandage".into(),
                            name: "Bandage".into(),
                            category: "Medical".into(),
                            weight: 0.2,
                            condition: 1,
                            condition_max: 1,
                            count: 3,
                            equipped: false,
                        },
                    ],
                },
            },
            zombies: Vec::new(),
            containers: Vec::new(),
            sound_events: Vec::new(),
        }
    }

    #[test]
    fn font_atlas_has_expected_dimensions_and_pixels() {
        let rgba = font::build_atlas_rgba();
        assert_eq!(rgba.len(), (font::ATLAS_W * font::ATLAS_H * 4) as usize);
        // Space (index 0) is blank; 'A' and '°' have lit pixels.
        let lit_pixels = rgba
            .as_chunks::<4>()
            .0
            .iter()
            .filter(|px| px[3] == 255)
            .count();
        assert!(lit_pixels > 500, "expected glyph pixels in atlas");
        let uv_deg = font::glyph_uv('°');
        assert!(uv_deg[2] > uv_deg[0] && uv_deg[3] > uv_deg[1]);
    }

    #[test]
    fn hud_renders_watch_moodles_hotbar_and_left_rail() {
        let snap = sample_snapshot();
        let state = UiState::default();
        let dl = build_hud((1280, 720), &snap, &state);

        assert!(dl.rect_quad_count() > 20);
        assert!(dl.glyph_quad_count() > 50);

        // The clock is zombie.ui.Clock (drawn by the client, oracle `clock`): this list carries no clock text, only the
        // speed strip (PLACEHOLDER for SpeedControls)
        assert!(!dl
            .texts
            .iter()
            .any(|t| t == "09:30" || t == "09/07" || t == "22.4°C"));
        assert!(dl.texts.iter().any(|t| t == ">>"));

        // Moodle badges & tags
        assert!(dl.texts.iter().any(|t| t == "HNG"));
        assert!(dl.texts.iter().any(|t| t == "THR"));
        assert!(dl.texts.iter().any(|t| t == "END"));
        assert!(dl.texts.iter().any(|t| t == "PNC"));
        assert!(dl.texts.iter().any(|t| t == "Hungry L2"));
        assert!(dl.texts.iter().any(|t| t == "Panic L4"));

        // Authentic 1:1 ISHotbar quick-attach belt slots (1..5)
        assert!(dl.texts.iter().any(|t| t == "1"));
        assert!(dl.texts.iter().any(|t| t == "Baseb.."));
        assert!(dl.texts.iter().any(|t| t == "Holster"));

        // Panels hidden by default
        assert!(!dl.texts.iter().any(|t| t == "INVENTORY"));
        assert!(!dl.texts.iter().any(|t| t == "HEALTH"));
    }

    #[test]
    fn collapsible_inventory_and_health_panels_emit_items_and_vitals() {
        let snap = sample_snapshot();
        let state = UiState {
            show_inventory: true,
            show_health: true,
            show_main_menu: false,
            ..UiState::default()
        };
        let dl_closed = build_hud((1280, 720), &snap, &UiState::default());
        let dl_open = build_hud((1280, 720), &snap, &state);

        assert!(dl_open.quads.len() > dl_closed.quads.len());
        assert!(dl_open.texts.iter().any(|t| t == "INVENTORY"));
        assert!(dl_open.texts.iter().any(|t| t == "3.4/15.0"));
        assert!(dl_open.texts.iter().any(|t| t.contains("[E] Baseball Bat")));
        assert!(dl_open.texts.iter().any(|t| t.contains("Bandage x3")));

        assert!(dl_open.texts.iter().any(|t| t == "HEALTH"));
        assert!(dl_open.texts.iter().any(|t| t == "Healthy"));
        assert!(dl_open.texts.iter().any(|t| t == "HP: 86/100"));
        assert!(dl_open.texts.iter().any(|t| t == "Body Temp: 37.0°C"));
    }

    #[test]
    fn paused_speed_and_dead_banner_render_properly() {
        let mut snap = sample_snapshot();
        snap.paused = true;
        snap.player.dead = true;
        snap.player.health = 0.0;
        snap.player.equipped_primary = None;
        snap.player.inventory.items.clear();

        let state = UiState {
            show_inventory: true,
            show_health: true,
            show_main_menu: false,
            ..UiState::default()
        };
        let dl = build_hud((1280, 720), &snap, &state);

        assert!(dl.texts.iter().any(|t| t == "||"));
        assert!(dl.texts.iter().any(|t| t == "Back"));
        assert!(dl.texts.iter().any(|t| t == "(Empty)"));
        assert!(dl.texts.iter().any(|t| t == "Deceased"));
        assert!(dl.texts.iter().any(|t| t == "YOU DIED"));
    }

    #[test]
    fn status_summary_and_drain_commands_stay_compatible() {
        let snap = sample_snapshot();
        let summary = status_summary(&snap);
        assert!(summary.contains("HP 86"));
        assert!(summary.contains("09:30"));
        assert!(summary.contains("Items 2"));

        let mut state = UiState::default();
        assert!(drain_commands(&mut state).is_empty());
    }

    #[test]
    fn bmfont_parses_angelcode_text_format() {
        let sample_fnt = r#"
info face="Noto Sans SemiBold" size=29 bold=0 italic=0 charset="" unicode=1
common lineHeight=29 base=22 scaleW=512 scaleH=512 pages=1 packed=0
page id=0 file="zomboidMedium_0.png"
chars count=2
char id=65 x=10 y=20 width=14 height=16 xoffset=1 yoffset=6 xadvance=15 page=0 chnl=15
char id=66 x=26 y=20 width=12 height=16 xoffset=1 yoffset=6 xadvance=13 page=0 chnl=15
"#;
        let font = BmFont::parse_fnt(sample_fnt).expect("parse sample fnt");
        assert_eq!(font.name, "Noto Sans SemiBold");
        assert_eq!(font.line_height, 29);
        assert_eq!(font.base, 22);
        assert_eq!(font.page_file, "zomboidMedium_0.png");
        let ga = font.glyph('A').expect("glyph A");
        assert_eq!(ga.x, 10);
        assert_eq!(ga.y, 20);
        assert_eq!(ga.width, 14);
        assert_eq!(ga.xadvance, 15);
        assert!(font.measure_text("AB", 1.5) > 0.0);
    }

    #[test]
    fn real_pz_assets_and_bmfont_load_when_media_present() {
        let game_root = Path::new("/Users/lakomoor/ported/ProjectZomboid");
        if !game_root.join("media/ui").is_dir() {
            return;
        }

        let assets = UiAssets::load_from_game_root(game_root).expect("load real PZ UI assets");
        assert!(
            assets.loaded_sprite_count() >= 30,
            "expected >=30 real PZ UI sprites, got {}",
            assets.loaded_sprite_count()
        );
        for d in 0..=9 {
            assert!(assets.clock_digit(d).is_some(), "missing clock digit {d}");
        }
        assert!(assets.clock_colon().is_some(), "missing clock colon");
        assert!(assets.moodle_icon("Panic").is_some());
        assert!(assets.moodle_icon("Hungry").is_some());
        assert!(assets.moodle_icon("Thirst").is_some());
        assert!(assets.moodle_icon("Endurance").is_some());
        assert!(assets.moodle_bg_solid().is_some());
        assert!(assets.moodle_bg_outline().is_some());
        assert!(assets.sprite("rail_heart_on").is_some());
        assert!(assets.sprite("rail_inv_on").is_some());

        let bm = assets.bmfont.as_ref().expect("expected real PZ BMFont");
        assert!(bm.glyphs.len() > 100);
        assert!(bm.glyph('A').is_some());

        // Verify HUD renders real sprites + BMFont glyphs when assets are provided.
        let snap = sample_snapshot();
        let state = UiState {
            show_inventory: true,
            show_health: true,
            show_main_menu: false,
            ..UiState::default()
        };
        let dl = build_hud_with_assets((1280, 720), &snap, &state, Some(&assets));
        assert!(
            dl.sprite_quad_count() >= 15,
            "expected real sprite quads for watch/moodles/rail, got {}",
            dl.sprite_quad_count()
        );
        assert!(
            dl.bmfont_glyph_quad_count() > 50,
            "expected BMFont glyph quads, got {}",
            dl.bmfont_glyph_quad_count()
        );
    }

    #[test]
    fn clickable_ui_hit_testing_and_commands() {
        let mut snap = sample_snapshot();
        snap.player.inventory.items.push(ItemSnapshot {
            id: 3,
            full_type: "Base.Apple".into(),
            name: "Apple".into(),
            category: "Food".into(),
            weight: 0.2,
            condition: 1,
            condition_max: 1,
            count: 1,
            equipped: false,
        });
        snap.containers.push(ContainerSnapshot {
            id: "crate_1".into(),
            label: "Wooden Crate".into(),
            x: 11,
            y: 10,
            z: 0,
            capacity: 50.0,
            weight: 1.5,
            items: vec![ItemSnapshot {
                id: 99,
                full_type: "Base.WaterBottleFull".into(),
                name: "Water Bottle".into(),
                category: "Food".into(),
                weight: 0.8,
                condition: 1,
                condition_max: 1,
                count: 1,
                equipped: false,
            }],
        });

        let vp = (1280, 720);
        let mut state = UiState::default();

        // 1. Left-rail HP & INV toggles
        let (hx, hy) = hud::health_button_rect().center();
        assert!(handle_click(vp, &snap, &mut state, hx, hy, false).is_empty());
        assert!(state.show_health);
        let (ix, iy) = hud::inventory_button_rect().center();
        assert!(handle_click(vp, &snap, &mut state, ix, iy, false).is_empty());
        assert!(state.show_inventory);

        // 2. Watch speed strip cycles SetSpeed (snap.speed == 2 -> 3)
        let (sx, sy) = hud::watch_speed_rect(vp.0 as f32).center();
        let cmds = handle_click(vp, &snap, &mut state, sx, sy, false);
        assert_eq!(cmds.len(), 1);
        assert!(matches!(cmds[0], GameCommand::SetSpeed { speed: 3 }));

        // 3. Inventory row 0 (Weapon, equipped): left click equips slot 0, right click unequips
        let (r0x, r0y) = hud::inventory_item_rect(0).center();
        let cmds = handle_click(vp, &snap, &mut state, r0x, r0y, false);
        assert!(matches!(
            cmds.as_slice(),
            [GameCommand::EquipPrimary { slot: Some(0) }]
        ));
        let cmds = handle_click(vp, &snap, &mut state, r0x, r0y, true);
        assert!(matches!(
            cmds.as_slice(),
            [GameCommand::EquipPrimary { slot: None }]
        ));

        // 4. Inventory row 1 (Medical) & row 2 (Food) emit UseItem
        let (r1x, r1y) = hud::inventory_item_rect(1).center();
        let cmds = handle_click(vp, &snap, &mut state, r1x, r1y, false);
        assert!(matches!(
            cmds.as_slice(),
            [GameCommand::UseItem { slot: 1 }]
        ));
        let (r2x, r2y) = hud::inventory_item_rect(2).center();
        let cmds = handle_click(vp, &snap, &mut state, r2x, r2y, false);
        assert!(matches!(
            cmds.as_slice(),
            [GameCommand::UseItem { slot: 2 }]
        ));

        // 5. Nearby Loot container row 0 emits TransferItem to "player"
        let (lx, ly) = hud::loot_item_rect(0).center();
        let cmds = handle_click(vp, &snap, &mut state, lx, ly, false);
        assert!(matches!(
            cmds.as_slice(),
            [GameCommand::TransferItem {
                from_container,
                to_container,
                item_index: 0,
            }] if from_container == "crate_1" && to_container == "player"
        ));
    }

    #[test]
    fn minimap_renders_buildings_vehicles_and_clips_outside_bounds() {
        let snap = sample_snapshot();
        let mut state = UiState {
            show_minimap: true,
            ..Default::default()
        };
        state.minimap.buildings.push(MinimapBuilding {
            x: 5,
            y: 5,
            w: 12,
            h: 10,
            visited: true,
        });
        // Far away building must be clipped out cleanly
        state.minimap.buildings.push(MinimapBuilding {
            x: 5000,
            y: 5000,
            w: 10,
            h: 10,
            visited: false,
        });
        state.minimap.vehicles.push((14.0, 12.0));
        state.minimap.zombies.push((8.0, 15.0));

        let dl = build_hud((1280, 720), &snap, &state);
        assert!(dl.texts.iter().any(|t| t == "WORLD MAP"));
        assert!(dl.texts.iter().any(|t| t == "10,10"));
        assert!(dl.texts.iter().any(|t| t == "B:2 V:1"));
    }

    #[test]
    fn title_screen_renders_authentic_mainscreen_items() {
        let snap = sample_snapshot();
        let state = UiState {
            show_title_screen: true,
            ..Default::default()
        };
        let dl = build_hud((1280, 720), &snap, &state);
        for item in [
            "CONTINUE", "LOAD", "SOLO", "HOST", "JOIN", "OPTIONS", "MODS", "WORKSHOP", "CREDITS",
            "QUIT", "42.23.0",
        ] {
            assert!(dl.texts.iter().any(|t| t == item), "missing {item}");
        }
    }

    #[test]
    fn options_screen_and_crafting_panel_and_sidebar_clicks_work() {
        let snap = sample_snapshot();
        let vp = (1280, 720);
        let mut state = UiState::default();

        // Sidebar clicks toggle Crafting and World Map
        let (cx, cy) = hud::craft_button_rect().center();
        assert_eq!(
            handle_click_with_action(vp, &snap, &mut state, cx, cy, false).0,
            UiHitAction::ToggleCrafting
        );
        assert!(state.show_crafting);
        let (mx, my) = hud::map_button_rect().center();
        assert_eq!(
            handle_click_with_action(vp, &snap, &mut state, mx, my, false).0,
            UiHitAction::ToggleMap
        );
        assert!(state.show_minimap);

        state.craft_recipes.push(CraftRecipeSummary {
            name: "RipClothing".into(),
            detail: "Ready".into(),
        });
        let dl_craft = build_hud(vp, &snap, &state);
        assert!(dl_craft.texts.iter().any(|t| t == "CRAFTING"));
        assert!(dl_craft.texts.iter().any(|t| t == "RipClothing"));

        // (the pause menu is the original MainScreen.lua now; only the options screen's own back button is tested)
        state.show_options = true;
        let dl_opt = build_hud(vp, &snap, &state);
        assert!(dl_opt.texts.iter().any(|t| t == "AUDIO"));
        assert!(dl_opt.texts.iter().any(|t| t == "Master Volume"));
        let (bx, by) = hud::options_back_rect(vp.0 as f32, vp.1 as f32).center();
        assert_eq!(
            handle_click_with_action(vp, &snap, &mut state, bx, by, false).0,
            UiHitAction::OptionsBack
        );
        assert!(!state.show_options);
    }

    #[test]
    fn char_tabs_options_tabs_craft_button_and_title_continue_work() {
        let snap = sample_snapshot();
        let vp = (1280, 720);
        let mut state = UiState {
            show_title_screen: true,
            ..Default::default()
        };

        // Title CONTINUE dismisses title screen
        let (tx, ty) = hud::title_continue_rect().center();
        assert_eq!(
            handle_click_with_action(vp, &snap, &mut state, tx, ty, false).0,
            UiHitAction::TitleContinue
        );
        assert!(!state.show_title_screen);

        // Character Info tabs: Info (0), Health (1), Skills (2), Protection (3)
        state.show_health = true;
        for (idx, expected) in [(0, "CHARACTER INFO"), (2, "SKILLS"), (3, "PROTECTION")] {
            let (rx, ry) = hud::char_tab_rect(hud::PANEL_X, 256.0, idx).center();
            assert_eq!(
                handle_click_with_action(vp, &snap, &mut state, rx, ry, false).0,
                UiHitAction::SelectCharTab(idx)
            );
            let dl = build_hud(vp, &snap, &state);
            assert!(dl.texts.iter().any(|t| t == expected), "missing {expected}");
        }

        // Crafting CRAFT (B) button hit-test
        state.show_crafting = true;
        let (cx, cy) = hud::craft_action_button_rect(&state).center();
        assert_eq!(
            hit_test(vp, &snap, &state, cx, cy),
            UiHitAction::CraftSelected
        );

        // MainOptions DISPLAY (0) and KEY BINDINGS (2) tabs
        state.show_options = true;
        let (dx, dy) = hud::options_tab_rect(vp.0 as f32, vp.1 as f32, 0).center();
        assert_eq!(
            handle_click_with_action(vp, &snap, &mut state, dx, dy, false).0,
            UiHitAction::SelectOptionsTab(0)
        );
        assert!(build_hud(vp, &snap, &state)
            .texts
            .iter()
            .any(|t| t == "Resolution"));
        let (kx, ky) = hud::options_tab_rect(vp.0 as f32, vp.1 as f32, 2).center();
        assert_eq!(
            handle_click_with_action(vp, &snap, &mut state, kx, ky, false).0,
            UiHitAction::SelectOptionsTab(2)
        );
        assert!(build_hud(vp, &snap, &state)
            .texts
            .iter()
            .any(|t| t == "B42 Crafting"));
    }

    #[test]
    fn worldmap_fullscreen_and_load_game_screen_work() {
        let snap = sample_snapshot();
        let vp = (1280, 720);
        // Title -> LOAD -> LoadGameScreen -> PLAY
        let mut state = UiState {
            show_title_screen: true,
            ..Default::default()
        };
        let (lx, ly) = hud::title_load_rect().center();
        assert_eq!(
            handle_click_with_action(vp, &snap, &mut state, lx, ly, false).0,
            UiHitAction::TitleLoad
        );
        assert!(state.show_load_screen);
        let dl_load = build_hud(vp, &snap, &state);
        assert!(dl_load.texts.iter().any(|t| t == "LOAD GAME"));
        assert!(dl_load.texts.iter().any(|t| t == "PLAY"));
        let (px, py) = hud::load_play_rect(vp.0 as f32, vp.1 as f32).center();
        assert_eq!(
            handle_click_with_action(vp, &snap, &mut state, px, py, false).0,
            UiHitAction::LoadPlay
        );
        assert!(!state.show_load_screen);

        // Fullscreen ISWorldMap -> CLOSE (M)
        state.show_worldmap = true;
        let dl_map = build_hud(vp, &snap, &state);
        assert!(dl_map.texts.iter().any(|t| t.contains("WORLD MAP")));
        let (cx, cy) = hud::worldmap_close_rect(vp.0 as f32, vp.1 as f32).center();
        assert_eq!(
            handle_click_with_action(vp, &snap, &mut state, cx, cy, false).0,
            UiHitAction::CloseWorldMap
        );
        assert!(!state.show_worldmap);
    }

    #[test]
    fn newgame_and_char_creation_flow_works() {
        let snap = sample_snapshot();
        let vp = (1280, 720);
        let mut state = UiState {
            show_title_screen: true,
            ..Default::default()
        };

        // Title SOLO -> NewGameScreen -> NEXT -> CharacterCreationMain -> PLAY
        let (sx, sy) = hud::title_solo_rect().center();
        assert_eq!(
            handle_click_with_action(vp, &snap, &mut state, sx, sy, false).0,
            UiHitAction::TitleSolo
        );
        assert!(state.show_newgame_screen);
        assert!(build_hud(vp, &snap, &state)
            .texts
            .iter()
            .any(|t| t == "PLAYSTYLE"));

        let (nx, ny) = hud::newgame_next_rect(vp.0 as f32, vp.1 as f32).center();
        assert_eq!(
            handle_click_with_action(vp, &snap, &mut state, nx, ny, false).0,
            UiHitAction::NewGameNext
        );
        assert!(state.show_char_creation);
        let dl_cc = build_hud(vp, &snap, &state);
        assert!(dl_cc.texts.iter().any(|t| t == "OCCUPATIONS"));
        assert!(dl_cc.texts.iter().any(|t| t == "MAJOR SKILLS"));

        let (px, py) = hud::charcreate_play_rect(vp.0 as f32, vp.1 as f32).center();
        assert_eq!(
            handle_click_with_action(vp, &snap, &mut state, px, py, false).0,
            UiHitAction::CharCreatePlay
        );
        assert!(!state.show_char_creation);
    }

    #[test]
    fn sandbox_options_and_occupation_selection_and_toast_work() {
        let snap = sample_snapshot();
        let vp = (1280, 720);
        let mut state = UiState {
            show_newgame_screen: true,
            ..Default::default()
        };

        // Pick CUSTOM SANDBOX (3) -> NEXT opens SandboxOptionsScreen
        let (sx, sy) = hud::newgame_playstyle_rect(vp.0 as f32, vp.1 as f32, 3).center();
        assert_eq!(
            handle_click_with_action(vp, &snap, &mut state, sx, sy, false).0,
            UiHitAction::SelectPlaystyle(3)
        );
        let (nx, ny) = hud::newgame_next_rect(vp.0 as f32, vp.1 as f32).center();
        assert_eq!(
            handle_click_with_action(vp, &snap, &mut state, nx, ny, false).0,
            UiHitAction::NewGameNext
        );
        assert!(state.show_sandbox_screen);

        // Switch sandbox category to World (1) -> NEXT opens CharacterCreationMain
        let (cx, cy) = hud::sandbox_category_rect(vp.0 as f32, vp.1 as f32, 1).center();
        assert_eq!(
            handle_click_with_action(vp, &snap, &mut state, cx, cy, false).0,
            UiHitAction::SelectSandboxCategory(1)
        );
        assert!(build_hud(vp, &snap, &state)
            .texts
            .iter()
            .any(|t| t == "Basements (B42)"));
        assert_eq!(
            handle_click_with_action(vp, &snap, &mut state, nx, ny, false).0,
            UiHitAction::SandboxNext
        );
        assert!(state.show_char_creation);

        // Select Carpenter (5) -> Carpentry level becomes 5; click RANDOM -> changes occupation
        let (ox, oy) = hud::charcreate_occupation_rect(vp.0 as f32, vp.1 as f32, 5).center();
        assert_eq!(
            handle_click_with_action(vp, &snap, &mut state, ox, oy, false).0,
            UiHitAction::SelectOccupation(5)
        );
        assert_eq!(state.char_info.profession, "Carpenter");
        assert!(state
            .char_info
            .skills
            .iter()
            .any(|(k, v)| k == "Carpentry" && *v == 5));
        let (rx, ry) = hud::charcreate_random_rect(vp.0 as f32, vp.1 as f32).center();
        assert_eq!(
            handle_click_with_action(vp, &snap, &mut state, rx, ry, false).0,
            UiHitAction::CharCreateRandom
        );
        assert_ne!(state.selected_occupation, 5);
    }
}
