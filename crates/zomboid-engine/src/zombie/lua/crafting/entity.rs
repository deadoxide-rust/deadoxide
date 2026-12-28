//! The components of a map object as Lua values: zombie.entity.components.ui.UiConfig, crafting.CraftBench,
//! spriteconfig.SpriteConfig, sounds.CraftBenchSounds and script.EntityScriptInfo, read from the bytes the object is
//! saved with, and what zombie.entity.GameEntity tells about them.
//!
//! The Resources and the DryingCraftLogic of a drying rack have a state of their own (`drying`).
//!
//! NOT PORTED: the other CraftLogics (the furnace, the masher) and Durability, whose getters fail; CraftBench.setRecipeTagQuery; the fluid and energy channels of a CraftBench (no
//! script of the game names any).
use std::rc::Rc;

use crate::java;
use crate::java_nio::{read_string, ByteBuffer};
use crate::se::krka::kahlua::vm::coroutine::FrameRef;
use crate::se::krka::kahlua::vm::object::{Object, Userdata};
use crate::zombie::core::properties::iso_property_type::ENTITY_SCRIPT_NAME;
use crate::zombie::entity::component_type::ComponentType;
use crate::zombie::entity::components::component_save::{
    DRYING_ID, RESOURCES_ID, SPRITE_OVERLAY_ID,
};
use crate::zombie::entity::game_entity_factory::create_entity;
use crate::zombie::inventory::inventory_item::ItemKind;
use crate::zombie::iso::iso_grid_square::GetSquare;
use crate::zombie::lua::building::{change, save};
use crate::zombie::lua::exposed_doors::{map_object, object_at, on, player_arg, receiver};
use crate::zombie::lua::exposed_methods::{
    int_arg, npe, ret, ret_bool, ret_int, ret_str, string_arg, type_error, ud, want_args,
};
use crate::zombie::lua::exposed_player::{with_tables, MapObjectObject};
use crate::zombie::lua::exposed_sprites::with_sprites;
use crate::zombie::lua::exposer::{Fail, Imp};
use crate::zombie::lua::fluid_container::component_id;
use crate::zombie::lua::item_place::{not_ported, read_item};

use super::build::{game_entity_script, object_infos, FaceInfo, ObjectInfo, TileInfo};
use super::item_ops::write;
use super::{
    as_list, drying, enum_field, list_arg, manager, own, scripts, skin, sprite_overlay, Js,
};

const COMPONENT: &str = "zombie.entity.Component";
const UI_CONFIG: &str = "zombie.entity.components.ui.UiConfig";
const CRAFT_BENCH: &str = "zombie.entity.components.crafting.CraftBench";
const CRAFT_RECIPE: &str = "zombie.entity.components.crafting.CraftRecipeComponent";
const SPRITE_CONFIG: &str = "zombie.entity.components.spriteconfig.SpriteConfig";
const SOUNDS: &str = "zombie.entity.components.sounds.CraftBenchSounds";
const CONTEXT_MENU: &str = "zombie.entity.components.contextmenuconfig.ContextMenuConfig";
const RESOURCES: &str = "zombie.entity.components.resources.Resources";
pub(super) const DRYING: &str = "zombie.entity.components.crafting.DryingCraftLogic";
const CRAFT_LOGIC: &str = "zombie.entity.components.crafting.CraftLogic";
const SPRITE_OVERLAY: &str = "zombie.entity.components.spriteconfig.SpriteOverlayConfig";
const SCRIPT_INFO: &str = "zombie.entity.components.script.EntityScriptInfo";
const TYPE: &str = "zombie.entity.ComponentType";
/// GameEntity.DEFAULT_ENTITY_DISPLAY_NAME
const DEFAULT_NAME: &str = "EC_Entity_DisplayName_Default";

const SPRITE_CONFIG_ID: i16 = 3;
const SCRIPT_ID: i16 = 9;
const UI_CONFIG_ID: i16 = 11;
const CRAFT_BENCH_ID: i16 = 19;

type Owner = Rc<dyn Userdata>;

fn type_of(id: i16) -> Option<ComponentType> {
    ComponentType::all().find(|t| t.get_id() == id)
}

fn class_of(id: i16) -> &'static str {
    match id {
        SPRITE_CONFIG_ID => SPRITE_CONFIG,
        SCRIPT_ID => SCRIPT_INFO,
        UI_CONFIG_ID => UI_CONFIG,
        CRAFT_BENCH_ID => CRAFT_BENCH,
        20 => CRAFT_RECIPE,
        23 => CONTEXT_MENU,
        25 => SOUNDS,
        RESOURCES_ID => RESOURCES,
        DRYING_ID => DRYING,
        SPRITE_OVERLAY_ID => SPRITE_OVERLAY,
        _ => COMPONENT,
    }
}

/// A component of a map object: the object and the component's id
pub struct EntityComponent {
    pub(super) owner: Owner,
    pub(super) id: i16,
}

impl Userdata for EntityComponent {
    fn class(&self) -> &'static crate::se::krka::kahlua::vm::object::JavaClass {
        crate::zombie::lua::exposer::class_named(class_of(self.id))
    }
    fn java_to_string(&self) -> String {
        let name = type_of(self.id).map_or("null", ComponentType::name);
        format!("[component: {name}]")
    }
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
    fn as_any_rc(self: Rc<Self>) -> Option<Rc<dyn std::any::Any>> {
        Some(self)
    }
}

/// The component as a Lua value, the same one while Lua holds it
fn component(owner: &Owner, id: i16) -> Result<Object, Fail> {
    let mut all = map_object(owner)?.components.borrow_mut();
    all.retain(|c| c.strong_count() > 0);
    let known = all.iter().filter_map(std::rc::Weak::upgrade);
    if let Some(c) = known.into_iter().find(|c| c.id == id) {
        return Ok(ud(c));
    }
    let owner = owner.clone();
    let c = Rc::new(EntityComponent { owner, id });
    all.push(Rc::downgrade(&c));
    Ok(ud(c))
}

/// The ids of the object's components, in their container's order
pub(super) fn ids(s: &Js, o: &MapObjectObject) -> Result<Vec<i16>, Fail> {
    on(s, o, |_, o, _, _| {
        let all = o.save.as_ref().map_or(&[][..], |v| &v.components);
        Ok(all.iter().map(|(id, _)| *id).collect())
    })
}

/// What `Component.save` wrote for the object's component; None without it
pub(super) fn saved(s: &Js, o: &MapObjectObject, id: i16) -> Result<Option<Vec<u8>>, Fail> {
    on(s, o, |_, o, _, _| {
        let all = o.save.as_ref().map_or(&[][..], |v| &v.components);
        Ok(all.iter().find(|(i, _)| *i == id).map(|(_, b)| b.clone()))
    })
}

pub(super) fn bad(e: String) -> Fail {
    not_ported(&format!("a component's saved bytes: {e}"))
}

/// UiConfig.load: xuiSkinName, entityStyleName, uiEnabled
fn ui_config(b: &mut ByteBuffer) -> Result<(Option<String>, Option<String>, bool), String> {
    let skin = if b.get()? != 0 {
        Some(read_string(b)?)
    } else {
        None
    };
    let style = if b.get()? != 0 {
        Some(read_string(b)?)
    } else {
        None
    };
    Ok((skin, style, b.get()? != 0))
}

/// EntityScriptInfo.load: originalScript, originalIsItem
fn script_info(s: &Js, o: &MapObjectObject) -> Result<Option<(Option<String>, bool)>, Fail> {
    let Some(bytes) = saved(s, o, SCRIPT_ID)? else {
        return Ok(None);
    };
    let mut b = ByteBuffer::wrap(&bytes);
    let mut read = || -> Result<_, String> {
        let is_item = b.get()? != 0;
        let name = if b.get()? != 0 {
            Some(read_string(&mut b)?)
        } else {
            None
        };
        Ok((name, is_item))
    };
    read().map(Some).map_err(bad)
}

/// GameEntity.getEntityScript of a map object. NOT PORTED: an item's script (an entity of a `CustomItem`)
fn entity_script(s: &Js, o: &MapObjectObject) -> Result<Object, Fail> {
    match script_info(s, o)? {
        Some((Some(name), false)) => game_entity_script(s, &name),
        Some((Some(_), true)) => Err(not_ported("GameEntity.getEntityScript of an item's entity")),
        _ => Ok(Object::Nil),
    }
}

/// GameEntity.getEntityFullTypeDebug of a map object
pub(super) fn full_type_debug(s: &Js, owner: &Owner) -> Result<String, Fail> {
    let v = script_info(s, map_object(owner)?)?;
    let name = v.and_then(|(name, _)| name);
    Ok(name.unwrap_or_else(|| "<anonymous>".into()))
}

/// The index of the object's entity script in `ScriptManager::entities`
pub(super) fn script_index(s: &Js, o: &MapObjectObject) -> Result<Option<usize>, Fail> {
    let Some((Some(name), false)) = script_info(s, o)? else {
        return Ok(None);
    };
    let all = scripts(s)?;
    let of = |e: &crate::zombie::scripting::script_manager::GameEntityScript| {
        format!("{}.{}", e.module, e.name) == name
    };
    Ok(all.entities.iter().position(of))
}

/// `isoObject.getEntityScript().getComponentScriptFor(ComponentType.CraftBench)`'s recipe query
pub(super) fn script_recipe_query(s: &Js, iso_object: &Object) -> Result<Option<String>, Fail> {
    let Object::Userdata(u) = iso_object else {
        return Ok(None);
    };
    let Some(i) = script_index(s, map_object(u)?)? else {
        return Ok(None);
    };
    let bench = scripts(s)?.entities[i].craft_bench.clone();
    Ok(bench.map(|b| b.recipe_tag_query))
}

/// The CraftBench argument of the crafting logics; nil for null
pub(super) fn craft_bench_arg(cf: &FrameRef, i: i32) -> Result<Object, Fail> {
    let o = cf.get(i);
    if !matches!(o, Object::Nil) && own::<EntityComponent>(&o)?.id != CRAFT_BENCH_ID {
        return Err(type_error("CraftBench", &o));
    }
    Ok(o)
}

/// SpriteConfig's objectInfo, faceInfo and tileInfo, as initObjectInfo finds them. None: the config is not valid
/// (resetObjectInfo).
pub(super) struct SpriteInfo {
    object: Rc<ObjectInfo>,
    pub(super) face: Rc<FaceInfo>,
    pub(super) tile: Rc<TileInfo>,
}

pub(super) fn sprite_info(s: &Js, o: &MapObjectObject) -> Result<Option<SpriteInfo>, Fail> {
    let Some(bytes) = saved(s, o, SPRITE_CONFIG_ID)? else {
        return Ok(None);
    };
    let mut b = ByteBuffer::wrap(&bytes);
    if b.get().map_err(bad)? == 0 {
        return Ok(None);
    }
    // ScriptsDictionary.spriteConfigs.loadScript has a byte of its own first
    if b.get().map_err(bad)? == 0 {
        return Ok(None);
    }
    let id = b.get_short().map_err(bad)?;
    let (name, candidates) = on(s, o, |_, object, _, t| {
        // ScriptsDictionary.spriteConfigs.loadScript
        let registers = &t.dictionary.script_registers;
        let all = registers.iter().find(|r| r.name == "SpriteConfigs");
        let name = all.and_then(|r| r.by_id.get(&id)).map(|i| i.name.clone());
        // getFaceInfoSprite: the sprite, else the closed or whole one of a window's sprite
        let mut sprites = Vec::new();
        if let Some(r) = object.sprite {
            let d = &t.tile_definitions;
            sprites.push(r);
            let first = d.glass_removed_window_sprite_map.get(&r);
            let first = first.or_else(|| d.open_window_sprite_map.get(&r));
            sprites.extend(first.or_else(|| d.smashed_window_sprite_map.get(&r)));
        }
        let names = sprites.into_iter();
        let names = names.filter_map(|r| t.sprites.sprite(r).name.clone());
        Ok((name, names.collect::<Vec<String>>()))
    })?;
    // SpriteConfigManager.GetObjectInfo(configScript.getName()): the name without its module
    let Some(name) = name else {
        return Ok(None);
    };
    let name = name.split_once('.').map_or(&*name, |(_, n)| n);
    let all = object_infos(s)?;
    let Some(object) = all.iter().find(|i| i.name() == name) else {
        return Ok(None);
    };
    for sprite in &candidates {
        if let Some(face) = object.face_for_sprite(sprite) {
            return Ok(face.of_sprite(sprite).map(|tile| SpriteInfo {
                object: object.clone(),
                face: face.clone(),
                tile: tile.clone(),
            }));
        }
    }
    Ok(None)
}

/// TileInfo.verifyObject
fn verify(tile: &TileInfo, sprite: Option<&str>) -> bool {
    !tile.empty
        && sprite.is_some_and(|n| {
            let of = tile.sprite.as_deref();
            of.is_some_and(|t| java::equals_ignore_case(n, t))
        })
}

/// The objects of a square and whether each has a SpriteConfig, with their sprites' names; None: it is not loaded
#[allow(clippy::type_complexity)]
fn on_square(s: &Js, at: [i32; 3]) -> Result<Option<Vec<(bool, Option<String>)>>, Fail> {
    with_tables(s, |g, t| {
        let q = g.get_grid_square(at[0], at[1], at[2]);
        Ok(q.map(|q| {
            let of = |o: &crate::zombie::iso::iso_object::IsoObject| {
                let all = o.save.as_ref().map_or(&[][..], |v| &v.components);
                let config = all.iter().any(|(id, _)| *id == SPRITE_CONFIG_ID);
                let name = o.sprite.and_then(|r| t.sprites.sprite(r).name.clone());
                (config, name)
            };
            q.objects.iter().map(of).collect()
        }))
    })
}

/// SpriteConfig.getMultiSquareMaster
fn multi_square_master(s: &Js, me: &Owner) -> Result<Object, Fail> {
    let o = map_object(me)?;
    let Some(info) = sprite_info(s, o)? else {
        return Ok(Object::Nil);
    };
    let master = info.face.tile(info.face.master)?;
    if !info.face.is_multi_square() || info.tile.master {
        let name = o.sprite_name(s)?;
        let there = verify(master, name.as_deref());
        return Ok(if there {
            Object::Userdata(me.clone())
        } else {
            Object::Nil
        });
    }
    let off = info.tile.master_offset;
    let at = [o.at.0 + off[0], o.at.1 + off[1], o.at.2 + off[2]];
    for (i, (config, sprite)) in on_square(s, at)?
        .unwrap_or_default()
        .into_iter()
        .enumerate()
    {
        if !config || !verify(master, sprite.as_deref()) {
            continue;
        }
        let v = object_at(s, (at[0], at[1], at[2]), Some(i))?;
        if let Object::Userdata(u) = &v {
            if sprite_info(s, map_object(u)?)?.is_some_and(|i| i.tile.master) {
                return Ok(v);
            }
        }
    }
    Ok(Object::Nil)
}

/// SpriteConfig.findAllMultiSquareObjects: false, with what was found so far, when a part is missing
pub(super) fn all_multi_square(s: &Js, me: &Owner) -> Result<(bool, Vec<Object>), Fail> {
    let o = map_object(me)?;
    let mut out = Vec::new();
    let Some(info) = sprite_info(s, o)? else {
        return Ok((false, out));
    };
    if !info.face.is_multi_square() {
        out.push(Object::Userdata(me.clone()));
        return Ok((true, out));
    }
    let [w, h, layers] = info.face.size;
    let [tx, ty, tz] = info.tile.at;
    for z in 0..layers {
        for x in 0..w {
            for y in 0..h {
                let tile = info.face.tile([x, y, z])?;
                if tile.empty {
                    continue;
                }
                let at = [o.at.0 - tx + x, o.at.1 - ty + y, o.at.2 - tz + z];
                let Some(objects) = on_square(s, at)? else {
                    return Ok((false, out));
                };
                let mut found = false;
                for (i, (config, sprite)) in objects.into_iter().enumerate() {
                    if verify(tile, sprite.as_deref()) && config {
                        out.push(object_at(s, (at[0], at[1], at[2]), Some(i))?);
                        found = true;
                    }
                }
                if !found {
                    return Ok((false, out));
                }
            }
        }
    }
    Ok((true, out))
}

/// UiConfig.getSkin: the named skin, else the default one
fn config_skin(s: &Js, name: Option<&str>) -> Result<Object, Fail> {
    skin::skin_or_default(s, name)
}

/// UiConfig.getEntityDisplayName
fn ui_display_name(s: &Js, o: &MapObjectObject) -> Result<Option<String>, Fail> {
    let Some(b) = saved(s, o, UI_CONFIG_ID)? else {
        return Ok(None);
    };
    let (name, style, _) = ui_config(&mut ByteBuffer::wrap(&b)).map_err(bad)?;
    let v = config_skin(s, name.as_deref())?;
    if matches!(v, Object::Nil) {
        return Ok(Some(DEFAULT_NAME.into()));
    }
    skin::entity_display_name(s, &v, style.as_deref())
}

/// zombie.entity.GameEntityFactory.CreateIsoEntityFromCellLoading: the entity of the object's sprite. NOT PORTED: that
/// of a `CustomItem` sprite, and one with a component `create_entity` does not know, which get no components.
pub(in crate::zombie::lua) fn create_iso_entity_from_cell_loading(
    s: &Js,
    o: &MapObjectObject,
) -> Result<(), Fail> {
    let Some(name) = o.property(s, ENTITY_SCRIPT_NAME)? else {
        return Ok(());
    };
    // GameEntityException: an entity that already has components keeps them
    if !ids(s, o)?.is_empty() {
        return Ok(());
    }
    let sprite = o.sprite_name(s)?;
    let scripts = scripts(s)?;
    let Some(e) = scripts.entities.iter().find(|e| e.name == name) else {
        return Ok(());
    };
    let client = crate::zombie::lua::new_game_player::client(s)?;
    let made = with_sprites(s, |t| {
        let rand = &mut client.rand_standard.borrow_mut();
        Ok(create_entity(e, &t.dictionary, sprite.as_deref(), rand))
    })?;
    if let Ok(components) = made {
        change(s, o, |obj| {
            save(obj).components = components;
            Ok(())
        })?;
    }
    Ok(())
}

/// GameEntityFactory.TransferComponents between a map object and an item, either way
pub(in crate::zombie::lua) fn transfer_components(
    s: &Js,
    source: &Object,
    target: &Object,
) -> Result<(), Fail> {
    /// The components of an item or a map object; None for another value (null)
    #[allow(clippy::type_complexity)]
    fn of(s: &Js, o: &Object) -> Result<Option<Vec<(i16, Vec<u8>)>>, Fail> {
        let Object::Userdata(u) = o else {
            return Ok(None);
        };
        if let Some(o) = u.as_any().downcast_ref::<MapObjectObject>() {
            return on(s, o, |_, o, _, _| {
                Ok(Some(
                    o.save.as_ref().map_or(Vec::new(), |v| v.components.clone()),
                ))
            });
        }
        read_item(u, |i| Ok(Some(i.components.clone().unwrap_or_default())))
    }
    fn set(s: &Js, o: &Object, v: Vec<(i16, Vec<u8>)>) -> Result<(), Fail> {
        let Object::Userdata(u) = o else {
            return Ok(());
        };
        if let Some(o) = u.as_any().downcast_ref::<MapObjectObject>() {
            return change(s, o, |obj| {
                save(obj).components = v;
                Ok(())
            });
        }
        write(u, |i| i.components = Some(v).filter(|v| !v.is_empty()))
    }
    // `source != null && target != null && source.hasComponents()`
    let (Some(mut from), Some(mut to)) = (of(s, source)?, of(s, target)?) else {
        return Ok(());
    };
    let Object::Userdata(u) = source else {
        return Ok(());
    };
    if from.is_empty() {
        return Ok(());
    }
    if let Some(o) = u.as_any().downcast_ref::<MapObjectObject>() {
        // "Cannot transfer components for multi-square objects."
        if sprite_info(s, o)?.is_some_and(|i| i.face.is_multi_square()) {
            return Ok(());
        }
        drying::leave(s, u)?;
        from = of(s, source)?.unwrap_or_default();
    } else {
        let sprite = read_item(u, |i| {
            Ok(match &i.kind {
                ItemKind::Moveable(m) | ItemKind::Radio(m, _) => Some(m.world_sprite.clone()),
                _ => None,
            })
        })?;
        let wide = with_sprites(s, |t| {
            let r = sprite.and_then(|n| t.sprites.named_map.get(&n).copied());
            let grid = r.and_then(|r| t.sprites.sprite(r).sprite_grid);
            let grid = grid.map(|g| t.sprites.grid(g));
            Ok(grid.is_some_and(|g| g.get_width() > 1 || g.get_height() > 1))
        })?;
        if wide {
            return Ok(());
        }
    }
    if from.iter().any(|(id, _)| *id == 2) {
        return Err(not_ported(
            "GameEntityFactory.TransferComponents of a fluid container",
        ));
    }
    for c in from {
        to.retain(|(id, _)| *id != c.0);
        to.push(c);
    }
    set(s, target, to)?;
    set(s, source, Vec::new())
}

pub(super) fn static_method(class: &str, name: &str) -> Option<Imp> {
    match (class, name) {
        ("zombie.entity.GameEntity", "getDefaultEntityDisplayName") => Some(|_, _, cf, n| {
            want_args(n, false, 0)?;
            ret_str(cf, Some(DEFAULT_NAME))
        }),
        _ => None,
    }
}

/// What zombie.entity.GameEntity and IsoObject say of a map object's components
pub(in crate::zombie::lua) fn map_object_method(name: &str) -> Option<Imp> {
    Some(match name {
        "getComponent" => |s, t, cf, n| {
            want_args(n, true, 1)?;
            let u = receiver(cf)?;
            let v = match component_id(cf, 1)? {
                Some(2) => crate::zombie::lua::world_object::fluid_container_of(s, t, &u)?,
                Some(id) if ids(s, map_object(&u)?)?.contains(&id) => component(&u, id)?,
                _ => Object::Nil,
            };
            ret(cf, v)
        },
        "getComponentForIndex" => |s, t, cf, n| {
            want_args(n, true, 1)?;
            let u = receiver(cf)?;
            let i = usize::try_from(int_arg(cf, 1)?).ok();
            let all = ids(s, map_object(&u)?)?;
            let v = match i.and_then(|i| all.get(i)) {
                Some(2) => crate::zombie::lua::world_object::fluid_container_of(s, t, &u)?,
                Some(id) => component(&u, *id)?,
                None => Object::Nil,
            };
            ret(cf, v)
        },
        "componentSize" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            ret_int(cf, ids(s, map_object(&receiver(cf)?)?)?.len() as i32)
        },
        "hasComponents" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            ret_bool(cf, !ids(s, map_object(&receiver(cf)?)?)?.is_empty())
        },
        "getSpriteConfig" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let u = receiver(cf)?;
            let there = ids(s, map_object(&u)?)?.contains(&SPRITE_CONFIG_ID);
            let v = if there {
                component(&u, SPRITE_CONFIG_ID)?
            } else {
                Object::Nil
            };
            ret(cf, v)
        },
        "getEntityScript" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let v = entity_script(s, map_object(&receiver(cf)?)?)?;
            ret(cf, v)
        },
        "getEntityFullTypeDebug" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let v = full_type_debug(s, &receiver(cf)?)?;
            ret_str(cf, Some(&v))
        },
        "getEntityDisplayName" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let v = match ui_display_name(s, map_object(&receiver(cf)?)?)? {
                Some(v) => v,
                // Translator.getEntityText
                None => {
                    let client = s.state.client.borrow().clone().ok_or_else(npe)?;
                    let v = client.translator.borrow().get_entity_text(DEFAULT_NAME);
                    v
                }
            };
            ret_str(cf, Some(&v))
        },
        "getGameEntityType" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            receiver(cf)?;
            let v = enum_field(s, "zombie.entity.GameEntityType", "IsoObject");
            ret(cf, v)
        },
        "isEntityValid" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            receiver(cf)?;
            ret_bool(cf, true)
        },
        // IsoObject.getMasterObject
        "getMasterObject" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let u = receiver(cf)?;
            let v = if ids(s, map_object(&u)?)?.contains(&SPRITE_CONFIG_ID) {
                multi_square_master(s, &u)?
            } else {
                Object::Userdata(u)
            };
            ret(cf, v)
        },
        "getUsingPlayer" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let used = map_object(&receiver(cf)?)?.used.get();
            ret(cf, using_player(s, used))
        },
        "setUsingPlayer" => |_, _, cf, n| {
            want_args(n, true, 1)?;
            let used = player_arg(cf, 1)?.is_some();
            map_object(&receiver(cf)?)?.used.set(used);
            Ok(0)
        },
        "isUsingPlayer" => |_, _, cf, n| {
            want_args(n, true, 1)?;
            let target = player_arg(cf, 1)?.is_some();
            ret_bool(cf, target && map_object(&receiver(cf)?)?.used.get())
        },
        _ => return None,
    })
}

/// GameEntity.usingPlayer: the one player
fn using_player(s: &Js, used: bool) -> Object {
    use crate::zombie::lua::animals::animal::{player_object, PLAYER};
    player_object(s, used.then_some(PLAYER))
}

pub(super) fn me(cf: &FrameRef) -> Result<Rc<EntityComponent>, Fail> {
    own::<EntityComponent>(&cf.get(0))
}

/// zombie.entity.Component
fn component_method(name: &str) -> Option<Imp> {
    Some(match name {
        "getComponentType" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let t = type_of(me(cf)?.id).ok_or_else(npe)?;
            ret(cf, enum_field(s, TYPE, t.name()))
        },
        "getOwner" | "getGameEntity" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            ret(cf, Object::Userdata(me(cf)?.owner.clone()))
        },
        // every component of the map's entities is valid on an IsoObject; SpriteConfig has its own test
        "isValid" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let c = me(cf)?;
            let v = c.id != SPRITE_CONFIG_ID || sprite_info(s, map_object(&c.owner)?)?.is_some();
            ret_bool(cf, v)
        },
        "getComponent" => |s, t, cf, n| {
            want_args(n, true, 1)?;
            let u = me(cf)?.owner.clone();
            let v = match component_id(cf, 1)? {
                Some(2) => crate::zombie::lua::world_object::fluid_container_of(s, t, &u)?,
                Some(id) if ids(s, map_object(&u)?)?.contains(&id) => component(&u, id)?,
                _ => Object::Nil,
            };
            ret(cf, v)
        },
        "getUsingPlayer" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let used = map_object(&me(cf)?.owner)?.used.get();
            ret(cf, using_player(s, used))
        },
        "isUsingPlayer" => |_, _, cf, n| {
            want_args(n, true, 1)?;
            let target = player_arg(cf, 1)?.is_some();
            ret_bool(cf, target && map_object(&me(cf)?.owner)?.used.get())
        },
        "isNoContainerOrEmpty" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let c = me(cf)?;
            if matches!(c.id, RESOURCES_ID | DRYING_ID) {
                let v = drying::rack(s, cf, 0)?.is_empty(c.id);
                return ret_bool(cf, v);
            }
            if matches!(c.id, 12 | 13 | 15 | 16) {
                return Err(not_ported("Component.isNoContainerOrEmpty of a CraftLogic"));
            }
            ret_bool(cf, true)
        },
        "dumpContentsInSquare" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            if matches!(me(cf)?.id, RESOURCES_ID | DRYING_ID) {
                drying::dump(s, cf)?;
            }
            Ok(0)
        },
        "toString" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            ret_str(cf, Some(&me(cf)?.java_to_string()))
        },
        _ => return None,
    })
}

fn ui_method(name: &str) -> Option<Imp> {
    /// The receiver's xuiSkinName, entityStyleName and uiEnabled
    fn read(s: &Js, cf: &FrameRef) -> Result<(Option<String>, Option<String>, bool), Fail> {
        let c = me(cf)?;
        let b = saved(s, map_object(&c.owner)?, UI_CONFIG_ID)?;
        ui_config(&mut ByteBuffer::wrap(&b.ok_or_else(npe)?)).map_err(bad)
    }
    Some(match name {
        // getSkin() and getSkin(boolean) are the same: the default skin stands for one that is missing
        "getSkin" | "getSkinOrDefault" => |s, _, cf, _| {
            let v = config_skin(s, read(s, cf)?.0.as_deref())?;
            ret(cf, v)
        },
        "getEntityUiStyle" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let (name, style, _) = read(s, cf)?;
            let v = config_skin(s, name.as_deref())?;
            ret(cf, skin::entity_ui_style(&v, style)?)
        },
        "getEntityStyleName" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            ret_str(cf, read(s, cf)?.1.as_deref())
        },
        "isUiEnabled" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            ret_bool(cf, read(s, cf)?.2)
        },
        "getEntityDisplayName" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let v = ui_display_name(s, map_object(&me(cf)?.owner)?)?;
            ret_str(cf, v.as_deref())
        },
        _ => return None,
    })
}

fn bench_method(name: &str) -> Option<Imp> {
    fn query(s: &Js, cf: &FrameRef) -> Result<String, Fail> {
        let c = me(cf)?;
        let b = saved(s, map_object(&c.owner)?, CRAFT_BENCH_ID)?;
        read_string(&mut ByteBuffer::wrap(&b.ok_or_else(npe)?)).map_err(bad)
    }
    Some(match name {
        "getRecipeTagQuery" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            ret_str(cf, Some(&query(s, cf)?))
        },
        "getRecipes" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let all = manager::query_recipes(s, &query(s, cf)?)?;
            ret(cf, as_list(manager::recipes(s, all)))
        },
        "getResources" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            ret(cf, as_list(Vec::new()))
        },
        _ => return None,
    })
}

fn sprite_method(name: &str) -> Option<Imp> {
    fn info(s: &Js, cf: &FrameRef) -> Result<Option<SpriteInfo>, Fail> {
        sprite_info(s, map_object(&me(cf)?.owner)?)
    }
    macro_rules! get {
        ($ret:ident, |$i:ident| $body:expr) => {
            |s, _, cf, n| {
                want_args(n, true, 0)?;
                let $i = info(s, cf)?;
                $ret(cf, $body)
            }
        };
    }
    fn offset(i: Option<SpriteInfo>, axis: usize) -> i32 {
        let i = i.filter(|i| i.face.is_multi_square());
        i.map_or(0, |i| i.tile.master_offset[axis])
    }
    Some(match name {
        "getObjectInfo" => get!(ret, |i| i.map_or(Object::Nil, |i| ud(i.object))),
        "getFaceInfo" => get!(ret, |i| i.map_or(Object::Nil, |i| ud(i.face))),
        "getTileInfo" => get!(ret, |i| i.map_or(Object::Nil, |i| ud(i.tile))),
        "isCanRotate" => get!(ret_bool, |i| match i {
            Some(i) => i.object.can_rotate()?,
            None => false,
        }),
        "isValidMultiSquare" => {
            get!(ret_bool, |i| i.is_some_and(|i| i.face.is_multi_square()))
        }
        "isMultiSquareMaster" => get!(ret_bool, |i| i.is_some_and(|i| i.tile.master)),
        "isMultiSquareSlave" => get!(ret_bool, |i| i.is_some_and(|i| !i.tile.master)),
        "getMasterOffsetX" => get!(ret_int, |i| offset(i, 0)),
        "getMasterOffsetY" => get!(ret_int, |i| offset(i, 1)),
        "getMasterOffsetZ" => get!(ret_int, |i| offset(i, 2)),
        "getMultiSquareMaster" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let v = multi_square_master(s, &me(cf)?.owner)?;
            ret(cf, v)
        },
        "isMultiSquareFullyLoaded" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let multi = info(s, cf)?.is_some_and(|i| i.face.is_multi_square());
            let v = multi && all_multi_square(s, &me(cf)?.owner)?.0;
            ret_bool(cf, v)
        },
        "getAllMultiSquareObjects" => |s, _, cf, n| {
            want_args(n, true, 1)?;
            let (all, found) = all_multi_square(s, &me(cf)?.owner)?;
            if !matches!(cf.get(1), Object::Nil) {
                list_arg(&cf.get(1))?.0.borrow_mut().extend(found);
            }
            ret_bool(cf, all)
        },
        // the last byte of what the component was loaded from. PLACEHOLDER: also true for a master made here
        "isWasLoadedAsMaster" => get!(ret_bool, |i| i.is_some_and(|i| i.tile.master)),
        _ => return None,
    })
}

/// zombie.entity.components.sounds.CraftBenchSounds.getSoundName; None too for an object without the component
pub(in crate::zombie::lua) fn bench_sound(
    s: &Js,
    o: &MapObjectObject,
    id: Option<&str>,
    param: Option<&str>,
) -> Result<Option<String>, Fail> {
    let Some(i) = script_index(s, o)? else {
        return Ok(None);
    };
    let same = |a: Option<&str>, b: Option<&str>| match (a, b) {
        (Some(a), Some(b)) => java::equals_ignore_case(a, b),
        (None, None) => true,
        _ => false,
    };
    let all = scripts(s)?;
    let mut sounds = all.entities[i].craft_bench_sounds.iter();
    let found = sounds.find(|v| same(Some(&v.id), id) && same(v.param1.as_deref(), param));
    Ok(found.map(|v| v.game_sound.to_string()))
}

fn sounds_method(name: &str) -> Option<Imp> {
    Some(match name {
        // CraftBenchSounds.getSoundName(id, param1)
        "getSoundName" => |s, _, cf, n| {
            want_args(n, true, 2)?;
            let (id, param) = (string_arg(cf, 1)?, string_arg(cf, 2)?);
            let owner = me(cf)?.owner.clone();
            let sound = bench_sound(s, map_object(&owner)?, id.as_deref(), param.as_deref())?;
            ret_str(cf, sound.as_deref())
        },
        _ => return None,
    })
}

fn info_method(name: &str) -> Option<Imp> {
    Some(match name {
        "getOriginalScript" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let v = script_info(s, map_object(&me(cf)?.owner)?)?;
            ret_str(cf, v.and_then(|(name, _)| name).as_deref())
        },
        "isOriginalIsItem" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let v = script_info(s, map_object(&me(cf)?.owner)?)?;
            ret_bool(cf, v.is_some_and(|(_, item)| item))
        },
        "getScript" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let v = entity_script(s, map_object(&me(cf)?.owner)?)?;
            ret(cf, v)
        },
        _ => return None,
    })
}

pub(super) fn method(class: &str, name: &str) -> Option<Imp> {
    match class {
        UI_CONFIG => ui_method(name),
        CRAFT_BENCH => bench_method(name),
        SPRITE_CONFIG => sprite_method(name),
        SOUNDS => sounds_method(name),
        SCRIPT_INFO => info_method(name),
        RESOURCES => drying::resources_method(name),
        DRYING | CRAFT_LOGIC => drying::logic_method(name),
        SPRITE_OVERLAY => sprite_overlay::method(name),
        CRAFT_RECIPE | COMPONENT => None,
        _ => return None,
    }
    .or_else(|| component_method(name))
}
