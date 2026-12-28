//! zombie.scripting.ScriptManager: so far reading the script files into modules and loading `entity` scripts'
//! SpriteConfig components, items, models, vehicle templates, vehicles, timed actions, craft recipes, the XUI scripts
//! (with XuiManager.ParseScripts), the sound scripts (with GameSounds.ScriptsLoaded) and the `soundTimeline` and
//! `vehicleEngineRPM` scripts. Old-style recipes and the other script types are collected as raw text only.
use std::collections::{HashMap, HashSet};
use std::path::Path;

use super::entity::components::crafting::craft_recipe::{CraftRecipe, LoadContext, VANILLA_ID};
use super::item::{Item, Value};
use super::model_script::ModelScript;
use super::objects::base_script_object::ScriptObject;
use super::objects::evolved_recipe::{link_items, EvolvedRecipe};
use super::objects::fixing::Fixing;
use super::objects::game_sound_script::GameSoundScript;
use super::objects::sound_timeline_script::SoundTimelineScript;
use super::objects::timed_action_script::TimedActionScript;
use super::objects::vehicle_script::VehicleScript;
use super::objects::vehicle_template::{TemplateContext, VehicleTemplate};
use super::objects::xui_colors_script::XuiColorsScript;
use super::objects::xui_config_script::XuiConfigScript;
use super::objects::xui_layout_script::XuiLayoutScript;
use super::objects::xui_skin_script::XuiSkinScript;
use super::script_parser::{self, Block};
use super::sprite_config::SpriteConfigScript;
use super::sprite_overlay_config::SpriteOverlayConfigScript;
use super::ui::xui_manager::{XuiManager, XuiScripts};
use super::ui::xui_script_type::XuiScriptType;
use crate::java::{self, JavaHashMap};
use crate::zombie::core::colors::Colors;
use crate::zombie::core::translator::Translator;
use crate::zombie::entity::components::component_save::{Groups, ResourceIo, ResourceSave};
use crate::zombie::entity::components::crafting::recipe::output_mapper::Lookups;
use crate::zombie::game_sounds::GameSounds;
use crate::zombie::util::string_utils;
use crate::zombie::vehicles::vehicle_engine_rpm::VehicleEngineRPM;

/// zombie.scripting.entity.GameEntityScript, the ported part.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct GameEntityScript {
    pub name: String,
    /// BaseScriptObject.getModule().getName(): the module whose script file defined the entity.
    pub module: String,
    pub enabled: bool,
    pub debug_only: bool,
    pub sprite_config: Option<SpriteConfigScript>,
    pub sprite_overlay_config: Option<SpriteOverlayConfigScript>,
    pub ui_config: Option<UiConfigScript>,
    pub wall_covering: Option<WallCoveringConfigScript>,
    /// CraftRecipeComponentScript.craftRecipe: its index for `ScriptManager::recipe`
    pub craft_recipe: Option<usize>,
    /// `componentScripts`: the names of the component types, in the order they were first loaded
    pub components: Vec<String>,
    pub craft_bench: Option<CraftBenchScript>,
    pub resources: Option<ResourcesScript>,
    /// The DryingCraftLogic's
    pub craft_logic: Option<CraftLogicScript>,
    /// `CraftBenchSoundsScript.sounds`
    pub craft_bench_sounds: Vec<CraftBenchSound>,
    /// The FluidContainer's (None too when it could not be read)
    pub fluid: Option<super::item::FluidScript>,
    /// The last `component CraftRecipe` block: each load makes the recipe anew
    recipe_block: Option<Block>,
}

/// zombie.scripting.entity.components.sound.CraftBenchSound, what is read of it
#[derive(Clone, Debug, PartialEq, Default)]
pub struct CraftBenchSound {
    pub id: String,
    pub game_sound: String,
    pub param1: Option<String>,
}

/// zombie.scripting.entity.components.crafting.CraftBenchScript
#[derive(Clone, Debug, PartialEq, Default)]
pub struct CraftBenchScript {
    /// `recipeTagQuery` as OnScriptsLoaded leaves it
    pub recipe_tag_query: String,
    /// The EnumBitStores of ResourceChannel
    pub fluid_input_channels: i32,
    pub energy_input_channels: i32,
}

/// zombie.scripting.entity.components.resources.ResourcesScript: `groupLines`
#[derive(Clone, Debug, Default)]
pub struct ResourcesScript(pub JavaHashMap<Vec<String>>);

impl PartialEq for ResourcesScript {
    fn eq(&self, other: &Self) -> bool {
        self.0.iter().eq(other.0.iter())
    }
}

/// zombie.scripting.entity.components.crafting.CraftLogicScript
#[derive(Clone, Debug, PartialEq, Default)]
pub struct CraftLogicScript {
    pub recipe_tag_query: Option<String>,
    /// The constant of StartMode; None: `Manual`
    pub start_mode: Option<String>,
    pub inputs_group: Option<String>,
    pub outputs_group: Option<String>,
    pub action_anim: Option<String>,
}

/// zombie.scripting.entity.components.ui.UiConfigScript
#[derive(Clone, Debug, PartialEq)]
pub struct UiConfigScript {
    pub xui_skin_name: Option<String>,
    pub entity_style: Option<String>,
    pub ui_enabled: bool,
}

impl Default for UiConfigScript {
    fn default() -> Self {
        UiConfigScript {
            xui_skin_name: None,
            entity_style: None,
            ui_enabled: true,
        }
    }
}

/// zombie.scripting.entity.components.crafting.WallCoveringConfigScript
#[derive(Clone, Debug, PartialEq, Default)]
pub struct WallCoveringConfigScript {
    /// The constant of WallCoveringType
    pub r#type: Option<&'static str>,
    /// SignType.getSpriteIndex
    pub sign: Option<i32>,
}

/// zombie.scripting.objects.ScriptModule with its ScriptBucket load data: script bodies by (tag, name), in file order.
#[derive(Clone, Debug, Default)]
pub struct ScriptModule {
    pub name: String,
    pub imports: Vec<String>,
    /// tag -> names in first-seen order
    pub names: HashMap<String, Vec<String>>,
    /// (tag, name) -> bodies in load order (later files add bodies to an existing script)
    pub bodies: HashMap<(String, String), Vec<String>>,
    /// (tag, name) -> index in `ScriptManager::load_file_names` of the file of the last body
    /// (`ScriptManager.currentFileName` when the bucket last ran `InitLoadPP`).
    pub last_file: HashMap<(String, String), usize>,
    /// (tag, name) -> the mod id of each of its bodies, for the scripts a mod has a body of (the others' are all the
    /// game's own)
    pub body_mods: HashMap<(String, String), Vec<String>>,
}

impl ScriptModule {
    /// The mod whose file body `i` of a script came from (ScriptManager.getCurrentLoadFileMod while it was parsed).
    pub fn body_mod(&self, key: &(String, String), i: usize) -> &str {
        self.body_mods
            .get(key)
            .and_then(|m| m.get(i))
            .map_or(VANILLA_ID, String::as_str)
    }
}

#[derive(Clone, Debug, Default)]
pub struct ScriptManager {
    /// Installed vanilla asset root used for lazy live item visuals.
    /// Synthetic script fixtures have no asset root.
    pub game_root: Option<std::path::PathBuf>,
    /// zombie.scripting.ScriptManager.moduleList
    pub module_list: Vec<ScriptModule>,
    /// Files in load order, relative lower-case paths.
    pub load_file_names: Vec<String>,
    /// zombie.scripting.ScriptManager.getAllGameEntities
    pub entities: Vec<GameEntityScript>,
    /// Item scripts that loaded, in module then script-name order (the original's list order is not reproduced).
    pub items: Vec<super::item::Item>,
    /// `items` by full name, made at the first lookup (the list does not change after the load).
    item_index: std::sync::OnceLock<HashMap<String, usize>>,
    /// Full names of the item scripts in the order `ScriptBucket.CreateFromTokenPP` first met them while the files were
    /// parsed (`InitLoadPP` -> `WorldDictionary.onLoadItem` fills its load list in this order): files in load order,
    /// definition order within a file.
    pub item_parse_order: Vec<String>,
    /// zombie.scripting.entity.GameEntityScript.InitLoadPP: full entity names in the order the
    /// entity bucket first discovered them while parsing files, before its per-name Load.
    pub entity_parse_order: Vec<String>,
    /// Model scripts that loaded, per module (same order as `module_list`), in the order of the script names.
    pub models: Vec<Vec<ModelScript>>,
    /// zombie.core.Translator, which `Item.OnScriptsLoaded` asks for display names.
    pub translator: Translator,
    /// Items the original drops because their script failed to load: (full name, error).
    pub item_errors: Vec<(String, String)>,
    /// Timed action scripts that loaded, per module (same order as `module_list`).
    pub timed_actions: Vec<Vec<TimedActionScript>>,
    /// zombie.scripting.ScriptManager.getAllCraftRecipes: the craftRecipe scripts that loaded, in the original's list
    /// order (per module, the HashMap order of their names).
    pub craft_recipes: Vec<CraftRecipe>,
    /// The recipes of the entities' CraftRecipe components, in the entities' order.
    pub entity_recipes: Vec<CraftRecipe>,
    /// craftRecipe scripts the original drops because a body failed to load (`RemoveLoadError`): (full type, error).
    pub craft_recipe_errors: Vec<(String, String)>,
    /// The exception that ended the craft recipes' OnScriptsLoaded loop (the later recipes are not processed).
    pub craft_recipe_scripts_loaded_error: Option<String>,
    /// The exception that ended the craft recipes' OnPostWorldDictionaryInit loop (the later recipes are not
    /// processed).
    pub craft_recipe_post_init_error: Option<String>,
    /// zombie.scripting.ScriptManager.getAllVehicleTemplates, in module order then first-seen order of the names
    /// (the original's HashMap order is not reproduced); their scripts as the vehicles' loading built them.
    pub vehicle_templates: Vec<VehicleTemplate>,
    /// zombie.scripting.ScriptManager.getAllVehicleScripts: per module, the HashMap order of the names kept.
    pub vehicles: Vec<VehicleScript>,
    /// Vehicle scripts the original drops: a body that threw (`RemoveLoadError`) or `Loaded` that threw (from
    /// `onScriptLoad`, before `scriptMap.put`): (full type, error).
    pub vehicle_errors: Vec<(String, String)>,
    /// The DebugLog lines and printed exceptions of the vehicles' and templates' loading.
    pub vehicle_log: Vec<String>,
    /// zombie.scripting.ScriptManager.getAllXuiConfigScripts: per module, the HashMap order of the names kept.
    pub xui_configs: Vec<XuiConfigScript>,
    /// zombie.scripting.ScriptManager.getAllXuiLayouts
    pub xui_layouts: Vec<XuiLayoutScript>,
    /// zombie.scripting.ScriptManager.getAllXuiStyles
    pub xui_styles: Vec<XuiLayoutScript>,
    /// zombie.scripting.ScriptManager.getAllXuiDefaultStyles
    pub xui_default_styles: Vec<XuiLayoutScript>,
    /// zombie.scripting.ScriptManager.getAllXuiColors
    pub xui_colors: Vec<XuiColorsScript>,
    /// zombie.scripting.ScriptManager.getAllXuiSkinScripts
    pub xui_skin_scripts: Vec<XuiSkinScript>,
    /// XUI scripts the original drops because a body failed to load (`RemoveLoadError`): (full type, error).
    pub xui_errors: Vec<(String, String)>,
    /// zombie.scripting.ui.XuiManager's static state (with XuiLuaStyle's var registry) after ParseScripts.
    pub xui_manager: XuiManager,
    /// zombie.core.Colors' static tables (ParseScripts adds the xuiGlobalColors).
    pub colors: Colors,
    /// zombie.scripting.ScriptManager.getAllGameSounds: the `sound` scripts that loaded, per module (in module
    /// order) the HashMap order of the names kept.
    pub sounds: Vec<GameSoundScript>,
    /// `sound` scripts the original drops because a body threw (`RemoveLoadError`): (full type, error).
    pub sound_errors: Vec<(String, String)>,
    /// zombie.scripting.ScriptManager.getAllFixing, and the scripts whose body threw
    pub fixings: Vec<Fixing>,
    pub fixing_errors: Vec<(String, String)>,
    /// zombie.scripting.ScriptManager.getAllEvolvedRecipes, with the scripts whose body threw and the items whose
    /// `EvolvedRecipe` names none
    pub evolved_recipes: Vec<EvolvedRecipe>,
    pub evolved_recipe_errors: Vec<(String, String)>,
    /// zombie.scripting.ScriptManager.getAllSoundTimelines: per module, the HashMap order of the names kept.
    pub sound_timelines: Vec<SoundTimelineScript>,
    /// zombie.scripting.ScriptManager.getAllVehicleEngineRPMs: per module, the HashMap order of the names kept.
    pub vehicle_engine_rpms: Vec<VehicleEngineRPM>,
    /// `soundTimeline` and `vehicleEngineRPM` scripts the original drops because a body threw: (full type, error).
    pub audio_script_errors: Vec<(String, String)>,
    /// zombie.GameSounds' static state after `GameSounds.ScriptsLoaded()`, without `loadINI` (ScriptManager.Load
    /// does not know the cache directory: the caller that has one runs `game_sounds.load_ini(cache_dir)`).
    pub game_sounds: GameSounds,
    /// The exception that ended `GameSounds.ScriptsLoaded` (the later sounds are not added).
    pub game_sounds_error: Option<String>,
    /// The exception that left XuiManager.ParseScripts. The original's ScriptManager.loadScripts catches it and then
    /// skips the remaining PostLoadScripts and every OnScriptsLoaded; that is not modelled (none in vanilla).
    pub xui_parse_error: Option<String>,
}

/// What ScriptBucketCollection.getScript reads for one script type: `fullTypeToScriptMap` and, per module (same order
/// as `module_list`), the names in its bucket's `scriptMap`.
pub struct BucketIndex {
    full_types: HashSet<String>,
    maps: Vec<HashSet<String>>,
}

impl BucketIndex {
    /// The index of `scripts`: (module index, script name) of every script that loaded.
    pub fn new<'a>(
        module_list: &[ScriptModule],
        scripts: impl Iterator<Item = (usize, &'a str)>,
    ) -> Self {
        let mut index = BucketIndex {
            full_types: HashSet::new(),
            maps: vec![HashSet::new(); module_list.len()],
        };
        for (m, name) in scripts {
            index
                .full_types
                .insert(format!("{}.{name}", module_list[m].name));
            index.maps[m].insert(name.to_string());
        }
        index
    }
}

/// zombie.scripting.ScriptManager.getItemName: the part after the first '.'.
pub fn get_item_name(name: &str) -> &str {
    match name.find('.') {
        Some(p) => &name[p + 1..],
        None => name,
    }
}

/// The depth at which a lookup stops: the original recurses through module imports without a guard and would end in
/// a StackOverflowError on an import cycle.
const MAX_LOOKUP_DEPTH: u32 = 64;

/// zombie.scripting.ScriptManager.searchFolders: every `.txt` below `fo`, as lower-case paths relative to the game
/// root, skipping folders whose path contains "tempNotWorking".
fn search_folders(root: &Path, fo: &Path, load_list: &mut Vec<(String, std::path::PathBuf)>) {
    if crate::vfs::is_dir(fo) {
        if fo.to_string_lossy().contains("tempNotWorking") {
            return;
        }
        let Ok(names) = crate::vfs::read_dir(fo) else {
            return;
        };
        for name in names {
            search_folders(root, &fo.join(name), load_list);
        }
    } else if fo.to_string_lossy().to_lowercase().ends_with(".txt") {
        if let Ok(rel) = fo.strip_prefix(root) {
            let rel = rel.to_string_lossy().replace('\\', "/").to_lowercase();
            load_list.push((rel, fo.to_path_buf()));
        }
    }
}

/// zombie.scripting.objects.ScriptModule.GetTokenType: the first word of a token's header.
fn get_token_type(token: &str) -> Option<&str> {
    let p = token.find('{')?;
    let header = java::trim(&token[..p]);
    let end = header.find([' ', '\t']).unwrap_or(header.len());
    Some(&header[..end])
}

/// The script tags `ScriptModule.CreateFromTokenPP` hands to a bucket; anything else is "unknown script object".
/// `template` tokens go to the template buckets and are kept under the tag "template".
fn token_name(tag: &str, token: &str) -> String {
    // token.split("[{}]")[0], minus the first occurrence of the tag text anywhere in it (String.replace replaces all).
    let head = token.split(['{', '}']).next().unwrap_or("");
    java::trim(&head.replace(tag, "")).to_string()
}

impl ScriptManager {
    /// zombie.scripting.ScriptManager.Load, the ported part: the vanilla script files, then the loaded mods', both in the
    /// original's order (`template_*` files first, then by path), each path once and read from the last mod that has it
    /// (a mod's file of a vanilla path takes that one's place), parsed into modules, then entity scripts loaded.
    pub fn load(root: &Path) -> Result<Self, String> {
        let mods = crate::zombie::modding::loaded_mods::of(root);
        let mut game_files = Vec::new();
        search_folders(root, &root.join("media").join("scripts"), &mut game_files);
        let file_name = |p: &str| p.rsplit('/').next().unwrap_or(p).to_string();
        let order = |a: &str, b: &str| {
            let (t1, t2) = (
                file_name(a).starts_with("template_"),
                file_name(b).starts_with("template_"),
            );
            // java.lang.String.compareTo: UTF-16 code unit order.
            t2.cmp(&t1)
                .then_with(|| a.encode_utf16().cmp(b.encode_utf16()))
        };
        game_files.sort_by(|a, b| order(&a.0, &b.0));
        game_files.dedup_by(|a, b| a.0 == b.0);
        if !mods.is_empty() {
            let mut mod_files: Vec<&str> = mods
                .files_by_mod("media/scripts/", ".txt")
                .into_iter()
                .flatten()
                .filter(|f| !mods.file(f).is_some_and(|p| p.contains("tempNotWorking")))
                .collect();
            mod_files.sort_by(|a, b| order(a, b));
            mod_files.dedup();
            let known: std::collections::HashSet<String> =
                game_files.iter().map(|f| f.0.clone()).collect();
            for (rel, path) in &mut game_files {
                if let Some(p) = mods.file(rel) {
                    *path = p.into();
                }
            }
            game_files.extend(
                (mod_files.into_iter())
                    .filter(|f| !known.contains(*f))
                    .filter_map(|f| Some((f.to_string(), mods.file(f)?.into()))),
            );
        }
        let mut m = ScriptManager {
            game_root: Some(root.to_path_buf()),
            translator: Translator::start(root, "EN").map_err(|e| e.to_string())?,
            ..ScriptManager::default()
        };
        for (rel, path) in game_files {
            // LoadFile: lines joined with '\n' (BufferedReader.readLine drops line terminators).
            let Ok(bytes) = crate::vfs::read(&path) else {
                continue;
            };
            let text = String::from_utf8_lossy(&bytes);
            let mut buf = String::with_capacity(text.len() + 1);
            for line in text.split('\n') {
                buf.push_str(line.strip_suffix('\r').unwrap_or(line));
                buf.push('\n');
            }
            if text.ends_with('\n') {
                buf.pop();
            }
            // currentLoadFileMod
            let file_mod = mods.file_mod(&rel).unwrap_or(VANILLA_ID);
            m.load_file_names.push(rel);
            m.parse_script(&script_parser::strip_comments(&buf), file_mod);
        }
        m.load_entities();
        m.load_models();
        m.load_items();
        // ScriptManager.bucketCollectionList order: VehicleTemplate (filled while parsing) first, Item before Vehicle.
        m.load_vehicles();
        // ScriptManager.bucketCollectionList order: Item before CraftRecipe before TimedAction. CraftRecipe.Load only
        // looks items up, and the timed actions are looked up after every collection loaded.
        m.load_craft_recipes();
        m.load_entity_recipes();
        m.load_timed_actions();
        // ScriptManager.loadScripts: XuiManager.setParseOnce(true), then the six XUI collections (after TimedAction)
        // load; the first one's PostLoadScripts runs XuiManager.ParseScripts, the other five find it parsed.
        m.xui_manager.set_parse_once(true);
        m.load_xui();
        m.xui_post_load_scripts();
        m.load_sounds();
        m.load_fixings();
        m.load_evolved_recipes();
        m.on_items_loaded()?;
        m.craft_recipes_on_scripts_loaded();
        // ScriptManager.Load after loadScripts: ... RecipeManager.ScriptsLoaded, then GameSounds.ScriptsLoaded.
        m.game_sounds_error = m.game_sounds.scripts_loaded(&m.sounds, None).err();
        // The end of ScriptManager.loadScripts.
        m.xui_manager.set_parse_once(false);
        // ScriptManager.Load after loadScripts: ... ModelScript.ScriptsLoaded -> Item.resolveModelScripts.
        for i in 0..m.items.len() {
            m.resolve_model_scripts(i);
        }
        // ScriptManager.PostWorldDictionaryInit, which the server runs once the world dictionary is set up.
        m.craft_recipes_on_post_world_dictionary_init();
        m.name_entity_recipes();
        Ok(m)
    }

    /// zombie.scripting.ScriptManager.ParseScript / CreateFromToken: top-level `module Name { ... }` tokens.
    /// `file_mod`: `currentLoadFileMod`.
    fn parse_script(&mut self, total_file: &str, file_mod: &str) {
        for token in script_parser::parse_tokens(total_file) {
            let token = java::trim(&token);
            if !token.starts_with("module") {
                continue;
            }
            let (Some(first_open), Some(last_close)) = (token.find('{'), token.rfind('}')) else {
                continue;
            };
            let name = java::trim(
                &token
                    .split(['{', '}'])
                    .next()
                    .unwrap_or("")
                    .replace("module", ""),
            )
            .to_string();
            if first_open + 1 > last_close {
                continue;
            }
            let actual = &token[first_open + 1..last_close];
            let idx = match self.module_list.iter().position(|w| w.name == name) {
                Some(i) => i,
                None => {
                    self.module_list.push(ScriptModule {
                        name: name.clone(),
                        ..ScriptModule::default()
                    });
                    self.module_list.len() - 1
                }
            };
            // ScriptModule.Load -> ParseScriptPP -> CreateFromTokenPP
            for t in script_parser::parse_tokens(java::trim(actual)) {
                let t = java::trim(&t).to_string();
                let Some(tag) = get_token_type(&t).map(str::to_string) else {
                    continue;
                };
                let module = &mut self.module_list[idx];
                if tag == "imports" {
                    if let Some(list) = t.split(['{', '}']).nth(1) {
                        for c in list.split(',') {
                            let c = java::trim(c);
                            if !c.is_empty() && c != module.name {
                                module.imports.push(c.to_string());
                            }
                        }
                    }
                    continue;
                }
                if tag == "template" {
                    // ScriptBucket.Template.CreateFromTokenPP of the VehicleTemplate bucket (the first bucket):
                    // `token.split("[{}]")[0]` without "template", trimmed and split on whitespace; "vehicle Name"
                    // makes a template, a later one of the same name replacing it (`scriptMap.put`).
                    let head = t
                        .split(['{', '}'])
                        .next()
                        .unwrap_or("")
                        .replace("template", "");
                    let split = java::split_whitespace_regex(java::trim(&head));
                    if split.len() == 2 && java::trim(split[0]) == "vehicle" {
                        let template = VehicleTemplate::new(&module.name, java::trim(split[1]), &t);
                        match self
                            .vehicle_templates
                            .iter_mut()
                            .find(|x| x.module == template.module && x.name == template.name)
                        {
                            Some(x) => *x = template,
                            None => self.vehicle_templates.push(template),
                        }
                    }
                }
                let name = token_name(&tag, &t);
                let names = module.names.entry(tag.clone()).or_default();
                if !names.contains(&name) {
                    names.push(name.clone());
                    if tag == "item" {
                        self.item_parse_order
                            .push(format!("{}.{name}", module.name));
                    } else if tag == "entity" {
                        self.entity_parse_order
                            .push(format!("{}.{name}", module.name));
                    }
                }
                module.last_file.insert(
                    (tag.clone(), name.clone()),
                    self.load_file_names.len().saturating_sub(1),
                );
                let key = (tag, name);
                let before = module.bodies.get(&key).map_or(0, Vec::len);
                if file_mod != VANILLA_ID || module.body_mods.contains_key(&key) {
                    module
                        .body_mods
                        .entry(key.clone())
                        .or_insert_with(|| vec![VANILLA_ID.to_string(); before])
                        .push(file_mod.to_string());
                }
                module.bodies.entry(key).or_default().push(t);
            }
        }
    }

    /// ScriptBucket.LoadScripts for the entity buckets, then ScriptBucketCollection.getAllScripts: per module, entities
    /// in the iteration order of the original's `HashMap` of names.
    fn load_entities(&mut self) {
        let mut all = Vec::new();
        for module in &self.module_list {
            let Some(names) = module.names.get("entity") else {
                continue;
            };
            let refs: Vec<&str> = names.iter().map(String::as_str).collect();
            let mut loaded: Vec<GameEntityScript> = Vec::new();
            for k in java::hash_map_order(&refs) {
                let name = &names[k];
                let mut script = GameEntityScript {
                    name: name.clone(),
                    module: module.name.clone(),
                    enabled: true,
                    debug_only: false,
                    ..GameEntityScript::default()
                };
                let mut ok = true;
                // ScriptType.Flags.ResetExisting calls reset() before every later body, but GameEntityScript keeps
                // BaseScriptObject's empty reset: a later body (an override) amends the script.
                for body in &module.bodies[&("entity".to_string(), name.clone())] {
                    if !script.load(body) {
                        ok = false;
                        break;
                    }
                }
                // A script that failed to load is still registered by the original (no RemoveLoadError flag here).
                let _ = ok;
                if script.enabled && !script.debug_only {
                    loaded.push(script);
                }
            }
            // scriptMap.values(): the HashMap order of the names that were kept.
            let kept: Vec<&str> = loaded.iter().map(|s| s.name.as_str()).collect();
            let order = java::hash_map_order(&kept);
            all.extend(order.into_iter().map(|i| loaded[i].clone()));
        }
        self.entities = all;
    }
}

impl ScriptManager {
    /// zombie.scripting.ScriptManager.getItem of a full type (`module.name`): the bucket's map.
    pub fn item(&self, full_type: &str) -> Option<&super::item::Item> {
        let index = self.item_index.get_or_init(|| {
            (self.items.iter().enumerate())
                .map(|(i, item)| (item.full_name(), i))
                .collect()
        });
        self.items.get(*index.get(full_type)?)
    }

    /// ScriptBucket.LoadScripts for the item buckets: every body of an item in file order, the script reset before
    /// each later body (`ScriptType.Flags.ResetExisting`: a later file replaces the item rather than amending it).
    /// A body that fails removes the item (`RemoveLoadError`); obsolete, disabled and debug-only items are left out.
    fn load_items(&mut self) {
        for module in &self.module_list {
            let Some(names) = module.names.get("item") else {
                continue;
            };
            let mut sorted: Vec<&String> = names.iter().collect();
            sorted.sort();
            for name in sorted {
                let mut item = Item::new(&module.name, name);
                let mut error = None;
                // ResetExisting calls Item.reset(), which is BaseScriptObject's empty one: later bodies amend.
                for body in &module.bodies[&("item".to_string(), name.clone())] {
                    if let Err(e) = item.load(body) {
                        error = Some(e);
                        break;
                    }
                }
                if let Some(e) = error {
                    self.item_errors.push((item.full_name(), e));
                    continue;
                }
                let obsolete = matches!(item.get("obsolete"), Some(Value::Bool(true)));
                if !obsolete && item.enabled && !item.debug_only {
                    self.items.push(item);
                }
            }
        }
        self.items.shrink_to_fit();
    }
}

impl ScriptManager {
    /// ScriptBucket.LoadScripts for the model buckets: every body in file order, `ModelScript.reset` before each later
    /// one; a body that throws removes the script; disabled and debug-only models are left out.
    fn load_models(&mut self) {
        let mut all = Vec::with_capacity(self.module_list.len());
        for module in &self.module_list {
            let mut loaded = Vec::new();
            for name in module.names.get("model").into_iter().flatten() {
                let mut script = ModelScript::new(&module.name, name);
                let mut ok = true;
                for (index, body) in module.bodies[&("model".to_string(), name.clone())]
                    .iter()
                    .enumerate()
                {
                    if index >= 1 {
                        script.reset();
                    }
                    if script.load(body).is_err() {
                        ok = false;
                        break;
                    }
                }
                if ok && script.enabled && !script.debug_only {
                    loaded.push(script);
                }
            }
            all.push(loaded);
        }
        self.models = all;
    }

    /// zombie.scripting.objects.ScriptModule.getModelScript -> ScriptBucket.get: the module's own model, else one
    /// from its imports (each import searched the same way; `seen` stops an import cycle, where the original would
    /// overflow its stack).
    pub(crate) fn module_model_script(
        &self,
        module: usize,
        name: &str,
        seen: &mut Vec<usize>,
    ) -> Option<&ModelScript> {
        if seen.contains(&module) {
            return None;
        }
        seen.push(module);
        if let Some(s) = self.models[module]
            .iter()
            .find(|s| s.script_object_name == name)
        {
            return Some(s);
        }
        for import in &self.module_list[module].imports {
            // ScriptManager.getModule(name): the first module with that name.
            let Some(m) = self.module_list.iter().position(|x| &x.name == import) else {
                continue;
            };
            if let Some(s) = self.module_model_script(m, name, seen) {
                return Some(s);
            }
        }
        None
    }

    /// zombie.scripting.ScriptManager.getModelScript (ScriptBucketCollection.getScript): `Module.Name`, or a name of Base.
    pub fn get_model_script(&self, name: &str) -> Option<&ModelScript> {
        let module = self.get_module(if name.contains('.') { name } else { "Base" })?;
        let short = name.split_once('.').map_or(name, |(_, n)| n);
        self.models[module]
            .iter()
            .find(|m| m.script_object_name == short)
    }

    /// zombie.scripting.ScriptManager.resolveModelScript: `None` for a blank name, a dotted name unchanged, else the
    /// full type of the model found in the item's module, then in any other module, else `???.name`.
    pub fn resolve_model_script(
        &self,
        module: usize,
        model_script_name: Option<&str>,
    ) -> Option<String> {
        let name = model_script_name?;
        if string_utils::is_null_or_whitespace(Some(name)) {
            return None;
        }
        if name.contains('.') {
            return Some(name.to_string());
        }
        if let Some(s) = self.module_model_script(module, name, &mut Vec::new()) {
            return Some(s.get_full_type());
        }
        for other in 0..self.module_list.len() {
            if other != module {
                if let Some(s) = self.module_model_script(other, name, &mut Vec::new()) {
                    return Some(s.get_full_type());
                }
            }
        }
        Some(format!("???.{name}"))
    }

    /// zombie.scripting.objects.Item.resolveModelScripts for `items[index]`.
    fn resolve_model_scripts(&mut self, index: usize) {
        let item = &self.items[index];
        let Some(module) = self.module_list.iter().position(|m| m.name == item.module) else {
            return;
        };
        let text = |f: &str| match item.get(f) {
            Some(Value::Str(s)) => s.clone(),
            _ => None,
        };
        let (s, w) = (text("staticModel"), text("worldStaticModel"));
        let s = self.resolve_model_script(module, s.as_deref());
        let w = self.resolve_model_script(module, w.as_deref());
        let item = &mut self.items[index];
        item.set("staticModel", Value::Str(s));
        item.set("worldStaticModel", Value::Str(w));
    }

    /// zombie.scripting.objects.Item.OnScriptsLoaded, the ported part: the display name becomes
    /// `Translator.getItemNameFromFullType(fullName)`.
    fn on_items_loaded(&mut self) -> Result<(), String> {
        for item in &mut self.items {
            let full = item.full_name();
            let own = match item.get("displayName") {
                Some(Value::Str(Some(s))) if !s.is_empty() => s.clone(),
                _ => full.clone(),
            };
            // getItem(fullType) finds this item: its getDisplayName() (the full name when it has none).
            let name = self
                .translator
                .get_item_name_from_full_type(&full, Some(own))?;
            item.set("displayName", Value::Str(Some(name)));
        }
        Ok(())
    }
}

impl ScriptManager {
    /// zombie.scripting.ScriptManager.getModule(name, true): "Base" (and any `Base.` name) is the Base module, a module
    /// name is that module (modules are never disabled and have no aliases here), a dotted name the module of its
    /// prefix; anything else falls back to Base.
    pub fn get_module(&self, name: &str) -> Option<usize> {
        let base = || self.module_list.iter().position(|m| m.name == "Base");
        if java::trim(name) == "Base" || name.starts_with("Base.") {
            return base();
        }
        if let Some(i) = self.module_list.iter().position(|m| m.name == name) {
            return Some(i);
        }
        if let Some(idx) = name.find('.') {
            if let Some(m) = self.get_module(&name[..idx]) {
                return Some(m);
            }
        }
        base()
    }

    /// zombie.scripting.ScriptBucketCollection.getScript for a type with the CacheFullType and SeekImports flags (item,
    /// craftRecipe, timedAction): the full type of the script found, `None` for the original's null.
    pub fn get_script(&self, index: &BucketIndex, name: &str) -> Option<String> {
        self.get_script_depth(index, name, 0)
    }

    fn get_script_depth(&self, index: &BucketIndex, name: &str, depth: u32) -> Option<String> {
        if depth > MAX_LOOKUP_DEPTH {
            return None;
        }
        if name.contains('.') && index.full_types.contains(name) {
            return Some(name.to_string());
        }
        let module = if !name.contains('.') {
            self.get_module("Base")
        } else {
            self.get_module(name)
        }?;
        self.bucket_get(index, module, get_item_name(name), depth + 1)
    }

    /// zombie.scripting.ScriptManager.getSpecificItem / getSpecificEntity: the full type of the script it finds for
    /// the full type `name`. Unlike `get_script`, a module that does not exist is not Base (`getModule(module, false)`).
    pub fn specific_script(&self, index: &BucketIndex, name: &str) -> Option<String> {
        let (module, script) = name.split_once('.')?;
        if index.full_types.contains(name) {
            return Some(name.to_string());
        }
        let module = self.module_list.iter().position(|m| m.name == module)?;
        self.bucket_get(index, module, script, 0)
    }

    /// The entity scripts' buckets.
    pub fn entity_index(&self) -> BucketIndex {
        let module = |name: &str| self.module_list.iter().position(|m| m.name == name);
        let entities = (self.entities.iter())
            .filter_map(|entity| Some((module(&entity.module)?, entity.name.as_str())));
        BucketIndex::new(&self.module_list, entities)
    }

    /// zombie.scripting.ScriptBucket.get: a dotted name that is not a script name of the module (`dotInName`) goes
    /// back to the manager (`getFromManager`); else the module's own script, else the first found in an import
    /// (`getFromModule`, which is the import's own `ScriptBucket.get`).
    fn bucket_get(
        &self,
        index: &BucketIndex,
        module: usize,
        name: &str,
        depth: u32,
    ) -> Option<String> {
        if depth > MAX_LOOKUP_DEPTH {
            return None;
        }
        let map = index.maps.get(module)?;
        if name.contains('.') && !map.contains(name) {
            return self.get_script_depth(index, name, depth + 1);
        }
        if map.contains(name) {
            return Some(format!("{}.{name}", self.module_list[module].name));
        }
        for import in &self.module_list[module].imports {
            let m = self.get_module(import)?;
            if let Some(s) = self.bucket_get(index, m, name, depth + 1) {
                return Some(s);
            }
        }
        None
    }

    /// zombie.scripting.ScriptManager.FindItem(name, true): a known full type, else the item of the module's bucket
    /// (`getModule(name)`, then `ScriptModule.getItem(getItemName(name))`; the original's retry over every module
    /// asks the same module again). The full type of the item found.
    pub fn find_item(&self, index: &BucketIndex, name: &str) -> Option<String> {
        if name.contains('.') && index.full_types.contains(name) {
            return Some(name.to_string());
        }
        let module = self.get_module(name)?;
        self.bucket_get(index, module, get_item_name(name), 1)
    }

    /// zombie.scripting.ScriptManager.LoadedAfterLua: each bucket collection's `OnLoadedAfterLua`. BaseScriptObject's is
    /// empty and so is what GameEntityScript's reaches (its craft recipe component's CraftRecipe has none); the two
    /// that do something are the item filters' (`ItemFilterScript`) and, after the recipes, RecipeManager's. Both are
    /// NOT PORTED, and the game's own scripts hold neither an `itemFilter` nor a `recipe`: returns the member for each
    /// kind these scripts do hold.
    pub fn loaded_after_lua(&self) -> Vec<&'static str> {
        [
            ("recipe", "inventory.RecipeManager.LoadedAfterLua"),
            (
                "itemFilter",
                "scripting.objects.ItemFilterScript.OnLoadedAfterLua",
            ),
        ]
        .into_iter()
        .filter(|(tag, _)| {
            self.module_list
                .iter()
                .any(|m| m.names.get(*tag).is_some_and(|n| !n.is_empty()))
        })
        .map(|(_, member)| member)
        .collect()
    }

    /// The scripts of one bucket type as ScriptBucket.LoadScripts visits them: modules in `moduleList` order, in each
    /// the names in the order of its `loadData` HashMap, each body of a name in file order. (name, body) pairs.
    pub fn bucket_scripts(&self, tag: &str) -> Vec<(String, String)> {
        let mut out = Vec::new();
        for module in &self.module_list {
            let Some(names) = module.names.get(tag) else {
                continue;
            };
            let keys: Vec<&str> = names.iter().map(String::as_str).collect();
            for i in java::hash_map_order(&keys) {
                let name = &names[i];
                for body in &module.bodies[&(tag.to_string(), name.clone())] {
                    out.push((name.clone(), body.clone()));
                }
            }
        }
        out
    }

    /// ScriptBucketCollection.getAllScripts of the items (ScriptManager.getAllItems): per module of `moduleList`, its
    /// bucket's `scriptMap.values()`, the HashMap the kept items were put into in `loadData` order. Indices into
    /// `items`.
    pub fn all_items(&self) -> Vec<usize> {
        let index: HashMap<String, usize> = (self.items.iter().enumerate())
            .map(|(i, item)| (item.full_name(), i))
            .collect();
        let mut out = Vec::with_capacity(self.items.len());
        for module in &self.module_list {
            let Some(names) = module.names.get("item") else {
                continue;
            };
            let all: Vec<&str> = names.iter().map(String::as_str).collect();
            let kept: Vec<(&str, usize)> = java::hash_map_order(&all)
                .into_iter()
                .filter_map(|i| Some((all[i], *index.get(&format!("{}.{}", module.name, all[i]))?)))
                .collect();
            let keys: Vec<&str> = kept.iter().map(|k| k.0).collect();
            out.extend(java::hash_map_order(&keys).into_iter().map(|i| kept[i].1));
        }
        out
    }

    /// Item.InitLoadPP's statics after ScriptManager.Load: `netIdToItem` gets an id per item token (each body of an
    /// item, in every module), `netItemToId` an entry per full type. (sizes)
    pub fn item_net_id_counts(&self) -> (usize, usize) {
        let mut ids = 0;
        let mut types = 0;
        for module in &self.module_list {
            for name in module.names.get("item").into_iter().flatten() {
                ids += module.bodies[&("item".to_string(), name.clone())].len();
                types += 1;
            }
        }
        (ids, types)
    }

    /// The lookup data of the item collection (ScriptManager.getItem).
    pub fn item_index(&self) -> BucketIndex {
        let module_of = |name: &str| self.module_list.iter().position(|m| m.name == name);
        BucketIndex::new(
            &self.module_list,
            self.items
                .iter()
                .filter_map(|i| Some((module_of(&i.module)?, i.name.as_str()))),
        )
    }

    /// The lookup data of the craftRecipe collection (ScriptManager.getCraftRecipe without its fallback to the
    /// CraftRecipe components of entities, which are not ported).
    pub fn craft_recipe_index(&self) -> BucketIndex {
        let module_of = |name: &str| self.module_list.iter().position(|m| m.name == name);
        BucketIndex::new(
            &self.module_list,
            self.craft_recipes
                .iter()
                .filter_map(|r| Some((module_of(&r.module)?, r.script_object_name.as_str()))),
        )
    }

    /// The lookup data of the sound collection (ScriptManager.getGameSound).
    pub fn sound_index(&self) -> BucketIndex {
        let module_of = |name: &str| self.module_list.iter().position(|m| m.name == name);
        BucketIndex::new(
            &self.module_list,
            (self.sounds.iter()).filter_map(|r| {
                Some((
                    module_of(r.base.module.as_deref()?)?,
                    r.base.script_object_name.as_deref()?,
                ))
            }),
        )
    }

    /// The lookup data of the timedAction collection (ScriptManager.getTimedActionScript).
    pub fn timed_action_index(&self) -> BucketIndex {
        BucketIndex::new(
            &self.module_list,
            self.timed_actions
                .iter()
                .enumerate()
                .flat_map(|(m, list)| list.iter().map(move |s| (m, s.name.as_str()))),
        )
    }

    /// ScriptBucket.LoadScripts for the timedAction buckets: every body in file order (TimedActionScript keeps
    /// BaseScriptObject's empty `reset`, so later bodies amend); a body that throws removes the script; disabled and
    /// debug-only scripts are left out.
    fn load_timed_actions(&mut self) {
        let tag = "timedAction".to_string();
        let mut all = Vec::with_capacity(self.module_list.len());
        for module in &self.module_list {
            let mut loaded = Vec::new();
            for name in module.names.get(&tag).into_iter().flatten() {
                let mut script = TimedActionScript::new(&module.name, name);
                let mut ok = true;
                for body in module
                    .bodies
                    .get(&(tag.clone(), name.clone()))
                    .into_iter()
                    .flatten()
                {
                    if script.load(body).is_err() {
                        ok = false;
                        break;
                    }
                }
                if ok && script.enabled && !script.debug_only {
                    loaded.push(script);
                }
            }
            all.push(loaded);
        }
        self.timed_actions = all;
    }

    /// ScriptBucket.CreateFromTokenPP and ScriptBucket.LoadScripts for the craftRecipe buckets, then
    /// ScriptBucketCollection.getAllScripts. Every body found gets `InitLoadPP` and `addLoadedScriptBody`; then, in
    /// the HashMap order of the names (`loadData.values()`), every body is loaded in file order (CraftRecipe keeps
    /// BaseScriptObject's empty `reset`, so later bodies amend). A body that throws removes the recipe
    /// (`RemoveLoadError`); disabled and debug-only recipes are left out (Core.debug is false); the others get their
    /// script version. The list is, per module, the HashMap order of the names kept (`scriptMap.values()`).
    fn load_craft_recipes(&mut self) {
        let tag = "craftRecipe".to_string();
        let items = self.item_index();
        let get_item = |name: &str| self.get_script(&items, name);
        let ctx = LoadContext {
            translator: &self.translator,
            get_item: &get_item,
        };
        let mut all = Vec::new();
        let mut errors = Vec::new();
        for module in &self.module_list {
            let Some(names) = module.names.get(&tag) else {
                continue;
            };
            let refs: Vec<&str> = names.iter().map(String::as_str).collect();
            let mut kept: Vec<CraftRecipe> = Vec::new();
            for k in java::hash_map_order(&refs) {
                let name = &names[k];
                let key = (tag.clone(), name.clone());
                let bodies = module
                    .bodies
                    .get(&key)
                    .map(Vec::as_slice)
                    .unwrap_or_default();
                let mut recipe = CraftRecipe::new(&module.name);
                for (i, body) in bodies.iter().enumerate() {
                    recipe.init_load_pp(name, body, module.body_mod(&key, i));
                }
                let mut error = None;
                for body in bodies {
                    if let Err(e) = recipe.load(name, body, &ctx) {
                        error = Some(e);
                        break;
                    }
                }
                if let Some(e) = error {
                    errors.push((recipe.get_script_object_full_type(), e));
                    continue;
                }
                if !recipe.enabled || recipe.debug_only {
                    continue;
                }
                recipe.calculate_script_version();
                kept.push(recipe);
            }
            let kept_names: Vec<&str> =
                kept.iter().map(|r| r.script_object_name.as_str()).collect();
            let order = java::hash_map_order(&kept_names);
            let mut slots: Vec<Option<CraftRecipe>> = kept.into_iter().map(Some).collect();
            all.extend(order.into_iter().filter_map(|i| slots[i].take()));
        }
        self.craft_recipes = all;
        self.craft_recipe_errors = errors;
    }

    /// zombie.scripting.entity.components.crafting.CraftRecipeComponentScript.load: the component's block as a recipe
    /// with the `EntityRecipe` tag. The original does it while the entity loads, before the craftRecipe collection. A
    /// recipe that throws would end the entity's load there; no script of the game does.
    fn load_entity_recipes(&mut self) {
        let items = self.item_index();
        let get_item = |name: &str| self.get_script(&items, name);
        let ctx = LoadContext {
            translator: &self.translator,
            get_item: &get_item,
        };
        let mut all = Vec::new();
        let mut errors = Vec::new();
        let mut at = Vec::new();
        for e in &self.entities {
            at.push(None);
            let Some(block) = &e.recipe_block else {
                continue;
            };
            let mut block = block.clone();
            block.add_value("tags", "EntityRecipe");
            let mut recipe = CraftRecipe::new(&e.module);
            recipe.init_load_pp(&e.name, "", VANILLA_ID);
            if let Err(error) = recipe.load_block(&e.name, &block, &ctx) {
                errors.push((recipe.get_script_object_full_type(), error));
                continue;
            }
            if let Some(slot) = at.last_mut() {
                *slot = Some(self.craft_recipes.len() + all.len());
            }
            all.push(recipe);
        }
        self.entity_recipes = all;
        self.craft_recipe_errors.extend(errors);
        for (e, at) in self.entities.iter_mut().zip(at) {
            e.craft_recipe = at;
            e.recipe_block = None;
        }
    }

    /// zombie.scripting.entity.components.crafting.CraftRecipeComponentScript.OnLoadedAfterLua: the recipe is called as
    /// the entity's style is (getTranslationName).
    fn name_entity_recipes(&mut self) {
        let first = self.craft_recipes.len();
        for i in 0..self.entities.len() {
            let Some(at) = self.entities[i].craft_recipe else {
                continue;
            };
            let Some(ui) = &self.entities[i].ui_config else {
                continue;
            };
            let skin = self.xui_manager.get_skin(ui.xui_skin_name.as_deref());
            let style = skin.map(|s| s.get_entity_ui_style(ui.entity_style.as_deref()));
            let name = style.and_then(|s| s.display_name.clone());
            let name = name.or_else(|| {
                let mut translator = self.translator.clone();
                translator
                    .get_text("EC_Entity_DisplayName_Default", &[])
                    .ok()
            });
            self.entity_recipes[at - first].translation_name = name;
        }
    }

    /// A recipe by its index: `craft_recipes`, then the entities' own.
    pub fn recipe(&self, i: usize) -> Option<&CraftRecipe> {
        let of_entity = || self.entity_recipes.get(i - self.craft_recipes.len());
        self.craft_recipes.get(i).or_else(of_entity)
    }

    /// The place in `entities` of the entity with this recipe.
    pub fn entity_of_recipe(&self, recipe: usize) -> Option<usize> {
        let mut all = self.entities.iter();
        all.position(|e| e.craft_recipe == Some(recipe))
    }

    /// ScriptBucketCollection.OnScriptsLoaded for the craft recipes: CraftRecipe.OnScriptsLoaded on every recipe in
    /// list order; the first exception ends the loop (ScriptManager.loadScripts catches it).
    fn craft_recipes_on_scripts_loaded(&mut self) {
        let timed = self.timed_action_index();
        let mut recipes = std::mem::take(&mut self.craft_recipes);
        let mut of_entities = std::mem::take(&mut self.entity_recipes);
        let get_timed_action = |name: &str| self.get_script(&timed, name);
        let mut error = None;
        for r in &mut recipes {
            if let Err(e) = r.on_scripts_loaded(&get_timed_action) {
                error = Some(e);
                break;
            }
        }
        // the entities' own collection
        for r in &mut of_entities {
            if let Err(e) = r.on_scripts_loaded(&get_timed_action) {
                error = error.or(Some(e));
                break;
            }
        }
        self.entity_recipes = of_entities;
        self.craft_recipe_scripts_loaded_error = error;
        self.craft_recipes = recipes;
    }

    /// ScriptBucketCollection.OnPostWorldDictionaryInit for the craft recipes: CraftRecipe.OnPostWorldDictionaryInit
    /// on every recipe in list order; the first exception ends the loop (ScriptManager.PostWorldDictionaryInit catches
    /// it per collection). Every recipe `OutputMapper.getItem` names (ScriptManager.getCraftRecipe) has
    /// `canBeResearched()` evaluated right away, as in the original.
    fn craft_recipes_on_post_world_dictionary_init(&mut self) {
        let items = self.item_index();
        let recipes_index = self.craft_recipe_index();
        let mut recipes = std::mem::take(&mut self.craft_recipes);
        let mut of_entities = std::mem::take(&mut self.entity_recipes);
        let by_full: HashMap<String, usize> = recipes
            .iter()
            .enumerate()
            .map(|(i, r)| (r.get_script_object_full_type(), i))
            .collect();
        let get_item = |name: &str| self.get_script(&items, name);
        let find_recipe = |name: &str| self.get_script(&recipes_index, name);
        let has_craft_recipe = |name: &str| find_recipe(name).is_some();
        let lookups = Lookups {
            get_item: &get_item,
            has_craft_recipe: &has_craft_recipe,
        };
        let mut error = None;
        for i in 0..recipes.len() {
            let mut research = Vec::new();
            let result = recipes[i].on_post_world_dictionary_init(&lookups, &mut research);
            for name in research {
                if let Some(&j) = find_recipe(&name).and_then(|f| by_full.get(&f)) {
                    recipes[j].can_be_researched();
                }
            }
            if let Err(e) = result {
                error = Some(e);
                break;
            }
        }
        // the entities' own collection
        for r in &mut of_entities {
            let mut research = Vec::new();
            let result = r.on_post_world_dictionary_init(&lookups, &mut research);
            for name in research {
                if let Some(&j) = find_recipe(&name).and_then(|f| by_full.get(&f)) {
                    recipes[j].can_be_researched();
                }
            }
            if let Err(e) = result {
                error = error.or(Some(e));
                break;
            }
        }
        self.entity_recipes = of_entities;
        self.craft_recipe_post_init_error = error;
        self.craft_recipes = recipes;
    }
}

impl ScriptManager {
    /// zombie.scripting.ScriptManager.resolveItemType: a dotted type as it is, else the item of that name in
    /// `module` (with its imports), else in the first module that has it, else "???." + the type; null for a null or
    /// whitespace type.
    pub fn resolve_item_type(
        &self,
        items: &BucketIndex,
        module: usize,
        item_type: &str,
    ) -> Option<String> {
        if string_utils::is_null_or_whitespace(Some(item_type)) {
            return None;
        }
        if item_type.contains('.') {
            return Some(item_type.to_string());
        }
        if let Some(full) = self.bucket_get(items, module, item_type, 0) {
            return Some(full);
        }
        // Modules are never disabled here.
        for m in 0..self.module_list.len() {
            if let Some(full) = self.bucket_get(items, m, item_type, 0) {
                return Some(full);
            }
        }
        Some(format!("???.{item_type}"))
    }

    /// The lookup data of the vehicleTemplate collection (ScriptManager.getVehicleTemplate).
    pub fn vehicle_template_index(&self) -> BucketIndex {
        let module_of = |name: &str| self.module_list.iter().position(|m| m.name == name);
        BucketIndex::new(
            &self.module_list,
            self.vehicle_templates
                .iter()
                .filter_map(|t| Some((module_of(&t.module)?, t.name.as_str()))),
        )
    }

    /// ScriptBucket.LoadScripts for the vehicle buckets, then ScriptBucketCollection.getAllScripts. Every body found
    /// gets `InitLoadPP` and `addLoadedScriptBody`; then, in the HashMap order of the names, every body is loaded in
    /// file order into the same script (the Vehicle type has no ResetExisting flag). A body that throws removes the
    /// vehicle (`RemoveLoadError`); disabled and debug-only vehicles are left out (Core.debug is false); the others
    /// get their script version, then `onScriptLoad` runs `VehicleScript.Loaded`, and one that throws there is not
    /// put in the map either. Templates (`template = ...`, `template! = ...`) are looked up with
    /// ScriptManager.getVehicleTemplate and built on first use.
    fn load_vehicles(&mut self) {
        let tag = "vehicle".to_string();
        let items = self.item_index();
        let template_index = self.vehicle_template_index();
        let mut templates = std::mem::take(&mut self.vehicle_templates);
        let mut all = Vec::new();
        let mut errors = Vec::new();
        let mut log = Vec::new();
        {
            let full_types: Vec<String> = templates
                .iter()
                .map(VehicleTemplate::get_script_object_full_type)
                .collect();
            let get_vehicle_template = |name: &str| {
                let full = self.get_script(&template_index, name)?;
                full_types.iter().position(|f| *f == full)
            };
            let mut ctx = TemplateContext {
                get_vehicle_template: &get_vehicle_template,
                templates: &mut templates,
                building: Vec::new(),
                log: Vec::new(),
            };
            for (mi, module) in self.module_list.iter().enumerate() {
                let Some(names) = module.names.get(&tag) else {
                    continue;
                };
                let refs: Vec<&str> = names.iter().map(String::as_str).collect();
                let mut kept: Vec<VehicleScript> = Vec::new();
                for k in java::hash_map_order(&refs) {
                    let name = &names[k];
                    let key = (tag.clone(), name.clone());
                    let bodies = module
                        .bodies
                        .get(&key)
                        .map(Vec::as_slice)
                        .unwrap_or_default();
                    let file = module
                        .last_file
                        .get(&key)
                        .and_then(|i| self.load_file_names.get(*i))
                        .map_or("", String::as_str);
                    let mut script = VehicleScript::new(&module.name);
                    for (i, body) in bodies.iter().enumerate() {
                        script.init_load_pp(name, file, body, module.body_mod(&key, i));
                    }
                    let mut error = None;
                    for body in bodies {
                        if let Err(e) = script.load(name, body, &mut ctx, None, 0) {
                            error = Some(e);
                            break;
                        }
                    }
                    if let Some(e) = error {
                        errors.push((script.get_script_object_full_type(), e));
                        continue;
                    }
                    if !script.enabled || script.debug_only {
                        continue;
                    }
                    script.calculate_script_version();
                    let resolve = |t: &str| self.resolve_item_type(&items, mi, t);
                    if let Err(e) = script.loaded(&resolve) {
                        errors.push((script.get_script_object_full_type(), e));
                        continue;
                    }
                    kept.push(script);
                }
                let kept_names: Vec<String> = kept
                    .iter()
                    .map(|v| v.script_object_name.clone().unwrap_or_default())
                    .collect();
                let refs: Vec<&str> = kept_names.iter().map(String::as_str).collect();
                let order = java::hash_map_order(&refs);
                let mut slots: Vec<Option<VehicleScript>> = kept.into_iter().map(Some).collect();
                all.extend(order.into_iter().filter_map(|i| slots[i].take()));
            }
            log.append(&mut ctx.log);
        }
        self.vehicle_templates = templates;
        self.vehicles = all;
        self.vehicle_errors = errors;
        self.vehicle_log = log;
    }
}

impl GameEntityScript {
    /// zombie.scripting.entity.GameEntityScript.Load (String, String): `false` where the original throws.
    /// Entity templates (`entitytemplate = ...`) are not applied; they cannot carry a SpriteConfig in the original.
    fn load(&mut self, body: &str) -> bool {
        let parsed = script_parser::parse(body);
        let Some(block) = parsed.children.first() else {
            return false;
        };
        // BaseScriptObject.LoadCommonBlock
        for value in &block.values {
            let (key, val) = (java::trim(value.get_key()), java::trim(value.get_value()));
            if !key.is_empty() && !val.is_empty() {
                if java::equals_ignore_case(key, "enabled") {
                    self.enabled = java::equals_ignore_case(val, "true");
                } else if java::equals_ignore_case(key, "debugOnly") {
                    self.debug_only = java::equals_ignore_case(val, "true");
                }
            }
        }
        for child in &block.children {
            self.load_component_block(child);
        }
        true
    }

    /// zombie.scripting.entity.GameEntityScript.LoadComponentBlock, for the component types ported so far
    /// (SpriteConfig, SpriteOverlayConfig, UiConfig, WallCoveringConfig, CraftRecipe, CraftBench, Resources,
    /// DryingCraftLogic and FluidContainer).
    fn load_component_block(&mut self, block: &Block) {
        if java::equals_ignore_case(&block.r#type, "component") {
            if let Some(id) = &block.id {
                if !self.components.contains(id) {
                    self.components.push(id.clone());
                }
            }
            match block.id.as_deref() {
                Some("CraftBench") => self
                    .craft_bench
                    .get_or_insert_with(CraftBenchScript::default)
                    .load(block),
                Some("CraftBenchSounds") => {
                    // CraftBenchSoundsScript.load
                    let sounds = block.values.iter().filter_map(|value| {
                        let key = java::trim(value.get_key());
                        let mut parts = java::trim(value.get_value()).split_ascii_whitespace();
                        Some(CraftBenchSound {
                            id: Some(key).filter(|k| !k.is_empty())?.to_string(),
                            game_sound: parts.next()?.to_string(),
                            param1: parts.next().map(str::to_string),
                        })
                    });
                    self.craft_bench_sounds.extend(sounds);
                }
                Some("SpriteConfig") => self
                    .sprite_config
                    .get_or_insert_with(SpriteConfigScript::default)
                    .load(block),
                Some("SpriteOverlayConfig") => self
                    .sprite_overlay_config
                    .get_or_insert_with(SpriteOverlayConfigScript::default)
                    .load(block),
                Some("UiConfig") => self
                    .ui_config
                    .get_or_insert_with(UiConfigScript::default)
                    .load(block),
                Some("WallCoveringConfig") => self
                    .wall_covering
                    .get_or_insert_with(WallCoveringConfigScript::default)
                    .load(block),
                Some("CraftRecipe") => self.recipe_block = Some(block.clone()),
                Some("FluidContainer") => {
                    self.fluid = super::item::FluidScript::load(block).ok();
                }
                Some("Resources") => self
                    .resources
                    .get_or_insert_with(ResourcesScript::default)
                    .load(block),
                Some("DryingCraftLogic") => self
                    .craft_logic
                    .get_or_insert_with(CraftLogicScript::default)
                    .load(block),
                _ => {}
            }
        }
    }
}

impl CraftBenchScript {
    /// zombie.scripting.entity.components.crafting.CraftBenchScript.load, then the query of OnScriptsLoaded
    fn load(&mut self, block: &Block) {
        const CHANNELS: [&str; 8] = [
            "Channel_Red",
            "Channel_Yellow",
            "Channel_Blue",
            "Channel_Orange",
            "Channel_Green",
            "Channel_Purple",
            "Channel_Cyan",
            "Channel_Magenta",
        ];
        // ResourceChannel.getBits; NO_CHANNEL has none
        let bits = |val: &str| {
            let of = |c: &str| CHANNELS.iter().position(|n| *n == c);
            let channels = java::split_char(val, ';').into_iter().filter_map(of);
            channels.fold(0, |bits, i| bits | 1 << i)
        };
        for value in &block.values {
            let (key, val) = (java::trim(value.get_key()), java::trim(value.get_value()));
            if key.is_empty() || val.is_empty() {
                continue;
            }
            if java::equals_ignore_case(key, "recipes") {
                self.recipe_tag_query = format_query_string(val);
            } else if java::equals_ignore_case(key, "fluidInputChannels") {
                self.fluid_input_channels |= bits(val);
            } else if java::equals_ignore_case(key, "energyInputChannels") {
                self.energy_input_channels |= bits(val);
            }
        }
    }
}

impl ResourcesScript {
    /// zombie.scripting.entity.components.resources.ResourcesScript.load
    fn load(&mut self, block: &Block) {
        self.load_resource_block("resources", block);
        for child in &block.children {
            if java::equals_ignore_case(&child.r#type, "group") {
                // a group without a name throws, and the entity is left out
                let name = child.id.as_deref().filter(|n| !java::trim(n).is_empty());
                if let Some(name) = name {
                    self.load_resource_block(name, child);
                }
            }
        }
    }

    /// ResourcesScript.loadResourceBlock
    fn load_resource_block(&mut self, group: &str, block: &Block) {
        if self.0.get(group).is_none() {
            self.0.put(group.to_string(), Vec::new());
        }
        let Some(list) = self.0.get_mut(group) else {
            return;
        };
        for value in &block.values {
            let line = java::trim(&value.string);
            if !line.contains('@') {
                continue;
            }
            let (key, val) = (java::trim(value.get_key()), java::trim(value.get_value()));
            list.push(if !key.is_empty() && !val.is_empty() {
                format!("{key}@{val}")
            } else {
                format!("{group}_{}@{line}", list.len())
            });
        }
    }

    /// The new resources of each group that has any (Resources.readFromScript, ResourceBlueprint.Deserialize). An error
    /// for what `ResourceSave` does not hold.
    pub fn new_resources(&self) -> Result<Groups<()>, String> {
        let mut groups: Groups<()> = Vec::new();
        for (name, lines) in self.0.iter() {
            let mut resources = Vec::new();
            for line in lines {
                let not_ported = || format!("the resource {line}");
                let e = java::split_char(line, '@');
                if !matches!(e.len(), 4 | 5) || e[1] != "Item" {
                    return Err(not_ported());
                }
                resources.push(ResourceSave {
                    id: e[0].to_string(),
                    io: ResourceIo::from_name(e[2]).ok_or_else(not_ported)?,
                    locked: false,
                    progress: 0.0,
                    capacity: e[3].parse::<i32>().map_err(|_| not_ported())? as f32,
                    stack_any: e
                        .get(4)
                        .is_some_and(|v| java::equals_ignore_case(v, "StackAny")),
                    items: (),
                });
            }
            if !resources.is_empty() {
                groups.push((name.to_string(), resources));
            }
        }
        Ok(groups)
    }
}

impl CraftLogicScript {
    /// zombie.scripting.entity.components.crafting.CraftLogicScript.load
    fn load(&mut self, block: &Block) {
        for value in &block.values {
            let (key, val) = (java::trim(value.get_key()), java::trim(value.get_value()));
            if key.is_empty() || val.is_empty() {
                continue;
            }
            if java::equals_ignore_case(key, "recipes") {
                self.recipe_tag_query = Some(format_query_string(val));
            } else if java::equals_ignore_case(key, "startMode") {
                self.start_mode = Some(val.to_string());
            } else if java::equals_ignore_case(key, "inputGroup") {
                self.inputs_group = Some(val.to_string());
            } else if java::equals_ignore_case(key, "outputGroup") {
                self.outputs_group = Some(val.to_string());
            } else if java::equals_ignore_case(key, "actionAnim") {
                self.action_anim = Some(val.to_string());
            }
        }
    }
}

/// zombie.util.TaggedObjectManager.formatQueryString: the tags wanted, then `-` and the tags refused, each part
/// trimmed, in lower case and sorted.
fn format_query_string(query: &str) -> String {
    let tags = |part: &str| {
        let mut tags: Vec<String> = java::split_char(part, ';')
            .into_iter()
            .map(|t| java::trim(t).to_lowercase())
            .collect();
        tags.sort();
        tags.join(";")
    };
    match query.split_once('-') {
        Some((wanted, refused)) => {
            let wanted = if wanted.is_empty() {
                String::new()
            } else {
                tags(wanted)
            };
            format!("{wanted}-{}", tags(refused))
        }
        None => tags(query),
    }
}

impl UiConfigScript {
    /// zombie.scripting.entity.components.ui.UiConfigScript.load
    fn load(&mut self, block: &Block) {
        for value in &block.values {
            let (key, val) = (java::trim(value.get_key()), java::trim(value.get_value()));
            if key.is_empty() || val.is_empty() {
                continue;
            }
            if java::equals_ignore_case(key, "xuiSkin") {
                self.xui_skin_name = Some(val.to_string());
            } else if java::equals_ignore_case(key, "entityStyle") {
                self.entity_style = Some(val.to_string());
            } else if java::equals_ignore_case(key, "uiEnabled") {
                self.ui_enabled = java::equals_ignore_case(val, "true");
            }
        }
    }
}

impl WallCoveringConfigScript {
    /// zombie.scripting.entity.components.crafting.WallCoveringConfigScript.load; an unknown type or sign, an exception
    /// in the original, stays null
    fn load(&mut self, block: &Block) {
        const TYPES: [(&str, &str); 4] = [
            ("paintThump", "PAINT_THUMP"),
            ("paintSign", "PAINT_SIGN"),
            ("plaster", "PLASTER"),
            ("wallpaper", "WALLPAPER"),
        ];
        for value in &block.values {
            let (key, val) = (java::trim(value.get_key()), java::trim(value.get_value()));
            if java::equals_ignore_case(key, "type") {
                let mut types = TYPES.iter();
                let found = types.find(|t| java::equals_ignore_case(t.0, val));
                self.r#type = found.map(|t| t.1);
            } else if java::equals_ignore_case(key, "sign") {
                self.sign = java::parse_int(val).filter(|v| (32..=36).contains(v));
            }
        }
    }
}

impl ScriptManager {
    /// ScriptBucket.CreateFromTokenPP and ScriptBucket.LoadScripts for the buckets of one script tag, then
    /// ScriptBucketCollection.getAllScripts. Every body found gets `InitLoadPP` and `addLoadedScriptBody`; then, in the
    /// HashMap order of the names, every body is loaded in file order (`reset()` before each later body with the
    /// ResetExisting flag). A body that throws removes the script (`RemoveLoadError`); disabled and debug-only scripts
    /// are left out (Core.debug is false); the others get their script version. The list is, per module, the HashMap
    /// order of the names kept (`scriptMap.values()`).
    fn load_bucket<S: ScriptObject>(
        &self,
        tag: &str,
        reset_existing: bool,
        new: impl Fn(&str) -> S,
        errors: &mut Vec<(String, String)>,
    ) -> Vec<S> {
        let mut all = Vec::new();
        for module in &self.module_list {
            let Some(names) = module.names.get(tag) else {
                continue;
            };
            let refs: Vec<&str> = names.iter().map(String::as_str).collect();
            let mut kept: Vec<S> = Vec::new();
            for k in java::hash_map_order(&refs) {
                let name = &names[k];
                let key = (tag.to_string(), name.clone());
                let bodies = module
                    .bodies
                    .get(&key)
                    .map(Vec::as_slice)
                    .unwrap_or_default();
                let mut script = new(&module.name);
                for (i, body) in bodies.iter().enumerate() {
                    let mod_id = module.body_mod(&key, i);
                    script.base_mut().init_load_pp(name, body, mod_id);
                }
                let mut error = None;
                for (index, body) in bodies.iter().enumerate() {
                    if reset_existing && index >= 1 {
                        script.reset();
                    }
                    if let Err(e) = script.load(name, body, &self.translator) {
                        error = Some(e);
                        break;
                    }
                }
                if let Some(e) = error {
                    errors.push((script.base().get_script_object_full_type(), e));
                    continue;
                }
                if !script.base().enabled || script.base().debug_only {
                    continue;
                }
                script.base_mut().calculate_script_version();
                kept.push(script);
            }
            let kept_names: Vec<String> = kept
                .iter()
                .map(|s| s.base().script_object_name.clone().unwrap_or_default())
                .collect();
            let refs: Vec<&str> = kept_names.iter().map(String::as_str).collect();
            let order = java::hash_map_order(&refs);
            let mut slots: Vec<Option<S>> = kept.into_iter().map(Some).collect();
            all.extend(order.into_iter().filter_map(|i| slots[i].take()));
        }
        all
    }

    /// ScriptBucketCollection.LoadScripts of the XUI collections, in bucketCollectionList order: xuiConfig,
    /// xuiLayout, xuiStyle, xuiDefaultStyle, xuiGlobalColors (the default flags, with ResetExisting) and xuiSkin
    /// (no ResetExisting: every body amends the skin).
    fn load_xui(&mut self) {
        let mut errors = Vec::new();
        let layout = |t: XuiScriptType| move |m: &str| XuiLayoutScript::new(Some(m), t);
        self.xui_configs = self.load_bucket(
            "xuiConfig",
            true,
            |m| XuiConfigScript::new(Some(m)),
            &mut errors,
        );
        self.xui_layouts = self.load_bucket(
            "xuiLayout",
            true,
            layout(XuiScriptType::Layout),
            &mut errors,
        );
        self.xui_styles =
            self.load_bucket("xuiStyle", true, layout(XuiScriptType::Style), &mut errors);
        self.xui_default_styles = self.load_bucket(
            "xuiDefaultStyle",
            true,
            layout(XuiScriptType::DefaultStyle),
            &mut errors,
        );
        self.xui_colors = self.load_bucket(
            "xuiGlobalColors",
            true,
            |m| XuiColorsScript::new(Some(m)),
            &mut errors,
        );
        self.xui_skin_scripts = self.load_bucket(
            "xuiSkin",
            false,
            |m| XuiSkinScript::new(Some(m)),
            &mut errors,
        );
        self.xui_errors = errors;
    }

    /// ScriptBucketCollection.LoadScripts of the `fixing` collection (the default flags; Fixing has no `reset`, so a
    /// later body of the same name adds its fixers). The original loads it before the items, which it does not look at.
    fn load_fixings(&mut self) {
        let mut errors = Vec::new();
        self.fixings = self.load_bucket("fixing", true, |m| Fixing::new(Some(m)), &mut errors);
        self.fixing_errors = errors;
    }

    /// ScriptBucketCollection.LoadScripts of the `evolvedrecipe` collection, then the ingredients Item.OnScriptsLoaded
    /// adds. The items' own order is not the original's (`items`): only the places inside one bucket of `itemsList`
    /// (a java.util.HashMap) depend on it.
    fn load_evolved_recipes(&mut self) {
        let mut errors = Vec::new();
        let new = |m: &str| EvolvedRecipe::new(Some(m));
        let mut recipes = self.load_bucket("evolvedrecipe", true, new, &mut errors);
        errors.extend(link_items(&mut recipes, &self.items));
        self.evolved_recipes = recipes;
        self.evolved_recipe_errors = errors;
    }

    /// ScriptBucketCollection.LoadScripts of the `sound`, `soundTimeline` and `vehicleEngineRPM` collections (the default
    /// flags: ResetExisting, RemoveLoadError): Load of every body, the script reset before each later one.
    fn load_sounds(&mut self) {
        let mut errors = Vec::new();
        self.sounds = self.load_bucket(
            "sound",
            true,
            |m| GameSoundScript::new(Some(m)),
            &mut errors,
        );
        self.sound_errors = errors;
        let mut errors = Vec::new();
        self.sound_timelines = self.load_bucket(
            "soundTimeline",
            true,
            |m| SoundTimelineScript::new(Some(m)),
            &mut errors,
        );
        self.vehicle_engine_rpms = self.load_bucket(
            "vehicleEngineRPM",
            true,
            |m| VehicleEngineRPM::new(Some(m)),
            &mut errors,
        );
        self.audio_script_errors = errors;
    }

    /// The lookup data of the xuiSkin collection (ScriptManager.getXuiSkinScript).
    pub fn xui_skin_index(&self) -> BucketIndex {
        let module_of = |name: &str| self.module_list.iter().position(|m| m.name == name);
        BucketIndex::new(
            &self.module_list,
            self.xui_skin_scripts.iter().filter_map(|s| {
                Some((
                    module_of(s.base.module.as_deref()?)?,
                    s.base.script_object_name.as_deref()?,
                ))
            }),
        )
    }

    /// The PostLoadScripts of the XUI collections: XuiManager.ParseScripts (once while `parseOnce` is set).
    fn xui_post_load_scripts(&mut self) {
        let index = self.xui_skin_index();
        let full_types: Vec<String> = self
            .xui_skin_scripts
            .iter()
            .map(|s| s.base.get_script_object_full_type())
            .collect();
        let mut manager = std::mem::take(&mut self.xui_manager);
        let mut colors = std::mem::take(&mut self.colors);
        let mut styles = std::mem::take(&mut self.xui_styles);
        let mut default_styles = std::mem::take(&mut self.xui_default_styles);
        let mut layouts = std::mem::take(&mut self.xui_layouts);
        let result = {
            let get_skin_script = |name: &str| {
                let full = self.get_script(&index, name)?;
                full_types.iter().position(|f| *f == full)
            };
            manager.parse_scripts(
                XuiScripts {
                    configs: &self.xui_configs,
                    colors: &self.xui_colors,
                    styles: &mut styles,
                    default_styles: &mut default_styles,
                    layouts: &mut layouts,
                    skins: &self.xui_skin_scripts,
                    get_skin_script: &get_skin_script,
                },
                &mut colors,
            )
        };
        self.xui_parse_error = result.err();
        self.xui_manager = manager;
        self.colors = colors;
        self.xui_styles = styles;
        self.xui_default_styles = default_styles;
        self.xui_layouts = layouts;
    }
}
