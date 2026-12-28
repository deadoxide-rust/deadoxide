//! The Java side of the exposed API: what each exposed method the port has written does, the Java singletons the
//! scripts reach (SandboxOptions.instance, Core, BodyLocations, ...), and the conversion of arguments and results
//! (se.krka.kahlua.integration.expose.LuaJavaInvoker with KahluaConverterManager: a Lua number becomes the Java
//! number type, a Java number becomes a Lua number, null becomes nil).
//!
//! The state is the original's in a standalone LuaManager.init (the oracle scenario): no translations loaded
//! (Translator.loadFiles is the game's startup, not LuaManager's), no renderer (Texture.getSharedTexture gives
//! null), no item scripts (ScriptManager.instance is empty), not a client or a server, Core.debug off.
use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

use crate::zombie::core::display_mode::DisplayMode;

use super::exposer::{is_instance, Fail, Imp, JavaEnum, JavaObject, JavaStatics, Ret};
use crate::java_formatter::FormatArg;
use crate::se::krka::kahlua::j2se::kahlua_table_impl::KahluaTableImpl;
use crate::se::krka::kahlua::vm::coroutine::FrameRef;
use crate::se::krka::kahlua::vm::kahlua_thread::KahluaThread;
use crate::se::krka::kahlua::vm::object::{
    rstr, JavaClass, Object, TableRef, Throwable, Userdata, R,
};
use crate::zombie::characters::attached_items::attached_locations::{
    AttachedLocation, AttachedLocationGroup, AttachedLocations,
};
use crate::zombie::characters::worn_items::body_locations::{
    BodyLocation, BodyLocationGroup, BodyLocations,
};
use crate::zombie::core::core_options::CoreOptions;
use crate::zombie::core::textures::color_info::ColorInfo;
use crate::zombie::iso::vector2::Vector2;
use crate::zombie::lua::exposer::class_named;
use crate::zombie::lua::map_objects::MapObjects;
use crate::zombie::sandbox_options::SandboxOptions;
use crate::zombie::scripting::objects::resource_location::ResourceLocation;
use crate::zombie::world_map::symbols::map_symbol_definitions::{
    MapSymbolDefinition, MapSymbolDefinitions,
};

/// The installed clothing registry (by registry index) and decals behind the main menu's `instanceItem`.
pub type MenuClothingAssets = (
    Vec<Option<crate::zombie::core::skinnedmodel::population::clothing_item::ClothingItem>>,
    Option<crate::zombie::core::skinnedmodel::population::clothing_decals::ClothingDecals>,
);

/// The `vis` byte of a square by its x, y, z
pub type SquareVis = Rc<dyn Fn(i32, i32, i32) -> u8>;

/// The Java state behind the exposed classes (statics in the original).
#[derive(Default)]
pub struct State {
    /// zombie.worldMap.WorldMapImages.s_filenameToImages
    pub world_map_images: RefCell<crate::zombie::world_map::world_map_images::WorldMapImagesCache>,
    /// zombie.worldMap.WorldMapData.s_fileNameToData
    pub world_map_data: RefCell<crate::zombie::world_map::world_map_data::WorldMapDataCache>,
    /// zombie.iso.MapFiles.getCurrentMapFiles of the loaded world, without their lot headers
    pub map_files: RefCell<Vec<crate::zombie::iso::map_files::MapFiles>>,
    /// zombie.worldMap.WorldMapSettings.instance
    pub map_settings: RefCell<Option<Rc<super::exposed_map_windows::SettingsObject>>>,
    /// zombie.core.Core.blinkAlpha
    pub blink: RefCell<super::exposed_map_windows::Blink>,
    /// UIManager.clock, once the client made it
    pub clock: RefCell<Option<Rc<super::exposed_window_methods::ClockObject>>>,
    /// IsoWorld.drawWorld (`true` in the original's field; the Lua sets it before it is ever read)
    pub draw_world: std::cell::Cell<bool>,
    /// zombie.GameWindow.closeRequested, set by Core.quitToDesktop.
    pub close_requested: std::cell::Cell<bool>,
    /// Lua or the waking up called GameWindow.save(true): the window saves after the frame
    pub save_requested: std::cell::Cell<bool>,
    /// zombie.core.Core.exiting, set by Core.quit in a game and by Core.exitToMenu.
    pub exiting: std::cell::Cell<bool>,
    /// The sound of a client with sound (None: `Core.soundDisabled`, the Dummy classes)
    pub audio: RefCell<Option<Rc<super::sound_host::AudioHost>>>,
    /// SoundManager.pauseSoundAndMusic during the main menu's shutdown.
    pub menu_audio_paused: std::cell::Cell<bool>,
    /// The installed clothing registry and decals used by main-menu `instanceItem` choices.
    pub menu_clothing_assets: RefCell<Option<MenuClothingAssets>>,
    pub menu_outfit_rng:
        RefCell<crate::zombie::core::skinnedmodel::population::outfit_rng::OutfitRng>,
    /// Which game is being played (Core.gameMode and the like).
    pub game: RefCell<super::exposed_savefile::CoreGame>,
    pub(super) character_spawn: RefCell<super::character_spawn::CharacterSpawn>,
    /// zombie.modding.ActiveMods' statics, and the Lua value of each list.
    pub active_mods: RefCell<crate::zombie::modding::active_mods::ActiveModsState>,
    pub active_mods_objects: RefCell<HashMap<usize, Rc<super::exposed_savefile::ActiveModsObject>>>,
    /// The Lua value of each `ChooseGameInfo.Mod`, by its handle
    pub mod_objects: RefCell<HashMap<usize, Rc<super::exposed_mods::ModObject>>>,
    /// Lua called forceChangeState(LoadingQueueState.new()); the host takes it.
    pub forced_loading: std::cell::Cell<bool>,
    /// Live UI command recording and input state (inactive in headless boot probes).
    pub ui_runtime: RefCell<super::ui_runtime::RuntimeState>,
    /// IsoPlayer.players (the Lua object of each local player; None is null) and IsoPlayer.instance.
    pub iso_players: RefCell<[Option<Object>; 4]>,
    pub iso_player_instance: RefCell<Option<Object>>,
    /// IsoWorld.instance.currentCell (= IsoCell.instance), the Lua object of the cell IsoWorld.init loaded.
    pub iso_cell: RefCell<Option<Object>>,
    /// IsoWorld.weather once Lua set it ("sunny" before)
    pub weather: RefCell<Option<Object>>,
    /// IsoCell.drag of that cell: each player's dragged building item (a Lua table), null until setDrag
    pub iso_cell_drag: RefCell<[Option<crate::se::krka::kahlua::vm::object::TableRef>; 4]>,
    /// IsoObjectPicker.Instance, UIManager.picked and the squares seen
    pub pick: RefCell<crate::zombie::iso::iso_object_picker::Picking>,
    /// The loaded cell's chunks and chunk maps (set with `iso_cell`), and the IsoGridSquare object of each square
    /// handed to Lua (one per square, as Lua compares them by identity)
    pub world_grid: RefCell<Option<Rc<RefCell<super::world_init_host::WorldGrid>>>>,
    pub squares: RefCell<HashMap<(i32, i32, i32), Rc<super::exposed_player::GridSquareObject>>>,
    /// `IsoGridSquare.staticMovingObjects` of the squares near the player
    pub corpses: RefCell<super::corpse_object::NearCorpses>,
    /// UIManager.PickedTile and the player's build button
    pub build: super::building::BuildState,
    /// The live vehicles (IsoCell.vehicles and what is around them)
    pub vehicles: super::vehicles::VehicleWorld,
    /// The systems of zombie.globalObjects, their objects and messages
    pub global_objects: RefCell<super::exposed_global_objects::GlobalObjects>,
    /// ZomboidRadio.instance and its RecordedMedia
    pub radio: RefCell<super::exposed_radio::RadioState>,
    /// VirtualZombieManager.instance
    pub virtual_zombies: RefCell<crate::zombie::virtual_zombie_manager::VirtualZombieManager>,
    /// AnimalDefinitions' and AnimalGenomeDefinitions' statics
    pub animals: RefCell<super::exposed_animals::AnimalState>,
    pub live_animals: super::animals::AnimalSession,
    /// The statics of zombie.chat.ChatUtility, and ChatManager's instance
    pub chat_icons: RefCell<crate::zombie::chat::chat_utility::ChatIcons>,
    pub chat_manager: RefCell<crate::zombie::chat::chat_manager::ChatManager>,
    /// The world load's tables (the sprites the squares' objects use), set with `world_grid`
    pub world_tables: RefCell<Option<super::world_init_host::SharedTables>>,
    /// The same of a new game until its WorldDictionary.bin is written
    pub new_world_tables: RefCell<Option<super::world_init_host::NewGameTables>>,
    /// The Lua values of those sprites and of their PropertyContainers, by class
    pub sprites: RefCell<
        HashMap<
            (
                crate::zombie::iso::sprite::iso_sprite_manager::SpriteRef,
                &'static str,
            ),
            Rc<super::exposed_sprites::SpriteObject>,
        >,
    >,
    /// The Lua value of each room (exposed_doors)
    pub rooms: RefCell<HashMap<usize, Rc<super::exposed_doors::RoomObject>>>,
    /// The Lua value of each IsoSpriteGrid
    pub sprite_grids: RefCell<
        HashMap<
            crate::zombie::iso::sprite::iso_sprite_manager::GridRef,
            Rc<super::world_object::SpriteGridObject>,
        >,
    >,
    /// The Lua value of each building and of its definition
    pub buildings: RefCell<HashMap<(usize, &'static str), Rc<super::world_object::BuildingObject>>>,
    /// Render3DItem's item of the last frame, until the host takes it
    pub cursor_item: RefCell<Option<super::placement::CursorItem>>,
    /// What Lua changed in the world, until the host gives it to the world scene
    pub world_requests: RefCell<Vec<super::exposed_doors::WorldRequest>>,
    /// The stoves and the foods that change with the clock
    pub appliances: super::appliances::Appliances,
    /// testHelicopter (true) or endHelicopter (false), until the next frame
    pub helicopter_request: std::cell::Cell<Option<bool>>,
    pub traps: super::iso_trap::Traps,
    pub chargers: super::battery_charger::Chargers,
    pub attached_lists: super::wall_corner::AttachedLists,
    pub mannequins: super::mannequin::Mannequins,
    pub seating: RefCell<Option<Rc<crate::zombie::seating::SeatingManager>>>,
    /// ZomboidRadio.devices, the televisions' screens and lights, and the radio the player carries
    pub radio_devices: super::radio_devices::RadioDevices,
    /// IsoGenerator.AllGenerators
    pub generators: super::generator::Generators,
    /// IsoCell.processIsoObject, its washers and dryers
    pub machines: super::laundry::Machines,
    pub fires: super::fire::Fires,
    /// The `getModData` tables of items that Lua holds
    pub item_mod_data: RefCell<
        Vec<(
            Rc<dyn crate::se::krka::kahlua::vm::object::Userdata>,
            crate::se::krka::kahlua::vm::object::TableRef,
        )>,
    >,
    /// The items whose changes could not be written, each told once (`container_follow`)
    pub unsaved_items: RefCell<std::collections::BTreeSet<String>>,
    /// What the `OnLoadMapZones` handlers register into
    pub map_zones: RefCell<super::exposed_map_zones::MapZones>,
    pub live_zones: super::live_zones::LiveZones,
    /// IsoMarkers.instance and WorldMarkers.instance
    pub markers: super::foraging::Markers,
    /// FishSchoolManager.INSTANCE
    pub fish: RefCell<crate::zombie::iso::fish_school_manager::FishSchoolManager>,
    /// GlobalModData.instance, and the statics of TemplateText and StashSystem
    pub world_state: RefCell<super::world_state::WorldState>,
    /// zombie.characters.HaloTextHelper's statics
    pub halo_text: RefCell<super::new_game_player::HaloText>,
    /// What is over the player's head (`overhead_text`)
    pub overhead: RefCell<super::overhead_text::Overhead>,
    /// zombie.entity.components.fluids.Fluid's objects
    pub fluids: super::fluid_container::Fluids,
    /// ErosionMain.instance
    pub erosion: RefCell<Option<crate::zombie::erosion::erosion_main::ErosionMain>>,
    /// WorldMapVisited.instance
    pub map_visited: RefCell<super::exposed_map_visited::MapVisitedState>,
    /// LightingJNI's `vis` byte (1 seen, 2 can see, 4 could see) of a square x, y, z: the world window gives it
    pub square_vis: RefCell<Option<SquareVis>>,
    /// SearchMode.instance (made by getInstance, null again after reset)
    pub search_mode: RefCell<Option<Rc<super::exposed_search_mode::SearchModeObject>>>,
    /// The crafting recipes as Lua sees them, with what their lines take
    pub crafting: super::crafting::CraftingState,
    /// The static methods of ISWorldObjectContextMenuLogic, once loaded (`context_menu_logic`)
    pub context_menu_logic: RefCell<Option<TableRef>>,
    /// SandboxOptions.instance, made when the exposer reads the field.
    pub sandbox_options: RefCell<Option<Rc<SandboxOptionsObject>>>,
    /// Core.getInstance()
    pub core: RefCell<Option<Rc<CoreObject>>>,
    pub body_locations: RefCell<BodyLocations>,
    pub attached_locations: RefCell<AttachedLocations>,
    /// MapSymbolDefinitions.instance (made by the first getInstance()).
    pub map_symbol_definitions: RefCell<Option<Rc<MapSymbolDefinitions>>>,
    /// zombie.Lua.MapObjects' statics.
    pub map_objects: RefCell<MapObjects>,
    /// RandomizedWorldBase's static clutter lists, by field name (made when first returned).
    pub clutter: RefCell<HashMap<&'static str, Object>>,
    /// CharacterInputBindingSet.loadedBindingSets and the CharacterJoypad*Binding enum statics.
    pub input_bindings:
        RefCell<crate::zombie::characters::character_input_binding_set::InputBindings>,
    /// zombie.ZomboidGlobals' statics (ZomboidGlobals.Load runs after LoadDirBase).
    pub zomboid_globals: RefCell<crate::zombie::zomboid_globals::ZomboidGlobals>,
    /// What the client's startup (GameWindow.init, initShared) left, when the host ran it before LuaManager.init;
    /// `None` for a Lua state made on its own (the translations, fonts and scripts not loaded).
    pub client: RefCell<Option<Rc<crate::zombie::game_window::ClientStartup>>>,
    /// What Lua set on an item script (setCanBeForaged; forageFocusCategories), by item index
    pub forage_items: RefCell<HashMap<usize, (bool, std::collections::BTreeSet<String>)>>,
    /// `Item.actualWeight` of the Moveable scripts an InstanceItem changed, by item index
    pub item_weights: RefCell<HashMap<usize, f32>>,
    /// The global `Hook`'s events (LuaHookManager)
    pub hooks: RefCell<Option<Rc<super::lua_event_manager::EventRegistry>>>,
    pub player_extra: super::player_extra::PlayerExtra,
    pub flies: super::square_extra::Flies,
    pub ui_blink: super::small_extra::BlinkInfo,
    pub sat_chairs: super::wall_extra::SatChairs,
    /// InventoryItem.setReplaceOnUse (false) and DrainableComboItem.setReplaceOnDeplete (true), by item id
    pub item_replacements: RefCell<HashMap<(i32, bool), Option<String>>>,
    /// IsoWorld.instance.metaGrid's minX, minY, maxX and maxY (None: before CreateStep1)
    pub meta_grid_bounds: std::cell::Cell<Option<[i32; 4]>>,
    /// The Item objects handed to Lua, by item index.
    pub items: RefCell<HashMap<usize, Rc<super::exposed_game::ItemObject>>>,
    /// The option objects handed to Lua, by (their SandboxOptions value's address, option index).
    pub sandbox_option_objects:
        RefCell<HashMap<(usize, usize), Rc<super::exposed_game::SandboxOptionObject>>>,
    /// The Texture objects handed to Lua, by texture.
    pub textures: RefCell<HashMap<usize, Rc<super::exposed_game::TextureObject>>>,
    /// GameWindow.averageFPS
    pub frame_rate: RefCell<super::window_globals::FrameRate>,
    /// Core.offscreenBuffer's zoom and IsoCamera.cameras[0], as the world scene drew its last frame (None: no world).
    pub offscreen_buffer:
        RefCell<crate::zombie::core::textures::multi_texture_fbo2::MultiTextureFbo2>,
    pub camera: RefCell<Option<crate::zombie::iso::player_camera::PlayerCamera>>,
    /// IsoWater's and IsoPuddles' `instance` (None until getInstance)
    pub iso_water: RefCell<Option<crate::zombie::iso::iso_water::IsoWater>>,
    pub iso_puddles: RefCell<Option<crate::zombie::iso::iso_puddles::IsoPuddles>>,
    /// zombie.SystemDisabler's switches.
    pub system_disabler: RefCell<crate::zombie::system_disabler::SystemDisabler>,
    /// zombie.core.PerformanceSettings' statics.
    pub performance_settings:
        RefCell<crate::zombie::core::performance_settings::PerformanceSettings>,
    /// TextureID.useFiltering (`useTextureFiltering(bool)`).
    pub use_texture_filtering: std::cell::Cell<bool>,
    /// VoiceManager.instance.testingMicrophone (setTestingMicrophone). Its `testingMicrophoneMs` (the wall clock) is
    /// read only by the voice thread, which nothing on the menu path starts (VoiceInitClient), so it is not kept.
    pub voice_testing_microphone: std::cell::Cell<bool>,
    /// ChooseGameInfo.Maps as getMapInfo fills it: map folder name â†’ its details (failures are not kept).
    pub map_details: RefCell<
        std::collections::HashMap<String, crate::zombie::game_states::choose_game_info::Map>,
    >,
    /// GameWindow.doRenderEvent (private: whether a frame fires OnRenderTick/OnPostRender).
    pub do_render_event: std::cell::Cell<bool>,
    /// The Language objects handed to Lua (a Language is one object in Java: found again by identity) and
    /// `Translator.availableLanguage`, the list `getAvailableLanguage` returns.
    pub language_objects: RefCell<
        Vec<(
            std::sync::Arc<crate::zombie::core::language::Language>,
            Rc<super::exposed_game::LanguageObject>,
        )>,
    >,
    pub available_language: RefCell<Option<Rc<ArrayListObject>>>,
    /// SurvivorDesc.idCount (the next descriptor's id).
    pub survivor_desc_id_count: std::cell::Cell<i32>,
    /// IsoMovingObject.idCount and IsoGameCharacter.instanceId.
    pub character_ids: RefCell<crate::zombie::characters::iso_survivor::CharacterIds>,
    /// OutfitRNG's LocationRNG (one per thread in the original): all zero until something seeds it (each
    /// InventoryItemFactory.CreateItem does, see zombie::inventory::inventory_item_factory::create_item).
    pub outfit_rng: RefCell<crate::zombie::core::skinnedmodel::population::outfit_rng::OutfitRng>,
    /// The HumanVisual objects handed to Lua, by their SurvivorDesc value's address.
    pub human_visual_objects:
        RefCell<HashMap<usize, Rc<super::exposed_creation::HumanVisualObject>>>,
    /// The HairStyles/BeardStyles objects handed to Lua.
    pub style_objects: RefCell<super::exposed_creation::StyleObjects>,
    /// The VoiceStyle objects handed to Lua, by index in VoiceStyles.instance.styles.
    pub voice_style_objects: RefCell<HashMap<usize, Rc<super::exposed_boot::VoiceStyleObject>>>,
    /// ObjectTooltip's statics.
    pub tooltip: RefCell<super::object_tooltip::TooltipStatics>,
    /// VideoTexture.successfullyLoaded: the video objects by media path.
    pub video_textures: RefCell<HashMap<String, Rc<super::exposed_io::VideoTextureObject>>>,
    /// The trait (false) and profession (true) definition objects handed to Lua, by index.
    pub definition_objects:
        RefCell<HashMap<(bool, usize), Rc<super::exposed_definitions::DefinitionObject>>>,
    /// UIManager's element lists.
    pub ui_manager: RefCell<crate::zombie::ui::ui_manager::UIManager>,
    /// SpriteRenderer.instance: the sprites the UI frame queues (see zombie::core::sprite_renderer).
    pub sprite_renderer: RefCell<crate::zombie::core::sprite_renderer::SpriteRenderer>,
    /// zombie.input.Mouse's statics (fed by the host).
    pub mouse: RefCell<crate::zombie::input::mouse::Mouse>,
    /// zombie.input.GameKeyboard's statics and its KeyboardState (fed by the host).
    pub keyboard: RefCell<crate::zombie::input::game_keyboard::GameKeyboard>,
    pub clipboard: RefCell<super::text_entry::Clipboard>,
    /// The AngelCodeFont objects handed to Lua, by font.
    pub fonts: RefCell<
        Vec<(
            crate::zombie::ui::text_manager::FontRef,
            Rc<super::exposed_game::AngelCodeFontObject>,
        )>,
    >,
    /// Item.usedInRecipes and isUsedInBuildRecipes, made by the first question (item_menu)
    pub recipe_uses: RefCell<Option<Rc<super::item_menu::RecipeUses>>>,
    /// MapItem.worldMapInstance and the symbols of the other map items Lua showed on a map
    pub map_items: RefCell<super::exposed_map_symbols::MapItems>,
    /// zombie.core.Colors' tables and their Lua objects (made by the first use, see `exposed_colors`).
    pub colors: RefCell<Option<super::exposed_colors::ColorsState>>,
    /// AccountDBHelper.instance (getInstance makes it; it holds the server list database's connection).
    pub account_db_helper: RefCell<crate::zombie::savefile::account_db_helper::AccountDBHelper>,
}

/// zombie.SandboxOptions as a Lua value.
pub struct SandboxOptionsObject(pub RefCell<SandboxOptions>);

impl Userdata for SandboxOptionsObject {
    fn class(&self) -> &'static JavaClass {
        class_named("zombie.SandboxOptions")
    }
    fn java_to_string(&self) -> String {
        format!("zombie.SandboxOptions@{:x}", hash(self))
    }
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
}

/// zombie.core.Core, the part the scripts reach so far: the highlight colours and the options below (at their
/// defaults, as no options.ini is read in this state).
pub struct CoreObject {
    /// `options` and `fakeOptions` of the Core (`newOption`, `newFakeOption`).
    pub options: RefCell<CoreOptions>,
    /// objectHighlitedColor, worldItemHighlightColor, workstationHighlitedColor, goodHighlitedColor,
    /// badHighlitedColor, targetColor, noTargetColor: the objects `getXxxColor` returns after setting them from the
    /// option.
    pub object_highlited_color: Rc<ColorInfo>,
    pub world_item_highlight_color: Rc<ColorInfo>,
    pub workstation_highlited_color: Rc<ColorInfo>,
    pub good_highlited_color: Rc<ColorInfo>,
    pub bad_highlited_color: Rc<ColorInfo>,
    pub target_color: Rc<ColorInfo>,
    pub no_target_color: Rc<ColorInfo>,
    /// mpTextColor: null until `getMpTextColor` or `setMpTextColor`.
    pub mp_text_color: RefCell<Option<Rc<ColorInfo>>>,
    /// `isAzerty` (false).
    pub is_azerty: std::cell::Cell<bool>,
    /// Core.isSelectingAll (false)
    pub is_selecting_all: std::cell::Cell<bool>,
    /// `iPerfSkybox` (1), `perfReflections` (true) and `iPerfPuddles` (0): what the options file held at load.
    pub i_perf_skybox: std::cell::Cell<i32>,
    pub perf_reflections: std::cell::Cell<bool>,
    pub i_perf_puddles: std::cell::Cell<i32>,
    /// `keyMaps` and `keyBindingByKeyValue`.
    pub key_maps: RefCell<crate::zombie::core::core::KeyMaps>,
    /// `optionModsEnabled` (a static, true; only setOptionModsEnabled and IngameState change it, not the options
    /// file).
    pub option_mods_enabled: std::cell::Cell<bool>,
    /// `modsPopupDone` (false; only setModsPopupDone changes it)
    pub mods_popup_done: std::cell::Cell<bool>,
    /// `Core.width` / `Core.height` (public statics, 1280 x 720 until GameWindow.InitDisplay's Core.init sets them to
    /// the display's size; Core.setScreenSize after)
    pub width: std::cell::Cell<i32>,
    pub height: std::cell::Cell<i32>,
    /// `optionsOnStartup` (a static HashMap<String, Object>: an option's value when the game started, kept by
    /// GameOption.restartRequired)
    pub options_on_startup: RefCell<HashMap<Option<String>, Object>>,
    /// `displayCursor` (true until setDisplayCursor)
    pub display_cursor: std::cell::Cell<bool>,
    /// `delayResetLuaActiveMods` / `delayResetLuaReason` (Core.DelayResetLua), and what Core.ResetLua
    /// asked for: the client boots the session again once the script is done
    pub delay_reset_lua: RefCell<Option<(Option<String>, Option<String>)>>,
    /// The display Core.setDisplayModeInternal works on (org.lwjglx.opengl.Display, owned by the window client)
    pub display: DisplayHost,
}

/// org.lwjglx.opengl.Display as the window client reports it, and the Core.setDisplayMode calls the window has yet to
/// carry out (the original runs them on the render thread, `RenderThread.invokeOnRenderContext`; here the client takes
/// them from `pending` and changes its window).
pub struct DisplayHost {
    /// Display.getWidth/getHeight/isFullscreen/isBorderlessWindow: the mode the last setDisplayModeInternal set (the
    /// client's window as made at boot until then)
    pub current: std::cell::Cell<super::client_boot::DisplayRequest>,
    /// Display.getDesktopDisplayMode
    pub desktop: std::cell::Cell<DisplayMode>,
    /// Display.getAvailableDisplayModes (glfwGetVideoModes of the primary monitor; empty with no display)
    pub modes: RefCell<Vec<DisplayMode>>,
    /// The modes set and not yet carried out by the window
    pub pending: RefCell<Vec<super::client_boot::DisplayRequest>>,
    /// DebugLog lines of setDisplayModeInternal / setScreenSize (and OnResolutionChange callback errors), for the
    /// window client to print
    pub log: RefCell<Vec<String>>,
}

impl Default for DisplayHost {
    fn default() -> DisplayHost {
        DisplayHost {
            current: std::cell::Cell::new(super::client_boot::DisplayRequest {
                width: CORE_WIDTH,
                height: CORE_HEIGHT,
                fullscreen: false,
                borderless: false,
            }),
            desktop: std::cell::Cell::new(DisplayMode {
                width: CORE_WIDTH,
                height: CORE_HEIGHT,
                bpp: 32,
                freq: 60,
            }),
            modes: RefCell::new(Vec::new()),
            pending: RefCell::new(Vec::new()),
            log: RefCell::new(Vec::new()),
        }
    }
}

/// zombie.core.Core.height (public static, 720 until the display is created).
pub const CORE_HEIGHT: i32 = 720;
/// zombie.core.Core.width (public static, 1280 until the display is created).
pub const CORE_WIDTH: i32 = 1280;

impl CoreObject {
    /// zombie.core.Core.<init>, the fields above.
    fn new() -> CoreObject {
        CoreObject {
            options: RefCell::new(CoreOptions::new()),
            object_highlited_color: Rc::new(ColorInfo::new(0.98, 0.56, 0.11, 1.0)),
            world_item_highlight_color: Rc::new(ColorInfo::new(0.5, 1.0, 1.0, 1.0)),
            workstation_highlited_color: Rc::new(ColorInfo::new(0.56, 0.98, 0.11, 1.0)),
            good_highlited_color: Rc::new(ColorInfo::new(0.0, 1.0, 0.0, 1.0)),
            bad_highlited_color: Rc::new(ColorInfo::new(1.0, 0.0, 0.0, 1.0)),
            target_color: Rc::new(ColorInfo::new(1.0, 1.0, 1.0, 1.0)),
            no_target_color: Rc::new(ColorInfo::new(1.0, 1.0, 1.0, 1.0)),
            mp_text_color: RefCell::new(None),
            is_azerty: std::cell::Cell::new(false),
            is_selecting_all: std::cell::Cell::new(false),
            i_perf_skybox: std::cell::Cell::new(1),
            perf_reflections: std::cell::Cell::new(true),
            i_perf_puddles: std::cell::Cell::new(0),
            key_maps: RefCell::new(Default::default()),
            option_mods_enabled: std::cell::Cell::new(true),
            mods_popup_done: std::cell::Cell::new(false),
            width: std::cell::Cell::new(CORE_WIDTH),
            height: std::cell::Cell::new(CORE_HEIGHT),
            options_on_startup: RefCell::new(HashMap::new()),
            display_cursor: std::cell::Cell::new(true),
            delay_reset_lua: RefCell::new(None),
            display: DisplayHost::default(),
        }
    }

    /// zombie.core.Core.getOptionFontSizeReal, with `getScreenHeight()` = Core.height.
    pub fn get_option_font_size_real(&self) -> i32 {
        let size = self.options.borrow().get("optionFontSize").int_value();
        crate::zombie::core::core::get_option_font_size_real(size, self.height.get())
    }

    /// zombie.core.Core.getOptionControllerButtonStyleString
    pub fn get_option_controller_button_style_string(&self) -> &'static str {
        let style = self
            .options
            .borrow()
            .get("optionControllerButtonStyle")
            .int_value();
        crate::zombie::input::controller_button_style::ControllerButtonStyle::from_option_code(
            style,
        )
        .get_label()
    }
}

impl Userdata for CoreObject {
    fn class(&self) -> &'static JavaClass {
        class_named("zombie.core.Core")
    }
    fn java_to_string(&self) -> String {
        format!("zombie.core.Core@{:x}", hash(self))
    }
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
}

/// zombie.scripting.ScriptManager.instance with no scripts loaded.
#[derive(Default)]
pub struct ScriptManagerObject {
    /// tagToItemMap: the list getAllItemsWithTag made for each ItemTag (by identity), returned again on the next
    /// call.
    pub tag_to_item_map: RefCell<Vec<(Object, Object)>>,
}

impl Userdata for ScriptManagerObject {
    fn class(&self) -> &'static JavaClass {
        class_named("zombie.scripting.ScriptManager")
    }
    fn java_to_string(&self) -> String {
        format!("zombie.scripting.ScriptManager@{:x}", hash(self))
    }
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
}

/// java.util.ArrayList of Java objects (Lua values as the converter hands them over).
#[derive(Default)]
pub struct ArrayListObject(pub RefCell<Vec<Object>>);

impl Userdata for ArrayListObject {
    fn class(&self) -> &'static JavaClass {
        class_named("java.util.ArrayList")
    }
    /// AbstractCollection.toString: "[a, b]".
    fn java_to_string(&self) -> String {
        let items: Vec<String> = self.0.borrow().iter().map(Object::java_to_string).collect();
        format!("[{}]", items.join(", "))
    }
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
    fn as_any_rc(self: Rc<Self>) -> Option<Rc<dyn std::any::Any>> {
        Some(self)
    }
}

/// zombie.iso.Vector2 as a Lua value.
pub struct Vector2Object(pub RefCell<Vector2>);

impl Userdata for Vector2Object {
    fn class(&self) -> &'static JavaClass {
        class_named("zombie.iso.Vector2")
    }
    /// zombie.iso.Vector2.toString
    fn java_to_string(&self) -> String {
        let v = self.0.borrow();
        format!(
            "Vector2 (X: {}, Y: {}) (L: {})",
            fmt_f(v.x),
            fmt_f(v.y),
            fmt_f(v.get_length())
        )
    }
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
}

/// `String.format("%f", f)` as Vector2.toString uses it (six decimals, half-up on the decimal value).
fn fmt_f(f: f32) -> String {
    format!("{:.6}", f64::from(f))
}

pub(crate) fn hash<T>(t: &T) -> usize {
    (t as *const T as usize >> 4) & 0x7fff_ffff
}

/// Classes whose registry constants print as their ResourceLocation (`Registries.X.getLocation(this).toString()`).
const LOCATION_REGISTRIES: [&str; 5] = [
    "zombie.scripting.objects.AmmoType",
    "zombie.scripting.objects.CharacterTrait",
    "zombie.scripting.objects.CharacterProfession",
    "zombie.scripting.objects.ItemBodyLocation",
    "zombie.scripting.objects.ItemTag",
];

/// The `toString()` of a registry constant: its ResourceLocation (traits, professions, body locations, tags),
/// its id (KeybindId, PerkFactory.Perk) or "Base." + id (ItemKey); `None` for an opaque object.
pub fn object_to_string(o: &JavaObject) -> Option<String> {
    let name = o.class.name;
    if LOCATION_REGISTRIES.contains(&name) {
        return ResourceLocation::of(o.id).ok().map(|l| l.to_string());
    }
    match name {
        // GameMode.toString: its id
        "zombie.input.KeybindId"
        | "zombie.characters.skills.PerkFactory$Perk"
        | "zombie.scripting.objects.ModelKey"
        | "zombie.core.GameMode" => Some(o.id.to_string()),
        "zombie.scripting.objects.ItemKey" => Some(format!("Base.{}", o.id)),
        _ => None,
    }
}

/// The object a public static field holds when the exposer reads it. Reading `SandboxOptions.instance`
/// initialises SandboxOptions, whose constructor runs Lua (see `sandbox_options_new`).
pub fn static_object(
    statics: &Rc<JavaStatics>,
    thread: &mut KahluaThread,
    owner: &str,
    field: &str,
    class: &'static JavaClass,
    id: &'static str,
) -> R<Object> {
    if owner == class.name && owner == "zombie.entity.components.fluids.Fluid" {
        return Ok(super::fluid_container::static_field(statics, field));
    }
    // Colors' Color fields: the colour instances of its tables
    if owner == "zombie.core.Colors" {
        if let Some(o) = super::exposed_colors::static_field(statics, field, id) {
            return Ok(o);
        }
    }
    Ok(match (owner, field, class.name) {
        ("zombie.SandboxOptions", "instance", _) => {
            Object::Userdata(sandbox_options_instance(statics, thread)?)
        }
        (_, "instance" | "INSTANCE", c) if c == owner => singleton(statics, class),
        ("zombie.characters.traits.ObservationFactory", "observationMap", _) => {
            ud(Rc::new(super::exposed_boot::ObservationMapObject::default()))
        }
        (_, _, "java.util.ArrayList") => Object::Userdata(Rc::new(ArrayListObject::default())),
        _ => match (
            statics.state.client.borrow().clone(),
            super::exposed_game::StartupMap::of(owner, field),
        ) {
            // a map the client's startup fills: its size follows the ported state
            (Some(client), Some(which)) => ud(Rc::new(super::exposed_game::StartupMapObject {
                class,
                client,
                which,
            })),
            _ => Object::Userdata(Rc::new(JavaObject { class, id })),
        },
    })
}

/// The one object of a singleton class (its `instance` field, `getInstance()`, the global getter): the port's
/// state for the classes it has written, an opaque object for the others.
pub fn singleton(statics: &Rc<JavaStatics>, class: &'static JavaClass) -> Object {
    statics.singleton(class.name, || match class.name {
        "zombie.scripting.ScriptManager" => ud(Rc::new(ScriptManagerObject::default())),
        name => super::exposed_world::make_singleton(name)
            .or_else(|| super::exposed_client::make_singleton(name))
            .or_else(|| super::exposed_server_settings::make_singleton(name))
            .or_else(|| super::exposed_game_time::make_singleton(name))
            .unwrap_or_else(|| Object::Userdata(Rc::new(JavaObject { class, id: "" }))),
    })
}

/// SandboxOptions.instance, made on first use.
pub fn sandbox_options_instance(
    statics: &Rc<JavaStatics>,
    thread: &mut KahluaThread,
) -> R<Rc<SandboxOptionsObject>> {
    if let Some(s) = statics.state.sandbox_options.borrow().as_ref() {
        return Ok(s.clone());
    }
    let s = Rc::new(SandboxOptionsObject(RefCell::new(sandbox_options_new(
        statics, thread,
    )?)));
    *statics.state.sandbox_options.borrow_mut() = Some(s.clone());
    Ok(s)
}

/// zombie.SandboxOptions.<init>: runs `media/lua/shared/defines.lua`, then loadGameFile("Apocalypse") (the preset
/// file run again even if loaded, its returned table read by every option), then setDefaultsToCurrentValues.
/// CustomSandboxOptions adds nothing without mods.
pub fn sandbox_options_new(
    statics: &Rc<JavaStatics>,
    thread: &mut KahluaThread,
) -> R<SandboxOptions> {
    let mut options = SandboxOptions::new();
    let defines = statics.loader.borrow().media_file("lua/shared/defines.lua");
    statics.run_lua(thread, &defines)?;
    sandbox_load_game_file(statics, thread, &mut options, "Apocalypse")?;
    options.set_defaults_to_current_values();
    Ok(options)
}

/// zombie.SandboxOptions.loadGameFile: `media/lua/shared/Sandbox/<preset>.lua` must return a table; a missing
/// file is fine; an error is logged (ExceptionLogger) and gives false.
pub fn sandbox_load_game_file(
    statics: &Rc<JavaStatics>,
    thread: &mut KahluaThread,
    options: &mut SandboxOptions,
    preset: &str,
) -> R<bool> {
    let file = statics
        .loader
        .borrow()
        .media_file(&format!("lua/shared/Sandbox/{preset}.lua"));
    if !std::path::Path::new(&file).exists() {
        return Ok(true);
    }
    statics
        .loader
        .borrow_mut()
        .remove_loaded(&file.replace('\\', "/"));
    match statics.run_lua(thread, &file)? {
        Object::Table(t) => {
            for i in 0..options.defs().len() {
                options.from_table(i, &t)?;
            }
            Ok(true)
        }
        _ => {
            let name = file.rsplit('/').next().unwrap_or(&file).to_string();
            statics.loader.borrow_mut().log.push(format!(
                "java.lang.RuntimeException: {name} must return a SandboxVars table"
            ));
            Ok(false)
        }
    }
}

// ---- arguments and results (LuaJavaInvoker + KahluaConverterManager) ----

/// The argument type failure of LuaJavaInvoker.prepareCall.
pub(super) fn type_error(expected: &str, got: &Object) -> Fail {
    let got = match got {
        Object::Number(_) => "Double".to_string(),
        Object::String(_) => "String".to_string(),
        Object::Boolean(_) => "Boolean".to_string(),
        Object::Table(_) => "KahluaTableImpl".to_string(),
        Object::Closure(_) => "LuaClosure".to_string(),
        o => o
            .class()
            .map(|c| {
                c.name
                    .rsplit(['.', '$'])
                    .next()
                    .unwrap_or(c.name)
                    .to_string()
            })
            .unwrap_or_default(),
    };
    Fail::Lua(Throwable::runtime(format!(
        "expected argument of type {expected}, got {got}"
    )))
}

/// The argument count failure of LuaJavaInvoker.prepareCall.
pub(super) fn arg_count_error(expected: i32, got: i32) -> Fail {
    Fail::Lua(Throwable::runtime(format!(
        "expected {expected} argument{}, got {got}",
        if expected == 1 { "" } else { "s" }
    )))
}

/// The argument count check of LuaJavaInvoker.prepareCall: exactly `params` arguments after `self`.
pub(super) fn want_args(n: i32, has_self: bool, params: i32) -> Result<(), Fail> {
    let got = n - i32::from(has_self);
    if got != params {
        return Err(arg_count_error(params, got));
    }
    Ok(())
}

/// A String parameter: a Lua string, or null for nil.
pub(super) fn string_arg(cf: &FrameRef, i: i32) -> Result<Option<String>, Fail> {
    match cf.get(i) {
        Object::Nil => Ok(None),
        Object::String(s) => Ok(Some(rstr(&s))),
        o => Err(type_error("String", &o)),
    }
}

/// zombie.iso.IsoWorld.setGameMode accepts a registered GameMode as well as a legacy string.
pub(super) fn mode_arg(cf: &FrameRef, i: i32) -> Result<String, Fail> {
    if let Object::Userdata(u) = cf.get(i) {
        if let Some(m) = u.as_any().downcast_ref::<JavaObject>() {
            if m.class.name == "zombie.core.GameMode" {
                return Ok(m.id.to_owned());
            }
        }
    }
    string_arg_nn(cf, i)
}

/// A String parameter the method dereferences: null is a NullPointerException.
pub(super) fn string_arg_nn(cf: &FrameRef, i: i32) -> Result<String, Fail> {
    string_arg(cf, i)?.ok_or_else(npe)
}

/// A NullPointerException in the method (logged by MethodCaller, nothing returned).
pub(super) fn npe() -> Fail {
    Fail::Java(Throwable::Java {
        class: "java.lang.NullPointerException",
        message: None,
    })
}

/// An int parameter: a Lua number through Double.intValue (KahluaNumberConverter).
pub(super) fn int_arg(cf: &FrameRef, i: i32) -> Result<i32, Fail> {
    match cf.get(i) {
        Object::Number(d) => Ok(d as i32),
        o => Err(type_error("int", &o)),
    }
}

/// A float parameter: a Lua number through Double.floatValue.
pub(super) fn float_arg(cf: &FrameRef, i: i32) -> Result<f32, Fail> {
    match cf.get(i) {
        Object::Number(d) => Ok(d as f32),
        o => Err(type_error("float", &o)),
    }
}

pub(super) fn bool_arg(cf: &FrameRef, i: i32) -> Result<bool, Fail> {
    match cf.get(i) {
        Object::Boolean(b) => Ok(b),
        o => Err(type_error("boolean", &o)),
    }
}

/// A KahluaTable parameter: a Lua table, or null for nil.
pub(super) fn table_arg(cf: &FrameRef, i: i32) -> Result<Option<TableRef>, Fail> {
    match cf.get(i) {
        Object::Nil => Ok(None),
        Object::Table(t) => Ok(Some(t)),
        o => Err(type_error("KahluaTable", &o)),
    }
}

/// The receiver of an instance method (the invoker has checked its class).
pub(super) fn this<T: 'static>(cf: &FrameRef) -> Result<Rc<dyn Userdata>, Fail> {
    match cf.get(0) {
        Object::Userdata(u) if u.as_any().is::<T>() => Ok(u),
        o => Err(type_error(std::any::type_name::<T>(), &o)),
    }
}

pub(super) fn ud<T: Userdata + 'static>(x: Rc<T>) -> Object {
    Object::Userdata(x)
}

pub(super) fn ret(cf: &FrameRef, o: Object) -> Ret {
    cf.push(o).map_err(Fail::Lua)?;
    Ok(1)
}

pub(super) fn ret_opt<T: Userdata + 'static>(cf: &FrameRef, o: Option<Rc<T>>) -> Ret {
    ret(cf, o.map_or(Object::Nil, ud))
}

pub(super) fn ret_str(cf: &FrameRef, s: Option<&str>) -> Ret {
    ret(cf, s.map_or(Object::Nil, Object::str))
}

pub(super) fn ret_int(cf: &FrameRef, v: i32) -> Ret {
    ret(cf, Object::Number(f64::from(v)))
}

pub(super) fn ret_float(cf: &FrameRef, v: f32) -> Ret {
    ret(cf, Object::Number(f64::from(v)))
}

pub(super) fn ret_bool(cf: &FrameRef, v: bool) -> Ret {
    ret(cf, Object::Boolean(v))
}

/// Runs `$body` with `$x` bound to the receiver of type `$t`.
macro_rules! with_this {
    ($cf:expr, $t:ty, $x:ident, $body:expr) => {{
        let u = $crate::zombie::lua::exposed_methods::this::<$t>($cf)?;
        let $x = u
            .as_any()
            .downcast_ref::<$t>()
            .ok_or_else($crate::zombie::lua::exposed_methods::npe)?;
        #[allow(clippy::let_and_return)]
        let r = $body;
        r
    }};
}
pub(super) use with_this;

// ---- global functions (LuaManager.GlobalObject) ----

/// The written ones of LuaManager.GlobalObject's `@LuaMethod(global = true)` functions.
pub fn global(name: &str) -> Option<Imp> {
    if name == "callLuaBool" {
        return Some(super::crafting::call_lua_bool);
    }
    if let Some(f) = super::single_player::global(name) {
        return Some(f);
    }
    if let Some(f) = super::object_extra::global(name) {
        return Some(f);
    }
    if let Some(f) = super::misc_extra::global(name) {
        return Some(f);
    }
    if let Some(f) = super::vehicles::extra::global(name) {
        return Some(f);
    }
    if let Some(f) = super::vehicles::exposed::global(name) {
        return Some(f);
    }
    if let Some(method) = super::character_spawn::global(name) {
        return Some(method);
    }
    if let Some(f) = super::exposed_search_mode::global(name) {
        return Some(f);
    }
    if let Some(f) = super::exposed_mods::global(name) {
        return Some(f);
    }
    if let Some(f) = super::exposed_savefile::global(name) {
        return Some(f);
    }
    if let Some(f) = super::animals::animal::global(name) {
        return Some(f);
    }
    if let Some(f) = super::animals::tracks::global(name) {
        return Some(f);
    }
    if let Some(f) = super::exposed_map_zones::global(name) {
        return Some(f);
    }
    if let Some(f) = super::exposed_xp::global(name) {
        return Some(f);
    }
    if let Some(f) = super::new_game_player::global(name) {
        return Some(f);
    }
    if let Some(f) = super::exposed_spawn_select::global(name) {
        return Some(f);
    }
    if let Some(f) = super::exposed_server_settings::global(name) {
        return Some(f);
    }
    if let Some(f) = super::exposed_game_time::global(name) {
        return Some(f);
    }
    if let Some(f) = super::exposed_input::global(name) {
        return Some(f);
    }
    if let Some(f) = super::exposed_animals::global(name) {
        return Some(f);
    }
    if let Some(f) = super::exposed_radio::global(name) {
        return Some(f);
    }
    if let Some(f) = super::exposed_io::global(name) {
        return Some(f);
    }
    if let Some(f) = super::exposed_game::global(name) {
        return Some(f);
    }
    if let Some(f) = super::exposed_world::global(name) {
        return Some(f);
    }
    if let Some(f) = super::world_click::global(name) {
        return Some(f);
    }
    if let Some(f) = super::live_zones::global(name) {
        return Some(f);
    }
    if let Some(f) = super::foraging::global(name) {
        return Some(f);
    }
    if let Some(f) = super::fishing::global(name) {
        return Some(f);
    }
    if let Some(f) = super::floor_blood::global(name) {
        return Some(f);
    }
    if let Some(f) = super::traps::global(name) {
        return Some(f);
    }
    if let Some(f) = super::building::global_method(name) {
        return Some(f);
    }
    if let Some(f) = super::moveables::global_method(name) {
        return Some(f);
    }
    if let Some(f) = super::exposed_boot::global(name) {
        return Some(f);
    }
    if let Some(f) = super::exposed_creation::global(name) {
        return Some(f);
    }
    if let Some(f) = super::exposed_definitions::global(name) {
        return Some(f);
    }
    if let Some(f) = super::evolved_recipe::global(name) {
        return Some(f);
    }
    if let Some(f) = super::placement::global(name) {
        return Some(f);
    }
    if let Some(f) = super::window_globals::global(name) {
        return Some(f);
    }
    if let Some(f) = super::timed_action::global(name) {
        return Some(f);
    }
    if let Some(f) = super::sleep::global(name) {
        return Some(f);
    }
    if let Some(f) = super::exposed_role::global(name) {
        return Some(f);
    }
    if let Some(f) = super::exposed_client::global(name) {
        return Some(f);
    }
    Some(match name {
        "getSandboxOptions" => |s, t, cf, _| {
            let o = sandbox_options_instance(s, t)?;
            ret(cf, ud(o))
        },
        "getCore" => |s, _, cf, _| ret(cf, ud(core(s))),
        // getDebug / isDebugEnabled: `Core.debug`
        "getDebug" | "isDebugEnabled" => |s, _, cf, _| ret_bool(cf, s.debug),
        // isAdmin: `GameClient.client && ...`, false in single player
        // isMultiplayer: `GameClient.client || GameServer.server`, both false in this single-player state
        // isSteamRunningOnSteamDeck: `SteamUtils.isSteamModeEnabled() ? ... : false`; the port runs without Steam
        "isAdmin"
        | "isClient"
        | "isServer"
        | "isCoopHost"
        | "isMultiplayer"
        | "isSteamRunningOnSteamDeck" => |_, _, cf, _| ret_bool(cf, false),
        // getServerAddressFromArgs / getServerPasswordFromArgs: the system properties a `-connect`/`-password` launch
        // argument sets; the port takes no such argument, so null
        "getServerAddressFromArgs" | "getServerPasswordFromArgs" => {
            |_, _, cf, _| ret(cf, Object::Nil)
        }
        // System.getProperty("os.name").contains("OS X") / startsWith("Win") / contains("Linux")
        "isSystemMacOS" => |_, _, cf, _| ret_bool(cf, cfg!(target_os = "macos")),
        "isSystemWindows" => |_, _, cf, _| ret_bool(cf, cfg!(target_os = "windows")),
        "isSystemLinux" => |_, _, cf, _| ret_bool(cf, cfg!(target_os = "linux")),
        "getText" => |s, _, cf, n| {
            let desc = string_arg_nn(cf, 0)?;
            let args = format_args(cf, n)?;
            let text = translator_get_text(s, &desc, &args)?;
            ret_str(cf, Some(&text))
        },
        "getTextOrNull" => |s, _, cf, n| {
            let desc = string_arg_nn(cf, 0)?;
            let args = format_args(cf, n)?;
            let Some(client) = s.state.client.borrow().clone() else {
                // no translation loaded: every key is missing
                return ret(cf, Object::Nil);
            };
            let text = client
                .translator
                .borrow_mut()
                .get_text_or_null(&desc, &args)
                .map_err(|m| Fail::Lua(Throwable::runtime(m)))?;
            ret_str(cf, text.as_deref())
        },
        // Texture.trygetTexture: null without a renderer (getTexture: exposed_game).
        "tryGetTexture" => |_, _, cf, _| {
            string_arg(cf, 0)?;
            ret(cf, Object::Nil)
        },
        "copyTable" => |_, _, cf, n| {
            let t = if n >= 2 {
                copy_table(table_arg(cf, 0)?, table_arg(cf, 1)?.as_ref())?
            } else {
                copy_table(None, table_arg(cf, 0)?.as_ref())?
            };
            ret(cf, Object::Table(t))
        },
        // to the chat of a multiplayer client only
        "showDebugInfoInChat" => |_, _, cf, _| {
            string_arg(cf, 0)?;
            Ok(0)
        },
        // a PZNetKahluaTableImpl, whose own load and save of the network are not needed here
        "convertToPZNetTable" => |_, _, cf, _| {
            let of = table_arg(cf, 0)?.ok_or_else(npe)?;
            let t = KahluaTableImpl::new_ref();
            for (k, v) in KahluaTableImpl::iterate_snapshot(&of) {
                KahluaTableImpl::rawset(&t, k, v);
            }
            ret(cf, Object::Table(t))
        },
        // DebugType.debugln: the game's debug log, kept with the loader's log here.
        "log" => |s, _, cf, n| {
            want_args(n, false, 2)?;
            let ty = cf.get(0).java_to_string();
            let msg = string_arg(cf, 1)?.unwrap_or_else(|| "null".into());
            s.loader.borrow_mut().log.push(format!("{ty}: {msg}"));
            Ok(0)
        },
        // the desktop Lua UI runtime's globals (from upstream) only where no ported module above answers the name:
        // a ported, oracle-checked one (getSoundManager in exposed_boot) wins
        _ => return super::ui_runtime::global_method(name),
    })
}

/// The `Object... args` of a varargs Java method from Lua argument 1 on, as `String.formatted` sees them (Kahlua
/// numbers are Doubles). Another object is its class, `toString()` and the identity hash that `toString` prints
/// (this port's, as in every `Class@hash`; 0 for an object whose `toString` prints none).
pub(super) fn format_args(cf: &FrameRef, n: i32) -> Result<Vec<FormatArg>, Fail> {
    Ok((1..n)
        .map(|i| match cf.get(i) {
            Object::Nil => FormatArg::Null,
            Object::String(s) => FormatArg::Str(rstr(&s)),
            Object::Number(d) => FormatArg::Double(d),
            Object::Boolean(b) => FormatArg::Bool(b),
            o => {
                let class = match &o {
                    Object::Table(_) => "se.krka.kahlua.j2se.KahluaTableImpl",
                    Object::Closure(_) => "se.krka.kahlua.vm.LuaClosure",
                    Object::Coroutine(_) => "se.krka.kahlua.vm.Coroutine",
                    Object::Function(f) => f.class().name,
                    Object::Userdata(u) => u.class().name,
                    _ => "java.lang.Object",
                };
                let string = o.java_to_string();
                let hash_code = string
                    .rsplit_once('@')
                    .and_then(|(_, h)| i64::from_str_radix(h, 16).ok())
                    .map_or(0, |h| h as i32);
                FormatArg::Object {
                    class: class.to_string(),
                    string,
                    hash_code,
                }
            }
        })
        .collect())
}

/// zombie.core.Translator.getText(String, Object...): through the client's Translator when its startup ran
/// (`Translator.loadFiles`), else as in a state where no translation file is loaded.
pub(super) fn translator_get_text(
    s: &Rc<JavaStatics>,
    desc: &str,
    args: &[FormatArg],
) -> Result<String, Fail> {
    if let Some(client) = s.state.client.borrow().clone() {
        return client
            .translator
            .borrow_mut()
            .get_text(desc, args)
            .map_err(|m| Fail::Lua(Throwable::runtime(m)));
    }
    translator_get_text_unloaded(desc)
}

/// zombie.core.Translator.getText in a state where no translation file is loaded: every key is missing, so the
/// key itself is the text, formatted with the arguments (`String.formatted`, which a key without `%` leaves as
/// it is) and with `<br>` turned into newlines.
fn translator_get_text_unloaded(desc: &str) -> Result<String, Fail> {
    if desc.contains('%') {
        return Err(Fail::Lua(Throwable::runtime(format!(
            "not ported: Translator.getText formatting of \"{desc}\""
        ))));
    }
    Ok(if desc.contains("<br>") || desc.contains("<BR>") {
        desc.replace("<br>", "\n").replace("<BR>", "\n")
    } else {
        desc.to_string()
    })
}

/// zombie.Lua.LuaManager.copyTable: `to` wiped (or a new table), then every entry of `from`, tables copied deeply.
pub fn copy_table(to: Option<TableRef>, from: Option<&TableRef>) -> R<TableRef> {
    let to = match to {
        Some(t) => {
            t.borrow_mut().wipe();
            t
        }
        None => KahluaTableImpl::new_ref(),
    };
    if let Some(from) = from {
        for (k, v) in KahluaTableImpl::iterate_snapshot(from) {
            let v = match v {
                Object::Table(t) => Object::Table(copy_table(None, Some(&t))?),
                v => v,
            };
            KahluaTableImpl::rawset(&to, k, v);
        }
    }
    Ok(to)
}

/// Core.getInstance()
pub(super) fn core(s: &Rc<JavaStatics>) -> Rc<CoreObject> {
    s.state
        .core
        .borrow_mut()
        .get_or_insert_with(|| Rc::new(CoreObject::new()))
        .clone()
}

/// `(Core.width, Core.height)`: Core.getInstance().getScreenWidth() / getScreenHeight()
pub fn core_size(s: &Rc<JavaStatics>) -> (i32, i32) {
    let c = core(s);
    (c.width.get(), c.height.get())
}

/// zombie.core.Core.setDisplayModeInternal: nothing when the display already has that size, fullscreen flag and
/// `optionBorderlessWindow`; else `fullScreen` takes `fullscreen` and the target mode is the primary monitor's desktop
/// size (borderless window), the size asked (window) or `choose_fullscreen`'s mode (fullscreen; none: "Failed to find
/// value mode", the display unchanged). Display.setDisplayMode / setDisplayModeAndFullscreen are the window client's
/// (`DisplayHost.pending`); `Display` reports the new mode at once, as lwjglx does after glfwSetWindowSize.
pub fn set_display_mode(
    c: &CoreObject,
    width: i32,
    height: i32,
    fullscreen: bool,
    log: &mut Vec<String>,
) {
    use crate::zombie::core::core_options::Opt;
    let borderless =
        matches!(c.options.borrow().get("optionBorderlessWindow"), Opt::Bool(b) if b.value);
    let cur = c.display.current.get();
    if cur.width == width
        && cur.height == height
        && cur.fullscreen == fullscreen
        && cur.borderless == borderless
    {
        return;
    }
    if let Opt::Bool(b) = c.options.borrow_mut().get_mut("fullScreen") {
        b.value = fullscreen;
    }
    let desktop = c.display.desktop.get();
    let target = if !fullscreen {
        Some(if borderless {
            (desktop.width, desktop.height)
        } else {
            (width, height)
        })
    } else {
        let modes = c.display.modes.borrow();
        crate::zombie::core::display_mode::choose_fullscreen(&modes, width, height, desktop)
            .map(|i| (modes[i].width, modes[i].height))
    };
    let Some((w, h)) = target else {
        log.push(format!(
            "Failed to find value mode: {width}x{height} fs={fullscreen}"
        ));
        return;
    };
    let next = super::client_boot::DisplayRequest {
        width: w,
        height: h,
        fullscreen,
        borderless,
    };
    c.display.current.set(next);
    c.display.pending.borrow_mut().push(next);
    log.push(format!(
        "Display mode changed to {w}x{h} fullScreen={fullscreen}"
    ));
}

/// zombie.core.Core.setScreenSize: when the size changes, `Core.width/height` take it and
/// `LuaEventManager.triggerEvent("OnResolutionChange", oldWidth, oldHeight, width, height)` runs. NOT PORTED: the
/// debug context, the offscreen buffer's re-creation (none in the menu) and the players' `dirtyRecalcGridStackTime`.
/// Returns the log lines and each callback's error.
pub fn set_screen_size(
    s: &Rc<JavaStatics>,
    thread: &mut KahluaThread,
    width: i32,
    height: i32,
) -> Vec<String> {
    let c = core(s);
    let (old_width, old_height) = (c.width.get(), c.height.get());
    let mut log = Vec::new();
    if old_width == width && old_height == height {
        return log;
    }
    let full = matches!(
        c.options.borrow().get("fullScreen"),
        crate::zombie::core::core_options::Opt::Bool(b) if b.value
    );
    log.push(format!(
        "Screen resolution changed from {old_width}x{old_height} to {width}x{height} fullScreen={full}"
    ));
    c.width.set(width);
    c.height.set(height);
    let params = [old_width, old_height, width, height].map(|v| Object::Number(f64::from(v)));
    let fired = s.env().and_then(|env| {
        s.events
            .trigger_event("OnResolutionChange", &env, thread, &params)
    });
    match fired {
        Ok(results) => {
            for (_, r) in results {
                if !matches!(r.first(), Some(Object::Boolean(true))) {
                    let msg = r.get(1).map(Object::java_to_string).unwrap_or_default();
                    log.push(format!("OnResolutionChange: {msg}"));
                }
            }
        }
        Err(e) => log.push(format!("OnResolutionChange: {e:?}")),
    }
    log
}

// ---- methods ----

/// The written method `name` of class `class` (instance or static), if any.
pub fn method(class: &str, name: &str, has_self: bool) -> Option<Imp> {
    if has_self {
        if let Some(f) = common_instance_method(class, name) {
            return Some(f);
        }
        return instance_method(class, name);
    }
    static_method(class, name)
}

/// Methods every exposed object answers the same way: an enum's name/ordinal/toString, a registry constant's
/// toString and identity equals.
fn common_instance_method(class: &str, name: &str) -> Option<Imp> {
    let registry = LOCATION_REGISTRIES.contains(&class)
        || class == "zombie.input.KeybindId"
        || class == "zombie.scripting.objects.ModelKey"
        || class == "zombie.scripting.objects.ItemKey";
    Some(match name {
        // a plain class with a `name()` of its own, not an enum (zombie.core.Language)
        "name" if class == "zombie.core.Language" => return None,
        "name" => |_, _, cf, _| match cf.get(0) {
            Object::Userdata(u) => match u.as_any().downcast_ref::<JavaEnum>() {
                Some(e) => ret_str(cf, Some(e.name)),
                None => Err(npe()),
            },
            _ => Err(npe()),
        },
        "ordinal" => |_, _, cf, _| match cf.get(0) {
            Object::Userdata(u) => match u.as_any().downcast_ref::<JavaEnum>() {
                Some(e) => ret_int(cf, e.ordinal),
                None => Err(npe()),
            },
            _ => Err(npe()),
        },
        "toString" => |_, _, cf, _| ret(cf, Object::str(&cf.get(0).java_to_string())),
        "equals" if registry || is_enum_class(class) => |_, _, cf, _| {
            let same = cf.get(0).same(&cf.get(1));
            ret_bool(cf, same)
        },
        _ => return None,
    })
}

fn is_enum_class(class: &str) -> bool {
    super::exposed_table::CLASSES.iter().any(|c| {
        super::exposed_table::JAVA_CLASSES[usize::from(c.class)].name == class
            && c.statics
                .iter()
                .any(|(_, s)| matches!(s, super::exposer::Static::Enum(..)))
    })
}

/// SandboxOptions' static methods.
fn static_sandbox_method(class: &str, name: &str) -> Option<Imp> {
    Some(match (class, name) {
        // SandboxOptions(): a new set of options (another object than SandboxOptions.instance): defines.lua and
        // Apocalypse.lua run again (so does the Lua state they change), then the defaults are the current values.
        ("zombie.SandboxOptions", "new") => |s, t, cf, n| {
            want_args(n, false, 0)?;
            let o = sandbox_options_new(s, t)?;
            ret(cf, ud(Rc::new(SandboxOptionsObject(RefCell::new(o)))))
        },
        _ => return None,
    })
}

/// The registry id of a JavaObject receiver.
pub(super) fn registry_id(cf: &FrameRef) -> Result<&'static str, Fail> {
    match cf.get(0) {
        Object::Userdata(u) => u
            .as_any()
            .downcast_ref::<JavaObject>()
            .map(|o| o.id)
            .ok_or_else(npe),
        _ => Err(npe()),
    }
}

fn static_method(class: &str, name: &str) -> Option<Imp> {
    if let Some(f) = super::foraging::static_method(class, name) {
        return Some(f);
    }
    if let Some(f) = super::fishing::static_method(class, name) {
        return Some(f);
    }
    if class == super::battery_charger::CLASS {
        return super::battery_charger::static_method(name);
    }
    if class == super::iso_trap::CLASS {
        return super::iso_trap::static_method(name);
    }
    if class == super::generator::CLASS {
        return super::generator::static_method(name);
    }
    if let Some(f) = super::vehicles::exposed_player::static_method(class, name) {
        return Some(f);
    }
    if let Some(f) = super::window_items::static_method(class, name) {
        return Some(f);
    }
    if let Some(f) = super::barricades::static_method(class, name)
        .or_else(|| super::item_extra::static_method(class, name))
        .or_else(|| super::small_extra::static_method(class, name))
        .or_else(|| super::misc_extra::static_method(class, name))
        .or_else(|| super::seats::static_method(class, name))
        .or_else(|| super::wall_corner::static_method(class, name))
        .or_else(|| super::mannequin::static_method(class, name))
        .or_else(|| super::square_extra::static_method(class, name))
    {
        return Some(f);
    }
    if let Some(f) = super::trees::static_method(class, name) {
        return Some(f);
    }
    if let Some(f) = super::building::static_method(class, name)
        .or_else(|| super::fire::static_method(class, name))
    {
        return Some(f);
    }
    if let Some(f) = super::vehicles::device::static_method(class, name) {
        return Some(f);
    }
    if let Some(f) = super::moveables::static_method(class, name) {
        return Some(f);
    }
    if let Some(f) = super::crafting::static_method(class, name) {
        return Some(f);
    }
    if let Some(f) = super::animals::static_method(class, name) {
        return Some(f);
    }
    if let Some(f) = super::exposed_role::static_method(class, name) {
        return Some(f);
    }
    if let Some(f) = super::item_fields::static_method(class, name) {
        return Some(f);
    }
    if let Some(f) = super::exposed_global_objects::static_method(class, name) {
        return Some(f);
    }
    if let Some(f) = super::exposed_forecaster::static_method(class, name) {
        return Some(f);
    }
    if let Some(f) = super::exposed_animals::static_method(class, name) {
        return Some(f);
    }
    if let Some(f) = super::exposed_radio::static_method(class, name) {
        return Some(f);
    }
    if let Some(f) = super::exposed_map_zones::static_method(class, name) {
        return Some(f);
    }
    if let Some(f) = super::world_state::static_method(class, name) {
        return Some(f);
    }
    if let Some(f) = super::fluid_container::static_method(class, name) {
        return Some(f);
    }
    if let Some(f) = super::new_game_player::static_method(class, name) {
        return Some(f);
    }
    if let Some(f) = super::exposed_spawn_select::static_method(class, name) {
        return Some(f);
    }
    if let Some(f) = super::exposed_character::static_method(class, name) {
        return Some(f);
    }
    if let Some(f) = super::exposed_sprites::static_method(class, name) {
        return Some(f);
    }
    if let Some(f) = super::exposed_doors::static_method(class, name) {
        return Some(f);
    }
    if let Some(f) = super::world_click::static_method(class, name) {
        return Some(f);
    }
    if let Some(f) = super::world_object::static_method(class, name) {
        return Some(f);
    }
    if let Some(f) = super::context_menu_logic::static_method(class, name) {
        return Some(f);
    }
    if let Some(f) = super::exercise::static_method(class, name) {
        return Some(f);
    }
    if let Some(f) = super::sleep::static_method(class, name) {
        return Some(f);
    }
    if let Some(f) = super::floor_items::static_method(class, name) {
        return Some(f);
    }
    if let Some(f) = super::transfer::static_method(class, name) {
        return Some(f);
    }
    if let Some(f) = super::timed_action::static_method(class, name) {
        return Some(f);
    }
    if let Some(f) = super::exposed_health_panel::static_method(class, name) {
        return Some(f);
    }
    if let Some(f) = super::exposed_radial_menu::static_method(class, name) {
        return Some(f);
    }
    if let Some(f) = super::exposed_atom_ui::static_method(class, name) {
        return Some(f);
    }
    if let Some(f) = super::exposed_vehicle_gauge::static_method(class, name) {
        return Some(f);
    }
    if let Some(f) = super::exposed_designation_zone::static_method(class, name) {
        return Some(f);
    }
    if let Some(f) = super::exposed_survival_guide::static_method(class, name) {
        return Some(f);
    }
    if let Some(f) = super::exposed_item_container::static_method(class, name) {
        return Some(f);
    }
    if let Some(f) = super::exposed_moodles_ui::static_method(class, name) {
        return Some(f);
    }
    if let Some(f) = super::exposed_map_symbols::static_method(class, name) {
        return Some(f);
    }
    if let Some(f) = super::exposed_map_visited::static_method(class, name) {
        return Some(f);
    }
    if let Some(f) = super::evolved_recipe::static_method(class, name) {
        return Some(f);
    }
    if let Some(f) = super::item_repair::static_method(class, name) {
        return Some(f);
    }
    if let Some(f) = super::item_weapon_parts::static_method(class, name) {
        return Some(f);
    }
    if let Some(f) = super::exposed_window_methods::static_method(class, name) {
        return Some(f);
    }
    if let Some(f) = super::exposed_map_windows::static_method(class, name) {
        return Some(f);
    }
    if let Some(f) = super::exposed_search_mode::static_method(class, name) {
        return Some(f);
    }
    if let Some(f) = static_sandbox_method(class, name) {
        return Some(f);
    }
    if let Some(f) = super::exposed_inventory_item::static_method(class, name) {
        return Some(f);
    }
    if let Some(f) = super::exposed_ui::static_method(class, name) {
        return Some(f);
    }
    if let Some(f) = super::exposed_game::static_method(class, name) {
        return Some(f);
    }
    if let Some(f) = super::exposed_world::static_method(class, name) {
        return Some(f);
    }
    if let Some(f) = super::exposed_boot::static_method(class, name) {
        return Some(f);
    }
    if let Some(f) = super::exposed_definitions::static_method(class, name) {
        return Some(f);
    }
    if let Some(f) = super::exposed_credits::static_method(class, name) {
        return Some(f);
    }
    if let Some(f) = super::exposed_colors::static_method(class, name) {
        return Some(f);
    }
    if let Some(f) = super::exposed_world_map::static_method(class, name) {
        return Some(f);
    }
    if let Some(f) = super::exposed_savefile::static_method(class, name) {
        return Some(f);
    }
    if let Some(f) = super::exposed_calendar::static_method(class, name) {
        return Some(f);
    }
    if let Some(f) = super::exposed_game_time::static_method(class, name) {
        return Some(f);
    }
    if let Some(f) = super::exposed_client::static_method(class, name) {
        return Some(f);
    }
    Some(match (class, name) {
        ("zombie.characters.WornItems.BodyLocations", "getGroup") => |s, _, cf, n| {
            want_args(n, false, 1)?;
            let id = string_arg_nn(cf, 0)?;
            let g = s.state.body_locations.borrow_mut().get_group(&id)?;
            ret(cf, ud(g))
        },
        ("zombie.characters.AttachedItems.AttachedLocations", "getGroup") => |s, _, cf, n| {
            want_args(n, false, 1)?;
            let id = string_arg_nn(cf, 0)?;
            let g = s.state.attached_locations.borrow_mut().get_group(&id)?;
            ret(cf, ud(g))
        },
        ("zombie.worldMap.symbols.MapSymbolDefinitions", "getInstance") => |s, _, cf, _| {
            let m = s
                .state
                .map_symbol_definitions
                .borrow_mut()
                .get_or_insert_with(|| Rc::new(MapSymbolDefinitions::default()))
                .clone();
            ret(cf, ud(m))
        },
        ("zombie.core.Core", "getInstance") => |s, _, cf, _| ret(cf, ud(core(s))),
        // ArrayList(), ArrayList(int), ArrayList(Collection)
        ("java.util.ArrayList", "new") => |s, _, cf, n| {
            let list = ArrayListObject::default();
            if n == 1 {
                match cf.get(0) {
                    Object::Number(d) if d < 0.0 => {
                        return Err(Throwable::Java {
                            class: "java.lang.IllegalArgumentException",
                            message: Some(format!("Illegal Capacity: {}", d as i32)),
                        }
                        .into())
                    }
                    Object::Number(_) => {}
                    Object::Userdata(u) => match u.as_any().downcast_ref::<ArrayListObject>() {
                        Some(other) => *list.0.borrow_mut() = other.0.borrow().clone(),
                        // a set gives its elements in the table's order (HashSet read back in the saved order; bins
                        // of 8 and more may differ, `java::hash_map_order`)
                        None => match u
                            .as_any()
                            .downcast_ref::<super::instance_item::HashSetObject>()
                        {
                            Some(set) => {
                                let names: Vec<String> = set.elements(s)?.into_iter().collect();
                                let keys: Vec<&str> = names.iter().map(String::as_str).collect();
                                let order = crate::java::hash_map_order(&keys);
                                *list.0.borrow_mut() =
                                    order.into_iter().map(|i| Object::str(&names[i])).collect();
                            }
                            None => {
                                return Err(type_error("Collection", &Object::Userdata(u.clone())))
                            }
                        },
                    },
                    o => return Err(type_error("int", &o)),
                }
            }
            ret(cf, ud(Rc::new(list)))
        },
        // Vector2(), Vector2(float, float), Vector2(Vector2)
        ("zombie.iso.Vector2", "new") => |_, _, cf, n| {
            let v = match n {
                0 => Vector2::default(),
                2 => Vector2::new(float_arg(cf, 0)?, float_arg(cf, 1)?),
                _ => match cf.get(0) {
                    Object::Userdata(u) => match u.as_any().downcast_ref::<Vector2Object>() {
                        Some(o) => *o.0.borrow(),
                        None => return Err(type_error("Vector2", &Object::Userdata(u.clone()))),
                    },
                    o => return Err(type_error("Vector2", &o)),
                },
            };
            ret(cf, ud(Rc::new(Vector2Object(RefCell::new(v)))))
        },
        // ColorInfo(), ColorInfo(float, float, float, float)
        ("zombie.core.textures.ColorInfo", "new") => |_, _, cf, n| {
            let c = if n == 0 {
                ColorInfo::new(1.0, 1.0, 1.0, 1.0)
            } else {
                want_args(n, false, 4)?;
                ColorInfo::new(
                    float_arg(cf, 0)?,
                    float_arg(cf, 1)?,
                    float_arg(cf, 2)?,
                    float_arg(cf, 3)?,
                )
            };
            ret(cf, ud(Rc::new(c)))
        },
        _ => return None,
    })
}

fn location_arg(cf: &FrameRef, i: i32) -> Object {
    cf.get(i)
}

fn instance_method(class: &str, name: &str) -> Option<Imp> {
    if let Some(f) = super::radio_devices::instance_method(class, name) {
        return Some(f);
    }
    if let Some(f) = super::animals::instance_method(class, name) {
        return Some(f);
    }
    if let Some(f) = super::live_zones::instance_method(class, name) {
        return Some(f);
    }
    if let Some(f) = super::foraging::instance_method(class, name) {
        return Some(f);
    }
    if let Some(f) = super::fishing::instance_method(class, name) {
        return Some(f);
    }
    if let Some(f) = super::floor_blood::instance_method(class, name) {
        return Some(f);
    }
    if let Some(f) = super::traps::instance_method(class, name) {
        return Some(f);
    }
    if let Some(f) = super::vehicles::extra::instance_method(class, name) {
        return Some(f);
    }
    if let Some(f) = super::vehicles::exposed::instance_method(class, name) {
        return Some(f);
    }
    if let Some(f) = super::trees::instance_method(class, name) {
        return Some(f);
    }
    if let Some(f) = super::wall_corner::instance_method(class, name) {
        return Some(f);
    }
    if let Some(f) = super::building::instance_method(class, name) {
        return Some(f);
    }
    if let Some(f) = super::moveables::instance_method(class, name) {
        return Some(f);
    }
    if let Some(f) = super::corpse_object::instance_method(class, name) {
        return Some(f);
    }
    if let Some(f) = super::exposed_xp::perk_info_method(class, name) {
        return Some(f);
    }
    if let Some(f) = super::crafting::instance_method(class, name) {
        return Some(f);
    }
    if let Some(f) = super::sound_host::instance_method(class, name) {
        return Some(f);
    }
    if let Some(method) = super::character_spawn::instance_method(class, name) {
        return Some(method);
    }
    if let Some(f) = super::instance_item::instance_method(class, name) {
        return Some(f);
    }
    if let Some(f) = super::world_state::instance_method(class, name) {
        return Some(f);
    }
    if let Some(f) = super::exposed_sprites::instance_method(class, name) {
        return Some(f);
    }
    if let Some(f) = super::exposed_doors::instance_method(class, name) {
        return Some(f);
    }
    if let Some(f) = super::world_object::instance_method(class, name) {
        return Some(f);
    }
    if let Some(f) = super::object_picker::instance_method(class, name) {
        return Some(f);
    }
    if let Some(f) = super::mannequin::instance_method(class, name) {
        return Some(f);
    }
    if let Some(f) = super::exposed_inventory_item::instance_method(class, name) {
        return Some(f);
    }
    if let Some(f) = super::exposed_item_container::instance_method(class, name) {
        return Some(f);
    }
    if let Some(f) = super::exposed_stats::instance_method(class, name) {
        return Some(f);
    }
    if let Some(f) = super::exposed_map_visited::instance_method(class, name) {
        return Some(f);
    }
    if let Some(f) = super::evolved_recipe::instance_method(class, name) {
        return Some(f);
    }
    if let Some(f) = super::item_repair::instance_method(class, name) {
        return Some(f);
    }
    if let Some(f) = super::firearm::instance_method(class, name) {
        return Some(f);
    }
    if let Some(f) = super::window_items::instance_method(class, name) {
        return Some(f);
    }
    if let Some(f) = super::placement::instance_method(class, name) {
        return Some(f);
    }
    if let Some(f) = super::item_menu::instance_method(class, name) {
        return Some(f);
    }
    if let Some(f) = super::item_garment::instance_method(class, name) {
        return Some(f);
    }
    if let Some(f) = super::exposed_window_methods::instance_method(class, name) {
        return Some(f);
    }
    if let Some(f) = super::exposed_map_windows::instance_method(class, name) {
        return Some(f);
    }
    if let Some(f) = super::exposed_search_mode::instance_method(class, name) {
        return Some(f);
    }
    if let Some(f) = super::overhead_text::instance_method(class, name) {
        return Some(f);
    }
    if let Some(f) = super::exposed_player::instance_method(class, name) {
        return Some(f);
    }
    if let Some(f) = super::timed_action::instance_method(class, name) {
        return Some(f);
    }
    if let Some(f) = super::sleep::instance_method(class, name) {
        return Some(f);
    }
    if let Some(f) = super::fluid_container::instance_method(class, name) {
        return Some(f);
    }
    if let Some(f) = super::exposed_body::instance_method(class, name) {
        return Some(f);
    }
    if let Some(f) = super::exposed_character::instance_method(class, name) {
        return Some(f);
    }
    if let Some(f) = super::exposed_health_panel::instance_method(class, name) {
        return Some(f);
    }
    if let Some(f) = super::exposed_radial_menu::instance_method(class, name) {
        return Some(f);
    }
    if let Some(f) = super::exposed_atom_ui::instance_method(class, name) {
        return Some(f);
    }
    if let Some(f) = super::exposed_vehicle_gauge::instance_method(class, name) {
        return Some(f);
    }
    if let Some(f) = super::exposed_survival_guide::instance_method(class, name) {
        return Some(f);
    }
    if let Some(f) = super::exposed_speed_controls::instance_method(class, name) {
        return Some(f);
    }
    if let Some(f) = super::exposed_world_map::instance_method(class, name)
        .or_else(|| super::exposed_map_symbols::instance_method(class, name))
        .or_else(|| super::exposed_map_style::instance_method(class, name))
        .or_else(|| super::exposed_map_streets::instance_method(class, name))
    {
        return Some(f);
    }
    if let Some(f) = super::exposed_mods::instance_method(class, name) {
        return Some(f);
    }
    if let Some(f) = super::exposed_savefile::instance_method(class, name) {
        return Some(f);
    }
    if let Some(f) = super::exposed_map_zones::instance_method(class, name) {
        return Some(f);
    }
    if let Some(f) = super::new_game_player::instance_method(class, name) {
        return Some(f);
    }
    if let Some(f) = super::exposed_spawn_select::instance_method(class, name) {
        return Some(f);
    }
    if let Some(f) = super::exposed_calendar::instance_method(class, name) {
        return Some(f);
    }
    if let Some(f) = super::barricades::instance_method(class, name)
        .or_else(|| super::object_state::instance_method(class, name))
        .or_else(|| super::item_extra::instance_method(class, name))
        .or_else(|| super::player_extra::instance_method(class, name))
        .or_else(|| super::small_extra::instance_method(class, name))
        .or_else(|| super::misc_extra::instance_method(class, name))
        .or_else(|| super::seats::instance_method(class, name))
        .or_else(|| super::force_open::instance_method(class, name))
        .or_else(|| super::item_swap::instance_method(class, name))
        .or_else(|| super::corpse_drag::container_method(class, name))
        .or_else(|| super::object_extra::instance_method(class, name))
        .or_else(|| super::fire::instance_method(class, name))
        .or_else(|| super::square_extra::instance_method(class, name))
        .or_else(|| super::wall_extra::instance_method(class, name))
    {
        return Some(f);
    }
    if let Some(f) = super::exposed_server_settings::instance_method(class, name) {
        return Some(f);
    }
    if let Some(f) = super::exposed_role::instance_method(class, name) {
        return Some(f);
    }
    if let Some(f) = super::item_fields::instance_method(class, name) {
        return Some(f);
    }
    if let Some(f) = super::exposed_global_objects::instance_method(class, name) {
        return Some(f);
    }
    if let Some(f) = super::exposed_animals::instance_method(class, name) {
        return Some(f);
    }
    if let Some(f) = super::exposed_radio::instance_method(class, name) {
        return Some(f);
    }
    if let Some(f) = super::exposed_forecaster::instance_method(class, name) {
        return Some(f);
    }
    if let Some(f) = super::exposed_climate::instance_method(class, name) {
        return Some(f);
    }
    if let Some(f) = super::exposed_game_time::instance_method(class, name) {
        return Some(f);
    }
    if let Some(f) = super::exposed_io::instance_method(class, name) {
        return Some(f);
    }
    if let Some(f) = super::exposed_core::instance_method(class, name) {
        return Some(f);
    }
    if let Some(f) = super::exposed_ui::instance_method(class, name) {
        return Some(f);
    }
    if let Some(f) = super::exposed_game::instance_method(class, name) {
        return Some(f);
    }
    if let Some(f) = super::exposed_world::instance_method(class, name) {
        return Some(f);
    }
    if let Some(f) = super::exposed_boot::instance_method(class, name) {
        return Some(f);
    }
    if let Some(f) = super::exposed_creation::instance_method(class, name) {
        return Some(f);
    }
    if let Some(f) = super::exposed_definitions::instance_method(class, name) {
        return Some(f);
    }
    if let Some(f) = super::exposed_credits::instance_method(class, name) {
        return Some(f);
    }
    if let Some(f) = super::exposed_colors::instance_method(class, name) {
        return Some(f);
    }
    if let Some(f) = super::exposed_client::instance_method(class, name) {
        return Some(f);
    }
    Some(match (class, name) {
        ("zombie.SandboxOptions", "initSandboxVars") => |s, _, cf, _| {
            let env = s.env()?;
            let vars = match KahluaTableImpl::rawget(&env, &Object::str("SandboxVars"))? {
                Object::Table(t) => t,
                Object::Nil => return Err(npe()),
                o => return Err(Throwable::class_cast(&o, "se.krka.kahlua.vm.KahluaTable").into()),
            };
            with_this!(
                cf,
                SandboxOptionsObject,
                o,
                o.0.borrow_mut().init_sandbox_vars(&vars)
            )?;
            Ok(0)
        },
        // zombie.SandboxOptions.copyValuesFrom(other): a null `other` is a NullPointerException; else every option
        // takes `other`'s getValueAsObject through setValueFromObject, in order
        ("zombie.SandboxOptions", "copyValuesFrom") => |_, _, cf, n| {
            want_args(n, true, 1)?;
            let other: Vec<Object> = match cf.get(1) {
                Object::Userdata(u) => match u.as_any().downcast_ref::<SandboxOptionsObject>() {
                    Some(o) => {
                        let o = o.0.borrow();
                        (0..o.get_num_options())
                            .map(|i| o.value_as_object(i))
                            .collect()
                    }
                    None => {
                        return Err(type_error(
                            "zombie.SandboxOptions",
                            &Object::Userdata(u.clone()),
                        ))
                    }
                },
                Object::Nil => return Err(npe()),
                o => return Err(type_error("zombie.SandboxOptions", &o)),
            };
            with_this!(cf, SandboxOptionsObject, o, {
                let mut o = o.0.borrow_mut();
                for (i, v) in other.iter().enumerate() {
                    o.set_value_from_object(i, v);
                }
            });
            Ok(0)
        },
        // zombie.SandboxOptions.randomWaterShut(modifier): Rand.Next(0, 30 / 60 / 180 / 360 / 1800) for 2..6,
        // Rand.Next(60, 180) for 7, Rand.Next(180, 360) for 8, Integer.MAX_VALUE for 9, -1 otherwise
        ("zombie.SandboxOptions", "randomWaterShut") => |s, _, cf, n| random_shut(s, cf, n, 0, -1),
        // zombie.SandboxOptions.randomElectricityShut(modifier): the same with 14 as the low bound of 2..6
        ("zombie.SandboxOptions", "randomElectricityShut") => {
            |s, _, cf, n| random_shut(s, cf, n, 14, -1)
        }
        // zombie.SandboxOptions.set(name, o): a null name or value is an IllegalArgumentException, an unknown name too
        // ("unknown SandboxOption \"name\""); else the option's setValueFromObject
        ("zombie.SandboxOptions", "set") => |_, _, cf, n| {
            want_args(n, true, 2)?;
            let name = match cf.get(1) {
                Object::String(s) => crate::se::krka::kahlua::vm::object::rstr(&s),
                Object::Nil => {
                    return Err(Fail::Java(Throwable::Java {
                        class: "java.lang.IllegalArgumentException",
                        message: None,
                    }))
                }
                o => return Err(type_error("String", &o)),
            };
            let v = cf.get(2);
            if v.is_nil() {
                return Err(Fail::Java(Throwable::Java {
                    class: "java.lang.IllegalArgumentException",
                    message: None,
                }));
            }
            with_this!(cf, SandboxOptionsObject, o, {
                let mut o = o.0.borrow_mut();
                match o.get_option_by_name(&name) {
                    Some(i) => {
                        o.set_value_from_object(i, &v);
                        Ok(())
                    }
                    None => Err(Fail::Java(Throwable::Java {
                        class: "java.lang.IllegalArgumentException",
                        message: Some(format!("unknown SandboxOption \"{name}\"")),
                    })),
                }
            })?;
            Ok(0)
        },
        ("zombie.SandboxOptions", "resetToDefault") => |_, _, cf, n| {
            want_args(n, true, 0)?;
            with_this!(
                cf,
                SandboxOptionsObject,
                o,
                o.0.borrow_mut().reset_to_default()
            );
            Ok(0)
        },
        // zombie.SandboxOptions.toLua: every option writes its value to SandboxVars
        ("zombie.SandboxOptions", "toLua") => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let env = s.env()?;
            let vars = match KahluaTableImpl::rawget(&env, &Object::str("SandboxVars"))? {
                Object::Table(t) => t,
                Object::Nil => return Err(npe()),
                o => return Err(Throwable::class_cast(&o, "se.krka.kahlua.vm.KahluaTable").into()),
            };
            with_this!(cf, SandboxOptionsObject, o, {
                let o = o.0.borrow();
                (0..o.get_num_options()).try_for_each(|i| o.to_table(i, &vars))
            })?;
            Ok(0)
        },
        // ---- BodyLocationGroup ----
        ("zombie.characters.WornItems.BodyLocationGroup", "getId") => {
            |_, _, cf, _| with_this!(cf, BodyLocationGroup, g, ret_str(cf, Some(&g.id)))
        }
        ("zombie.characters.WornItems.BodyLocationGroup", "getLocation") => |_, _, cf, _| {
            with_this!(
                cf,
                BodyLocationGroup,
                g,
                ret_opt(cf, g.get_location(&location_arg(cf, 1)))
            )
        },
        ("zombie.characters.WornItems.BodyLocationGroup", "getOrCreateLocation") => {
            |_, _, cf, n| {
                want_args(n, true, 1)?;
                with_this!(cf, BodyLocationGroup, g, {
                    let l = g.get_or_create_location(&location_arg(cf, 1));
                    ret(cf, ud(l))
                })
            }
        }
        ("zombie.characters.WornItems.BodyLocationGroup", "getLocationByIndex") => |_, _, cf, _| {
            with_this!(
                cf,
                BodyLocationGroup,
                g,
                ret_opt(cf, g.get_location_by_index(int_arg(cf, 1)?))
            )
        },
        ("zombie.characters.WornItems.BodyLocationGroup", "moveLocationToIndex") => {
            |_, _, cf, _| {
                with_this!(cf, BodyLocationGroup, g, {
                    g.move_location_to_index(&location_arg(cf, 1), int_arg(cf, 2)?);
                    Ok(0)
                })
            }
        }
        ("zombie.characters.WornItems.BodyLocationGroup", "size") => {
            |_, _, cf, _| with_this!(cf, BodyLocationGroup, g, ret_int(cf, g.size()))
        }
        ("zombie.characters.WornItems.BodyLocationGroup", "indexOf") => |_, _, cf, _| {
            with_this!(
                cf,
                BodyLocationGroup,
                g,
                ret_int(cf, g.index_of(&location_arg(cf, 1)))
            )
        },
        ("zombie.characters.WornItems.BodyLocationGroup", "setExclusive") => |_, _, cf, n| {
            want_args(n, true, 2)?;
            with_this!(
                cf,
                BodyLocationGroup,
                g,
                g.set_exclusive(&location_arg(cf, 1), &location_arg(cf, 2))
            )?;
            Ok(0)
        },
        ("zombie.characters.WornItems.BodyLocationGroup", "isExclusive") => |_, _, cf, _| {
            let b = with_this!(
                cf,
                BodyLocationGroup,
                g,
                g.is_exclusive(&location_arg(cf, 1), &location_arg(cf, 2))
            )?;
            ret_bool(cf, b)
        },
        ("zombie.characters.WornItems.BodyLocationGroup", "setHideModel") => |_, _, cf, n| {
            want_args(n, true, 2)?;
            with_this!(
                cf,
                BodyLocationGroup,
                g,
                g.set_hide_model(&location_arg(cf, 1), &location_arg(cf, 2))
            )?;
            Ok(0)
        },
        ("zombie.characters.WornItems.BodyLocationGroup", "isHideModel") => |_, _, cf, _| {
            let b = with_this!(
                cf,
                BodyLocationGroup,
                g,
                g.is_hide_model(&location_arg(cf, 1), &location_arg(cf, 2))
            )?;
            ret_bool(cf, b)
        },
        ("zombie.characters.WornItems.BodyLocationGroup", "setAltModel") => |_, _, cf, n| {
            want_args(n, true, 2)?;
            with_this!(
                cf,
                BodyLocationGroup,
                g,
                g.set_alt_model(&location_arg(cf, 1), &location_arg(cf, 2))
            )?;
            Ok(0)
        },
        ("zombie.characters.WornItems.BodyLocationGroup", "isAltModel") => |_, _, cf, _| {
            let b = with_this!(
                cf,
                BodyLocationGroup,
                g,
                g.is_alt_model(&location_arg(cf, 1), &location_arg(cf, 2))
            )?;
            ret_bool(cf, b)
        },
        ("zombie.characters.WornItems.BodyLocationGroup", "setMultiItem") => |_, _, cf, n| {
            want_args(n, true, 2)?;
            let multi = bool_arg(cf, 2)?;
            with_this!(
                cf,
                BodyLocationGroup,
                g,
                g.set_multi_item(&location_arg(cf, 1), multi)
            )?;
            Ok(0)
        },
        ("zombie.characters.WornItems.BodyLocationGroup", "isMultiItem") => |_, _, cf, _| {
            let b = with_this!(
                cf,
                BodyLocationGroup,
                g,
                g.is_multi_item(&location_arg(cf, 1))
            )?;
            ret_bool(cf, b)
        },
        // ---- BodyLocation ----
        ("zombie.characters.WornItems.BodyLocation", "getId") => {
            |_, _, cf, _| with_this!(cf, BodyLocation, l, ret(cf, l.id.clone()))
        }
        ("zombie.characters.WornItems.BodyLocation", "isMultiItem") => {
            |_, _, cf, _| with_this!(cf, BodyLocation, l, ret_bool(cf, l.multi_item.get()))
        }
        ("zombie.characters.WornItems.BodyLocation", "setMultiItem") => |_, _, cf, _| {
            let multi = bool_arg(cf, 1)?;
            with_this!(cf, BodyLocation, l, l.multi_item.set(multi));
            ret(cf, cf.get(0))
        },
        ("zombie.characters.WornItems.BodyLocation", "setExclusive") => |_, _, cf, _| {
            with_this!(cf, BodyLocation, l, l.set_exclusive(&location_arg(cf, 1)));
            ret(cf, cf.get(0))
        },
        ("zombie.characters.WornItems.BodyLocation", "setHideModel") => |_, _, cf, _| {
            with_this!(cf, BodyLocation, l, l.set_hide_model(&location_arg(cf, 1)));
            ret(cf, cf.get(0))
        },
        ("zombie.characters.WornItems.BodyLocation", "setAltModel") => |_, _, cf, _| {
            with_this!(cf, BodyLocation, l, l.set_alt_model(&location_arg(cf, 1)));
            ret(cf, cf.get(0))
        },
        ("zombie.characters.WornItems.BodyLocation", "isExclusive") => |_, _, cf, _| {
            with_this!(
                cf,
                BodyLocation,
                l,
                ret_bool(cf, l.is_exclusive(&location_arg(cf, 1)))
            )
        },
        ("zombie.characters.WornItems.BodyLocation", "isHideModel") => |_, _, cf, _| {
            with_this!(
                cf,
                BodyLocation,
                l,
                ret_bool(cf, l.is_hide_model(&location_arg(cf, 1)))
            )
        },
        ("zombie.characters.WornItems.BodyLocation", "isAltModel") => |_, _, cf, _| {
            with_this!(
                cf,
                BodyLocation,
                l,
                ret_bool(cf, l.is_alt_model(&location_arg(cf, 1)))
            )
        },
        ("zombie.characters.WornItems.BodyLocation", "isId") => |_, _, cf, _| {
            with_this!(
                cf,
                BodyLocation,
                l,
                ret_bool(cf, l.is_id(&location_arg(cf, 1)))
            )
        },
        // ---- AttachedLocationGroup / AttachedLocation ----
        ("zombie.characters.AttachedItems.AttachedLocationGroup", "getLocation") => {
            |_, _, cf, _| {
                let id = string_arg(cf, 1)?;
                with_this!(
                    cf,
                    AttachedLocationGroup,
                    g,
                    ret_opt(cf, id.and_then(|id| g.get_location(&id)))
                )
            }
        }
        ("zombie.characters.AttachedItems.AttachedLocationGroup", "getOrCreateLocation") => {
            |_, _, cf, n| {
                want_args(n, true, 1)?;
                let id = string_arg_nn(cf, 1)?;
                let l = with_this!(cf, AttachedLocationGroup, g, g.get_or_create_location(&id))?;
                ret(cf, ud(l))
            }
        }
        ("zombie.characters.AttachedItems.AttachedLocationGroup", "getLocationByIndex") => {
            |_, _, cf, _| {
                let i = int_arg(cf, 1)?;
                with_this!(
                    cf,
                    AttachedLocationGroup,
                    g,
                    ret_opt(cf, g.get_location_by_index(i))
                )
            }
        }
        ("zombie.characters.AttachedItems.AttachedLocationGroup", "size") => {
            |_, _, cf, _| with_this!(cf, AttachedLocationGroup, g, ret_int(cf, g.size()))
        }
        ("zombie.characters.AttachedItems.AttachedLocationGroup", "indexOf") => |_, _, cf, _| {
            let id = string_arg(cf, 1)?;
            with_this!(
                cf,
                AttachedLocationGroup,
                g,
                ret_int(cf, id.map_or(-1, |id| g.index_of(&id)))
            )
        },
        ("zombie.characters.AttachedItems.AttachedLocationGroup", "checkValid") => |_, _, cf, _| {
            let id = string_arg_nn(cf, 1)?;
            with_this!(cf, AttachedLocationGroup, g, g.check_valid(&id))?;
            Ok(0)
        },
        ("zombie.characters.AttachedItems.AttachedLocation", "setAttachmentName") => {
            |_, _, cf, n| {
                want_args(n, true, 1)?;
                let name = string_arg(cf, 1)?;
                with_this!(cf, AttachedLocation, l, l.set_attachment_name(name))?;
                Ok(0)
            }
        }
        ("zombie.characters.AttachedItems.AttachedLocation", "getAttachmentName") => {
            |_, _, cf, _| {
                with_this!(cf, AttachedLocation, l, {
                    let name = l.attachment_name.borrow().clone();
                    ret_str(cf, name.as_deref())
                })
            }
        }
        ("zombie.characters.AttachedItems.AttachedLocation", "getId") => {
            |_, _, cf, _| with_this!(cf, AttachedLocation, l, ret_str(cf, Some(&l.id)))
        }
        // ---- MapSymbolDefinitions ----
        // addTexture(id, path), addTexture(id, path, tab), addTexture(id, path, width, height, tab)
        ("zombie.worldMap.symbols.MapSymbolDefinitions", "addTexture") => |_, _, cf, n| {
            let id = string_arg(cf, 1)?.unwrap_or_default();
            let path = string_arg(cf, 2)?.unwrap_or_default();
            with_this!(cf, MapSymbolDefinitions, m, {
                match n - 1 {
                    2 => m.add_texture_sized_by(&id, &path, None, false),
                    3 => m.add_texture_sized_by(&id, &path, string_arg(cf, 3)?.as_deref(), false),
                    5 => m.add_texture(
                        &id,
                        &path,
                        int_arg(cf, 3)?,
                        int_arg(cf, 4)?,
                        string_arg(cf, 5)?.as_deref(),
                    ),
                    got => return Err(arg_count_error(3, got)),
                }
                Ok(0)
            })
        },
        ("zombie.worldMap.symbols.MapSymbolDefinitions", "getSymbolCount") => |_, _, cf, _| {
            with_this!(
                cf,
                MapSymbolDefinitions,
                m,
                ret_int(cf, m.get_symbol_count())
            )
        },
        ("zombie.worldMap.symbols.MapSymbolDefinitions", "getSymbolByIndex") => |_, _, cf, _| {
            let i = int_arg(cf, 1)?;
            with_this!(cf, MapSymbolDefinitions, m, {
                let s = usize::try_from(i)
                    .ok()
                    .and_then(|i| m.symbol_list.borrow().get(i).cloned());
                match s {
                    Some(s) => ret(cf, ud(s)),
                    None => Err(Throwable::Java {
                        class: "java.lang.IndexOutOfBoundsException",
                        message: Some(format!(
                            "Index {i} out of bounds for length {}",
                            m.symbol_list.borrow().len()
                        )),
                    }
                    .into()),
                }
            })
        },
        ("zombie.worldMap.symbols.MapSymbolDefinitions", "getSymbolById") => |_, _, cf, _| {
            let id = string_arg(cf, 1)?;
            with_this!(cf, MapSymbolDefinitions, m, {
                let s = id.and_then(|id| m.symbol_by_id.borrow().get(&id).cloned());
                ret_opt(cf, s)
            })
        },
        ("zombie.worldMap.symbols.MapSymbolDefinitions$MapSymbolDefinition", "getId") => {
            |_, _, cf, _| with_this!(cf, MapSymbolDefinition, d, ret_str(cf, Some(&d.id)))
        }
        ("zombie.worldMap.symbols.MapSymbolDefinitions$MapSymbolDefinition", "getTexturePath") => {
            |_, _, cf, _| {
                with_this!(
                    cf,
                    MapSymbolDefinition,
                    d,
                    ret_str(cf, Some(&d.texture_path))
                )
            }
        }
        ("zombie.worldMap.symbols.MapSymbolDefinitions$MapSymbolDefinition", "getWidth") => {
            |_, _, cf, _| with_this!(cf, MapSymbolDefinition, d, ret_int(cf, d.width))
        }
        ("zombie.worldMap.symbols.MapSymbolDefinitions$MapSymbolDefinition", "getHeight") => {
            |_, _, cf, _| with_this!(cf, MapSymbolDefinition, d, ret_int(cf, d.height))
        }
        ("zombie.worldMap.symbols.MapSymbolDefinitions$MapSymbolDefinition", "getTab") => {
            |_, _, cf, _| with_this!(cf, MapSymbolDefinition, d, ret_str(cf, d.tab.as_deref()))
        }
        // ---- Core ----
        // ---- ColorInfo ----
        ("zombie.core.textures.ColorInfo", "getR") => {
            |_, _, cf, _| with_this!(cf, ColorInfo, c, ret_float(cf, c.r.get()))
        }
        ("zombie.core.textures.ColorInfo", "getG") => {
            |_, _, cf, _| with_this!(cf, ColorInfo, c, ret_float(cf, c.g.get()))
        }
        ("zombie.core.textures.ColorInfo", "getB") => {
            |_, _, cf, _| with_this!(cf, ColorInfo, c, ret_float(cf, c.b.get()))
        }
        ("zombie.core.textures.ColorInfo", "getA") => {
            |_, _, cf, _| with_this!(cf, ColorInfo, c, ret_float(cf, c.a.get()))
        }
        // equals: the four channels of another ColorInfo
        ("zombie.core.textures.ColorInfo", "equals") => |_, _, cf, n| {
            want_args(n, true, 1)?;
            let b = with_this!(
                cf,
                ColorInfo,
                c,
                match cf.get(1) {
                    Object::Userdata(u) =>
                        u.as_any().downcast_ref::<ColorInfo>().is_some_and(|o| {
                            c.r.get() == o.r.get()
                                && c.g.get() == o.g.get()
                                && c.b.get() == o.b.get()
                                && c.a.get() == o.a.get()
                        }),
                    _ => false,
                }
            );
            ret_bool(cf, b)
        },
        // toColor: `new Color(r, g, b, a)` (clamped to [0, 1])
        ("zombie.core.textures.ColorInfo", "toColor") => |_, _, cf, n| {
            want_args(n, true, 0)?;
            let c = with_this!(cf, ColorInfo, c, c.to_color());
            ret(
                cf,
                ud(Rc::new(super::exposed_boot::ColorObject(RefCell::new(c)))),
            )
        },
        // set(ColorInfo) and set(float, float, float, float): the channels, then `this`
        ("zombie.core.textures.ColorInfo", "set") => |_, _, cf, n| {
            match n - 1 {
                1 => {
                    let Object::Userdata(o) = cf.get(1) else {
                        return Err(npe());
                    };
                    let other = o.as_any().downcast_ref::<ColorInfo>().ok_or_else(npe)?;
                    let (r, g, b, a) = (other.r.get(), other.g.get(), other.b.get(), other.a.get());
                    with_this!(cf, ColorInfo, c, c.set(r, g, b, a));
                }
                4 => {
                    let (r, g) = (float_arg(cf, 1)?, float_arg(cf, 2)?);
                    let (b, a) = (float_arg(cf, 3)?, float_arg(cf, 4)?);
                    with_this!(cf, ColorInfo, c, c.set(r, g, b, a));
                }
                _ => {
                    return Err(Fail::Lua(Throwable::runtime(
                        "not ported: ColorInfo.set with these arguments",
                    )))
                }
            }
            ret(cf, cf.get(0))
        },
        ("zombie.core.textures.ColorInfo", "interp") => |_, _, cf, n| {
            want_args(n, true, 3)?;
            let to = cf.get(1);
            let dest = cf.get(3);
            let delta = float_arg(cf, 2)?;
            let (Object::Userdata(to), Object::Userdata(dest)) = (to, dest) else {
                return Err(npe());
            };
            let (Some(to), Some(dest)) = (
                to.as_any().downcast_ref::<ColorInfo>(),
                dest.as_any().downcast_ref::<ColorInfo>(),
            ) else {
                return Err(npe());
            };
            with_this!(cf, ColorInfo, c, c.interp(to, delta, dest));
            Ok(0)
        },
        // ---- ArrayList ----
        // add(E) -> true, add(int, E)
        ("java.util.ArrayList", "add") => |_, _, cf, n| {
            with_this!(cf, ArrayListObject, l, {
                if n - 1 == 2 {
                    let i = int_arg(cf, 1)?;
                    let len = l.0.borrow().len();
                    match usize::try_from(i) {
                        Ok(i) if i <= len => l.0.borrow_mut().insert(i, cf.get(2)),
                        _ => {
                            return Err(Throwable::Java {
                                class: "java.lang.IndexOutOfBoundsException",
                                message: Some(format!("Index: {i}, Size: {len}")),
                            }
                            .into())
                        }
                    }
                    Ok(0)
                } else {
                    want_args(n, true, 1)?;
                    l.0.borrow_mut().push(cf.get(1));
                    ret_bool(cf, true)
                }
            })
        },
        ("java.util.ArrayList", "size") => |_, _, cf, _| {
            with_this!(
                cf,
                ArrayListObject,
                l,
                ret_int(cf, l.0.borrow().len() as i32)
            )
        },
        ("java.util.ArrayList", "isEmpty") => |_, _, cf, _| {
            with_this!(
                cf,
                ArrayListObject,
                l,
                ret_bool(cf, l.0.borrow().is_empty())
            )
        },
        ("java.util.ArrayList", "clear") => |_, _, cf, _| {
            with_this!(cf, ArrayListObject, l, l.0.borrow_mut().clear());
            Ok(0)
        },
        ("java.util.ArrayList", "get") => |_, _, cf, _| {
            let i = int_arg(cf, 1)?;
            with_this!(cf, ArrayListObject, l, {
                let len = l.0.borrow().len();
                match usize::try_from(i) {
                    Ok(u) if u < len => {
                        let v = l.0.borrow()[u].clone();
                        ret(cf, v)
                    }
                    _ => Err(Throwable::Java {
                        class: "java.lang.IndexOutOfBoundsException",
                        message: Some(format!("Index {i} out of bounds for length {len}")),
                    }
                    .into()),
                }
            })
        },
        ("java.util.ArrayList", "contains") => |_, _, cf, _| {
            let x = cf.get(1);
            with_this!(
                cf,
                ArrayListObject,
                l,
                ret_bool(cf, l.0.borrow().iter().any(|y| java_equals(y, &x)))
            )
        },
        // AbstractCollection.containsAll, of another ArrayList
        ("java.util.ArrayList", "containsAll") => |_, _, cf, n| {
            want_args(n, true, 1)?;
            let of = match cf.get(1) {
                Object::Userdata(u) => match u.as_any().downcast_ref::<ArrayListObject>() {
                    Some(l) => l.0.borrow().clone(),
                    None => {
                        return Err(Fail::Lua(Throwable::runtime(
                            "not ported: java.util.ArrayList.containsAll of another collection",
                        )))
                    }
                },
                _ => return Err(npe()),
            };
            with_this!(cf, ArrayListObject, l, {
                let l = l.0.borrow();
                ret_bool(cf, of.iter().all(|x| l.iter().any(|y| java_equals(y, x))))
            })
        },
        // ArrayList.addAll(Collection): whether anything was added; the argument may be the list itself
        ("java.util.ArrayList", "addAll") => |_, _, cf, n| {
            want_args(n, true, 1)?;
            let of = match cf.get(1) {
                Object::Userdata(u) => match u.as_any().downcast_ref::<ArrayListObject>() {
                    Some(l) => l.0.borrow().clone(),
                    None => {
                        return Err(Fail::Lua(Throwable::runtime(
                            "not ported: java.util.ArrayList.addAll of another collection",
                        )))
                    }
                },
                _ => return Err(npe()),
            };
            with_this!(cf, ArrayListObject, l, {
                let added = !of.is_empty();
                l.0.borrow_mut().extend(of);
                ret_bool(cf, added)
            })
        },
        // ArrayList.remove(Object): the first element `equals` to it removed, true; false when none. A number
        // argument would also match remove(int), whose choice by MultiLuaJavaInvoker is not measured: not ported
        ("java.util.ArrayList", "remove") => |_, _, cf, n| {
            want_args(n, true, 1)?;
            let x = cf.get(1);
            if matches!(x, Object::Number(_)) {
                return Err(Fail::Lua(Throwable::runtime(
                    "not ported: java.util.ArrayList.remove of a number (remove(int) or remove(Object))",
                )));
            }
            with_this!(cf, ArrayListObject, l, {
                let i = l.0.borrow().iter().position(|y| java_equals(y, &x));
                if let Some(i) = i {
                    l.0.borrow_mut().remove(i);
                }
                ret_bool(cf, i.is_some())
            })
        },
        ("java.util.ArrayList", "indexOf") => |_, _, cf, _| {
            let x = cf.get(1);
            with_this!(cf, ArrayListObject, l, {
                let i =
                    l.0.borrow()
                        .iter()
                        .position(|y| java_equals(y, &x))
                        .map_or(-1, |i| i as i32);
                ret_int(cf, i)
            })
        },
        // ---- Vector2 ----
        ("zombie.iso.Vector2", "getX") => {
            |_, _, cf, _| with_this!(cf, Vector2Object, v, ret_float(cf, v.0.borrow().x))
        }
        ("zombie.iso.Vector2", "getY") => {
            |_, _, cf, _| with_this!(cf, Vector2Object, v, ret_float(cf, v.0.borrow().y))
        }
        ("zombie.iso.Vector2", "getLength") => |_, _, cf, _| {
            with_this!(
                cf,
                Vector2Object,
                v,
                ret_float(cf, v.0.borrow().get_length())
            )
        },
        // ---- registry constants ----
        ("zombie.input.KeybindId", "getId") => |_, _, cf, _| ret_str(cf, Some(registry_id(cf)?)),
        (
            "zombie.scripting.objects.CharacterTrait"
            | "zombie.scripting.objects.CharacterProfession",
            "getName",
        ) => |_, _, cf, _| {
            let id = registry_id(cf)?;
            let path = ResourceLocation::of(id).map_err(Throwable::runtime)?.path;
            ret_str(cf, Some(&path))
        },
        (
            "zombie.scripting.objects.ItemTag" | "zombie.scripting.objects.ItemBodyLocation",
            "getTranslationName",
        ) => |_, _, cf, _| ret_str(cf, Some(registry_id(cf)?)),
        ("zombie.scripting.objects.ItemKey", "id") => {
            |_, _, cf, _| ret_str(cf, Some(registry_id(cf)?))
        }
        _ => return None,
    })
}

/// `Object.equals` for list searches: numbers, strings and booleans by value, everything else by identity.
fn java_equals(a: &Object, b: &Object) -> bool {
    match (a, b) {
        (Object::Number(x), Object::Number(y)) => {
            x.to_bits() == y.to_bits() || (x.is_nan() && y.is_nan())
        }
        (Object::String(x), Object::String(y)) => x[..] == y[..],
        _ => a.same(b),
    }
}

/// `clazz.isInstance` for argument checks the methods above do not make themselves.
pub fn instance_of(o: &Object, class: &str) -> bool {
    is_instance(o, class_named(class))
}

/// zombie.SandboxOptions.randomWaterShut / randomElectricityShut: `low` is the lower bound of modifiers 2..6.
fn random_shut(s: &Rc<JavaStatics>, cf: &FrameRef, n: i32, low: i32, default: i32) -> Ret {
    want_args(n, true, 1)?;
    with_this!(cf, SandboxOptionsObject, _o, ());
    let m = int_arg(cf, 1)?;
    let range = match m {
        2 => Some((low, 30)),
        3 => Some((low, 60)),
        4 => Some((low, 180)),
        5 => Some((low, 360)),
        6 => Some((low, 1800)),
        7 => Some((60, 180)),
        8 => Some((180, 360)),
        _ => None,
    };
    let v = match (m, range) {
        (_, Some((a, b))) => {
            let client = s.state.client.borrow().clone().ok_or_else(|| {
                Fail::Lua(Throwable::runtime(
                    "not ported: zombie.SandboxOptions.randomWaterShut without the client's RandStandard",
                ))
            })?;
            let v = client.rand_standard.borrow_mut().next_range(a, b);
            v
        }
        (9, None) => i32::MAX,
        _ => default,
    };
    ret_int(cf, v)
}
