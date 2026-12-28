//! Host bindings for the installed CharacterCreationProfession.initWorld callback.
use std::cell::RefCell;
use std::path::{Component, Path, PathBuf};
use std::rc::Rc;

use super::client_boot::MenuSession;
use super::exposed_boot::{ImmutableColorObject, SurvivorDescObject};
use super::exposed_methods::{
    int_arg, npe, ret, ret_bool, ret_str, string_arg, string_arg_nn, type_error, ud, want_args,
    ArrayListObject,
};
use super::exposer::{Fail, Imp, JavaObject, JavaStatics, Ret};
use crate::se::krka::kahlua::vm::coroutine::FrameRef;
use crate::se::krka::kahlua::vm::object::{Object, Throwable, Userdata};
use crate::zombie::characters::hair_outfit_definitions::VisualFail;
use crate::zombie::characters::survivor_desc::SurvivorDesc;
use crate::zombie::core::skinnedmodel::visual::human_visual::VisualRefs;
use crate::zombie::scripting::objects::resource_location::ResourceLocation;
use crate::zombie::ui::ui_3d_model::{
    AnimatedModel, AvatarAppearance, MenuAvatarClothing, MenuAvatarFeature, SavedLook,
};

/// Appearance copied from the menu descriptor when the world begins loading.
#[derive(Clone, Debug, PartialEq)]
pub struct SelectedCharacter {
    pub descriptor: SurvivorDesc,
    pub traits: Vec<ResourceLocation>,
    pub trait_xp: Vec<(String, i32)>,
    pub skin_texture: String,
    pub hair: Option<MenuAvatarFeature>,
    pub beard: Option<MenuAvatarFeature>,
    pub clothing: Vec<MenuAvatarClothing>,
    /// `SurvivorDesc.getWornItems()` of the menu's descriptor, in the order WornItems stores them: what
    /// `IsoGameCharacter.Dressup` turns into the new player's inventory. Empty for a character read from a save.
    pub worn: Vec<SelectedWorn>,
}

/// One `WornItem` of the menu descriptor: the item type, its body location and the visual that drives its look.
#[derive(Clone, Debug, PartialEq)]
pub struct SelectedWorn {
    pub full_type: String,
    pub body_location: String,
    pub visual: crate::zombie::core::skinnedmodel::visual::item_visual::ItemVisual,
}

#[derive(Default)]
pub(super) struct CharacterSpawn {
    pub world: Option<String>,
    pub position: [Option<i32>; 3],
    pub(super) descriptor: Option<Rc<dyn Userdata>>,
    traits: Option<Rc<ArrayListObject>>,
    pub selected: Option<SelectedCharacter>,
    /// `setPlayerMouse(nil)` was called: the host takes the new character (`MenuSession::take_respawn`)
    pub respawn: bool,
}

impl CharacterSpawn {
    /// `new IsoWorld()`: luaPosX/Y/Z, luaDesc and luatraits at their initialisers.
    pub fn new_iso_world(&mut self) {
        self.position = [None; 3];
        self.descriptor = None;
        self.traits = None;
    }
}

fn runtime(message: impl Into<String>) -> Fail {
    Fail::Lua(Throwable::runtime(message.into()))
}

/// zombie.iso.IsoWorld.getLuaTraits: the traits the creation screen gave (setLuaTraits).
pub(super) fn lua_traits(session: &MenuSession) -> Result<Vec<ResourceLocation>, String> {
    let pending = session.lm.statics.state.character_spawn.borrow();
    trait_ids(pending.traits.as_deref())
}

fn trait_ids(traits: Option<&ArrayListObject>) -> Result<Vec<ResourceLocation>, String> {
    traits.map_or(Ok(Vec::new()), |traits| {
        traits
            .0
            .borrow()
            .iter()
            .map(|value| {
                let Object::Userdata(value) = value else {
                    return Err("OnInitWorld returned an invalid trait".into());
                };
                let trait_value = value
                    .as_any()
                    .downcast_ref::<JavaObject>()
                    .ok_or("OnInitWorld returned an invalid trait")?;
                ResourceLocation::of(trait_value.id)
            })
            .collect::<Result<Vec<_>, String>>()
    })
}

/// zombie.Lua.LuaManager.GlobalObject.sanitizeWorldName: the save-folder name typed into the menu.
pub(super) fn sanitized_world_name(name: &str) -> String {
    let name = name
        .replace(' ', "_")
        .replace(['/', '\\', '?', '*', '<', '>', ':', '|'], "");
    crate::java::trim(&name).to_owned()
}

fn path_component(value: &str) -> bool {
    let mut parts = Path::new(value).components();
    matches!(parts.next(), Some(Component::Normal(_)))
        && parts.next().is_none()
        && !value.trim_end_matches('.').is_empty()
}

/// zombie.Lua.LuaManager.GlobalObject.getServerSavedWorldVersion: GMTM and big-endian version.
fn server_version(path: &Path) -> i32 {
    use std::io::Read;
    let Ok(mut file) = std::fs::File::open(path) else {
        return 0;
    };
    let mut buf = [0u8; 4];
    if file.read_exact(&mut buf).is_err() {
        return 0;
    }
    if &buf != b"GMTM" {
        return 1;
    }
    if file.read_exact(&mut buf).is_ok() {
        i32::from_be_bytes(buf)
    } else {
        0
    }
}

/// ServerWorldDatabase.containsUser / PlayerDBHelper.containsNetworkPlayer, read-only for the menu.
fn has_user(path: &Path, sql: &str, user: &str, world: &str) -> bool {
    if !path.is_file() {
        return false;
    }
    rusqlite::Connection::open_with_flags(path, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)
        .and_then(|db| db.query_row(sql, [user, world], |_| Ok(true)))
        .unwrap_or(false)
}

pub(super) fn global(name: &str) -> Option<Imp> {
    Some(match name {
        "getServerSavedWorldVersion" => |s, _, cf, n| {
            want_args(n, false, 1)?;
            let name = string_arg_nn(cf, 0)?.replace('\\', "/");
            let version = if name.split('/').all(path_component) {
                server_version(
                    &PathBuf::from(s.cache_dir()?)
                        .join("Saves")
                        .join(name)
                        .join("map_t.bin"),
                )
            } else {
                0
            };
            super::exposed_methods::ret_int(cf, version)
        },
        "checkPlayerExistsInDatabase" => |s, _, cf, n| {
            want_args(n, false, 3)?;
            let name = string_arg_nn(cf, 0)?.replace('\\', "/");
            let user = string_arg_nn(cf, 1)?;
            let world = string_arg_nn(cf, 2)?;
            let cache = PathBuf::from(s.cache_dir()?);
            let found = name.split('/').all(path_component)
                && path_component(&world)
                && (has_user(
                    &cache.join("db").join(format!("{world}.db")),
                    "SELECT id FROM whitelist WHERE username=? AND world=?",
                    &user,
                    &world,
                ) || has_user(
                    &cache.join("Saves").join(name).join("players.db"),
                    "SELECT id FROM networkPlayers WHERE username=? AND world=?",
                    &user,
                    &world,
                ));
            ret_bool(cf, found)
        },
        // zombie.Lua.LuaManager.GlobalObject.getFileSeparator: File.separator
        "getFileSeparator" => |_, _, cf, n| {
            want_args(n, false, 0)?;
            ret_str(cf, Some(std::path::MAIN_SEPARATOR_STR))
        },
        // zombie.Lua.LuaManager.GlobalObject.checkSaveFolderExists: look up a save relative to Saves.
        "checkSaveFolderExists" => |s, _, cf, n| {
            want_args(n, false, 1)?;
            let name = string_arg_nn(cf, 0)?.replace('\\', "/");
            let exists = name.split('/').all(path_component)
                && PathBuf::from(s.cache_dir()?)
                    .join("Saves")
                    .join(name)
                    .exists();
            ret_bool(cf, exists)
        },
        // zombie.Lua.LuaManager.GlobalObject.checkSaveFileExists: look up a file in the current save.
        "checkSaveFileExists" => |s, _, cf, n| {
            want_args(n, false, 1)?;
            let filename = string_arg_nn(cf, 0)?;
            let game = s.state.game.borrow();
            let exists = path_component(&filename)
                && path_component(&game.game_mode)
                && path_component(&game.game_save_world)
                && PathBuf::from(s.cache_dir()?)
                    .join("Saves")
                    .join(&game.game_mode)
                    .join(&game.game_save_world)
                    .join(filename)
                    .exists();
            ret_bool(cf, exists)
        },
        "sanitizeWorldName" => |_, _, cf, n| {
            want_args(n, false, 1)?;
            let name = string_arg(cf, 0)?.ok_or_else(npe)?;
            ret_str(cf, Some(&sanitized_world_name(&name)))
        },
        // zombie.Lua.LuaManager.GlobalObject.createWorld: make the save directories and set Core.gameSaveWorld.
        "createWorld" => |s, _, cf, n| {
            want_args(n, false, 1)?;
            let name = string_arg(cf, 0)?
                .filter(|s| !s.is_empty())
                .unwrap_or_else(|| "blah".into());
            let name = sanitized_world_name(&name);
            let mode = s.state.game.borrow().game_mode.clone();
            if !path_component(&name) || !path_component(&mode) {
                return Err(runtime("invalid new game save name or mode"));
            }
            let dir = PathBuf::from(s.cache_dir()?)
                .join("Saves")
                .join(mode)
                .join(&name);
            for folder in ["apop", "chunkdata", "map", "zpop", "metagrid"] {
                std::fs::create_dir_all(dir.join(folder))
                    .map_err(|error| runtime(format!("{}: {error}", dir.display())))?;
            }
            s.state.game.borrow_mut().game_save_world = name.clone();
            *s.state.character_spawn.borrow_mut() = CharacterSpawn {
                world: Some(name),
                ..CharacterSpawn::default()
            };
            Ok(0)
        },
        _ => return None,
    })
}

fn set_position(s: &Rc<JavaStatics>, cf: &FrameRef, n: i32, axis: usize) -> Ret {
    want_args(n, true, 1)?;
    s.state.character_spawn.borrow_mut().position[axis] = Some(int_arg(cf, 1)?);
    Ok(0)
}

pub(super) fn instance_method(class: &str, name: &str) -> Option<Imp> {
    if class != "zombie.iso.IsoWorld" {
        return None;
    }
    Some(match name {
        // zombie.iso.IsoWorld.setLuaPosX/Y/Z: the square picked by the installed OnInitWorld callback.
        "setLuaPosX" => |s, _, cf, n| set_position(s, cf, n, 0),
        "setLuaPosY" => |s, _, cf, n| set_position(s, cf, n, 1),
        "setLuaPosZ" => |s, _, cf, n| set_position(s, cf, n, 2),
        // zombie.iso.IsoWorld.setLuaPlayerDesc: keep the real live descriptor chosen in the creation screen.
        "setLuaPlayerDesc" => |s, _, cf, n| {
            want_args(n, true, 1)?;
            let descriptor = match cf.get(1) {
                Object::Userdata(object) if object.as_any().is::<SurvivorDescObject>() => {
                    Some(object)
                }
                Object::Nil => None,
                other => return Err(type_error("SurvivorDesc", &other)),
            };
            s.state.character_spawn.borrow_mut().descriptor = descriptor;
            Ok(0)
        },
        // zombie.iso.IsoWorld.getLuaTraits: the same ArrayList that the Lua callback fills.
        "getLuaTraits" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let traits = Rc::clone(
                s.state
                    .character_spawn
                    .borrow_mut()
                    .traits
                    .get_or_insert_with(|| Rc::new(ArrayListObject(RefCell::new(Vec::new())))),
            );
            ret(cf, ud(traits))
        },
        // zombie.iso.IsoWorld.addLuaTrait: append a trait to the pending player.
        "addLuaTrait" => |s, _, cf, n| {
            want_args(n, true, 1)?;
            let value = cf.get(1);
            let mut pending = s.state.character_spawn.borrow_mut();
            pending
                .traits
                .get_or_insert_with(|| Rc::new(ArrayListObject(RefCell::new(Vec::new()))))
                .0
                .borrow_mut()
                .push(value);
            Ok(0)
        },
        _ => return None,
    })
}

/// zombie.core.skinnedmodel.population.PopTemplateManager.init: textures of living human players.
pub(super) fn human_skins() -> (Vec<String>, Vec<String>) {
    (
        (1..=5).map(|i| format!("FemaleBody{i:02}")).collect(),
        (1..=5).map(|i| format!("MaleBody{i:02}")).collect(),
    )
}

/// The same resolved installed appearance is used by the menu drawer and by the new player.
pub(super) fn copy_appearance(
    s: &Rc<JavaStatics>,
    desc: &SurvivorDescObject,
    model: &mut AnimatedModel,
) -> Result<(), Fail> {
    let client = s.state.client.borrow().clone();
    let shared = client
        .as_ref()
        .and_then(|client| client.shared.get())
        .ok_or_else(|| {
            runtime("not ported: UI3DModel.setSurvivorDesc without a client's startup")
        })?;
    let colors = match s.field("zombie.characters.SurvivorDesc", "HairCommonColors") {
        Object::Userdata(value) => value
            .as_any()
            .downcast_ref::<ArrayListObject>()
            .map(|list| {
                list.0
                    .borrow()
                    .iter()
                    .filter_map(|entry| match entry {
                        Object::Userdata(color) => color
                            .as_any()
                            .downcast_ref::<ImmutableColorObject>()
                            .map(|color| color.0),
                        _ => None,
                    })
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default(),
        _ => Vec::new(),
    };
    // PopTemplateManager's skin lists exist for desktop previews; the Java headless oracle leaves them empty.
    let (female_skins, male_skins) = if s.state.sprite_renderer.borrow().avatar_previews {
        human_skins()
    } else {
        (Vec::new(), Vec::new())
    };
    let refs = VisualRefs {
        hair_styles: shared.hair_styles.as_ref(),
        beard_styles: shared.beard_styles.as_ref(),
        hair_common_colors: &colors,
        female_skins: &female_skins,
        male_skins: &male_skins,
    };
    model
        .set_survivor_desc(
            &mut desc.0.borrow_mut(),
            &desc.menu_worn_visuals(),
            &mut s.state.outfit_rng.borrow_mut(),
            &refs,
        )
        .map_err(|error| match error {
            VisualFail::Java { class, message } => Fail::Java(Throwable::Java { class, message }),
            VisualFail::NotPorted(message) => runtime(message),
        })
}

/// zombie.core.skinnedmodel.advancedanimation.AnimatedModel.setCharacter of a player: `outfitName = null`, then the
/// looks of its HumanVisual and worn items (setModelData, populateCharacterModelSlot). Not ported: the attached and
/// held items; the wounds, bandages, blood, dirt and holes (MenuAvatar does not carry them); an animal.
pub(super) fn character_appearance(
    s: &Rc<JavaStatics>,
    p: &super::exposed_player::IsoPlayerObject,
    model: &mut AnimatedModel,
) -> Result<(), Fail> {
    super::exposed_boot::load_clothing_assets(s)?;
    let client = s.state.client.borrow().clone().ok_or_else(npe)?;
    let shared = client.shared.get().ok_or_else(npe)?;
    let assets = s.state.menu_clothing_assets.borrow();
    let (clothing, decals) = assets.as_ref().ok_or_else(npe)?;
    let player = p.player.borrow();
    let (look, worn) = SelectedCharacter::from_worn_items(
        &player,
        |full_type| {
            let at = shared.item_by_full_type.get(full_type)?;
            clothing.get(*at)?.as_ref()
        },
        decals.as_ref(),
        shared.hair_styles.as_ref(),
        shared.beard_styles.as_ref(),
    )
    .map_err(|e| runtime(&e))?;
    let saved = SavedLook::new(player.character.visual.clone(), worn).map_err(|e| runtime(&e))?;
    model.set_appearance(AvatarAppearance {
        saved: Some(Rc::new(saved)),
        female: look.descriptor.female,
        skin: look.skin_texture,
        hair: look.hair,
        beard: look.beard,
        clothing: look.clothing,
    });
    Ok(())
}

/// Run the installed OnInitWorld event after the player chose a region and pressed Play.
pub(super) fn init_world(session: &mut MenuSession) -> Result<(), String> {
    use crate::zombie::game_states::game_loading_state::GameLoadingHost;
    // a new character is made for a world just created, or for a saved one whose player died
    let players =
        std::path::PathBuf::from(GameLoadingHost::current_save_dir(session)).join("players.db");
    let died = players.is_file()
        && crate::zombie::characters::iso_player::player_db::load_everything_except_bytes(
            &players, 1,
        )
        .is_ok_and(|p| p.is_some_and(|p| p.is_dead));
    let state = &session.lm.statics.state;
    let pending = &state.character_spawn;
    let created =
        pending.borrow().world.as_deref() == Some(state.game.borrow().game_save_world.as_str());
    if !created && !died {
        return Ok(());
    }
    {
        let mut pending = pending.borrow_mut();
        pending.position = [None; 3];
        pending.descriptor = None;
        pending.selected = None;
    }
    let before = session.boot_errors.len();
    session.fire("OnInitWorld", &[])?;
    if let Some(error) = session.boot_errors.get(before) {
        return Err(error.clone());
    }
    select_character(session)
}

/// The character the creation screens chose (setLuaPos*, setLuaPlayerDesc, addLuaTrait), for a new world or for the new
/// character of the death screen.
pub(super) fn select_character(session: &mut MenuSession) -> Result<(), String> {
    let mut pending = session.lm.statics.state.character_spawn.borrow_mut();
    if pending.position.iter().any(Option::is_none) {
        return Err("OnInitWorld did not choose a complete spawn square".into());
    }
    let descriptor = pending
        .descriptor
        .clone()
        .ok_or("OnInitWorld did not supply a player descriptor")?;
    let descriptor = descriptor
        .as_any()
        .downcast_ref::<SurvivorDescObject>()
        .ok_or("OnInitWorld supplied an invalid player descriptor")?;
    let mut model = AnimatedModel::default();
    copy_appearance(&session.lm.statics, descriptor, &mut model)
        .map_err(|error| format!("new player appearance: {error:?}"))?;
    let appearance = model
        .appearance()
        .ok_or("the new player's appearance was not resolved")?;
    let traits = trait_ids(pending.traits.as_deref())?;
    let client = session
        .lm
        .statics
        .state
        .client
        .borrow()
        .clone()
        .ok_or("missing menu client")?;
    let defs = &client
        .shared
        .get()
        .ok_or("missing trait definitions")?
        .traits;
    let mut trait_xp = Vec::new();
    for id in &traits {
        if let Some(i) = defs.get(id) {
            trait_xp.extend(
                defs.definitions[i]
                    .xp_boosts
                    .iter()
                    .map(|&(name, n)| (name.to_owned(), n)),
            );
        }
    }
    pending.selected = Some(SelectedCharacter {
        trait_xp,
        descriptor: descriptor.0.borrow().clone(),
        traits,
        skin_texture: appearance.skin.clone(),
        hair: appearance.hair.clone(),
        beard: appearance.beard.clone(),
        clothing: appearance.clothing.clone(),
        worn: descriptor.menu_worn_items(),
    });
    Ok(())
}
