//! What zombie.entity.components.build.BuildLogic adds to BaseCraftingLogic (`logic`), and
//! zombie.entity.components.spriteconfig.SpriteConfigManager: the objects the scripts can build, face by face.
//!
//! NOT PORTED: FaceInfo.verifyObject, ObjectInfo.getVersion, the layers of a FaceScript.
use std::rc::Rc;
use std::sync::Arc;

use crate::java;
use crate::se::krka::kahlua::j2se::kahlua_table_impl::KahluaTableImpl;
use crate::se::krka::kahlua::vm::object::{rstr, Object, TableRef};
use crate::zombie::entity::game_entity_factory::{create_entity, COMPONENTS};
use crate::zombie::lua::exposed_inventory_item::try_get_texture;
use crate::zombie::lua::exposed_methods::{
    int_arg, npe, ret, ret_bool, ret_int, ret_str, string_arg, ud, want_args,
};
use crate::zombie::lua::exposer::{Fail, Imp};
use crate::zombie::lua::instance_item::texture_value;
use crate::zombie::lua::item_place::read_item;
use crate::zombie::scripting::script_manager::{GameEntityScript, ScriptManager};
use crate::zombie::scripting::sprite_config::{
    get_face_id_for_string, FaceScript, SpriteConfigScript,
};

use super::data::RecipeData;
use super::script_objects::{recipe_icon, recipe_object};
use super::{as_list, enum_field, java_class, own, scripts, Js};

const MANAGER: &str = "zombie.entity.components.spriteconfig.SpriteConfigManager";
const OBJECT_INFO: &str = "zombie.entity.components.spriteconfig.SpriteConfigManager$ObjectInfo";
const FACE_INFO: &str = "zombie.entity.components.spriteconfig.SpriteConfigManager$FaceInfo";
const TILE_INFO: &str = "zombie.entity.components.spriteconfig.SpriteConfigManager$TileInfo";
const CONFIG: &str = "zombie.scripting.entity.components.spriteconfig.SpriteConfigScript";
const FACE_SCRIPT: &str =
    "zombie.scripting.entity.components.spriteconfig.SpriteConfigScript$FaceScript";
const ENTITY: &str = "zombie.scripting.entity.GameEntityScript";
const COMPONENT: &str = "zombie.scripting.entity.components.crafting.CraftRecipeComponentScript";
const WALL_COVERING: &str = "zombie.scripting.objects.WallCoveringType";

/// The entity a script object belongs to: its place in `ScriptManager::entities`.
#[derive(Clone)]
pub(super) struct Entity(Arc<ScriptManager>, usize);

/// `ScriptManager.instance.getGameEntityScript(name)`
pub(in crate::zombie::lua) fn game_entity_script(s: &Js, name: &str) -> Result<Object, Fail> {
    let client = super::super::new_game_player::client(s)?;
    let scripts = super::super::new_game_player::shared(&client)?
        .scripts
        .clone();
    let of = |e: &GameEntityScript| format!("{}.{}", e.module, e.name) == name;
    let i = scripts.entities.iter().position(of);
    Ok(i.map_or(Object::Nil, |i| {
        ud(Rc::new(EntityObject(Entity(scripts, i))))
    }))
}

impl Entity {
    fn get(&self) -> &GameEntityScript {
        &self.0.entities[self.1]
    }
    fn config(&self) -> Result<&SpriteConfigScript, Fail> {
        self.get().sprite_config.as_ref().ok_or_else(npe)
    }
}

struct EntityObject(Entity);
java_class!(EntityObject, ENTITY);
struct ConfigObject(Entity);
java_class!(ConfigObject, CONFIG);
struct ComponentObject(Entity);
java_class!(ComponentObject, COMPONENT);
struct FaceScriptObject(Entity, usize);
java_class!(FaceScriptObject, FACE_SCRIPT);

impl FaceScriptObject {
    fn get(&self) -> Result<&FaceScript, Fail> {
        self.0.config()?.faces[self.1].as_ref().ok_or_else(npe)
    }
}

/// SpriteConfigManager.TileInfo
pub(super) struct TileInfo {
    pub(super) sprite: Option<String>,
    pub(super) at: [i32; 3],
    pub(super) master_offset: [i32; 3],
    pub(super) master: bool,
    pub(super) empty: bool,
    blocking: bool,
}
java_class!(TileInfo, TILE_INFO);

/// SpriteConfigManager.FaceInfo
pub(super) struct FaceInfo {
    pub(super) name: String,
    /// width, height, zLayers
    pub(super) size: [i32; 3],
    /// `tileInfos[z][x][y]`
    tiles: Vec<Rc<TileInfo>>,
    pub(super) master: [i32; 3],
    master_set: bool,
}
java_class!(FaceInfo, FACE_INFO);

impl FaceInfo {
    /// What SpriteConfigManager.parseSpriteConfigScript makes of a face: the first tile is its master.
    fn new(f: &FaceScript) -> FaceInfo {
        let size = [
            f.total_width as i32,
            f.total_height as i32,
            f.layers.len() as i32,
        ];
        let mut master = None;
        for (z, layer) in f.layers.iter().enumerate() {
            for (y, row) in layer.iter().enumerate() {
                for (x, tile) in row.iter().enumerate() {
                    if !tile.is_empty_space && master.is_none() {
                        master = Some([x as i32, y as i32, z as i32]);
                    }
                }
            }
        }
        let m = master.unwrap_or_default();
        let mut tiles = Vec::new();
        for z in 0..size[2] {
            for x in 0..size[0] {
                for y in 0..size[1] {
                    let row = f.layers[z as usize].get(y as usize);
                    let tile = row.and_then(|row| row.get(x as usize));
                    // ensureTileInfos: what the rows leave out is empty and does not block
                    tiles.push(Rc::new(TileInfo {
                        sprite: tile.and_then(|t| t.tile_name.clone()),
                        at: [x, y, z],
                        master_offset: [m[0] - x, m[1] - y, m[2] - z],
                        master: master == Some([x, y, z]),
                        empty: tile.is_none_or(|t| t.is_empty_space),
                        blocking: tile.is_some_and(|t| !t.is_empty_space || t.blocks_square),
                    }));
                }
            }
        }
        FaceInfo {
            name: f.face_name.to_lowercase(),
            size,
            tiles,
            master: m,
            master_set: master.is_some(),
        }
    }

    pub(super) fn tile(&self, at: [i32; 3]) -> Result<&Rc<TileInfo>, Fail> {
        let ([x, y, z], [w, h, l]) = (at, self.size);
        if !(0..w).contains(&x) || !(0..h).contains(&y) || !(0..l).contains(&z) {
            // ArrayIndexOutOfBoundsException
            return Err(npe());
        }
        Ok(&self.tiles[((z * w + x) * h + y) as usize])
    }

    /// FaceInfo.isMultiSquare
    pub(super) fn is_multi_square(&self) -> bool {
        self.size.iter().any(|v| *v > 1)
    }

    /// `sprites`, a HashMap: no face names a sprite twice
    pub(super) fn of_sprite(&self, name: &str) -> Option<&Rc<TileInfo>> {
        let mut tiles = self.tiles.iter();
        tiles.find(|t| t.sprite.as_deref() == Some(name))
    }
}

/// SpriteConfigManager.ObjectInfo
pub(super) struct ObjectInfo {
    entity: Entity,
    faces: [Option<Rc<FaceInfo>>; 6],
}
java_class!(ObjectInfo, OBJECT_INFO);

impl ObjectInfo {
    pub(super) fn name(&self) -> &str {
        &self.entity.get().name
    }
    /// ObjectInfo.canRotate
    pub(super) fn can_rotate(&self) -> Result<bool, Fail> {
        let faces = self.faces[..4].iter().flatten().count();
        Ok(!self.entity.config()?.is_single_face && faces > 1)
    }
    pub(super) fn face_for_sprite(&self, name: &str) -> Option<&Rc<FaceInfo>> {
        let mut faces = self.faces.iter().flatten();
        faces.find(|f| f.of_sprite(name).is_some())
    }
}

/// SpriteConfigManager.objectInfosList, as InitScriptsPostTileDef fills it: an entity whose sprites another one took is
/// an error of the loading world (`sprite_config::init_scripts_post_tile_def`), but its info is there.
pub(super) fn object_infos(s: &Js) -> Result<Rc<Vec<Rc<ObjectInfo>>>, Fail> {
    if let Some(all) = &*s.state.crafting.object_infos.borrow() {
        return Ok(all.clone());
    }
    let scripts = scripts(s)?;
    let mut all: Vec<Rc<ObjectInfo>> = Vec::new();
    for (i, e) in scripts.entities.iter().enumerate() {
        let Some(config) = e.sprite_config.as_ref().filter(|c| c.is_valid) else {
            continue;
        };
        // "double entry"
        if all.iter().any(|o| o.name() == e.name) {
            continue;
        }
        let face = |f: usize| config.faces[f].as_ref().map(|f| Rc::new(FaceInfo::new(f)));
        all.push(Rc::new(ObjectInfo {
            entity: Entity(scripts.clone(), i),
            faces: std::array::from_fn(face),
        }));
    }
    let all = Rc::new(all);
    *s.state.crafting.object_infos.borrow_mut() = Some(all.clone());
    Ok(all)
}

/// SpriteConfigManager.GetObjectInfo
fn object_info(s: &Js, name: &str) -> Result<Object, Fail> {
    let all = object_infos(s)?;
    let found = all.iter().find(|o| o.name() == name);
    Ok(found.map_or(Object::Nil, |o| ud(o.clone())))
}

/// The entity whose CraftRecipe component is this recipe (`recipeComponentScriptLookup`).
fn entity_of(s: &Js, recipe: Option<usize>) -> Result<Option<Entity>, Fail> {
    let scripts = scripts(s)?;
    let at = recipe.and_then(|r| scripts.entity_of_recipe(r));
    Ok(at.map(|i| Entity(scripts, i)))
}

/// BuildLogic.getSelectedBuildObject
pub(super) fn selected_build_object(s: &Js, recipe: Option<usize>) -> Result<Object, Fail> {
    match entity_of(s, recipe)? {
        Some(e) if e.get().sprite_config.is_some() => object_info(s, &e.get().name),
        _ => Ok(Object::Nil),
    }
}

/// What this port cannot build yet of the recipe's entity: known before the materials are used up.
pub(super) fn not_buildable(s: &Js, recipe: Option<usize>) -> Result<Option<String>, Fail> {
    let Some(e) = entity_of(s, recipe)? else {
        return Ok(None);
    };
    let e = e.get();
    if e.sprite_config.as_ref().is_some_and(|c| c.is_prop) {
        return Ok(Some(format!("building the prop {}", e.name)));
    }
    let known = |c: &&String| !COMPONENTS.iter().any(|(name, _)| name == c);
    let missing = e.components.iter().find(known);
    Ok(missing.map(|c| format!("building {}: its {c} component", e.name)))
}

/// zombie.entity.GameEntityFactory.createEntity of an IsoObject with this sprite (`game_entity_factory`)
pub(in crate::zombie::lua) fn entity_components(
    s: &Js,
    script: &Object,
    sprite: Option<&str>,
) -> Result<Vec<(i16, Vec<u8>)>, Fail> {
    let o = own::<EntityObject>(script)?;
    let client = crate::zombie::lua::new_game_player::client(s)?;
    let rand = &mut client.rand_standard.borrow_mut();
    crate::zombie::lua::exposed_sprites::with_sprites(s, |t| {
        create_entity(o.0.get(), &t.dictionary, sprite, rand)
            .map_err(|e| crate::zombie::lua::item_place::not_ported(&e))
    })
}

/// BuildLogic.getWallCoveringParams
pub(super) fn wall_covering_params(s: &Js, data: &RecipeData) -> Result<Object, Fail> {
    let Some(e) = entity_of(s, data.recipe())? else {
        return Ok(Object::Nil);
    };
    let Some(config) = &e.get().wall_covering else {
        return Ok(Object::Nil);
    };
    let table = KahluaTableImpl::new_ref();
    let set = |k: &str, v: Object| KahluaTableImpl::rawset(&table, Object::str(k), v);
    let kind = config.r#type;
    let constant = kind.map_or(Object::Nil, |k| enum_field(s, WALL_COVERING, k));
    set("actionType", constant);
    if kind == Some("PAINT_SIGN") {
        let sign = config.sign.ok_or_else(npe)?;
        set("sign", Object::Number(f64::from(sign)));
    }
    // InventoryItem.getType
    let first = |tag: &str| -> Result<Option<String>, Fail> {
        let Some(item) = data.first_with_tag(s, tag)? else {
            return Ok(None);
        };
        let full = read_item(&item, |i| Ok(i.full_type.clone()))?;
        let name = full.split_once('.').map(|(_, n)| n.to_string());
        Ok(Some(name.unwrap_or(full)))
    };
    if matches!(kind, Some("PAINT_SIGN" | "PAINT_THUMP")) {
        if let Some(paint) = first("base:paint")? {
            set("paintType", Object::str(&paint));
            if let Some([r, g, b]) = paint_color(s, &paint)? {
                set("r", Object::Number(f64::from(r)));
                set("g", Object::Number(f64::from(g)));
                set("b", Object::Number(f64::from(b)));
            }
        }
    }
    if kind == Some("WALLPAPER") {
        if let Some(wallpaper) = first("base:wallpaper")? {
            set("wallpaperType", Object::str(&wallpaper));
        }
    }
    Ok(Object::Table(table))
}

/// BuildLogic.getPaintColor: blue is the colour's second number too, as in the original
fn paint_color(s: &Js, paint: &str) -> Result<Option<[f32; 3]>, Fail> {
    let get = |t: &TableRef, k: Object| KahluaTableImpl::rawget(t, &k).map_err(Fail::Lua);
    let Object::Table(menu) = get(&s.env()?, Object::str("ISPaintMenu"))? else {
        return Ok(None);
    };
    let Object::Table(items) = get(&menu, Object::str("PaintMenuItems"))? else {
        return Ok(None);
    };
    // the table is a list: its iterator goes 1, 2, 3...
    for i in 1.. {
        let Object::Table(value) = get(&items, Object::Number(f64::from(i)))? else {
            break;
        };
        let named = matches!(get(&value, Object::str("paint"))?, Object::String(n)
            if java::equals_ignore_case(&rstr(&n), paint));
        let Object::Table(color) = get(&value, Object::str("color"))? else {
            continue;
        };
        let (r, g) = (
            get(&color, Object::Number(1.0))?,
            get(&color, Object::Number(2.0))?,
        );
        if let (true, Object::Number(r), Object::Number(g)) = (named, r, g) {
            return Ok(Some([r as f32, g as f32, g as f32]));
        }
    }
    Ok(None)
}

/// BuildLogic.getAllBuildableRecipes
pub(super) fn all_buildable_recipes(s: &Js) -> Result<Object, Fail> {
    let scripts = scripts(s)?;
    let entity_recipe = |r: &usize| {
        let recipe = scripts.recipe(*r);
        recipe.is_some_and(|r| r.has_tag("EntityRecipe"))
    };
    let all = scripts.entities.iter().filter_map(|e| e.craft_recipe);
    let all = all.filter(entity_recipe);
    Ok(as_list(all.map(|r| recipe_object(s, Some(r))).collect()))
}

pub(super) fn static_method(class: &str, name: &str) -> Option<Imp> {
    if class != MANAGER {
        return None;
    }
    Some(match name {
        "GetObjectInfo" => |s, _, cf, n| {
            want_args(n, false, 1)?;
            let v = match string_arg(cf, 0)? {
                Some(name) => object_info(s, &name)?,
                None => Object::Nil,
            };
            ret(cf, v)
        },
        "getObjectInfoFromSprite" => |s, _, cf, n| {
            want_args(n, false, 1)?;
            let name = string_arg(cf, 0)?.unwrap_or_default();
            let all = object_infos(s)?;
            let found = all.iter().find(|o| o.face_for_sprite(&name).is_some());
            ret(cf, found.map_or(Object::Nil, |o| ud(o.clone())))
        },
        "GetObjectInfoList" => |s, _, cf, n| {
            want_args(n, false, 0)?;
            let all = object_infos(s)?;
            ret(cf, as_list(all.iter().map(|o| ud(o.clone())).collect()))
        },
        "GetFaceIdForString" => |_, _, cf, n| {
            want_args(n, false, 1)?;
            let face = string_arg(cf, 0)?.ok_or_else(npe)?;
            let id = get_face_id_for_string(&face);
            ret_int(cf, id.map_or(-1, |f| f as i32))
        },
        _ => return None,
    })
}

/// A getter of the receiver: `|js, object|`.
macro_rules! getter {
    ($t:ty, $ret:ident, |$s:ident, $o:ident| $body:expr) => {
        |$s, _, cf, n| {
            want_args(n, true, 0)?;
            let $o = own::<$t>(&cf.get(0))?;
            $ret(cf, $body)
        }
    };
}

pub(super) fn method(class: &str, name: &str) -> Option<Imp> {
    match class {
        OBJECT_INFO => object_info_method(name),
        FACE_INFO => face_info_method(name),
        TILE_INFO => tile_info_method(name),
        CONFIG => config_method(name),
        FACE_SCRIPT => face_script_method(name),
        ENTITY => entity_method(name),
        COMPONENT => component_method(name),
        WALL_COVERING if name == "toString" => Some(|_, _, cf, n| {
            want_args(n, true, 0)?;
            ret_str(cf, Some(&cf.get(0).java_to_string()))
        }),
        _ => None,
    }
}

fn object_info_method(name: &str) -> Option<Imp> {
    Some(match name {
        "getScript" => getter!(ObjectInfo, ret, |_s, o| ud(Rc::new(ConfigObject(
            o.entity.clone()
        )))),
        "getRecipe" => getter!(ObjectInfo, ret, |_s, o| match o.entity.get().craft_recipe {
            Some(_) => ud(Rc::new(ComponentObject(o.entity.clone()))),
            None => Object::Nil,
        }),
        "getName" => getter!(ObjectInfo, ret_str, |_s, o| Some(o.name())),
        // getMainSpriteName looks for a tile that is null, and finds none
        "getMainSpriteNameUI" => getter!(ObjectInfo, ret, |_s, _o| Object::Nil),
        "isSingleFace" => {
            getter!(ObjectInfo, ret_bool, |_s, o| o
                .entity
                .config()?
                .is_single_face)
        }
        "canRotate" => getter!(ObjectInfo, ret_bool, |_s, o| o.can_rotate()?),
        // (String) and (int)
        "getFace" => |_, _, cf, n| {
            want_args(n, true, 1)?;
            let o = own::<ObjectInfo>(&cf.get(0))?;
            let id = match cf.get(1) {
                Object::String(v) => get_face_id_for_string(&rstr(&v)),
                _ => usize::try_from(int_arg(cf, 1)?).ok(),
            };
            let face = match id {
                // getFace lets 6 through: ArrayIndexOutOfBoundsException
                Some(6) => return Err(npe()),
                Some(f) => o.faces.get(f).cloned().flatten(),
                None => None,
            };
            ret(cf, face.map_or(Object::Nil, ud))
        },
        "getFaceForSprite" => |_, _, cf, n| {
            want_args(n, true, 1)?;
            let name = string_arg(cf, 1)?.unwrap_or_default();
            let o = own::<ObjectInfo>(&cf.get(0))?;
            let face = o.face_for_sprite(&name).cloned();
            ret(cf, face.map_or(Object::Nil, ud))
        },
        "isProp" | "needToBeLearn" => getter!(ObjectInfo, ret_bool, |_s, _o| false),
        "getTime" | "getRequiredSkillCount" => getter!(ObjectInfo, ret_int, |_s, _o| 0),
        "getTags" => getter!(ObjectInfo, ret, |_s, _o| as_list(Vec::new())),
        "getIconTexture" => getter!(ObjectInfo, ret, |s, o| {
            let icon = match o.entity.config()?.all_tile_names.first() {
                Some(name) => try_get_texture(s, name)?,
                None => None,
            };
            texture_value(s, icon.as_ref())
        }),
        _ => return None,
    })
}

fn face_info_method(name: &str) -> Option<Imp> {
    macro_rules! get {
        ($ret:ident, |$o:ident| $body:expr) => {
            getter!(FaceInfo, $ret, |_s, $o| $body)
        };
    }
    Some(match name {
        "getFaceName" => get!(ret_str, |o| Some(&o.name)),
        "getWidth" => get!(ret_int, |o| o.size[0]),
        "getHeight" => get!(ret_int, |o| o.size[1]),
        "getzLayers" => get!(ret_int, |o| o.size[2]),
        "getMasterX" => get!(ret_int, |o| o.master[0]),
        "getMasterY" => get!(ret_int, |o| o.master[1]),
        "getMasterZ" => get!(ret_int, |o| o.master[2]),
        "isMasterSet" => get!(ret_bool, |o| o.master_set),
        "isMultiSquare" => get!(ret_bool, |o| o.is_multi_square()),
        "getMasterTileInfo" => get!(ret, |o| ud(o.tile(o.master)?.clone())),
        "getTileInfo" => |_, _, cf, n| {
            want_args(n, true, 3)?;
            let o = own::<FaceInfo>(&cf.get(0))?;
            let t = o.tile([int_arg(cf, 1)?, int_arg(cf, 2)?, int_arg(cf, 3)?])?;
            ret(cf, ud(t.clone()))
        },
        "getTileInfoForSprite" => |_, _, cf, n| {
            want_args(n, true, 1)?;
            let name = string_arg(cf, 1)?.unwrap_or_default();
            let o = own::<FaceInfo>(&cf.get(0))?;
            let t = o.of_sprite(&name).cloned();
            ret(cf, t.map_or(Object::Nil, ud))
        },
        _ => return None,
    })
}

fn tile_info_method(name: &str) -> Option<Imp> {
    macro_rules! get {
        ($ret:ident, |$o:ident| $body:expr) => {
            getter!(TileInfo, $ret, |_s, $o| $body)
        };
    }
    Some(match name {
        "getSpriteName" => get!(ret_str, |o| o.sprite.as_deref()),
        "getX" => get!(ret_int, |o| o.at[0]),
        "getY" => get!(ret_int, |o| o.at[1]),
        "getZ" => get!(ret_int, |o| o.at[2]),
        "isMaster" => get!(ret_bool, |o| o.master),
        "isEmpty" => get!(ret_bool, |o| o.empty),
        "isBlocking" => get!(ret_bool, |o| o.blocking),
        "getMasterOffsetX" => get!(ret_int, |o| o.master_offset[0]),
        "getMasterOffsetY" => get!(ret_int, |o| o.master_offset[1]),
        "getMasterOffsetZ" => get!(ret_int, |o| o.master_offset[2]),
        _ => return None,
    })
}

fn strings(v: &[String]) -> Object {
    as_list(v.iter().map(|t| Object::str(t)).collect())
}

fn config_method(name: &str) -> Option<Imp> {
    macro_rules! get {
        ($ret:ident, |$c:ident| $body:expr) => {
            getter!(ConfigObject, $ret, |_s, o| {
                let $c = o.0.config()?;
                $body
            })
        };
    }
    Some(match name {
        "getName" => getter!(ConfigObject, ret_str, |_s, o| Some(&o.0.get().name)),
        "getParent" => getter!(ConfigObject, ret, |_s, o| {
            ud(Rc::new(EntityObject(o.0.clone())))
        }),
        "getFace" => |_, _, cf, n| {
            want_args(n, true, 1)?;
            let o = own::<ConfigObject>(&cf.get(0))?;
            let id = int_arg(cf, 1)? as usize;
            let there = o.0.config()?.faces.get(id).ok_or_else(npe)?.is_some();
            let face = there.then(|| ud(Rc::new(FaceScriptObject(o.0.clone(), id))));
            ret(cf, face.unwrap_or(Object::Nil))
        },
        "getCornerSprite" => get!(ret_str, |c| c.corner_sprite.as_deref()),
        "getAllTileNames" => get!(ret, |c| strings(&c.all_tile_names)),
        "isSingleFace" => get!(ret_bool, |c| c.is_single_face),
        "isMultiTile" => get!(ret_bool, |c| c.is_multi_tile),
        "isValid" => get!(ret_bool, |c| c.is_valid),
        "isProp" => get!(ret_bool, |c| c.is_prop),
        "getHealth" => get!(ret_int, |c| c.health),
        "getSkillBaseHealth" => get!(ret_int, |c| c.skill_base_health),
        "getIsThumpable" => get!(ret_bool, |c| c.is_thumpable),
        "getCanBePadlocked" => get!(ret_bool, |c| c.can_be_padlocked),
        "getBreakSound" => get!(ret_str, |c| Some(&c.break_sound)),
        "getDontNeedFrame" => get!(ret_bool, |c| c.dont_need_frame),
        "getNeedWindowFrame" => get!(ret_bool, |c| c.need_window_frame),
        "getNeedToBeAgainstWall" => get!(ret_bool, |c| c.need_to_be_against_wall),
        "isPole" => get!(ret_bool, |c| c.is_pole),
        "getLightRadius" => get!(ret_int, |c| c.light_radius),
        "getLightsourceItem" => get!(ret_str, |c| c.lightsource_item.as_deref()),
        "getLightsourceFuel" => get!(ret_str, |c| c.lightsource_fuel.as_deref()),
        "getLightsourceTagItem" => get!(ret, |c| {
            let tags = c.lightsource_tag_item.as_deref();
            tags.map_or(Object::Nil, strings)
        }),
        "getDebugItem" => get!(ret_str, |c| c.debug_item.as_deref()),
        "getPreviousStages" => get!(ret, |c| strings(&c.previous_stage)),
        "getBonusHealth" => get!(ret_int, |c| c.bonus_health),
        "getOnCreate" => get!(ret_str, |c| c.on_create.as_deref()),
        "getOnIsValid" => get!(ret_str, |c| c.on_is_valid.as_deref()),
        "getTimedActionOnIsValid" => get!(ret_str, |c| c.timed_action_on_is_valid.as_deref()),
        _ => return None,
    })
}

fn face_script_method(name: &str) -> Option<Imp> {
    macro_rules! get {
        ($ret:ident, |$f:ident| $body:expr) => {
            getter!(FaceScriptObject, $ret, |_s, o| {
                let $f = o.get()?;
                $body
            })
        };
    }
    Some(match name {
        "getFaceName" => get!(ret_str, |f| Some(&f.face_name)),
        "getTotalWidth" => get!(ret_int, |f| f.total_width as i32),
        "getTotalHeight" => get!(ret_int, |f| f.total_height as i32),
        "getZLayers" => get!(ret_int, |f| f.layers.len() as i32),
        "getLightsourceOffsetX" => get!(ret_int, |f| f.lightsource_offset[0]),
        "getLightsourceOffsetY" => get!(ret_int, |f| f.lightsource_offset[1]),
        "getLightsourceOffsetZ" => get!(ret_int, |f| f.lightsource_offset[2]),
        _ => return None,
    })
}

fn entity_method(name: &str) -> Option<Imp> {
    macro_rules! get {
        ($ret:ident, |$e:ident| $body:expr) => {
            getter!(EntityObject, $ret, |_s, o| {
                let $e = o.0.get();
                $body
            })
        };
    }
    Some(match name {
        "getName" => get!(ret_str, |e| Some(&e.name)),
        "getModuleName" => get!(ret_str, |e| Some(&e.module)),
        "getFullName" => get!(ret_str, |e| Some(&format!("{}.{}", e.module, e.name))),
        _ => return None,
    })
}

fn component_method(name: &str) -> Option<Imp> {
    Some(match name {
        "getCraftRecipe" => getter!(ComponentObject, ret, |s, o| {
            recipe_object(s, o.0.get().craft_recipe)
        }),
        "getIconTexture" => getter!(ComponentObject, ret, |s, o| {
            recipe_icon(s, o.0.get().craft_recipe.ok_or_else(npe)?)?
        }),
        // the first tag, whatever it is
        "getBuildCategory" => getter!(ComponentObject, ret_str, |_s, o| {
            let scripts = &o.0 .0;
            let r = o.0.get().craft_recipe.and_then(|r| scripts.recipe(r));
            r.and_then(|r| r.category_tags.first()).map(String::as_str)
        }),
        _ => return None,
    })
}
