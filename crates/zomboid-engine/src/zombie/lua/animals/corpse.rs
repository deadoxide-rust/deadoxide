//! zombie.iso.objects.IsoDeadBody of an animal: made from one, carried as `Base.CorpseAnimal`, laid down again, rotting,
//! and its parts (zombie.characters.animals.AnimalPart, AnimalPartsDefinitions).
//!
//! The world scene owns the corpses that lie on squares; a change here goes to it as a `WorldRequest`.
//!
//! NOT PORTED: a `Base.CorpseAnimal` made without a corpse (`createDefaultDeadBody`), IsoDeadBody.reanimateAnimal, the
//! object ids of corpses, `setTexturerotten`, FliesSound.
use std::rc::{Rc, Weak};

use super::super::corpse_object::{made, CorpseFields};
use super::super::crafting::item_ops;
use super::super::exposed_doors::{as_player, map_object, request, WorldRequest};
use super::super::exposed_inventory_item::flush_mod_data;
use super::super::exposed_methods::{
    copy_table, float_arg, int_arg, npe, ret, ret_bool, ret_float, ret_int, ret_str, string_arg_nn,
    this, translator_get_text, type_error, ud, want_args,
};
use super::super::exposed_player::{square_xyz, MapObjectObject};
use super::super::exposer::{class_named, Fail, Imp, JavaStatics};
use super::super::item_place::{add_item, item_of, loose_item, not_ported, read_item};
use super::super::new_game_player::create_item;
use super::super::vehicles;
use super::animal::{full_name, AnimalObject};
use super::objects::list;
use super::{draw, mod_data, object, on_all, on_animal, thrown, with_live};
use crate::java_formatter::FormatArg;
use crate::java_nio::{ByteBuffer, ByteBufferWriter};
use crate::se::krka::kahlua::j2se::kahlua_table_impl::KahluaTableImpl;
use crate::se::krka::kahlua::vm::coroutine::FrameRef;
use crate::se::krka::kahlua::vm::kahlua_thread::KahluaThread;
use crate::se::krka::kahlua::vm::object::{JavaClass, Object, TableRef, Userdata};
use crate::zombie::characters::animals::iso_animal::IsoAnimal;
use crate::zombie::characters::animals::live::ground::{Key, Square};
use crate::zombie::core::math::pz_math;
use crate::zombie::inventory::inventory_item::{InventoryItem, ItemKind};
use crate::zombie::inventory::types::food::FoodSave;
use crate::zombie::iso::chunk_save::WORLD_VERSION;
use crate::zombie::iso::iso_moving_object::IsoMovingObject;
use crate::zombie::iso::objects::animal_body::AnimalBody;
use crate::zombie::iso::objects::iso_dead_body::IsoDeadBody;

pub const BODY: &str = "zombie.iso.objects.IsoDeadBody";
const VISUAL: &str = "zombie.core.skinnedmodel.visual.AnimalVisual";
const PART: &str = "zombie.characters.animals.AnimalPart";
const PARTS: &str = "zombie.characters.animals.AnimalPartsDefinitions";
const SQUARE: &str = "zombie.iso.IsoGridSquare";

type Body = Rc<MapObjectObject>;

fn fields(o: &MapObjectObject) -> Result<&CorpseFields, Fail> {
    o.corpse.as_ref().ok_or_else(npe)
}

fn world_age(s: &Rc<JavaStatics>) -> f64 {
    let mut age = 0.0;
    super::super::exposed_game_time::with_game_time(s, |g| age = g.get_world_age_hours());
    age
}

/// Reads or changes the animal part of a corpse
fn with_animal<R>(o: &MapObjectObject, f: impl FnOnce(&mut AnimalBody) -> R) -> Result<R, Fail> {
    let mut a = fields(o)?.animal.borrow_mut();
    a.as_deref_mut().map(f).ok_or_else(npe)
}

fn is_animal(o: &MapObjectObject) -> bool {
    let c = o.corpse.as_ref();
    c.is_some_and(|c| {
        c.animal
            .borrow()
            .as_ref()
            .is_some_and(|a| !a.kind.is_empty())
    })
}

/// zombie.iso.IsoMovingObject.setX, setY and setZ, which give back what they set. The corpse stays on its square; the
/// world scene knows it by its place, so there it is taken away and laid down again. NOT PORTED: a person's corpse
fn set_position(s: &Rc<JavaStatics>, cf: &FrameRef, n: i32, axis: usize) -> Result<i32, Fail> {
    want_args(n, true, 1)?;
    let mut v = float_arg(cf, 1)?;
    if axis == 2 {
        v = v.clamp(-32.0, 31.0);
    }
    let o = receiver(cf)?;
    if !is_animal(&o) {
        return Err(not_ported("IsoDeadBody.setX of a person's corpse"));
    }
    let c = fields(&o)?;
    let place = c.place();
    let mut at = c.pos.get();
    at[axis] = v;
    c.pos.set(at);
    if c.place() != place && near(s, &o) {
        request(s, WorldRequest::RemoveCorpse { at: o.at, place });
        let body = Box::new(now(s, &o)?);
        request(s, WorldRequest::AddCorpse { at: o.at, body });
    }
    ret_float(cf, v)
}

/// The corpse as the session has it now, with the mod data Lua wrote
fn now(s: &Rc<JavaStatics>, o: &MapObjectObject) -> Result<IsoDeadBody, Fail> {
    let table = o.mod_data(s)?;
    let mut body = fields(o)?.now();
    body.moving.table = Some(super::super::exposed_global_objects::saved_table(
        &table, None,
    ));
    Ok(body)
}

fn near(s: &Rc<JavaStatics>, o: &MapObjectObject) -> bool {
    let key = (o.at.0.div_euclid(8), o.at.1.div_euclid(8));
    let near = s.state.corpses.borrow();
    let mut here = near.get(&key).into_iter().flatten();
    here.any(|v| std::ptr::eq(v.as_ref(), o))
}

/// A changed corpse, to the world scene when it lies on a square
fn tell(s: &Rc<JavaStatics>, o: &MapObjectObject) -> Result<(), Fail> {
    if near(s, o) {
        let body = Box::new(now(s, o)?);
        request(s, WorldRequest::Corpse { at: o.at, body });
    }
    Ok(())
}

/// zombie.iso.IsoGridSquare.addCorpse, with IsoDeadBody.addToWorld: a time of death to come is now
fn add_to_square(s: &Rc<JavaStatics>, o: &Body) -> Result<(), Fail> {
    if near(s, o) {
        return Ok(());
    }
    let age = world_age(s) as f32;
    let c = fields(o)?;
    if c.death_time.get() < 0.0 || c.death_time.get() > age {
        c.death_time.set(age);
    }
    let key = (o.at.0.div_euclid(8), o.at.1.div_euclid(8));
    let mut near = s.state.corpses.borrow_mut();
    near.entry(key).or_default().push(o.clone());
    drop(near);
    let body = Box::new(now(s, o)?);
    request(s, WorldRequest::AddCorpse { at: o.at, body });
    Ok(())
}

/// IsoDeadBody.removeFromWorld and removeFromSquare
pub fn remove_from_square(s: &Rc<JavaStatics>, o: &MapObjectObject) {
    let key = (o.at.0.div_euclid(8), o.at.1.div_euclid(8));
    let mut gone = false;
    if let Some(here) = s.state.corpses.borrow_mut().get_mut(&key) {
        let before = here.len();
        here.retain(|v| !std::ptr::eq(v.as_ref(), o));
        gone = here.len() != before;
    }
    if let Some(c) = o.corpse.as_ref().filter(|_| gone) {
        let place = c.place();
        request(s, WorldRequest::RemoveCorpse { at: o.at, place });
    }
}

/// zombie.iso.IsoGridSquare.removeCorpse(body, false) of the corpse's own square
pub fn take_away(s: &Rc<JavaStatics>, t: &mut KahluaThread, body: &Object) -> Result<(), Fail> {
    let Object::Userdata(u) = body else {
        return Err(npe());
    };
    let o = map_object(u)?;
    remove_from_square(s, o);
    let q = super::super::exposed_player::square_object(&s.state, o.at.0, o.at.1, o.at.2);
    vehicles::Cx { s, t }.trigger("OnContainerUpdate", &[Object::Userdata(q)])
}

/// `new IsoDeadBody(died, wasCorpseAlready, bAddToSquareAndWorld)` of an animal. The animal leaves the world unless a
/// hutch has it.
pub fn make(
    s: &Rc<JavaStatics>,
    t: &mut KahluaThread,
    key: Key,
    already: bool,
    add: bool,
) -> Result<Rc<dyn Userdata>, Fail> {
    let animal = object(s, key);
    let table = copy_table(None, Some(&mod_data(s, key)?)).map_err(Fail::Lua)?;
    // setAnimalData: LuaManager.caller.protectedCallVoid
    let fill = super::super::container_items::function_object(s, "setAnimalBodyData")?;
    if let Some(f) = fill {
        let args = [animal, Object::Table(table.clone())];
        let r = super::super::exposed_ui::call_void(t, &f, &args);
        super::failed(s, r);
    }
    let (died, angle, hutch, square) = on_animal(s, key, |a| {
        let square = a.current.or(a.hutch);
        (a.animal.clone(), a.forward.get_direction(), a.hutch, square)
    })?;
    let name = full_name(s, &died)?;
    let mut moving = IsoMovingObject::at(died.x, died.y, died.z);
    if died.z < -32.0 {
        moving.z = 0.0;
    }
    moving.dir = died.dir.ordinal() as i32;
    moving.table = Some(super::super::exposed_global_objects::saved_table(
        &table, None,
    ));
    let part = AnimalBody::of(&died, name);
    moving.weight = part.weight;
    let body = IsoDeadBody {
        moving,
        female: died.female,
        was_zombie: false,
        object_id: (0, 0),
        server: false,
        persistent_outfit_id: 0,
        outfit: None,
        desc: None,
        human_visual: Default::default(),
        container: None,
        worn_items: Vec::new(),
        attached_items: Vec::new(),
        death_time: world_age(s) as f32,
        reanimate_time: 0.0,
        fall_on_front: false,
        killed_by_fall: false,
        was_skeleton: false,
        angle,
        // the field initialiser
        zombie_rot_stage_at_death: 1,
        animal_rot_stage_at_death: 0,
        rotten_texture: died.data.breed.rotten_texture.clone(),
        skel_inv_icon: AnimalBody::skeleton_icon(&died),
        crawling: false,
        fake_dead: false,
        ragdoll_fall: false,
        died_bone_transforms: Vec::new(),
        animal: Some(Box::new(part)),
    };
    let o = made(body);
    *o.mod_data.borrow_mut() = Some(table);
    if hutch.is_none() {
        on_all(s, |live| live.remove(key))?;
    }
    if add && square.is_some() {
        add_to_square(s, &o)?;
    }
    let u: Rc<dyn Userdata> = o;
    let mut v = vehicles::Cx { s, t };
    if !already {
        v.trigger("OnContainerUpdate", &[Object::Userdata(u.clone())])?;
    }
    if add {
        v.trigger("OnDeadBodySpawn", &[Object::Userdata(u.clone())])?;
    }
    Ok(u)
}

/// The corpse of an animal that lies in a hutch: `new IsoDeadBody(animal, false, false)`
pub fn body_of(
    s: &Rc<JavaStatics>,
    t: &mut KahluaThread,
    key: Key,
) -> Result<Rc<dyn Userdata>, Fail> {
    make(s, t, key, false, false)
}

/// The number the animals know a corpse by, for as long as the corpse lives
fn id_for(s: &Rc<JavaStatics>, o: &Body) -> i32 {
    let mut ids = s.state.live_animals.corpse_ids.borrow_mut();
    let known = ids
        .iter()
        .position(|w| std::ptr::eq(w.as_ptr(), Rc::as_ptr(o)));
    let i = known.unwrap_or_else(|| {
        ids.push(Rc::downgrade(o));
        ids.len() - 1
    });
    i as i32
}

pub fn by_id(s: &Rc<JavaStatics>, id: i32) -> Option<Body> {
    let ids = s.state.live_animals.corpse_ids.borrow();
    ids.get(usize::try_from(id).ok()?).and_then(Weak::upgrade)
}

/// The animals' corpses on a square
pub fn animal_corpses(s: &Rc<JavaStatics>, sq: Square) -> Vec<i32> {
    let key = (sq.0.div_euclid(8), sq.1.div_euclid(8));
    let here: Vec<Body> = {
        let near = s.state.corpses.borrow();
        let here = near.get(&key).into_iter().flatten();
        here.filter(|o| o.at == sq && is_animal(o))
            .cloned()
            .collect()
    };
    here.iter().map(|o| id_for(s, o)).collect()
}

/// `getAnimalVisual()` of a corpse as a Lua value
struct VisualObject(Body);

impl Userdata for VisualObject {
    fn class(&self) -> &'static JavaClass {
        class_named(VISUAL)
    }
    fn java_to_string(&self) -> String {
        let hash = super::super::exposed_methods::hash(self);
        format!("{VISUAL}@{hash:x}")
    }
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
}

/// The skin and the rot stage, when `u` is the visual of a corpse
pub fn look_of(
    _: &Rc<JavaStatics>,
    u: &Rc<dyn Userdata>,
) -> Result<Option<(Option<String>, i32)>, Fail> {
    let Some(v) = u.as_any().downcast_ref::<VisualObject>() else {
        return Ok(None);
    };
    with_animal(&v.0, |a| Some((a.skin_texture.clone(), a.rot_stage)))
}

fn hidden(t: &TableRef, name: &str) -> Result<Object, Fail> {
    KahluaTableImpl::rawget(t, &Object::str(name)).map_err(Fail::Lua)
}

fn is_text(v: &Object, text: &str) -> bool {
    matches!(v, Object::String(v) if String::from_utf16_lossy(v) == text)
}

/// zombie.iso.objects.IsoDeadBody.isAnimalSkeleton
fn is_animal_skeleton(s: &Rc<JavaStatics>, o: &MapObjectObject) -> Result<bool, Fail> {
    let v = hidden(&o.mod_data(s)?, "skeleton")?;
    Ok(is_text(&v, "true") || matches!(v, Object::Boolean(true)))
}

/// zombie.iso.objects.IsoDeadBody.getBreed
fn breed_of(s: &Rc<JavaStatics>, o: &MapObjectObject) -> Result<Option<String>, Fail> {
    KahluaTableImpl::rawget_str(&o.mod_data(s)?, "AnimalBreed").map_err(Fail::Lua)
}

/// zombie.iso.objects.IsoDeadBody.getInitialItemAge
fn initial_item_age(
    s: &Rc<JavaStatics>,
    o: &MapObjectObject,
    item: &InventoryItem,
) -> Result<f32, Fail> {
    // InventoryItem's own offAge and offAgeMax
    let (off_age, off_age_max) = match &item.kind {
        ItemKind::Food(f) => (f.off_age, f.off_age_max),
        _ => (1_000_000_000, 1_000_000_000),
    };
    if with_animal(o, |a| a.rot_stage)? == 1 {
        return Ok(off_age_max as f32);
    }
    Ok(match hidden(&o.mod_data(s)?, "deathAge")? {
        Object::Number(age) if age > 24.0 => off_age as f32,
        _ => 0.0,
    })
}

/// zombie.inventory.InventoryItem.storeInByteData
fn stored(body: &IsoDeadBody) -> Result<Vec<u8>, String> {
    let mut w = ByteBufferWriter::new();
    body.save(&mut w)?;
    let mut out = vec![87, 86, 69, 82];
    out.extend(WORLD_VERSION.to_be_bytes());
    // the byte of Serialize() and the class id are left out
    out.extend(&w.bytes()[2..]);
    Ok(out)
}

/// IsoDeadBody.getItem of a person's corpse. NOT PORTED: its object id as the item's id; the container in it is the one the
/// world scene last told of
fn person_item(
    s: &Rc<JavaStatics>,
    t: &mut KahluaThread,
    o: &Body,
) -> Result<Rc<dyn Userdata>, Fail> {
    let body = now(s, o)?;
    let kind = if body.female {
        "Base.CorpseFemale"
    } else {
        "Base.CorpseMale"
    };
    let mut item = create_item(s, t, kind)?.ok_or_else(npe)?;
    if body.was_skeleton {
        item.custom_weight = Some(7.0);
    }
    item.byte_data = Some(stored(&body).map_err(thrown)?);
    let id = item.id;
    let u = loose_item(item)?;
    *fields(o)?.item.borrow_mut() = Some(u.clone());
    let mut bodies = s.state.live_animals.dead_bodies.borrow_mut();
    bodies.insert(id, o.clone());
    Ok(u)
}

/// zombie.iso.objects.IsoDeadBody.getItem
pub fn get_item(
    s: &Rc<JavaStatics>,
    t: &mut KahluaThread,
    o: &Body,
) -> Result<Rc<dyn Userdata>, Fail> {
    if let Some(u) = &*fields(o)?.item.borrow() {
        return Ok(u.clone());
    }
    if !is_animal(o) {
        return person_item(s, t, o);
    }
    let mut item = create_item(s, t, "Base.CorpseAnimal")?.ok_or_else(npe)?;
    let body = now(s, o)?;
    let skeleton = is_animal_skeleton(s, o)?;
    let a = body.animal.as_deref().ok_or_else(npe)?;
    item.table.clone_from(&body.moving.table);
    item.texture = if skeleton {
        body.skel_inv_icon.clone()
    } else {
        a.inv_icon.clone()
    };
    let key = if skeleton {
        "IGUI_Item_AnimalSkeleton"
    } else {
        "IGUI_Item_AnimalCorpse"
    };
    let name = match &a.custom_name {
        Some(n) => FormatArg::Str(n.clone()),
        None => FormatArg::Null,
    };
    item.name = Some(translator_get_text(s, key, &[name])?);
    item.custom_name = true;
    // setActualWeight: none below zero
    item.custom_weight = Some(if a.weight < 0.0 { 0.0 } else { a.weight });
    let age = initial_item_age(s, o, &item)?;
    if let ItemKind::Food(f) = &mut item.kind {
        f.age = age;
    }
    item.byte_data = Some(stored(&body).map_err(thrown)?);
    let id = item.id;
    let u = loose_item(item)?;
    *fields(o)?.item.borrow_mut() = Some(u.clone());
    let mut bodies = s.state.live_animals.dead_bodies.borrow_mut();
    bodies.insert(id, o.clone());
    Ok(u)
}

/// zombie.inventory.InventoryItem.tryLoadCorpseFromByteData, laid at `at`
pub fn load_body(
    s: &Rc<JavaStatics>,
    item: &InventoryItem,
    at: [f32; 3],
) -> Result<IsoDeadBody, Fail> {
    let data = item.byte_data.as_ref();
    let data = data.ok_or_else(|| not_ported("InventoryItem.createDefaultDeadBody"))?;
    let mut body = super::super::floor_items::with_factory(s, |factory| {
        let mut b = ByteBuffer::wrap(data);
        if b.get_bytes(4)? != [87, 86, 69, 82] {
            return Err("expected 'WVER' signature in byteData".to_string());
        }
        let version = b.get_int()?;
        IsoDeadBody::load(&mut b, version, factory)
    })?;
    [body.moving.x, body.moving.y, body.moving.z] = at;
    Ok(body)
}

/// zombie.inventory.InventoryItem.loadCorpseFromByteData of a `Base.CorpseAnimal`, laid at `at`
fn load_corpse(s: &Rc<JavaStatics>, item: &Rc<dyn Userdata>, at: [f32; 3]) -> Result<Body, Fail> {
    flush_mod_data(s)?;
    let i = read_item(item, |i| Ok(i.clone()))?;
    let body = load_body(s, &i, at)?;
    let table = body.moving.table.as_ref();
    let table = table.map_or_else(KahluaTableImpl::new_ref, |t| t.to_live());
    let own = i.table.as_ref().map(|t| t.to_live());
    let skeleton = own.map_or(Ok(Object::Nil), |t| hidden(&t, "skeleton"))?;
    let says_true = match &skeleton {
        Object::Boolean(b) => *b,
        Object::String(v) => crate::java::equals_ignore_case("true", &String::from_utf16_lossy(v)),
        _ => false,
    };
    if says_true {
        KahluaTableImpl::rawset(&table, Object::str("skeleton"), Object::str("true"));
    }
    let o = made(body);
    *o.mod_data.borrow_mut() = Some(table.clone());
    let age = match &i.kind {
        ItemKind::Food(f) => f.age,
        _ => 0.0,
    };
    let mut hours = f64::from(age * 24.0f32);
    if let Object::Number(death_age) = hidden(&table, "deathAge")? {
        hours += death_age;
        let initial = initial_item_age(s, &o, &i)? * 24.0f32;
        hours -= f64::from(pz_math::min(hours as f32, initial));
    }
    fields(&o)?.death_time.set((world_age(s) - hours) as f32);
    KahluaTableImpl::rawset(&table, Object::str("deathAge"), Object::Number(hours));
    Ok(o)
}

/// zombie.iso.IsoGridSquare.AddWorldInventoryItem of an animal's corpse (tryAddCorpseToWorld) or of a carried animal;
/// any other item takes the way of `floor_items`
fn add_world_item(
    s: &Rc<JavaStatics>,
    t: &mut KahluaThread,
    cf: &FrameRef,
    n: i32,
) -> Result<i32, Fail> {
    let special = match cf.get(1) {
        Object::Userdata(u) if item_of(&u).is_ok() => read_item(&u, |i| {
            let corpse = i.full_type.eq_ignore_ascii_case("Base.CorpseAnimal");
            Ok((corpse || matches!(i.kind, ItemKind::Animal(_))).then_some(corpse))
        })?
        .map(|corpse| (u, corpse)),
        _ => None,
    };
    let Some((item, corpse)) = special else {
        let f = super::super::floor_items::square_method("AddWorldInventoryItem");
        return f.ok_or_else(npe)?(s, t, cf, n);
    };
    let at = square_xyz(cf)?;
    if corpse {
        let (x, y) = (
            at.0 as f32 + float_arg(cf, 2)?,
            at.1 as f32 + float_arg(cf, 3)?,
        );
        // shortcut: the height of a slope under the corpse is not added; when corpses on stairs matter
        let o = load_corpse(s, &item, [x, y, at.2 as f32])?;
        add_to_square(s, &o)?;
    } else {
        super::inventory::put_down(s, t, &item, at)?;
    }
    // removeFromProcessItems: the item is in no container and updates no more
    let c = item_of(&item)?
        .listed
        .borrow()
        .as_ref()
        .and_then(Weak::upgrade);
    if let Some(c) = c {
        let c: Rc<dyn Userdata> = c;
        super::super::item_place::do_remove_item(&c, &item)?;
    }
    ret(cf, Object::Userdata(item))
}

/// zombie.characters.animals.IsoAnimal.createAnimalFromCorpse
pub fn animal_of(s: &Rc<JavaStatics>, t: &mut KahluaThread, body: &Object) -> Result<Key, Fail> {
    let Object::Userdata(u) = body else {
        return Err(npe());
    };
    let o = map_object(u)?;
    let table = o.mod_data(s)?;
    let kind = KahluaTableImpl::rawget_str(&table, "AnimalType").map_err(Fail::Lua)?;
    let breed = KahluaTableImpl::rawget_str(&table, "AnimalBreed").map_err(Fail::Lua)?;
    let kind = kind.ok_or_else(npe)?;
    let from = with_animal(o, |a| a.clone())?;
    let at = o.at;
    let id = with_live(s, t, |live, cx| {
        let def = cx.defs.get_def(&kind);
        let def = def.ok_or_else(|| format!("java.lang.NullPointerException: no animal {kind}"))?;
        let breed = breed
            .as_deref()
            .and_then(|n| def.get_breed_by_name(n))
            .cloned();
        let env = cx.tick.env;
        let mut a = IsoAnimal::new(at, &kind, breed, false, cx.defs, &env, cx.rand)?;
        a.custom_name = from.custom_name;
        a.skin_texture = from.skin_texture;
        a.full_genome = Default::default();
        for gene in from.genome {
            a.full_genome
                .put(gene.name.clone().unwrap_or_default(), gene);
        }
        a.genetic_disorder = from.genetic_disorder;
        a.data.weight = from.weight;
        Ok(live.insert(a))
    })?;
    // setModData: the same table
    if let Object::Userdata(u) = object(s, id) {
        if let Some(a) = u.as_any().downcast_ref::<AnimalObject>() {
            *a.mod_data.borrow_mut() = Some(table);
        }
    }
    Ok(id)
}

// ---- the parts

/// zombie.characters.animals.AnimalPart
struct PartOf {
    item: Option<String>,
    min_nb: i32,
    max_nb: i32,
    nb: i32,
}

impl PartOf {
    /// `new AnimalPart(KahluaTableImpl)`
    fn new(def: &TableRef) -> Result<Self, Fail> {
        let int = |k| KahluaTableImpl::rawget_int_of(def, k).map_err(Fail::Lua);
        Ok(PartOf {
            item: KahluaTableImpl::rawget_str(def, "item").map_err(Fail::Lua)?,
            min_nb: int("minNb")?,
            max_nb: int("maxNb")?,
            nb: int("nb")?,
        })
    }
}

impl Userdata for PartOf {
    fn class(&self) -> &'static JavaClass {
        class_named(PART)
    }
    fn java_to_string(&self) -> String {
        let hash = super::super::exposed_methods::hash(self);
        format!("{PART}@{hash:x}")
    }
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
}

/// zombie.characters.animals.IsoAnimal.modifyMeat
fn modify(s: &Rc<JavaStatics>, f: &mut FoodSave, size: f32, ratio: f32) -> Result<(), Fail> {
    let next = || draw(s, |r| r.next_float(0.9, 1.1));
    f.hung_change = f.base_hunger * size * ratio * next()?;
    f.base_hunger = super::super::item_state::hunger_change(f);
    f.calories = f.calories * size * ratio * next()?;
    f.lipids = f.lipids * size * ratio * next()?;
    f.proteins = f.proteins * size * ratio * next()?;
    Ok(())
}

/// The arguments of a static method, called on the class or on an instance
fn first(n: i32, count: i32) -> Result<i32, Fail> {
    if n != count && n != count + 1 {
        want_args(n, false, count)?;
    }
    Ok(n - count)
}

pub fn modify_meat(
    s: &Rc<JavaStatics>,
    _: &mut KahluaThread,
    cf: &FrameRef,
    n: i32,
) -> Result<i32, Fail> {
    let i = first(n, 3)?;
    let Object::Userdata(u) = cf.get(i) else {
        return Err(npe());
    };
    let (size, ratio) = (float_arg(cf, i + 1)?, float_arg(cf, i + 2)?);
    item_ops::write(&u, |item| match &mut item.kind {
        ItemKind::Food(f) => modify(s, f, size, ratio),
        _ => Err(npe()),
    })??;
    Ok(0)
}

/// zombie.characters.animals.IsoAnimal.addAnimalPart
pub fn add_animal_part(
    s: &Rc<JavaStatics>,
    t: &mut KahluaThread,
    cf: &FrameRef,
    n: i32,
) -> Result<i32, Fail> {
    let i = first(n, 3)?;
    let (Object::Userdata(part), Object::Userdata(player), Object::Userdata(carcass)) =
        (cf.get(i), cf.get(i + 1), cf.get(i + 2))
    else {
        return Err(npe());
    };
    let part = part.as_any().downcast_ref::<PartOf>().ok_or_else(npe)?;
    let carcass = map_object(&carcass)?;
    let size = with_animal(carcass, |a| a.size)?;
    let mut min_nb = part.min_nb as f32 * size;
    let mut max_nb = part.max_nb as f32 * size;
    let mut nb = part.nb;
    let mut ratio = match hidden(&carcass.mod_data(s)?, "meatRatio")? {
        Object::Number(v) => v as f32,
        _ => return Err(npe()),
    };
    if ratio <= 0.0 {
        ratio = 1.0;
    }
    let kind = part.item.clone().unwrap_or_default();
    let item = create_item(s, t, &kind)?;
    if item.is_some_and(|i| matches!(i.kind, ItemKind::Food(_))) {
        min_nb *= ratio;
        max_nb *= ratio;
    }
    if nb == -1 {
        nb = draw(s, |r| r.next_range(min_nb as i32, max_nb as i32))?;
    }
    if nb < 1 {
        nb = 1;
    }
    let inventory: Rc<dyn Userdata> = as_player(&player)?.inventory.clone();
    for _ in 0..nb {
        let Some(mut item) = create_item(s, t, &kind)? else {
            // ItemContainer.AddItem(null)
            continue;
        };
        if let ItemKind::Food(f) = &mut item.kind {
            modify(s, f, size, ratio)?;
        }
        add_item(s, t, &inventory, &loose_item(item)?)?;
    }
    Ok(0)
}

/// zombie.characters.animals.AnimalPartsDefinitions.getAnimalDef
fn animal_def(s: &Rc<JavaStatics>, kind: &str) -> Result<Option<TableRef>, Fail> {
    let table = |t: &TableRef, k| KahluaTableImpl::rawget_table(t, k).map_err(Fail::Lua);
    let Some(definitions) = table(&s.env()?, "AnimalPartsDefinitions")? else {
        return Ok(None);
    };
    match table(&definitions, "animals")? {
        Some(animals) => table(&animals, kind),
        None => Ok(None),
    }
}

/// zombie.characters.animals.AnimalPartsDefinitions.getDef
fn parts_in(def: Option<TableRef>, name: &str) -> Result<Object, Fail> {
    let mut all = Vec::new();
    let parts = match def {
        Some(def) => KahluaTableImpl::rawget_table(&def, name).map_err(Fail::Lua)?,
        None => None,
    };
    if let Some(parts) = parts {
        for (_, v) in KahluaTableImpl::iterate_snapshot(&parts) {
            let Object::Table(def) = v else {
                return Err(npe());
            };
            all.push(ud(Rc::new(PartOf::new(&def)?)));
        }
    }
    Ok(list(all))
}

pub fn static_method(class: &str, name: &str) -> Option<Imp> {
    Some(match (class, name) {
        // new IsoDeadBody(IsoGameCharacter[, wasCorpseAlready[, bAddToSquareAndWorld]])
        (BODY, "new") => |s, t, cf, n| {
            if !(1..=3).contains(&n) {
                return Err(not_ported("new IsoDeadBody with these arguments"));
            }
            let Object::Userdata(u) = cf.get(0) else {
                return Err(npe());
            };
            let Some(a) = u.as_any().downcast_ref::<AnimalObject>() else {
                return Err(not_ported("new IsoDeadBody of a person"));
            };
            let flag = |i, other| match cf.get(i) {
                Object::Boolean(b) if n > i => b,
                _ => other,
            };
            let (already, add) = (flag(1, false), flag(2, true));
            let body = make(s, t, a.key, already, add)?;
            ret(cf, Object::Userdata(body))
        },
        (PARTS, "getLeather") => |s, _, cf, n| {
            want_args(n, false, 1)?;
            let leather = match animal_def(s, &string_arg_nn(cf, 0)?)? {
                Some(def) => KahluaTableImpl::rawget_str(&def, "leather").map_err(Fail::Lua)?,
                None => None,
            };
            ret_str(cf, leather.as_deref())
        },
        (PARTS, "getAllPartsDef") => |s, _, cf, n| {
            want_args(n, false, 1)?;
            ret(
                cf,
                parts_in(animal_def(s, &string_arg_nn(cf, 0)?)?, "parts")?,
            )
        },
        (PARTS, "getAllBonesDef") => |s, _, cf, n| {
            want_args(n, false, 1)?;
            ret(
                cf,
                parts_in(animal_def(s, &string_arg_nn(cf, 0)?)?, "bones")?,
            )
        },
        _ => return None,
    })
}

fn receiver(cf: &FrameRef) -> Result<Body, Fail> {
    let u = this::<MapObjectObject>(cf)?;
    map_object(&u)?.weak().upgrade().ok_or_else(npe)
}

macro_rules! get {
    ($ret:ident, $f:expr) => {
        |_, _, cf, n| {
            want_args(n, true, 0)?;
            let o = receiver(cf)?;
            let v = with_animal(&o, $f)?;
            $ret(cf, v)
        }
    };
}

/// zombie.iso.objects.IsoDeadBody.changeRotStage
fn change_rot_stage(s: &Rc<JavaStatics>, o: &Body, stage: i32) -> Result<(), Fail> {
    if stage > 4 {
        remove_from_square(s, o);
        return Ok(());
    }
    let at_death = &fields(o)?.animal_rot_stage_at_death;
    with_animal(o, |a| a.rot_stage = a.rot_stage - at_death.get() + stage)?;
    at_death.set(stage);
    tell(s, o)
}

fn body_method(name: &str) -> Option<Imp> {
    Some(match name {
        "isAnimal" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            ret_bool(cf, is_animal(&*receiver(cf)?))
        },
        "isSkeleton" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let o = receiver(cf)?;
            let v = if fields(&o)?.animal.borrow().is_none() {
                fields(&o)?.body().was_skeleton
            } else {
                match hidden(&o.mod_data(s)?, "skeleton")? {
                    Object::String(v) => {
                        crate::java::equals_ignore_case("true", &String::from_utf16_lossy(&v))
                    }
                    _ => false,
                }
            };
            ret_bool(cf, v)
        },
        "isAnimalSkeleton" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            ret_bool(cf, is_animal_skeleton(s, &*receiver(cf)?)?)
        },
        "hasAnimalParts" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let v = hidden(&receiver(cf)?.mod_data(s)?, "parts")?;
            ret_bool(cf, matches!(v, Object::Boolean(true)))
        },
        "isSkinRemoved" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let v = hidden(&receiver(cf)?.mod_data(s)?, "skinned")?;
            ret_bool(cf, matches!(v, Object::Boolean(true)))
        },
        "getAnimalType" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            let o = receiver(cf)?;
            let v = fields(&o)?.animal.borrow().as_ref().map(|a| a.kind.clone());
            ret_str(cf, v.as_deref())
        },
        "getAnimalSize" => get!(ret_float, |a| a.size),
        "getWeight" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            let o = receiver(cf)?;
            // IsoMovingObject's field for a person
            let v = fields(&o)?.animal.borrow().as_ref().map(|a| a.weight);
            ret_float(cf, v.unwrap_or(fields(&o)?.body().moving.weight))
        },
        "getCustomName" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            let o = receiver(cf)?;
            let v = with_animal(&o, |a| a.custom_name.clone()).ok().flatten();
            ret_str(cf, v.as_deref())
        },
        "getCorpseItem" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            let o = receiver(cf)?;
            let v = with_animal(&o, |a| a.corpse_item.clone()).ok().flatten();
            ret_str(cf, v.as_deref())
        },
        "getAnimalGenome" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            let genes = with_animal(&*receiver(cf)?, |a| a.genome.clone())?;
            let all = genes.into_iter().map(super::data::GeneObject::own);
            ret(cf, list(all.map(|g| ud(Rc::new(g))).collect()))
        },
        "getAnimalGeneticDisorder" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            let all = with_animal(&*receiver(cf)?, |a| a.genetic_disorder.clone())?;
            ret(cf, list(all.iter().map(|d| Object::str(d)).collect()))
        },
        "getAnimalVisual" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            let o = receiver(cf)?;
            if fields(&o)?.animal.borrow().is_none() {
                return ret(cf, Object::Nil);
            }
            ret(cf, ud(Rc::new(VisualObject(o))))
        },
        "getBreed" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            ret_str(cf, breed_of(s, &*receiver(cf)?)?.as_deref())
        },
        "getCarcassName" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let o = receiver(cf)?;
            let kind = with_animal(&o, |a| a.kind.clone()).unwrap_or_default();
            let breed = breed_of(s, &o)?.unwrap_or_default();
            let name = if kind.is_empty() || breed.is_empty() {
                String::new()
            } else {
                kind + &breed
            };
            ret_str(cf, Some(&name))
        },
        "getInvIcon" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            let o = receiver(cf)?;
            let skeleton = fields(&o)?.body().skel_inv_icon.clone();
            let icon = with_animal(&o, |a| match a.rot_stage {
                -1 | 0 => a.inv_icon.clone(),
                1 => Some(format!("{}Rotten", a.inv_icon.as_deref().unwrap_or("null"))),
                _ => skeleton,
            });
            ret_str(cf, icon.ok().flatten().as_deref())
        },
        "getPickUpSound" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let o = receiver(cf)?;
            let kind = with_animal(&o, |a| a.kind.clone()).unwrap_or_default();
            let breed = breed_of(s, &o)?;
            let sound = breed_sound(s, &kind, breed.as_deref(), "pick_up_corpse");
            let sound = sound.filter(|v| !crate::java::trim(v).is_empty());
            ret_str(cf, Some(sound.as_deref().unwrap_or("CorpseGrab")))
        },
        "getItem" => |s, t, cf, n| {
            want_args(n, true, 0)?;
            let item = get_item(s, t, &receiver(cf)?)?;
            ret(cf, Object::Userdata(item))
        },
        "changeRotStage" => |s, _, cf, n| {
            want_args(n, true, 1)?;
            change_rot_stage(s, &receiver(cf)?, int_arg(cf, 1)?)?;
            Ok(0)
        },
        "getDeathTime" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            ret_float(cf, fields(&*receiver(cf)?)?.death_time.get())
        },
        "setDeathTime" => |s, _, cf, n| {
            want_args(n, true, 1)?;
            let o = receiver(cf)?;
            fields(&o)?.death_time.set(float_arg(cf, 1)?);
            tell(s, &o)?;
            Ok(0)
        },
        // IsoMovingObject.setX, setY, setZ
        "setX" => |s, _, cf, n| set_position(s, cf, n, 0),
        "setY" => |s, _, cf, n| set_position(s, cf, n, 1),
        "setZ" => |s, _, cf, n| set_position(s, cf, n, 2),
        // IsoObject.setModData: `table`
        "setModData" => |s, _, cf, n| {
            want_args(n, true, 1)?;
            let table = match cf.get(1) {
                Object::Nil => None,
                Object::Table(t) => Some(t),
                o => return Err(type_error("KahluaTable", &o)),
            };
            let o = receiver(cf)?;
            *o.mod_data.borrow_mut() = table;
            tell(s, &o)?;
            Ok(0)
        },
        "isOnHook" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            ret_bool(cf, fields(&*receiver(cf)?)?.on_hook.get())
        },
        "setOnHook" => |_, _, cf, n| {
            want_args(n, true, 1)?;
            let v = super::super::exposed_methods::bool_arg(cf, 1)?;
            fields(&*receiver(cf)?)?.on_hook.set(v);
            Ok(0)
        },
        // the drawing follows the corpse's own state here
        "invalidateCorpse" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            tell(s, &*receiver(cf)?)?;
            Ok(0)
        },
        _ => return None,
    })
}

/// `AnimalDefinitions.getDef(type).getBreedByName(breed).getSound(id).soundName`
pub fn breed_sound(
    s: &Rc<JavaStatics>,
    kind: &str,
    breed: Option<&str>,
    id: &str,
) -> Option<String> {
    let defs = s.state.animals.borrow();
    let def = defs.animal_defs.as_ref()?.get(kind)?;
    let breed = def.get_breed_by_name(breed?)?;
    breed.get_sound(Some(id))?.sound_name.clone()
}

fn square_method(name: &str) -> Option<Imp> {
    fn body_arg(cf: &FrameRef) -> Result<Body, Fail> {
        let Object::Userdata(u) = cf.get(1) else {
            return Err(npe());
        };
        map_object(&u)?.weak().upgrade().ok_or_else(npe)
    }
    Some(match name {
        "AddWorldInventoryItem" => |s, t, cf, n| add_world_item(s, t, cf, n),
        // tryAddCorpseToWorld(item, x, y[, isVisible]). NOT PORTED: one that is not drawn
        "tryAddCorpseToWorld" => |s, _, cf, n| {
            if n != 5 {
                want_args(n, true, 3)?;
            }
            let Object::Userdata(u) = cf.get(1) else {
                return Err(npe());
            };
            let kind = read_item(&u, |i| Ok(i.full_type.clone()))?;
            let person = kind == "Base.CorpseMale" || kind == "Base.CorpseFemale";
            if !person && kind != "Base.CorpseAnimal" {
                return ret(cf, Object::Nil);
            }
            let at = square_xyz(cf)?;
            let (x, y) = (
                at.0 as f32 + float_arg(cf, 2)?,
                at.1 as f32 + float_arg(cf, 3)?,
            );
            let to = [x, y, at.2 as f32];
            let o = if person {
                let i = read_item(&u, |i| Ok(i.clone()))?;
                super::super::corpse_object::made(load_body(s, &i, to)?)
            } else {
                load_corpse(s, &u, to)?
            };
            add_to_square(s, &o)?;
            ret(cf, Object::Userdata(o))
        },
        // addCorpse(body[, bRemote])
        "addCorpse" => |s, _, cf, n| {
            if n != 3 {
                want_args(n, true, 1)?;
            }
            square_xyz(cf)?;
            add_to_square(s, &body_arg(cf)?)?;
            Ok(0)
        },
        "removeCorpse" => |s, t, cf, n| {
            want_args(n, true, 2)?;
            square_xyz(cf)?;
            remove_from_square(s, &*body_arg(cf)?);
            vehicles::Cx { s, t }.trigger("OnContainerUpdate", &[cf.get(0)])?;
            Ok(0)
        },
        // createAnimalCorpseFromItem: `loadCorpseFromByteData(null)`
        "createAnimalCorpseFromItem" => |s, _, cf, n| {
            want_args(n, true, 1)?;
            let Object::Userdata(u) = cf.get(1) else {
                return Err(npe());
            };
            if !read_item(&u, |i| Ok(i.full_type == "Base.CorpseAnimal"))? {
                return ret(cf, Object::Nil);
            }
            ret(cf, Object::Userdata(load_corpse(s, &u, [0.0; 3])?))
        },
        _ => return None,
    })
}

pub fn instance_method(class: &str, name: &str) -> Option<Imp> {
    match (class, name) {
        (BODY, _) => body_method(name),
        (SQUARE, _) => square_method(name),
        (PART, "getItem") => Some(|_, _, cf, n| {
            want_args(n, true, 0)?;
            let u = this::<PartOf>(cf)?;
            let p = u.as_any().downcast_ref::<PartOf>().ok_or_else(npe)?;
            ret_str(cf, p.item.as_deref())
        }),
        (PART, "getMinNb") => Some(|_, _, cf, n| part_number(cf, n, |p| p.min_nb)),
        (PART, "getMaxNb") => Some(|_, _, cf, n| part_number(cf, n, |p| p.max_nb)),
        (PART, "getNb") => Some(|_, _, cf, n| part_number(cf, n, |p| p.nb)),
        // InventoryItem.getDeadBodyObject: the corpse the item was made of; none for a loaded item
        (_, "getDeadBodyObject") if class.starts_with("zombie.inventory.") => {
            Some(|s, _, cf, n| {
                want_args(n, true, 0)?;
                let u = super::super::exposed_inventory_item::item_arg(cf, 0)?;
                let id = super::super::item_place::id_of(&u)?;
                let body = s.state.live_animals.dead_bodies.borrow().get(&id).cloned();
                ret(cf, body.map_or(Object::Nil, |o| Object::Userdata(o)))
            })
        }
        // InventoryItem.getDropSound of an animal's corpse; the others' is item_fields'
        (_, "getDropSound") if class.starts_with("zombie.inventory.") => Some(|s, t, cf, n| {
            want_args(n, true, 0)?;
            let u = super::super::exposed_inventory_item::item_arg(cf, 0)?;
            if let Some(sound) = drop_sound(s, &u)? {
                return ret_str(cf, Some(&sound));
            }
            let class = u.class().name;
            let f = super::super::item_fields::item_method(class, "getDropSound");
            f.ok_or_else(npe)?(s, t, cf, n)
        }),
        _ => None,
    }
}

fn part_number(cf: &FrameRef, n: i32, f: impl Fn(&PartOf) -> i32) -> Result<i32, Fail> {
    want_args(n, true, 0)?;
    let u = this::<PartOf>(cf)?;
    let p = u.as_any().downcast_ref::<PartOf>().ok_or_else(npe)?;
    ret_int(cf, f(p))
}

/// zombie.inventory.InventoryItem.getDropSound, its branch of an animal's corpse
fn drop_sound(s: &Rc<JavaStatics>, item: &Rc<dyn Userdata>) -> Result<Option<String>, Fail> {
    if !read_item(item, |i| {
        Ok(i.full_type.eq_ignore_ascii_case("Base.CorpseAnimal"))
    })? {
        return Ok(None);
    }
    let o = load_corpse(s, item, [0.0; 3])?;
    let kind = with_animal(&o, |a| a.kind.clone())?;
    let breed = breed_of(s, &o)?;
    let own = breed_sound(s, &kind, breed.as_deref(), "put_down_corpse");
    if own.is_some() {
        return Ok(own);
    }
    super::super::container_items::with_script_and_all(s, item, |_, script, _| {
        crate::zombie::inventory::item_picker_roll::script_str(script, "dropSound")
            .map(str::to_string)
    })
}

/// zombie.iso.objects.IsoDeadBody.updateBodies, the animals: updateAnimalRotting of the corpses near the player.
/// `deathAge` is written every time and saved with the next change: the stage follows from the time of death alone.
pub fn update_bodies(s: &Rc<JavaStatics>, t: &mut KahluaThread) -> Result<(), Fail> {
    let removal = vehicles::Cx { s, t }.sandbox_double("HoursForCorpseRemoval")? as f32;
    let all: Vec<Body> = {
        let near = s.state.corpses.borrow();
        near.values()
            .flatten()
            .filter(|o| is_animal(o))
            .cloned()
            .collect()
    };
    let age_now = world_age(s) as f32;
    for o in all {
        let read = o.mod_data_read.take();
        let mut changed = false;
        if removal > 0.0 {
            let table = o.mod_data(s)?;
            o.mod_data_read.set(false);
            let set = |k: &str, v| KahluaTableImpl::rawset(&table, Object::str(k), v);
            let c = fields(&o)?;
            let (died, at_death) = (c.death_time.get(), c.animal_rot_stage_at_death.get());
            set("deathAge", Object::Number(f64::from(age_now - died)));
            let stage = with_animal(&o, |a| {
                a.new_rot_stage(died, at_death, age_now, removal / 4.0f32)
            })?;
            match stage {
                Some(stage) if stage <= 4 => {
                    if stage >= 2 {
                        set("parts", Object::Boolean(false));
                        set("skeleton", Object::Boolean(true));
                    }
                    with_animal(&o, |a| a.rot_stage = stage)?;
                    set("animalRotStage", Object::Number(f64::from(stage)));
                    changed = true;
                }
                Some(_) => {
                    remove_from_square(s, &o);
                    continue;
                }
                None => {}
            }
        }
        // what Lua wrote in the table goes to the save with it
        if changed || read {
            tell(s, &o)?;
        }
    }
    Ok(())
}
