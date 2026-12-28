//! zombie.core.SurvivalGuideEntry: the survival guide's entries, registered in `Registries.SURVIVAL_GUIDE_ENTRY` in
//! the order of the class's static fields (Registry.values: registration order).

/// One `registerBase(id, subCategory, keys, joypadKeys)` call: (id, subCategory, keys, joypadKeys).
pub type EntrySpec = (
    &'static str,
    Option<&'static str>,
    &'static [&'static str],
    &'static [&'static str],
);

/// The static fields' `registerBase` calls, in order (the one- and two-argument forms have empty key lists).
pub const ENTRIES: &[EntrySpec] = &[
    // MOVEMENT
    ("movement", None, &[], &[]),
    // MOVEMENT_WALKING_RUNNING
    (
        "walkingrunning",
        Some("movement"),
        &["Forward", "Left", "Backward", "Right", "Run", "Sprint"],
        &[
            "<JOYPAD:LStick,28,28>",
            "<JOYPAD:RTrigger,28,28>",
            "<JOYPAD:RTrigger,28,28> + <JOYPAD:BButton,28,28>",
        ],
    ),
    // MOVEMENT_CLIMBING
    (
        "climbing",
        Some("movement"),
        &["Interact"],
        &["<JOYPAD:AButton,28,28>"],
    ),
    // MOVEMENT_VAULTING
    (
        "vaulting",
        Some("movement"),
        &["Interact"],
        &["<JOYPAD:AButton,28,28>"],
    ),
    // MOVEMENT_AIMING
    (
        "aiming",
        Some("movement"),
        &["Aim"],
        &["<JOYPAD:LStick,28,28>"],
    ),
    // MOVEMENT_STRAFING
    ("strafing", Some("movement"), &[], &[]),
    // MOVEMENT_SNEAK_FENCE
    (
        "sneak_fence",
        Some("movement"),
        &["Crouch"],
        &["<JOYPAD:LStick,28,28>"],
    ),
    // INVENTORY
    ("inventory", None, &[], &[]),
    // INVENTORY_BACKPACKS
    (
        "backpacks",
        Some("inventory"),
        &["IGUI_Key_LSHIFT", "IGUI_Key_LCONTROL"],
        &["IGUI_Key_LSHIFT", "IGUI_Key_LCONTROL"],
    ),
    // INVENTORY_DOUBLE_CLICK
    ("double_click", Some("inventory"), &[], &[]),
    // INVENTORY_WEIGHT
    ("weight_distribution", Some("inventory"), &[], &[]),
    // INTERACTABLE
    ("interactable", None, &[], &[]),
    // RIGHT_CLICK_INTERACT
    (
        "right_click_interact",
        Some("interactable"),
        &["IGUI_mouse_btn_1"],
        &["<JOYPAD:XButton,28,28>"],
    ),
    // DOORS
    (
        "doors",
        Some("interactable"),
        &["Interact", "IGUI_mouse_btn_0"],
        &["<JOYPAD:AButton,28,28>"],
    ),
    // WINDOWS
    (
        "windows",
        Some("interactable"),
        &["Interact", "Interact"],
        &["<JOYPAD:BButton,28,28>", "<JOYPAD:AButton,28,28>"],
    ),
    // CURTAINS
    (
        "curtains",
        Some("interactable"),
        &["IGUI_Key_LSHIFT", "IGUI_mouse_btn_0"],
        &["<JOYPAD:XButton,28,28>"],
    ),
    // LIGHTS
    (
        "lights",
        Some("interactable"),
        &["IGUI_mouse_btn_0"],
        &["<JOYPAD:AButton,28,28>"],
    ),
    // MAP
    (
        "map",
        Some("interactable"),
        &["Map", "<IMAGE:media/ui/Sidebar/48/Map_On_48.png,35,28>"],
        &[
            "<JOYPAD:DPadRight,28,28>",
            "<IMAGE:media/ui/Sidebar/48/Map_On_48.png,35,28>",
        ],
    ),
    // TELEVISION
    ("television", Some("interactable"), &[], &[]),
    // BAD_GASES
    ("bad_gases", Some("interactable"), &[], &[]),
    // COMBAT
    ("combat", None, &[], &[]),
    // COMBAT_EQUIP_PRIMARY
    (
        "equip_primary",
        Some("combat"),
        &["IGUI_mouse_btn_1"],
        &["<JOYPAD:AButton,28,28>"],
    ),
    // COMBAT_MELEE_ATTACK
    (
        "melee_attack",
        Some("combat"),
        &["Aim", "Attack/Click", "Melee"],
        &[
            "<JOYPAD:RStick,28,28>",
            "<JOYPAD:RTrigger,28,28>",
            "<JOYPAD:RTrigger,28,28>",
        ],
    ),
    // COMBAT_SHOVE
    (
        "shove",
        Some("combat"),
        &["Melee", "Melee"],
        &["<JOYPAD:LTrigger,28,28>", "<JOYPAD:RTrigger,28,28>"],
    ),
    // STEALTH_KILL
    (
        "stealth_kill",
        Some("combat"),
        &["Attack/Click"],
        &["<JOYPAD:RTrigger,28,28>"],
    ),
    // COMBAT_SHOOTING
    (
        "shooting",
        Some("combat"),
        &["Aim", "Attack/Click"],
        &["<JOYPAD:RStick,28,28>", "<JOYPAD:RTrigger,28,28>"],
    ),
    // RELOAD
    (
        "reload",
        Some("combat"),
        &["ReloadWeapon", "IGUI_mouse_btn_1", "ReloadWeapon"],
        &[
            "<JOYPAD:LBumper,28,28>",
            "<JOYPAD:AButton,28,28>",
            "<JOYPAD:LBumper,28,28>",
        ],
    ),
    // ZOMBIE_ATTACKS
    ("zombie_attacks", Some("combat"), &[], &[]),
    // SHOUTING
    (
        "shouting",
        Some("combat"),
        &["Shout"],
        &[
            "<JOYPAD:DPadDown,28,28>",
            "<IMAGE:media/ui/Traits/trait_talkative.png,28,28>",
        ],
    ),
    // HOTBAR
    (
        "hotbar",
        Some("combat"),
        &["IGUI_mouse_btn_1", "IGUI_mouse_btn_0"],
        &["<JOYPAD:AButton,28,28>", "<JOYPAD:DPadLeft,28,28>"],
    ),
    // FENCE_DEFENSE
    ("fence_defense", Some("combat"), &[], &[]),
    // FOOD_AND_WATER
    ("food_and_water", None, &[], &[]),
    // OPEN_CANS
    (
        "open_cans",
        Some("food_and_water"),
        &["IGUI_mouse_btn_1"],
        &["<JOYPAD:XButton,28,28>"],
    ),
    // FOOD_PREPARATION
    (
        "food_preparation",
        Some("food_and_water"),
        &["IGUI_mouse_btn_1"],
        &["<JOYPAD:XButton,28,28>"],
    ),
    // COOKING
    (
        "cooking",
        Some("food_and_water"),
        &["<JOYPAD:XButton,28,28>"],
        &["<JOYPAD:XButton,28,28>"],
    ),
    // LIQUID
    (
        "liquid",
        Some("food_and_water"),
        &[
            "IGUI_mouse_btn_1",
            "<IMAGE:media/ui/survival_guide_spiffo/mood_nauseous.png,28,28>",
        ],
        &[
            "<JOYPAD:XButton,28,28>",
            "<IMAGE:media/ui/survival_guide_spiffo/mood_nauseous.png,28,28>",
        ],
    ),
    // TREAT_WATER
    ("treat_water", Some("food_and_water"), &[], &[]),
    // CHARACTER
    ("character", None, &[], &[]),
    // MOODLES
    (
        "moodles",
        Some("character"),
        &[
            "<IMAGE:media/ui/survival_guide_spiffo/green_status.png,28,28>",
            "<IMAGE:media/ui/survival_guide_spiffo/red_status.png,28,28>",
            "<IMAGE:media/ui/survival_guide_spiffo/mood_dead.png,28,28>",
        ],
        &[
            "<IMAGE:media/ui/survival_guide_spiffo/green_status.png,28,28>",
            "<IMAGE:media/ui/survival_guide_spiffo/red_status.png,28,28>",
            "<IMAGE:media/ui/survival_guide_spiffo/mood_dead.png,28,28>",
        ],
    ),
    // EATING_DRINKING
    (
        "eating_drinking",
        Some("character"),
        &["IGUI_mouse_btn_1"],
        &["<JOYPAD:XButton,28,28>"],
    ),
    // FIRST_AID
    (
        "first_aid",
        Some("character"),
        &[
            "Toggle Health Panel",
            "<IMAGE:media/ui/Sidebar/48/Heart_On_48.png,35,28>",
            "IGUI_mouse_btn_1",
            "<IMAGE:media/ui/survival_guide_spiffo/mood_first_aid.png,28,28>",
        ],
        &[
            "<JOYPAD:Menu,28,28>",
            "<IMAGE:media/ui/Sidebar/48/Heart_On_48.png,35,28>",
            "<JOYPAD:LBumper,28,28>",
            "<JOYPAD:RBumper,28,28>",
            "<JOYPAD:AButton,28,28>",
            "<IMAGE:media/ui/survival_guide_spiffo/mood_first_aid.png,28,28>",
        ],
    ),
    // REST
    (
        "rest",
        Some("character"),
        &[
            "<IMAGE:media/ui/survival_guide_spiffo/mood_sleep.png,28,28>",
            "<IMAGE:media/ui/survival_guide_spiffo/mood_fatigue.png,28,28>",
        ],
        &[
            "<IMAGE:media/ui/survival_guide_spiffo/mood_sleep.png,28,28>",
            "<IMAGE:media/ui/survival_guide_spiffo/mood_fatigue.png,28,28>",
        ],
    ),
    // EXERCISE
    ("exercise", Some("character"), &[], &[]),
    // SKILL_BOOKS
    ("skill_books", Some("character"), &[], &[]),
    // BAD_SMELLS
    (
        "bad_smells",
        Some("character"),
        &["<IMAGE:media/ui/survival_guide_spiffo/mood_nauseous.png,28,28>"],
        &["<IMAGE:media/ui/survival_guide_spiffo/mood_nauseous.png,28,28>"],
    ),
    // CRAFTING
    ("crafting", None, &[], &[]),
    // CRAFTING_MENU
    (
        "crafting_menu",
        Some("crafting"),
        &[
            "Crafting UI",
            "<IMAGE:media/ui/Sidebar/48/Carpentry_On_48.png,35,28>",
            "IGUI_Key_LSHIFT",
            "IGUI_mouse_btn_1",
        ],
        &[
            "<JOYPAD:Menu,28,28>",
            "<IMAGE:media/ui/Sidebar/48/Carpentry_On_48.png,35,28>",
        ],
    ),
    // CRAFTING_INVENTORY
    (
        "crafting_inventory",
        Some("crafting"),
        &["IGUI_mouse_btn_1"],
        &["<JOYPAD:XButton,28,28>"],
    ),
    // CRAFT_ON_SURFACE
    (
        "craft_on_surface",
        Some("crafting"),
        &["<IMAGE:media/ui/Sidebar/48/Carpentry_On_48.png,35,28>"],
        &["<IMAGE:media/ui/Sidebar/48/Carpentry_On_48.png,35,28>"],
    ),
    // SHEET_ROPES
    (
        "sheet_ropes",
        Some("crafting"),
        &["IGUI_mouse_btn_1"],
        &["<JOYPAD:XButton,28,28>"],
    ),
    // BUILD_MENU
    (
        "build_menu",
        Some("crafting"),
        &["<IMAGE:media/ui/Sidebar/48/Build_On_48.png,35,28>"],
        &[
            "<JOYPAD:Menu,28,28>",
            "<IMAGE:media/ui/Sidebar/48/Build_On_48.png,35,28>",
        ],
    ),
    // BARRICADES
    (
        "barricades",
        Some("crafting"),
        &[
            "<IMAGE:media/ui/Sidebar/48/Build_On_48.png,35,28>",
            "IGUI_mouse_btn_1",
        ],
        &[
            "<IMAGE:media/ui/Sidebar/48/Build_On_48.png,35,28>",
            "<JOYPAD:XButton,28,28>",
        ],
    ),
    // BUILD_WALLS
    ("build_walls", Some("crafting"), &[], &[]),
    // CRAFTING_STATION
    ("crafting_station", Some("crafting"), &[], &[]),
    // VEHICLES
    ("vehicles", None, &[], &[]),
    // START_VEHICLE
    (
        "start_vehicle",
        Some("vehicles"),
        &["Forward", "Forward", "Left", "Backward", "Right"],
        &["<JOYPAD:RTrigger,28,28>", "<JOYPAD:LStick,28,28>"],
    ),
    // VEHICLE_RADIAL_MENU
    (
        "vehicle_radial_menu",
        Some("vehicles"),
        &["VehicleRadialMenu"],
        &["<JOYPAD:DPadUp,28,28>", "<JOYPAD:LStick,28,28>"],
    ),
    // GAS_REFILL
    (
        "gas_refill",
        Some("vehicles"),
        &["VehicleRadialMenu"],
        &["<JOYPAD:DPadUp,28,28>", "<JOYPAD:LStick,28,28>"],
    ),
    // MECHANICS_MENU
    (
        "mechanics_menu",
        Some("vehicles"),
        &[
            "Interact",
            "VehicleRadialMenu",
            "<IMAGE:media/ui/vehicles/vehicle_repair.png,28,28>",
        ],
        &[
            "<JOYPAD:AButton,28,28>",
            "<JOYPAD:DPadUp,28,28>",
            "<IMAGE:media/ui/vehicles/vehicle_repair.png,28,28>",
        ],
    ),
    // TRAILERS
    (
        "trailers",
        Some("vehicles"),
        &[
            "VehicleRadialMenu",
            "<IMAGE:media/ui/ZoomIn.png,28,28>",
            "<IMAGE:media/ui/ZoomOut.png,28,28>",
        ],
        &[
            "<JOYPAD:DPadUp,28,28>",
            "<IMAGE:media/ui/ZoomIn.png,28,28>",
            "<IMAGE:media/ui/ZoomOut.png,28,28>",
        ],
    ),
    // VEHICLE_STORAGE
    ("vehicle_storage", Some("vehicles"), &[], &[]),
    // WEATHER
    ("weather", None, &[], &[]),
    // SEASONS_AND_WEATHER
    ("seasons_and_weather", Some("weather"), &[], &[]),
    // TEMPERATURE
    ("temperature", Some("weather"), &[], &[]),
    // FORAGING_MINING
    ("foraging_mining", None, &[], &[]),
    // FORAGING
    (
        "foraging",
        Some("foraging_mining"),
        &["<IMAGE:media/ui/Sidebar/48/Search_On_48.png,35,28>"],
        &[
            "<JOYPAD:Menu,28,28>",
            "<IMAGE:media/ui/Sidebar/48/Search_On_48.png,35,28>",
            "<JOYPAD:AButton,28,28>",
        ],
    ),
    // MINING
    (
        "mining",
        Some("foraging_mining"),
        &["Interact"],
        &["<JOYPAD:RTrigger,28,28>"],
    ),
    // FARMING
    ("farming", None, &[], &[]),
    // OPEN_SEEDS
    (
        "open_seeds",
        Some("farming"),
        &["IGUI_mouse_btn_1"],
        &["<JOYPAD:XButton,28,28>"],
    ),
    // DIG_FURROW
    (
        "dig_furrow",
        Some("farming"),
        &["IGUI_mouse_btn_1"],
        &["<JOYPAD:XButton,28,28>"],
    ),
    // SOW_SEEDS
    (
        "sow_seeds",
        Some("farming"),
        &["IGUI_mouse_btn_1", "Interact"],
        &["<JOYPAD:XButton,28,28>"],
    ),
    // HARVESTING
    (
        "harvesting",
        Some("farming"),
        &["IGUI_mouse_btn_1"],
        &["<JOYPAD:XButton,28,28>"],
    ),
    // RANCHING
    ("ranching", None, &[], &[]),
    // ANIMAL_ZONE
    (
        "animal_zone",
        Some("ranching"),
        &["<IMAGE:media/ui/Sidebar/48/AnimalZone_On_48.png,35,28>"],
        &[
            "<JOYPAD:Menu,28,28>",
            "<IMAGE:media/ui/Sidebar/48/AnimalZone_On_48.png,35,28>",
        ],
    ),
    // ANIMAL_MENU
    (
        "animal_menu",
        Some("ranching"),
        &["AnimalRadialMenu", "IGUI_mouse_btn_1"],
        &["<JOYPAD:XButton,28,28>", "<JOYPAD:DPadUp,28,28>"],
    ),
    // ANIMAL_UPKEEP
    ("animal_upkeep", Some("ranching"), &[], &[]),
    // ANIMAL_STRESS
    ("animal_stress", Some("ranching"), &[], &[]),
    // ANIMAL_ROPE
    (
        "animal_rope",
        Some("ranching"),
        &["IGUI_mouse_btn_1"],
        &["<JOYPAD:XButton,28,28>"],
    ),
    // ANIMAL_HUTCH
    (
        "animal_hutch",
        Some("ranching"),
        &["IGUI_mouse_btn_1"],
        &["<JOYPAD:XButton,28,28>"],
    ),
    // BUTCHERING
    (
        "butchering",
        Some("ranching"),
        &["IGUI_mouse_btn_1"],
        &["<JOYPAD:XButton,28,28>"],
    ),
    // PETTING
    ("petting", Some("ranching"), &[], &[]),
    // FISHING
    ("fishing", None, &[], &[]),
    // FISHING_ZONE
    (
        "fishing_zone",
        Some("fishing"),
        &["IGUI_mouse_btn_1"],
        &["<JOYPAD:XButton,28,28>"],
    ),
    // ADD_BAIT
    (
        "add_bait",
        Some("fishing"),
        &["IGUI_mouse_btn_1"],
        &["<JOYPAD:XButton,28,28>"],
    ),
    // CAST_AND_CATCH
    (
        "cast_and_catch",
        Some("fishing"),
        &["Aim", "Attack/Click", "Attack/Click"],
        &[
            "<JOYPAD:RStick,28,28>",
            "<JOYPAD:RTrigger,28,28>",
            "<JOYPAD:RTrigger,28,28>",
        ],
    ),
    // TRAPPING
    (
        "trapping",
        Some("fishing"),
        &["IGUI_mouse_btn_1", "IGUI_mouse_btn_1"],
        &["<JOYPAD:AButton,28,28>", "<JOYPAD:XButton,28,28>"],
    ),
    // CLEANING
    ("cleaning", None, &[], &[]),
    // BURN_CORPSES
    (
        "burn_corpse",
        Some("cleaning"),
        &["Interact"],
        &["<JOYPAD:AButton,28,28>"],
    ),
    // CLEANING_AREA
    (
        "cleaning_area",
        Some("cleaning"),
        &["IGUI_mouse_btn_1"],
        &["<JOYPAD:XButton,28,28>"],
    ),
    // CLEAN_SELF
    ("clean_self", Some("cleaning"), &[], &[]),
    // LAUNDRY
    ("laundry", Some("cleaning"), &[], &[]),
    // MULTIPLAYER
    ("multiplayer", None, &[], &[]),
    // ACTIVATE_PVP
    (
        "activate_pvp",
        Some("multiplayer"),
        &["<IMAGE:media/ui/Sidebar/48/Safety_Tintable_48.png,35,28>"],
        &["<IMAGE:media/ui/Sidebar/48/Safety_Tintable_48.png,35,28>"],
    ),
    // FACTION_MENU
    (
        "faction_menu",
        Some("multiplayer"),
        &["<IMAGE:media/ui/Sidebar/48/Client_Icon_On_48.png,28,28>"],
        &["<IMAGE:media/ui/Sidebar/48/Client_Icon_On_48.png,28,28>"],
    ),
    // MULTIPLAYER_CHAT
    (
        "multiplayer_chat",
        Some("multiplayer"),
        &["Toggle chat"],
        &["Toggle chat"],
    ),
    // MEDICAL_CHECK
    (
        "medical_check",
        Some("multiplayer"),
        &["IGUI_mouse_btn_1"],
        &["<JOYPAD:XButton,28,28>"],
    ),
];

/// A SurvivalGuideEntry's derived fields (the constructor).
#[derive(Clone, Debug, PartialEq)]
pub struct SurvivalGuideEntry {
    pub id: &'static str,
    /// `"SurvivalGuide_%s_title".formatted(id)`
    pub title: String,
    /// `"SurvivalGuide_%s_description".formatted(id)`
    pub description: String,
    pub keys: &'static [&'static str],
    pub joypad_keys: &'static [&'static str],
    pub thumbnail: String,
    pub video: String,
    pub sub_category: Option<&'static str>,
    pub category_image: Option<String>,
}

impl SurvivalGuideEntry {
    /// zombie.core.SurvivalGuideEntry.<init>(id, subCategory, keys, joypadKeys): with a sub-category
    /// (`!StringUtils.isNullOrEmpty`) a thumbnail and a video; without one a category image and empty thumbnail and
    /// video.
    pub fn new(&(id, sub_category, keys, joypad_keys): &EntrySpec) -> SurvivalGuideEntry {
        let has_sub = sub_category.is_some_and(|s| !s.is_empty());
        SurvivalGuideEntry {
            id,
            title: format!("SurvivalGuide_{id}_title"),
            description: format!("SurvivalGuide_{id}_description"),
            keys,
            joypad_keys,
            thumbnail: if has_sub {
                format!("media/ui/playstyleIcons/{id}.png")
            } else {
                String::new()
            },
            video: if has_sub {
                format!("survival_guide/sg_{id}.bik")
            } else {
                String::new()
            },
            sub_category,
            category_image: (!has_sub).then(|| format!("SurvivalGuide_{id}_category_image")),
        }
    }

    /// Every registered entry, in registration order.
    pub fn all() -> Vec<SurvivalGuideEntry> {
        ENTRIES.iter().map(SurvivalGuideEntry::new).collect()
    }
}
