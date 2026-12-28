//! `instanceItem` (LuaManager.GlobalObject): an item of any script as InventoryItemFactory.CreateItem makes it, with
//! the draws and the texture it leaves; and the java.util.HashSet values the foraging Lua reads.
//! NOT PORTED: the other state of the item (condition, uses, fluids, name, ...): the methods that read it say so.
use std::cell::{Cell, RefCell};
use std::collections::{BTreeSet, HashSet};
use std::rc::Rc;

use super::exposed_boot::MenuClothingItemObject;
use super::exposed_boot::{load_clothing_assets, pick_menu_item_visual, survivor_factory};
use super::exposed_inventory_item::moveable_texture;
use super::exposed_inventory_item::{question_texture, try_get_texture};
use super::exposed_methods::{hash, npe, ret, ret_bool, ret_int, string_arg, this, want_args};
use super::exposed_sprites::with_sprites;
use super::exposer::{class_named, Fail, Imp, JavaEnum, JavaStatics};
use super::item_on_create::own_texture;
use super::item_place::{loose_item, not_ported};
use super::new_game_player::create_item_seeded;
use crate::java;
use crate::se::krka::kahlua::j2se::kahlua_table_impl::KahluaTableImpl;
use crate::se::krka::kahlua::vm::kahlua_thread::KahluaThread;
use crate::se::krka::kahlua::vm::object::{JavaClass, Object, TableRef, Userdata};
use crate::zombie::core::skinnedmodel::visual::item_visual::ItemVisual;
use crate::zombie::core::textures::texture::TextureRef;
use crate::zombie::inventory::inventory_item::ItemType;
use crate::zombie::inventory::inventory_item_factory::{
    get_item, moveable_name, CreateDrawn, CreateEnv, CreateScript,
};
use crate::zombie::inventory::item_picker_roll::{
    has_tag, map_definition_ids, script_complex, script_item_type, script_str, MoveableSprite,
};
use crate::zombie::scripting::item::{Item, Value};
use crate::zombie::scripting::logic::item_code_on_create::{
    on_create, subjects, OnCreateItem, PrintMedia,
};
use crate::zombie::util::string_utils::is_null_or_whitespace;

/// An InventoryItem `instanceItem` made (a garment is a `MenuClothingItemObject`).
pub struct InstancedItemObject {
    pub full_type: String,
    class: &'static JavaClass,
    /// `item.id`, drawn after OnCreate
    pub id: Cell<i32>,
    texture: RefCell<Option<TextureRef>>,
    /// The texture OnCreate drew, when it is not the script's icon
    drawn_texture: Option<String>,
    /// What OnCreate gave a newspaper, a flier or a brochure to read; only an item of the session shows it
    print: Option<PrintMedia>,
    /// The look its texture was picked from
    visual: Option<ItemVisual>,
    /// `table`: null until getModData
    mod_data: RefCell<Option<TableRef>>,
}

impl InstancedItemObject {
    pub(super) fn texture(&self) -> Option<TextureRef> {
        self.texture.borrow().clone()
    }
}

impl Userdata for InstancedItemObject {
    fn class(&self) -> &'static JavaClass {
        self.class
    }
    /// InventoryItem.toString: `getFullType() + ":" + super.toString()`
    fn java_to_string(&self) -> String {
        format!("{}:{}@{:x}", self.full_type, self.class.name, hash(self))
    }
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
}

/// LuaManager.GlobalObject.instanceItem in a loaded world: the item, one of the session (it can go into a container).
/// It has the model and the look drawn here. PLACEHOLDER: its other random state (condition, uses, fluids) comes from draws of its own, seeded with its id; an item the
/// session cannot make stays as `instance_item` gives it, and so does a garment while no living player is in the world
/// (the creation screens dress their descriptor in it).
pub(super) fn instance_session_item(
    s: &Rc<JavaStatics>,
    t: &mut KahluaThread,
    item_type: &str,
) -> Result<Object, Fail> {
    // InventoryItemFactory.CreateItem of `Moveables.<sprite>`: a Moveables.Moveable that reads that sprite
    if let Some(sprite) = moveable_name(item_type) {
        let made = instance_session_item(s, t, "Moveables.Moveable")?;
        if let Object::Userdata(u) = &made {
            super::moveables::read_from_world_sprite(s, u, sprite)?;
        }
        return Ok(made);
    }
    let (made, id, model_index) = instance_drawn(s, t, item_type, true)?;
    let Object::Userdata(u) = &made else {
        return Ok(made);
    };
    let any = u.as_any();
    let (full_type, drawn_texture, visual) = if let Some(i) = any.downcast_ref() {
        let i: &InstancedItemObject = i;
        (&i.full_type, i.drawn_texture.clone(), i.visual.clone())
    } else if let Some(i) = any.downcast_ref::<MenuClothingItemObject>() {
        let player = s.state.iso_player_instance.borrow().clone();
        let alive = matches!(&player, Some(Object::Userdata(p))
            if p.as_any().downcast_ref().is_some_and(|p| !super::ingame_time::is_dead(p)));
        if !alive {
            return Ok(made);
        }
        let visual = i.asset.is_some().then(|| i.visual.borrow().clone());
        (&i.full_type, None, visual)
    } else {
        return Ok(made);
    };
    let deferred = any.is::<InstancedItemObject>();
    // `item_type`: a trailing `Empty` leaves the fluid container empty
    let Ok(Some(mut real)) = create_item_seeded(s, t, item_type, id) else {
        if deferred {
            lua_on_create(s, t, full_type, &made)?;
        }
        return Ok(made);
    };
    real.id = id;
    real.model_index = model_index;
    real.texture = drawn_texture;
    if visual.is_some() {
        real.visual = visual;
    }
    let real = loose_item(real)?;
    if let Some(print) = any
        .downcast_ref()
        .and_then(|i: &InstancedItemObject| i.print.as_ref())
    {
        super::item_on_create::write_print(s, &real, print)?;
    }
    let real = Object::Userdata(real);
    if deferred {
        lua_on_create(s, t, full_type, &real)?;
    }
    Ok(real)
}

/// InventoryItem.initialiseItem of a script whose OnCreate is a function of the game's Lua. For an item of the session
/// it runs on the item itself, after the id's draw (the original draws the id last).
fn lua_on_create(
    s: &Rc<JavaStatics>,
    t: &mut KahluaThread,
    full_type: &str,
    item: &Object,
) -> Result<(), Fail> {
    let client = s.state.client.borrow().clone().ok_or_else(npe)?;
    let script = get_item(&client, full_type).and_then(|i| client.item(i));
    let name = script.and_then(|v| script_str(v, "luaCreate").map(java::trim));
    if let Some(name) = name.filter(|n| !n.starts_with("ItemCodeOnCreate.")) {
        if let Some(f) = super::container_items::function_object(s, name)? {
            super::exposed_ui::call_void(t, &f, std::slice::from_ref(item))?;
        }
    }
    Ok(())
}

/// The ported methods of an `InstancedItemObject`.
pub(super) fn instanced_method(name: &str) -> Option<Imp> {
    Some(match name {
        // InventoryItem.getTexture: `texture`, unless the mod data names a `customInventoryIcon` with a texture
        "getTexture" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let u = this::<InstancedItemObject>(cf)?;
            let item = u.as_any().downcast_ref::<InstancedItemObject>();
            let item = item.ok_or_else(npe)?;
            let table = item.mod_data.borrow().clone();
            let custom = match &table {
                Some(t) => KahluaTableImpl::rawget(t, &Object::str("customInventoryIcon"))?,
                None => Object::Nil,
            };
            let mut texture = item.texture.borrow().clone();
            if let Object::String(_) = custom {
                texture = shared_texture(s, &custom.java_to_string())?.or(texture);
            }
            ret(cf, texture_value(s, texture.as_ref()))
        },
        "getFullType" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            let u = this::<InstancedItemObject>(cf)?;
            let item = u.as_any().downcast_ref::<InstancedItemObject>();
            ret(cf, Object::str(&item.ok_or_else(npe)?.full_type))
        },
        "getModData" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            let u = this::<InstancedItemObject>(cf)?;
            let item = u.as_any().downcast_ref::<InstancedItemObject>();
            let mut table = item.ok_or_else(npe)?.mod_data.borrow_mut();
            let t = table.get_or_insert_with(KahluaTableImpl::new_ref).clone();
            drop(table);
            ret(cf, Object::Table(t))
        },
        _ => return None,
    })
}

pub(super) fn texture_value(s: &Rc<JavaStatics>, t: Option<&TextureRef>) -> Object {
    t.map_or(Object::Nil, |t| super::exposed_game::texture_object(s, t))
}

/// zombie.core.textures.Texture.getSharedTexture(name)
pub(super) fn shared_texture(s: &Rc<JavaStatics>, name: &str) -> Result<Option<TextureRef>, Fail> {
    let client = s.state.client.borrow().clone();
    let client = client.ok_or_else(|| not_ported("Texture before the startup"))?;
    let t = client
        .textures
        .borrow_mut()
        .get_shared_texture(&client.fs, Some(name));
    Ok(t)
}

/// `Texture.trygetTexture("Item_" + icon)`, else Question_On.png.
fn icon_texture(s: &Rc<JavaStatics>, icon: &str) -> Result<Option<TextureRef>, Fail> {
    match try_get_texture(s, &format!("Item_{icon}"))? {
        Some(t) => Ok(Some(t)),
        None => question_texture(s),
    }
}

/// `Item.iconsForTexture`: the `IconsForTexture` pieces, trimmed.
pub(super) fn icons_for_texture(script: &Item) -> Option<Vec<&str>> {
    let v = script_complex(script, "iconsfortexture")?;
    Some(
        java::split_char(v, ';')
            .into_iter()
            .map(java::trim)
            .collect(),
    )
}

/// The texture the item's constructor sets: by name (`"Item_" + icon`, for a garment with its palette) for Key,
/// WeaponPart, InventoryContainer, Radio and Clothing; `Item.normalTexture` for the others.
fn constructor_texture(
    s: &Rc<JavaStatics>,
    script: &Item,
    d: &CreateDrawn,
) -> Result<Option<TextureRef>, Fail> {
    let icon = script_complex(script, "icon");
    match d.class {
        ItemType::Key | ItemType::WeaponPart | ItemType::Container | ItemType::Radio => {
            icon_texture(s, icon.unwrap_or("None"))
        }
        ItemType::Clothing | ItemType::AlarmClockClothing => {
            let mut name = icon.unwrap_or("None").replace(".png", "");
            if let (Some(_), Some(pal)) = (script_complex(script, "palettes"), &d.palette) {
                let start = script_str(script, "palettesStart").unwrap_or("");
                // String.replace("", "") changes nothing
                name = format!("{name}_{}", pal.replace(start, ""));
            }
            icon_texture(s, &name)
        }
        _ => normal_texture(s, script),
    }
}

/// Item.normalTexture: `Icon`'s, else (OnScriptsLoaded) the first icon's, null when there is none
pub(super) fn normal_texture(
    s: &Rc<JavaStatics>,
    script: &Item,
) -> Result<Option<TextureRef>, Fail> {
    let icon = script_complex(script, "icon");
    match (icon, icons_for_texture(script).as_deref()) {
        (Some(icon), _) => icon_texture(s, icon),
        (None, Some([first, ..])) => try_get_texture(s, &format!("Item_{first}")),
        _ => Ok(None),
    }
}

/// What the running world has of the script's `WorldObjectSprite` (null sprites: no world loaded).
fn moveable_sprite(s: &Rc<JavaStatics>, sprite: &str) -> Option<MoveableSprite> {
    with_sprites(s, |t| {
        let r = t.sprites.named_map.get(sprite).copied();
        Ok(r.and_then(|r| MoveableSprite::of(&t.sprites, &t.alias, r)))
    })
    .unwrap_or(None)
}

/// zombie.Lua.LuaManager.GlobalObject.instanceItem (String): `InventoryItemFactory.CreateItem(item)`, that is
/// createItemInternal(type, 1.0F, true, true) on the game (or loader) thread: the script (none: null), Item.InstanceItem
/// (its draws, `synchWithVisual`, then the script's OnCreate), the id's draw. The radio channels of ZomboidRadio are NOT
/// WIRED (no session makes that object): a radio draws as with no channel registered.
pub(super) fn instance_item(
    s: &Rc<JavaStatics>,
    t: &mut KahluaThread,
    item_type: &str,
) -> Result<Object, Fail> {
    instance_drawn(s, t, item_type, false).map(|(item, _, _)| item)
}

/// `instance_item`, with the id and the `modelIndex` drawn for the item.
fn instance_drawn(
    s: &Rc<JavaStatics>,
    t: &mut KahluaThread,
    item_type: &str,
    session: bool,
) -> Result<(Object, i32, i32), Fail> {
    let client = s.state.client.borrow().clone();
    let client = client.ok_or_else(|| not_ported("instanceItem without a client startup"))?;
    if client.shared.get().is_none() {
        return Err(not_ported("instanceItem before ScriptManager.Load"));
    }
    let mov_name = moveable_name(item_type);
    let script_type = mov_name.map_or(item_type, |_| "Moveables.Moveable");
    let Some(index) = get_item(&client, script_type) else {
        return Ok((Object::Nil, 0, -1));
    };
    if mov_name.is_some() {
        // its fullType, name, weight and texture come from that sprite
        return Err(not_ported(&format!("instanceItem of {item_type}")));
    }
    let script = client.item(index).ok_or_else(npe)?;
    let class = script_item_type(script).map_err(|e| not_ported(&e))?;
    let class_name = class
        .class_name()
        .ok_or_else(|| not_ported(&format!("instanceItem of a {class:?}")))?;
    let full_type = script.full_name();

    let world_sprite = script_str(script, "worldObjectSprite");
    let moveable = match (class, world_sprite) {
        (ItemType::Moveable, Some(sprite)) => moveable_sprite(s, sprite),
        _ => None,
    };
    let env = CreateEnv {
        flatpack_sprites: match (moveable, world_sprite) {
            (Some(m), Some(sprite)) if m.flatpack => HashSet::from([sprite.to_string()]),
            _ => HashSet::new(),
        },
        map_definitions: match class {
            ItemType::Map => map_definition_ids(&s.env()?)?.len() as i32,
            _ => 0,
        },
        last_stand: s.state.game.borrow().last_stand,
        ..CreateEnv::default()
    };
    let mut d = env
        .instance_draws(
            &full_type,
            class,
            &CreateScript::of(script),
            &mut *client.rand_standard.borrow_mut(),
        )
        .map_err(|e| not_ported(&e))?;

    let mut texture = constructor_texture(s, script, &d)?;
    if class == ItemType::Moveable {
        // Moveable.ReadFromWorldSprite, then `this.actualWeight = moveable.getActualWeight()` on the script
        if let Some(m) = moveable {
            let question = question_texture(s)?;
            let plain = match (&texture, &question) {
                (Some(t), Some(q)) => {
                    Rc::ptr_eq(t, q) || script_complex(script, "icon") == Some("Moveable_object")
                }
                _ => true,
            };
            if m.flatpack {
                texture = shared_texture(s, "Item_Flatpack")?.or(question);
            } else if plain {
                let sprite = world_sprite.unwrap_or_default();
                texture = moveable_texture(s, script, sprite)?.or(texture);
            }
        }
        let weight = moveable.map_or(1.0, |m| m.weight);
        s.state.item_weights.borrow_mut().insert(index, weight);
    }

    // InventoryItem.synchWithVisual
    let icons = icons_for_texture(script);
    let pick = |i: i32| {
        let icon = usize::try_from(i).ok().zip(icons.as_ref());
        icon.and_then(|(i, icons)| icons.get(i).copied())
    };
    if d.model_index != -1 && icons.is_some() {
        // `ArrayList.get` throws past the end
        let icon = pick(d.model_index)
            .ok_or_else(|| not_ported("IconsForTexture.get(modelIndex) out of range"))?;
        if !is_null_or_whitespace(Some(icon)) {
            texture = icon_texture(s, icon)?;
        }
    }
    let garment = matches!(class, ItemType::Clothing | ItemType::AlarmClockClothing);
    let mut asset = None;
    let mut visual = ItemVisual::default();
    if garment || class == ItemType::Container {
        load_clothing_assets(s)?;
        let assets = s.state.menu_clothing_assets.borrow();
        let (assets, decals) = assets.as_ref().ok_or_else(npe)?;
        asset = assets.get(index).cloned().flatten();
        if let Some(asset) = &asset {
            // InventoryItem.getVisual: a new ItemVisual picks its values from OutfitRNG
            visual.full_type.clone_from(&full_type);
            visual.clothing_item_name = asset.mame.clone().unwrap_or_default();
            let mut rng = s.state.menu_outfit_rng.borrow_mut();
            let seed = rng.get_seed();
            rng.set_seed(i64::from(d.outfit_seed));
            let no_black = s.state.sandbox_options.borrow().as_ref().is_none_or(|o| {
                let value = o.0.borrow().get("NoBlackClothes").cloned();
                value == Some(crate::zombie::sandbox_options::Value::Boolean(true))
            });
            let picked =
                pick_menu_item_visual(&mut visual, asset, &mut rng, decals.as_ref(), no_black);
            rng.set_seed(seed);
            picked.map_err(|e| not_ported(&e))?;
            if asset.base_textures.len() > 1 || visual.texture_choice > -1 {
                let icon = pick(visual.base_texture).or_else(|| pick(visual.texture_choice));
                if !is_null_or_whitespace(icon) {
                    texture = icon_texture(s, icon.unwrap_or_default())?;
                }
            }
        }
    }

    // InventoryItem.initialiseItem: the script's OnCreate
    let lua_create = script_str(script, "luaCreate").map(java::trim);
    let mut drawn_texture = None;
    let mut print = None;
    if let Some(name) = lua_create.filter(|n| n.starts_with("ItemCodeOnCreate.")) {
        let options = super::exposed_methods::sandbox_options_instance(s, t)?;
        let start_year = options.0.borrow().get_int("StartYear").unwrap_or(1);
        let names = survivor_factory(s);
        let item = OnCreateItem {
            has_tag: &|tag| has_tag(script, tag),
            literature: class == ItemType::Literature,
            book_subjects: subjects(script, "book_subject"),
            magazine_subjects: subjects(script, "magazine_subject"),
            names: [
                &names.female_forenames,
                &names.male_forenames,
                &names.surnames,
            ]
            .map(|l| l.len() as i32),
            year: 1993 + start_year - 1,
        };
        let set = on_create(name, &item, &mut client.rand_standard.borrow_mut());
        let written = set.map_err(|e| not_ported(&e))?;
        print = written.print;
        if let Some(name) = written.texture {
            texture = shared_texture(s, &name)?;
            drawn_texture = own_texture(script, name);
        }
    }
    let (item, id): (Rc<dyn Userdata>, _) = if garment {
        let display_name = match script.get("displayName") {
            Some(Value::Str(Some(value))) if !value.is_empty() => value.clone(),
            _ => full_type.clone(),
        };
        let item = MenuClothingItemObject {
            full_type,
            body_location: script_complex(script, "bodylocation")
                .unwrap_or_default()
                .to_string(),
            display_name,
            asset,
            visual: Rc::new(RefCell::new(visual)),
            texture,
        };
        (Rc::new(item), None)
    } else {
        let item = Rc::new(InstancedItemObject {
            full_type,
            class: class_named(&format!("zombie.inventory.types.{class_name}")),
            id: Cell::new(0),
            texture: RefCell::new(texture),
            print,
            drawn_texture,
            visual: asset.is_some().then_some(visual),
            mod_data: RefCell::new(None),
        });
        (item.clone(), Some(item))
    };
    let item = Object::Userdata(item);
    if !session || garment {
        lua_on_create(s, t, &script.full_name(), &item)?;
    }
    env.id_draws(&mut d, None, &mut *client.rand_standard.borrow_mut());
    if let Some(i) = id {
        i.id.set(d.id);
    }
    Ok((item, d.id, d.model_index))
}

/// A java.util.HashSet of strings, read where the original keeps it. Its iteration order is not modelled.
pub enum HashSetObject {
    /// StringConfigOption.valueCacheSet of the option (its SandboxOptions, its index)
    SplitCsv(Rc<dyn Userdata>, usize),
    /// Item.forageFocusCategories of the item script
    ForageFocus(usize),
    /// Role.capabilities of a role, as the names of the constants
    Capabilities(Rc<dyn Userdata>),
    /// IsoGameCharacter.readPrintMedia of a player
    ReadPrintMedia(Rc<super::exposed_player::IsoPlayerObject>),
}

impl HashSetObject {
    pub(super) fn elements(&self, s: &Rc<JavaStatics>) -> Result<BTreeSet<String>, Fail> {
        Ok(match self {
            // StringConfigOption.setValueInternal: `value.replaceAll("\\s+", "").split(",")`
            HashSetObject::SplitCsv(owner, index) => {
                let options = owner
                    .as_any()
                    .downcast_ref::<super::exposed_methods::SandboxOptionsObject>()
                    .ok_or_else(npe)?;
                let mut value = options.0.borrow().value_as_string(*index);
                value.retain(|c| !matches!(c, ' ' | '\t' | '\n' | '\u{b}' | '\u{c}' | '\r'));
                let parts = java::split_char(&value, ',');
                parts.into_iter().map(str::to_string).collect()
            }
            HashSetObject::ForageFocus(index) => {
                let items = s.state.forage_items.borrow();
                items.get(index).map(|i| i.1.clone()).unwrap_or_default()
            }
            HashSetObject::ReadPrintMedia(p) => {
                p.player.borrow().character.read_print_media.clone()
            }
            HashSetObject::Capabilities(role) => {
                let role = role
                    .as_any()
                    .downcast_ref::<super::exposed_role::RoleObject>();
                let set = role.ok_or_else(npe)?.capabilities.borrow();
                // a null among them as an empty name
                set.iter().map(|c| c.unwrap_or("").to_string()).collect()
            }
        })
    }
}

impl Userdata for HashSetObject {
    fn class(&self) -> &'static JavaClass {
        class_named("java.util.HashSet")
    }
    /// PLACEHOLDER: AbstractCollection.toString lists the elements, in an order that is not modelled
    fn java_to_string(&self) -> String {
        format!("java.util.HashSet@{:x}", hash(self))
    }
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
}

/// The instance methods of java.util.HashSet.
pub(super) fn instance_method(class: &str, name: &str) -> Option<Imp> {
    if class != "java.util.HashSet" {
        return None;
    }
    Some(match name {
        // HashSet.contains(Object): only a string can be in it, or a Capability in a role's
        "contains" => |s, _, cf, n| {
            want_args(n, true, 1)?;
            let u = this::<HashSetObject>(cf)?;
            let set = u.as_any().downcast_ref::<HashSetObject>();
            let set = set.ok_or_else(npe)?;
            if let HashSetObject::Capabilities(_) = set {
                let of = |e: &JavaEnum| e.class.name == "zombie.characters.Capability";
                let name = match cf.get(1) {
                    Object::Nil => Some(""),
                    Object::Userdata(u) => {
                        let e = u.as_any().downcast_ref::<JavaEnum>();
                        e.filter(|e| of(e)).map(|e| e.name)
                    }
                    _ => None,
                };
                let set = set.elements(s)?;
                return ret_bool(cf, name.is_some_and(|n| set.contains(n)));
            }
            let set = set.elements(s)?;
            let found = matches!(cf.get(1), Object::String(_))
                && string_arg(cf, 1)?.is_some_and(|x| set.contains(&x));
            ret_bool(cf, found)
        },
        "size" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let u = this::<HashSetObject>(cf)?;
            let set = u.as_any().downcast_ref::<HashSetObject>();
            ret_int(cf, set.ok_or_else(npe)?.elements(s)?.len() as i32)
        },
        "isEmpty" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let u = this::<HashSetObject>(cf)?;
            let set = u.as_any().downcast_ref::<HashSetObject>();
            ret_bool(cf, set.ok_or_else(npe)?.elements(s)?.is_empty())
        },
        _ => return None,
    })
}
