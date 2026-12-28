//! zombie.GameWindow: the client's startup (MainScreenState.main, then mainThreadInit, init and initShared) as far
//! as the Lua state sees it, run without a window or sound: the client `-nosound` starts on a fresh cache folder.
//! Each step below is one the original runs headless (LuaGameProbe runs the original's); a step the scripts do not
//! see (the asset managers, DebugOptions, GameProfiler, VoiceManager.loadConfig, the texture packs' pixels, the
//! cursor, tile geometry, seams, seating, controllers) has nothing to port here. The list, with what cannot run
//! without a window, is in docs/COMPATIBILITY.md.
use std::cell::{OnceCell, RefCell};
use std::collections::HashMap;
use std::path::{Path, PathBuf};

use super::characters::professions::character_profession_definition::CharacterProfessionDefinitions;
use super::characters::skills::perk_factory::PerkFactory;
use super::characters::traits::character_trait_definition::CharacterTraitDefinitions;
use super::core::core::get_option_font_size_real;
use super::core::random::rand_abstract::RandAbstract;
use super::core::skinnedmodel::population::beard_styles::BeardStyles;
use super::core::skinnedmodel::population::hair_styles::HairStyles;
use super::core::skinnedmodel::population::voice_styles::VoiceStyles;
use super::core::textures::texture::Textures;
use super::core::translator::Translator;
use super::game_states::choose_game_info::ChooseGameInfo;
use super::lua::exposed_methods::CORE_HEIGHT;
use super::modding::active_mods::ActiveModsState;
use super::modding::loaded_mods;
use super::scripting::objects::resource_location::ResourceLocation;
use super::scripting::script_manager::{BucketIndex, ScriptManager};
use super::ui::text_manager::TextManager;
use super::zomboid_file_system::ZomboidFileSystem;
use crate::org::lwjglx::input::keyboard::Keyboard;
use crate::org::uncommons::maths::random::cellular_automaton_rng::CellularAutomatonRng;
use crate::zombie::core::random::pz_seed_generator::seed_bytes;

/// What the startup steps leave that the Lua state reads.
pub struct ClientStartup {
    /// The game folder.
    pub root: PathBuf,
    /// ZomboidFileSystem.instance after `init()`.
    pub fs: ZomboidFileSystem,
    /// Translator's statics after `loadFiles()`.
    pub translator: RefCell<Translator>,
    /// TextManager.instance after `Init()` (taken by the Lua state's TextManager object).
    pub text_manager: RefCell<Option<TextManager>>,
    /// Texture's and GameWindow's texture statics (the packs' index, the shared table): empty until initShared.
    pub textures: RefCell<Textures>,
    /// The scripts another startup of this process already loaded, for initShared to take instead of loading them again
    /// (unset: it loads them).
    pub loaded_scripts: OnceCell<std::sync::Arc<ScriptManager>>,
    /// What initShared leaves (unset before it runs).
    pub shared: OnceCell<Shared>,
    /// Rand (RandStandard.INSTANCE) and RandLua.INSTANCE, seeded again by initShared.
    pub rand_standard: RefCell<RandAbstract<CellularAutomatonRng>>,
    pub rand_lua: RefCell<RandAbstract<CellularAutomatonRng>>,
    /// org.lwjglx.input.Keyboard's statics after `Keyboard.create` (Display.create, in InitDisplay).
    pub keyboard: RefCell<Keyboard>,
    /// zombie.modding.ActiveMods' statics after the mods' load (taken by the Lua state; None: no mod was looked for)
    pub active_mods: RefCell<Option<ActiveModsState>>,
    /// The mods' folders and `mod.info`s the Lua asks about, made at its first question.
    pub mods: RefCell<Option<super::lua::exposed_mods::ModLookup>>,
    /// What the mods' load logged
    pub mods_log: Vec<String>,
}

/// What a client session loads its mods from.
#[derive(Clone, Debug)]
pub struct StartupMods {
    /// ZomboidFileSystem.getCacheDir
    pub cache_dir: String,
    /// The ActiveMods list to load ("default" at the start; Core.ResetLua's)
    pub list: String,
    /// ActiveMods' statics as the session before left them
    pub active: ActiveModsState,
    /// GameWindow.init: the first session of the process (`resetDefaultModsForNewRelease` runs)
    pub first: bool,
}

/// The statics GameWindow.initShared fills (after LuaManager.init, before LoadDirBase).
pub struct Shared {
    /// PerkFactory.init's perks.
    pub perks: PerkFactory,
    /// ScriptManager.instance after `Load()` (the ported part). One instance: the world scene and the World Streamer
    /// hold this one too.
    pub scripts: std::sync::Arc<ScriptManager>,
    /// The item collection's lookup data (`scripts.item_index()`).
    pub item_index: BucketIndex,
    /// The index in `scripts.items` of each item's full type.
    pub item_by_full_type: HashMap<String, usize>,
    /// ScriptManager.getAllItems (`scripts.all_items()`).
    pub all_items: Vec<usize>,
    /// CharacterTraitDefinition.characterTraitDefinitions (ScriptManager.Load's trait scripts).
    pub traits: CharacterTraitDefinitions,
    /// CharacterProfessionDefinition.characterProfessionDefinitions (its profession scripts).
    pub professions: CharacterProfessionDefinitions,
    /// BeardStyles.instance and HairStyles.instance after `init()` (`None`: null).
    pub beard_styles: Option<BeardStyles>,
    pub hair_styles: Option<HairStyles>,
    /// VoiceStyles.instance after `init()`.
    pub voice_styles: Option<VoiceStyles>,
}

/// The registry lookups ScriptManager.Load's definition scripts use: whether `Registries.CHARACTER_TRAIT` and
/// `Registries.CHARACTER_PROFESSION` hold a location.
pub struct Registries<'a> {
    pub character_trait: &'a dyn Fn(&ResourceLocation) -> bool,
    pub character_profession: &'a dyn Fn(&ResourceLocation) -> bool,
}

/// The seeds of RandStandard and RandLua: the original's come from SecureRandom (PZSeedGenerator); LuaGameProbe
/// gives both generators these fixed seeds after initShared's `init()`, and so does the port unless the client gave
/// `pz_seed_generator` entropy.
pub const RAND_STANDARD_SEED: [u8; 4] = [0, 0, 0, 1];
pub const RAND_LUA_SEED: [u8; 4] = [0, 0, 0, 2];

/// Core's options the startup reads, at their defaults (no options.ini on a fresh cache folder).
const OPTION_FONT_SIZE: i32 = 6;
const OPTION_ENABLE_DYSLEXIC_FONT: bool = false;

/// What the startup reads of Core after GameWindow.InitDisplay: `getOptionFontSize()`, `Core.height` (through
/// `getOptionFontSizeReal`), `getOptionEnableDyslexicFont()` and the language option (`Translator.getLanguage`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StartupOptions {
    pub font_size: i32,
    pub screen_height: i32,
    pub dyslexic_font: bool,
    /// `getOptionLanguageName()`; None: InitDisplay with no options.ini, `user.language` upper-cased
    pub language_name: Option<String>,
}

impl Default for StartupOptions {
    /// No options.ini and no display yet: the defaults at Core's 1280 x 720.
    fn default() -> Self {
        StartupOptions {
            font_size: OPTION_FONT_SIZE,
            screen_height: CORE_HEIGHT,
            dyslexic_font: OPTION_ENABLE_DYSLEXIC_FONT,
            language_name: None,
        }
    }
}

/// GameWindow.initFonts: `TextManager.instance.Init()` in the language Translator.getLanguage() picks (the original
/// then waits for the fonts' textures, which load on the render thread; not here).
fn init_fonts(
    fs: &ZomboidFileSystem,
    tm: &mut TextManager,
    translator: &mut Translator,
    options: &StartupOptions,
) -> Result<(), String> {
    let lang = translator.get_language().name.clone();
    tm.init(
        fs,
        &lang,
        options.dyslexic_font,
        get_option_font_size_real(options.font_size, options.screen_height),
    )
}

impl ClientStartup {
    /// The startup in the original's order up to LuaManager.init, the steps the Lua state sees:
    /// InitDisplay with no options.ini: `Core.setOptionLanguageName(user.language.toUpperCase())`, then Display.create's
    /// `Keyboard.create()`;
    /// mainThreadInit: `ZomboidFileSystem.instance.init()`;
    /// init: `initFonts()`, the mods (`init_with_mods`), `Languages.instance.init()`,
    /// `Translator.language = null`, `initFonts()`, `Translator.loadFiles()`.
    /// The caller makes the Lua state (LuaManager.init), then runs `init_shared`.
    pub fn init(root: &Path) -> Result<ClientStartup, String> {
        ClientStartup::init_with(root, &StartupOptions::default())
    }

    /// `init` after an InitDisplay that read options.ini (or made the first run's display): its font size, screen
    /// height, dyslexic font and language option.
    pub fn init_with(root: &Path, options: &StartupOptions) -> Result<ClientStartup, String> {
        ClientStartup::init_with_mods(root, options, None)
    }

    /// `init_with` and the mods: `resetModFolders()`, `resetDefaultModsForNewRelease("42_00")`, `loadMods(list)` and
    /// `loadModPackFiles()`, whose outcome every reader of the game's files then sees (`loaded_mods`). With `mods` None
    /// the mods already loaded in this process stay (the world scene's own startups follow the session's).
    pub fn init_with_mods(
        root: &Path,
        options: &StartupOptions,
        mods: Option<StartupMods>,
    ) -> Result<ClientStartup, String> {
        let mut translator = Translator::new(root);
        // InitDisplay: the language option (with no options.ini, the JVM's user.language upper-cased)
        translator.option_language_name = match &options.language_name {
            Some(name) => name.clone(),
            None => crate::java::to_upper_case(&translator.user_language),
        };
        // InitDisplay's Display.create: Keyboard.create = initKeyNames
        let mut keyboard = Keyboard::new();
        keyboard.create();
        let mut fs = if mods.is_none() && !loaded_mods::of(root).is_empty() {
            ZomboidFileSystem::init_again(root)?
        } else {
            ZomboidFileSystem::init(root)?
        };
        let mut tm = TextManager::new();
        init_fonts(&fs, &mut tm, &mut translator, options)?;
        let mut mods_log = Vec::new();
        let active_mods = mods.map(|m| {
            let mut active = m.active;
            let mut cgi = ChooseGameInfo::new();
            fs.set_cache_dir(&m.cache_dir);
            fs.reset_mod_folders();
            let mut log = |r: Result<(), super::modding::active_mods::ActiveModsError>| {
                if let Err(e) = r {
                    mods_log.push(format!("mods: {}: {}", e.class, e.message));
                }
            };
            if m.first {
                log(fs.reset_default_mods_for_new_release(&mut active, "42_00"));
            }
            log(fs.load_mods_by_id(&mut cgi, &mut translator, &mut active, &m.list));
            fs.load_mods_guid_table(&mut cgi, &mut translator);
            let loaded = loaded_mods::publish(&mut fs, &mut cgi, &mut translator);
            mods_log.extend(loaded.log.iter().map(|l| format!("mods: {l}")));
            active
        });
        translator.languages.init(root);
        translator.language = None;
        init_fonts(&fs, &mut tm, &mut translator, options)?;
        translator.load_files().map_err(|e| e.to_string())?;
        Ok(ClientStartup {
            root: root.to_path_buf(),
            fs,
            translator: RefCell::new(translator),
            text_manager: RefCell::new(Some(tm)),
            textures: RefCell::new(Textures::new(root)),
            loaded_scripts: OnceCell::new(),
            shared: OnceCell::new(),
            // MainScreenState.main's init; drawn from only after initShared seeds them again
            rand_standard: RefCell::new(RandAbstract::new(CellularAutomatonRng::new(seed_bytes(
                RAND_STANDARD_SEED,
            )))),
            rand_lua: RefCell::new(RandAbstract::new(CellularAutomatonRng::new(seed_bytes(
                RAND_LUA_SEED,
            )))),
            keyboard: RefCell::new(keyboard),
            active_mods: RefCell::new(active_mods),
            mods: RefCell::new(None),
            mods_log,
        })
    }

    /// The UI texture packs initShared loads (`LoadTexturePack(name, 2)`), in order.
    pub const UI_PACKS: [&'static str; 7] = [
        "UI",
        "UI2",
        "IconsMoveables",
        "RadioIcons",
        "ApComUI",
        "Mechanics",
        "WeatherFx",
    ];

    /// zombie.GameWindow.initShared, the steps the Lua state sees: the UI texture packs and their lookup,
    /// `PerkFactory.init()`, `ScriptManager.instance.Load()` (items, the trait and profession definition scripts),
    /// RandStandard/RandLua `init()` (seeded, see RAND_STANDARD_SEED).
    pub fn init_shared(&self, registries: &Registries) -> Result<(), String> {
        {
            let mut textures = self.textures.borrow_mut();
            // GameWindow.init's loadModPackFiles, before any pack of the game: theirs win a name
            for (name, file) in &loaded_mods::of(&self.root).packs {
                textures.load_texture_pack_file(name, file);
            }
            for p in Self::UI_PACKS {
                textures.load_texture_pack(&self.fs, p);
            }
            textures.set_texture_pack_lookup();
        }
        let mut translator = self.translator.borrow_mut();
        let perks = PerkFactory::init(&mut translator)?;
        let scripts = match self.loaded_scripts.get() {
            Some(s) => s.clone(),
            None => std::sync::Arc::new(ScriptManager::load(&self.root)?),
        };
        let traits = CharacterTraitDefinitions::load(
            &scripts.bucket_scripts("character_trait_definition"),
            registries.character_trait,
            &mut translator,
        );
        let professions = CharacterProfessionDefinitions::load(
            &scripts.bucket_scripts("character_profession_definition"),
            registries.character_profession,
            registries.character_trait,
            &mut translator,
        );
        let item_index = scripts.item_index();
        let all_items = scripts.all_items();
        let item_by_full_type = (scripts.items.iter().enumerate())
            .map(|(i, item)| (item.full_name(), i))
            .collect();
        // SpriteModelManager.init, ClothingDecals.init (not kept here), then these two
        let beard_styles = BeardStyles::init(&self.root);
        let hair_styles = HairStyles::init(&self.root);
        // OutfitManager.init, then
        let voice_styles = VoiceStyles::init(&self.root);
        *self.rand_standard.borrow_mut() =
            RandAbstract::new(CellularAutomatonRng::new(seed_bytes(RAND_STANDARD_SEED)));
        *self.rand_lua.borrow_mut() =
            RandAbstract::new(CellularAutomatonRng::new(seed_bytes(RAND_LUA_SEED)));
        let shared = Shared {
            perks,
            scripts,
            item_index,
            item_by_full_type,
            all_items,
            traits,
            professions,
            beard_styles,
            hair_styles,
            voice_styles,
        };
        self.shared
            .set(shared)
            .map_err(|_| "GameWindow.initShared ran twice".to_string())
    }

    /// The tile texture packs GameWindow.enter loads (texture2x: the 2x ones), in order.
    pub const TILE_PACKS: [&'static str; 8] = [
        "Tiles2x",
        "Overlays2x",
        "JumboTrees2x",
        "JumboTreesBigs2x",
        "Tiles2x.floor",
        "B42ChunkCaching2x",
        "B42ChunkCaching2x.floor",
        "Clock2x",
    ];

    /// zombie.GameWindow.enter before its OnGameBoot, the part the Lua state sees: the tile texture packs (Core's
    /// texture2x option is on by default: the 2x ones) and their lookup. The original then checks that
    /// `TileIndieStoneTentFrontLeft` exists (a RuntimeException otherwise; `Err` here).
    pub fn enter(&self) -> Result<(), String> {
        let mut t = self.textures.borrow_mut();
        for p in Self::TILE_PACKS {
            t.load_texture_pack(&self.fs, p);
        }
        t.set_texture_pack_lookup();
        for i in 0..4 {
            t.get_shared_texture(&self.fs, Some(&format!("animated_clock_01_{i}")));
        }
        if t.get_shared_texture(&self.fs, Some("TileIndieStoneTentFrontLeft"))
            .is_none()
        {
            return Err("Rebuild Tiles.pack with \"1 Include This in .pack\" as individual images not tilesheets".into());
        }
        Ok(())
    }
}

impl ClientStartup {
    /// ScriptManager.FindItem(name): the index of the item in the scripts' `items` (none before initShared).
    pub fn find_item(&self, name: &str) -> Option<usize> {
        let shared = self.shared.get()?;
        let full = shared.scripts.find_item(&shared.item_index, name)?;
        shared.item_by_full_type.get(&full).copied()
    }

    /// The item script at `index` of ScriptManager's items (an index `find_item` returned).
    pub fn item(&self, index: usize) -> Option<&super::scripting::item::Item> {
        self.shared.get()?.scripts.items.get(index)
    }

    /// `Item.obsolete` of the item script at `index`.
    pub fn is_obsolete(&self, index: usize) -> bool {
        use super::scripting::item::Value;
        self.item(index)
            .is_some_and(|i| matches!(i.get("obsolete"), Some(Value::Bool(true))))
    }
}
