//! zombie.characters.animals.IsoAnimal as a Lua value: one [`AnimalObject`] per live animal, whose methods act on the
//! animal of its key. Same conventions as `exposed_methods`.
//!
//! Known differences: `getAttachmentWorldPos` gives the animal's own place (the attachments of a model are the
//! client's), and `setAttachedItem` keeps nothing. Both are marked PLACEHOLDER below.
use std::cell::RefCell;
use std::rc::{Rc, Weak};

use super::super::exposed_client::Vector3fObject;
use super::super::exposed_doors::{as_player, map_object, player_arg, square_or_nil};
use super::super::exposed_inventory_item::item_arg;
use super::super::exposed_methods::{
    bool_arg, float_arg, hash, int_arg, npe, ret, ret_bool, ret_float, ret_int, ret_str,
    string_arg, string_arg_nn, table_arg, translator_get_text, type_error, ud, want_args,
};
use super::super::exposed_player::IsoPlayerObject;
use super::super::exposer::{class_named, Fail, Imp, JavaEnum, JavaStatics};
use super::super::item_place::{container_of, item_of, not_ported, read_item, values_of};
use super::super::world_object::call;
use super::super::{fluid_container, new_game_player};
use super::data::{GeneObject, PartObject, BEHAVIOR, DATA};
use super::objects::{list, square_at};
use super::{
    env_of, failed, mod_data, object, object_or_nil, on_all, on_animal, thrown, with_live,
};
use crate::java::{double_to_string, float_to_string};
use crate::java_formatter::FormatArg;
use crate::se::krka::kahlua::vm::coroutine::FrameRef;
use crate::se::krka::kahlua::vm::kahlua_thread::KahluaThread;
use crate::se::krka::kahlua::vm::object::{JavaClass, Object, TableRef, Userdata};
use crate::zombie::characters::animals::animal_data::AnimalEnv;
use crate::zombie::characters::animals::iso_animal::IsoAnimal;
use crate::zombie::characters::animals::live::ground::{ItemKey, Key, Who};
use crate::zombie::characters::animals::live::interaction::Shears;
use crate::zombie::characters::animals::live::LiveAnimal;
use crate::zombie::core::math::pz_math;
use crate::zombie::core::skinnedmodel::advancedanimation::animation_variable_source::SlotValue;
use crate::zombie::iso::iso_directions::IsoDirections;

pub const ANIMAL: &str = "zombie.characters.animals.IsoAnimal";
const VISUAL: &str = "zombie.core.skinnedmodel.visual.AnimalVisual";
/// The one player of the session, by its index
pub const PLAYER: i32 = 0;

pub struct AnimalObject {
    pub key: Key,
    /// The live `modData` table, once Lua asked for it
    pub mod_data: RefCell<Option<TableRef>>,
    stats: RefCell<Option<Rc<AnimalStatsObject>>>,
}

impl AnimalObject {
    pub fn new(key: Key) -> Self {
        AnimalObject {
            key,
            mod_data: RefCell::new(None),
            stats: RefCell::new(None),
        }
    }
}

impl Userdata for AnimalObject {
    fn class(&self) -> &'static JavaClass {
        class_named(ANIMAL)
    }
    fn java_to_string(&self) -> String {
        format!("{ANIMAL}@{:x}", hash(self))
    }
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
}

/// The Stats of an animal as a Lua value; `exposed_stats` reads and writes them.
pub struct AnimalStatsObject {
    pub statics: Weak<JavaStatics>,
    pub key: Key,
}

impl Userdata for AnimalStatsObject {
    fn class(&self) -> &'static JavaClass {
        class_named("zombie.characters.Stats")
    }
    fn java_to_string(&self) -> String {
        format!("zombie.characters.Stats@{:x}", hash(self))
    }
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
}

/// An IsoAnimal argument, null included
pub fn arg_or_nil(cf: &FrameRef, i: i32) -> Result<Option<Key>, Fail> {
    match cf.get(i) {
        Object::Nil => Ok(None),
        Object::Userdata(u) => match u.as_any().downcast_ref::<AnimalObject>() {
            Some(o) => Ok(Some(o.key)),
            None => Err(type_error(ANIMAL, &Object::Userdata(u.clone()))),
        },
        o => Err(type_error(ANIMAL, &o)),
    }
}

pub fn arg(cf: &FrameRef, i: i32) -> Result<Key, Fail> {
    arg_or_nil(cf, i)?.ok_or_else(npe)
}

fn key(cf: &FrameRef) -> Result<Key, Fail> {
    arg(cf, 0)
}

/// An IsoGameCharacter argument: an animal, or the player
fn who_arg(cf: &FrameRef, i: i32) -> Result<Option<Who>, Fail> {
    match cf.get(i) {
        Object::Nil => Ok(None),
        Object::Userdata(u) if u.as_any().is::<AnimalObject>() => {
            Ok(Some(Who::Animal(arg(cf, i)?)))
        }
        Object::Userdata(u) if u.as_any().is::<IsoPlayerObject>() => Ok(Some(Who::Player(PLAYER))),
        // AnimalContextMenu's fake attacker: a zombie that is nowhere
        Object::Userdata(_) => Ok(None),
        o => Err(type_error("zombie.characters.IsoGameCharacter", &o)),
    }
}

/// The IsoPlayer argument that must be there
fn a_player(cf: &FrameRef, i: i32) -> Result<Rc<dyn Userdata>, Fail> {
    player_arg(cf, i)?.ok_or_else(npe)
}

/// The Lua value of the player with this index
pub fn player_object(s: &JavaStatics, index: Option<i32>) -> Object {
    let all = s.state.iso_players.borrow();
    let i = index.and_then(|i| usize::try_from(i).ok());
    let p = i.and_then(|i| all.get(i).cloned().flatten());
    p.unwrap_or(Object::Nil)
}

pub fn get_text(s: &Rc<JavaStatics>, key: &str) -> Result<String, Fail> {
    translator_get_text(s, key, &[])
}

/// `Core.getInstance().animalCheat`: no Lua sets it, AnimalContextMenu.cheat is its own field
const ANIMAL_CHEAT: bool = false;

/// zombie.characters.animals.IsoAnimal.getFullName
pub fn full_name(s: &Rc<JavaStatics>, a: &IsoAnimal) -> Result<String, Fail> {
    let wild = if a.wild {
        format!(" ({})", get_text(s, "IGUI_Animal_Wild")?)
    } else {
        String::new()
    };
    if let Some(name) = a.custom_name.as_deref().filter(|n| !n.is_empty()) {
        return Ok(format!("{name}{wild}"));
    }
    let kind = a.kind.as_deref().unwrap_or("null");
    let kind = get_text(s, &format!("IGUI_AnimalType_{kind}"))?;
    let breed = a.data.breed.name.as_deref().unwrap_or("null");
    let breed = get_text(s, &format!("IGUI_Breed_{breed}"))?;
    let args = [FormatArg::Str(breed), FormatArg::Str(kind)];
    let name = translator_get_text(s, "IGUI_AnimalFullName", &args)?;
    Ok(format!("{name}{wild}"))
}

/// zombie.characters.animals.IsoAnimal.getAgeText
pub fn age_text(
    s: &Rc<JavaStatics>,
    a: &IsoAnimal,
    cheat: bool,
    skill: i32,
) -> Result<String, Fail> {
    let (mut key, mut debug) = ("", String::new());
    let days = a.get_days_survived();
    let min_age = a.adef.min_age;
    if a.is_baby() {
        let of_kind =
            |g: &&crate::zombie::characters::animals::animal_definitions::AnimalGrowStage| {
                Some(&g.stage) == a.kind.as_ref()
                    && g.next_stage.as_deref().is_some_and(|n| !n.is_empty())
            };
        if let Some(stage) = a.adef.stages.iter().find(of_kind) {
            let to_grow = a.age_to_grow(stage);
            if days < to_grow / 2 {
                key = "IGUI_Animal_Baby";
                debug = format!("/ {}", to_grow / 2);
            } else {
                key = "IGUI_Animal_Juvenile";
                debug = format!("/ {to_grow}");
            }
            if skill < 4 && !ANIMAL_CHEAT {
                key = "IGUI_Animal_Juvenile";
            }
        }
    } else {
        let delta = a.get_max_age_geriatric() - min_age as f32;
        if days < a.get_min_age_for_baby() {
            key = "IGUI_Animal_JuvenileWeaned";
            debug = format!("/ {}", a.get_min_age_for_baby());
        } else {
            key = "IGUI_Animal_Adolescent";
            debug = format!("/ {}", min_age * 2);
        }
        if days > min_age * 2 {
            key = if a.is_geriatric() {
                "IGUI_Animal_Geriatric"
            } else {
                "IGUI_Animal_Adult"
            };
            debug = format!("/ {}", (delta * 0.8f32) as i32);
        }
        if skill < 4 && !ANIMAL_CHEAT {
            key = "IGUI_Animal_Adult";
        }
    }
    let text = if key.is_empty() {
        String::new()
    } else {
        get_text(s, key)?
    };
    if cheat {
        let hours = double_to_string(a.hours_survived);
        return Ok(format!("{text} ( {days}{debug})({hours} hrs)"));
    }
    Ok(text)
}

/// zombie.characters.animals.IsoAnimal.getHealthText
pub fn health_text(
    s: &Rc<JavaStatics>,
    a: &IsoAnimal,
    cheat: bool,
    skill: i32,
) -> Result<String, Fail> {
    let mut debug = String::new();
    if cheat {
        debug = format!(" ({})", float_to_string(pz_math::round_float(a.health, 2)));
        if a.is_geriatric() {
            debug.push_str(" losing health due to age.");
        }
    }
    let health = f64::from(a.health);
    let mut key = if health > 0.8 {
        "IGUI_Animal_Healthy"
    } else if health > 0.55 {
        "IGUI_Animal_OffColor"
    } else if health > 0.3 {
        "IGUI_Animal_Sickly"
    } else {
        "IGUI_Animal_Dying"
    };
    if skill < 5 {
        key = "IGUI_Animal_Healthy";
        if health < 0.7 {
            key = "IGUI_Animal_Sickly";
        }
    }
    Ok(get_text(s, key)? + &debug)
}

/// `new DecimalFormat("###.##").format`: two decimals at most, half-even, with no 0 before the point
fn two_decimals(v: f32) -> String {
    // Rust rounds the exact value half to even, as DecimalFormat does with a double
    let text = format!("{:.2}", f64::from(v));
    let text = text.trim_end_matches('0').trim_end_matches('.');
    let (sign, digits) = text.strip_prefix('-').map_or(("", text), |d| ("-", d));
    match digits.strip_prefix("0.") {
        Some(fraction) => format!("{sign}.{fraction}"),
        None if digits == "0" => format!("{sign}0"),
        None => text.to_string(),
    }
}

/// zombie.characters.animals.IsoAnimal.getAppearanceText
pub fn appearance_text(s: &Rc<JavaStatics>, a: &LiveAnimal, cheat: bool) -> Result<String, Fail> {
    let level = |v: f32, keys: [&'static str; 3]| {
        let v = f64::from(v);
        if v < 0.3 {
            keys[0]
        } else if v < 0.6 {
            keys[1]
        } else {
            keys[2]
        }
    };
    let hunger = level(
        a.hunger(),
        [
            "IGUI_Animal_WellFed",
            "IGUI_Animal_Underfed",
            "IGUI_Animal_Starving",
        ],
    );
    let thirst = level(
        a.thirst(),
        [
            "IGUI_Animal_FullyWatered",
            "IGUI_Animal_Thirsty",
            "IGUI_Animal_DyingThirst",
        ],
    );
    let debug = if cheat {
        let (hunger, thirst) = (two_decimals(a.hunger()), two_decimals(a.thirst()));
        format!(" ({hunger},{thirst})")
    } else {
        String::new()
    };
    Ok(format!(
        "{}, {}{debug}",
        get_text(s, hunger)?,
        get_text(s, thirst)?
    ))
}

/// Runs a text method on an animal: the translator is asked with the animals lent, which it does not touch.
fn text_of(
    s: &Rc<JavaStatics>,
    key: Key,
    f: impl FnOnce(&LiveAnimal) -> Result<String, Fail>,
) -> Result<String, Fail> {
    on_animal(s, key, |a| f(a))?
}

/// zombie.characters.animals.IsoAnimal.tryLure
pub fn lure(
    s: &Rc<JavaStatics>,
    t: &mut KahluaThread,
    id: Key,
    player: &Rc<dyn Userdata>,
    item: &Rc<dyn Userdata>,
) -> Result<(), Fail> {
    let all = possible_food(s, t, id, player)?;
    let possible = all.iter().any(|u| Rc::ptr_eq(u, item));
    with_live(s, t, |live, cx| live.try_lure(id, PLAYER, possible, cx))?;
    Ok(())
}

/// zombie.characters.animals.IsoAnimal.getAllPossibleFoodFromInv: the items of `getAllFoodsForAnimals` it eats
fn possible_food(
    s: &Rc<JavaStatics>,
    t: &mut KahluaThread,
    animal: Key,
    player: &Rc<dyn Userdata>,
) -> Result<Vec<Rc<dyn Userdata>>, Fail> {
    let me = [Object::Userdata(player.clone())];
    let bag = call(s, t, player.class().name, "getInventory", &me)?;
    let Object::Userdata(bag) = bag else {
        return Err(npe());
    };
    let name = bag.class().name;
    let foods = call(
        s,
        t,
        name,
        "getAllFoodsForAnimals",
        &[Object::Userdata(bag)],
    )?;
    let Object::Userdata(foods) = foods else {
        return Err(npe());
    };
    let foods = foods
        .as_any()
        .downcast_ref::<super::super::exposed_methods::ArrayListObject>()
        .ok_or_else(npe)?;
    let foods = foods.0.borrow().clone();
    let mut keys: Vec<(ItemKey, Option<String>, Rc<dyn Userdata>)> = Vec::new();
    for food in foods {
        let Object::Userdata(u) = food else { continue };
        let milk = read_item(&u, |i| {
            Ok(match &i.kind {
                crate::zombie::inventory::inventory_item::ItemKind::Food(f) => {
                    f.milk.as_ref().map(|m| m.1.clone())
                }
                _ => None,
            })
        })?;
        keys.push((s.state.live_animals.items.key(&u)?, milk, u));
    }
    with_live(s, t, |live, cx| {
        let eats = |(item, milk, _): &(ItemKey, Option<String>, _)| {
            let facts = cx.ground.item(*item, None);
            facts.is_some_and(|f| live.can_be_fed_with(animal, &f, milk.as_deref()))
        };
        Ok(keys.into_iter().filter(eats).map(|(.., u)| u).collect())
    })
}

/// `chr.getFreeInventoryCapacity()`, for a bucket in hand divided by `equippedOrWornEncumbranceMultiplier`
fn milk_capacity(
    s: &Rc<JavaStatics>,
    t: &mut KahluaThread,
    player: &Rc<dyn Userdata>,
    bucket: &Rc<dyn Userdata>,
) -> Result<f32, Fail> {
    let class = player.class().name;
    let me = Object::Userdata(player.clone());
    let free = call(
        s,
        t,
        class,
        "getFreeInventoryCapacity",
        std::slice::from_ref(&me),
    )?;
    let Object::Number(free) = free else {
        return Err(npe());
    };
    let item = Object::Userdata(bucket.clone());
    let is = |o: Object| matches!(o, Object::Boolean(true));
    let worn = is(call(
        s,
        t,
        bucket.class().name,
        "isEquipped",
        std::slice::from_ref(&item),
    )?) || is(call(s, t, class, "isEquippedClothing", &[me, item])?);
    if !worn {
        return Ok(free as f32);
    }
    let globals = crate::se::krka::kahlua::j2se::kahlua_table_impl::KahluaTableImpl::rawget_table(
        &s.env()?,
        "ZomboidGlobals",
    )
    .map_err(Fail::Lua)?
    .ok_or_else(npe)?;
    let key = Object::str("EquippedOrWornEncumbranceMultiplier");
    let by =
        crate::se::krka::kahlua::j2se::kahlua_table_impl::KahluaTableImpl::rawget(&globals, &key)
            .map_err(Fail::Lua)?;
    match by {
        Object::Number(by) => Ok(free as f32 / by as f32),
        _ => Err(npe()),
    }
}

macro_rules! get {
    ($ret:ident, $f:expr) => {
        |s, _, cf, n| {
            want_args(n, true, 0)?;
            let v = on_animal(s, key(cf)?, $f)?;
            $ret(cf, v)
        }
    };
}
macro_rules! get_str {
    ($f:expr) => {
        |s, _, cf, n| {
            want_args(n, true, 0)?;
            let v: Option<String> = on_animal(s, key(cf)?, $f)?;
            ret_str(cf, v.as_deref())
        }
    };
}
macro_rules! set {
    ($arg:ident, $f:expr) => {
        |s, _, cf, n| {
            want_args(n, true, 1)?;
            let v = $arg(cf, 1)?;
            on_animal(s, key(cf)?, |a| $f(a, v))?;
            Ok(0)
        }
    };
}
/// A call without arguments that acts on the world
macro_rules! act {
    ($f:expr) => {
        |s, t, cf, n| {
            want_args(n, true, 0)?;
            let id = key(cf)?;
            with_live(s, t, |live, cx| $f(live, id, cx))?;
            Ok(0)
        }
    };
}

type L<'a> = &'a mut crate::zombie::characters::animals::live::LiveAnimals;
type C<'a, 'b> = &'a mut crate::zombie::characters::animals::live::ground::Cx<'b>;
type A<'a> = &'a mut LiveAnimal;

fn getters(name: &str) -> Option<Imp> {
    Some(match name {
        "getX" => get!(ret_float, |a| a.animal.x),
        "getY" => get!(ret_float, |a| a.animal.y),
        "getZ" => get!(ret_float, |a| a.animal.z),
        "getXi" => get!(ret_int, |a| a.tile().0),
        "getYi" => get!(ret_int, |a| a.tile().1),
        "getZi" => get!(ret_int, |a| a.tile().2),
        "getOnlineID" => get!(ret_int, |a| i32::from(a.animal.online_id)),
        "getAnimalID" => get!(ret_int, |a| a.animal.animal_id),
        "getItemID" => get!(ret_int, |a| a.animal.item_id),
        "getAnimalType" => get_str!(|a| a.animal.kind.clone()),
        "getCustomName" => get_str!(|a| a.animal.custom_name.clone()),
        "GetAnimSetName" => get_str!(|a| a.animal.adef.animset.clone()),
        "getMate" => get_str!(|a| a.animal.adef.mate.clone()),
        "getBabyType" => get_str!(|a| a.animal.adef.baby_type.clone()),
        "getMilkType" => get_str!(|a| a.animal.data.breed.milk_type.clone()),
        "getMilkAnimPreset" => get_str!(|a| a.animal.adef.milk_anim_preset.clone()),
        "getFeedByHandAnim" => get_str!(|a| a.animal.adef.feed_by_hand_anim.clone()),
        "getNextStageAnimalType" => get_str!(|a| a.animal.get_next_stage_animal_type()),
        "getInventoryIconTextureName" => get_str!(|a| {
            let name = a.animal.get_inventory_icon_texture_name();
            name.map(str::to_string)
        }),
        "getTypeAndBreed" => get_str!(|a| {
            let kind = a.animal.kind.clone().unwrap_or_else(|| "null".into());
            Some(kind + a.animal.data.breed.name.as_deref().unwrap_or("null"))
        }),
        "getMigrationGroup" => get_str!(|a| a.animal.migration_group.clone()),
        "isDead" => get!(ret_bool, |a| a.is_dead()),
        "isAlive" => get!(ret_bool, |a| !a.is_dead()),
        "isFemale" => get!(ret_bool, |a| a.animal.female),
        "isBaby" => get!(ret_bool, |a| a.animal.is_baby()),
        "isGeriatric" => get!(ret_bool, |a| a.animal.is_geriatric()),
        "isWild" => get!(ret_bool, |a| a.animal.wild),
        "isInvincible" => get!(ret_bool, |a| a.animal.invincible),
        "isHeld" => get!(ret_bool, |a| a.held_by.is_some()),
        "isOnHook" => get!(ret_bool, |a| a.animal.on_hook),
        "isRoadKill" => get!(ret_bool, |a| a.animal.road_kill),
        "isExistInTheWorld" => get!(ret_bool, |a| a.exists()),
        "isAnimalSitting" => get!(ret_bool, |a| a.is_animal_sitting()),
        "isAnimalEating" => get!(ret_bool, |a| a.is_animal_eating()),
        "isAnimalAttacking" => get!(ret_bool, |a| a.is_animal_attacking()),
        "isAnimalMoving" => get!(ret_bool, |a| a.is_animal_moving()),
        "isLocalPlayer" => get!(ret_bool, |_| true),
        "isAnimal" => get!(ret_bool, |_| true),
        "isOnFire" | "isOnFireNow" => get!(ret_bool, |a| a.on_fire),
        "canBeSheared" => get!(ret_bool, |a| a.animal.can_be_sheared()),
        "canBeMilked" => get!(ret_bool, |a| a.animal.adef.can_be_milked),
        "canBePet" => get!(ret_bool, |a| a.animal.adef.can_be_pet),
        "canBeKilledWithoutWeapon" => {
            get!(ret_bool, |a| { a.animal.adef.can_be_killed_without_weapon })
        }
        "canBeAttached" => get!(ret_bool, |a| a.animal.adef.can_be_attached),
        "canHaveEggs" => get!(ret_bool, |a| a.animal.adef.eggs_per_day > 0),
        "canPoop" => get!(ret_bool, |a| a.animal.adef.dung.is_some()),
        "canRagdoll" => get!(ret_bool, |_| false),
        "hasUdder" => get!(ret_bool, |a| a.animal.adef.udder),
        "haveHappyAnim" => get!(ret_bool, |a| a.animal.adef.happy_anim > 0),
        "haveMatingSeason" => get!(ret_bool, |a| {
            a.animal.adef.mating_period_start != 0 && a.animal.adef.mating_period_end != 0
        }),
        "needHutch" => get!(ret_bool, |a| {
            a.animal
                .adef
                .hutches
                .as_ref()
                .is_some_and(|h| !h.is_empty())
        }),
        "needMom" => get!(ret_bool, |a| a.animal.adef.need_mom),
        "petTimerDone" => get!(ret_bool, |a| a.animal.pet_timer <= 0.0),
        "getPetTimer" => get!(ret_float, |a| a.animal.pet_timer),
        "readyToBeSheared" => get!(ret_bool, |a| a.animal.ready_to_be_sheared()),
        "readyToBeMilked" => get!(ret_bool, |a| a.animal.ready_to_be_milked()),
        "attackOtherMales" => get!(ret_bool, |a| a.attack_other_males()),
        "shouldAnimalStressAboveGround" => {
            get!(ret_bool, |a| { a.should_animal_stress_above_ground() })
        }
        "getHealth" => get!(ret_float, |a| a.animal.health),
        "getStress" => get!(ret_float, |a| a.animal.stress_level),
        "getHunger" => get!(ret_float, |a| a.hunger()),
        "getThirst" => get!(ret_float, |a| a.thirst()),
        "getThirstBoost" => get!(ret_float, |a| a.animal.adef.thirst_boost),
        "getHungerBoost" => get!(ret_float, |a| a.animal.adef.hunger_boost),
        "getAnimalSize" => get!(ret_float, |a| a.animal.data.size),
        "getAnimalOriginalSize" => get!(ret_float, |a| a.animal.data.original_size),
        "getAnimalTrailerSize" => get!(ret_float, |a| a.animal.get_animal_trailer_size()),
        "getMeatRatio" => get!(ret_float, |a| a.animal.get_meat_ratio()),
        "getBloodQuantity" => get!(ret_float, |a| a.animal.get_blood_quantity()),
        "getFeatherNumber" => get!(ret_int, |a| a.animal.get_feather_number()),
        "getAge" => get!(ret_int, |a| a.animal.data.age),
        "getEggsPerDay" => get!(ret_int, |a| a.animal.adef.eggs_per_day),
        "getFertilizedTimeMax" => get!(ret_int, |a| a.animal.adef.fertilized_time_max),
        "getMinAgeForBaby" => get!(ret_int, |a| a.animal.get_min_age_for_baby()),
        "getCurrentClutchSize" => get!(ret_int, |a| a.animal.data.clutch_size),
        "getMinClutchSize" => get!(ret_int, |a| {
            a.animal.clutch_size_bound(a.animal.adef.min_clutch_size)
        }),
        "getMaxClutchSize" => get!(ret_int, |a| {
            a.animal.clutch_size_bound(a.animal.adef.max_clutch_size)
        }),
        "getNestBoxIndex" => get!(ret_int, |a| a.nest_box),
        "getHoursSurvived" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let v = on_animal(s, key(cf)?, |a| a.animal.hours_survived)?;
            ret(cf, Object::Number(v))
        },
        _ => return None,
    })
}

fn setters(name: &str) -> Option<Imp> {
    Some(match name {
        "setHealth" => set!(float_arg, |a: A, v| a.animal.set_health(v)),
        "setX" => set!(float_arg, |a: A, v| {
            a.animal.x = v;
            a.next.0 = v;
        }),
        "setY" => set!(float_arg, |a: A, v| {
            a.animal.y = v;
            a.next.1 = v;
        }),
        "setZ" => set!(float_arg, |a: A, v| a.animal.z = v),
        "setItemID" => set!(int_arg, |a: A, v| a.animal.item_id = v),
        "setAnimalID" => set!(int_arg, |a: A, v| a.animal.animal_id = v),
        "setCustomName" => set!(string_arg, |a: A, v| a.animal.custom_name = v),
        "setFemale" => set!(bool_arg, |a: A, v| a.animal.female = v),
        "setIsInvincible" => set!(bool_arg, |a: A, v| a.animal.invincible = v),
        "setOnHook" => set!(bool_arg, |a: A, v| {
            a.animal.on_hook = v;
            a.set_bool("onhook", v);
        }),
        "setIsRoadKill" => set!(bool_arg, |a: A, v| a.animal.road_kill = v),
        "setDebugStress" => set!(float_arg, |a: A, v| a.animal.stress_level = v),
        "changeStress" => set!(float_arg, |a: A, v| a.animal.change_stress(v)),
        "setOnFire" => set!(bool_arg, |a: A, v| a.on_fire = v),
        "setHitReaction" => set!(string_arg, |a: A, v| a.hit_reaction = v),
        "clearVariable" => set!(string_arg_nn, |a: A, v: String| a.vars.clear(&v)),
        _ => return None,
    })
}

/// What reads or acts on more than the animal
fn others(name: &str) -> Option<Imp> {
    Some(match name {
        "getData" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            part(s, cf, DATA)
        },
        "getBehavior" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            part(s, cf, BEHAVIOR)
        },
        "getAnimalVisual" | "getVisual" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            part(s, cf, VISUAL)
        },
        "getStats" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let id = key(cf)?;
            let Object::Userdata(u) = object(s, id) else {
                return Err(npe());
            };
            let o = u.as_any().downcast_ref::<AnimalObject>().ok_or_else(npe)?;
            let mut stats = o.stats.borrow_mut();
            let stats = stats.get_or_insert_with(|| {
                Rc::new(AnimalStatsObject {
                    statics: Rc::downgrade(s),
                    key: id,
                })
            });
            ret(cf, ud(stats.clone()))
        },
        "getBreed" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let breed = on_animal(s, key(cf)?, |a| a.animal.data.breed.clone())?;
            ret(cf, ud(breed))
        },
        "getModData" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            ret(cf, Object::Table(mod_data(s, key(cf)?)?))
        },
        "hasModData" => {
            |s, _, cf, n| {
                want_args(n, true, 0)?;
                let t = mod_data(s, key(cf)?)?;
                let all = crate::se::krka::kahlua::j2se::kahlua_table_impl::KahluaTableImpl::iterate_snapshot(&t);
                ret_bool(cf, !all.is_empty())
            }
        }
        "setModData" => |s, _, cf, n| {
            // IsoObject.setModData: the table itself
            want_args(n, true, 1)?;
            let table = table_arg(cf, 1)?.ok_or_else(npe)?;
            let Object::Userdata(u) = object(s, key(cf)?) else {
                return Err(npe());
            };
            let o = u.as_any().downcast_ref::<AnimalObject>().ok_or_else(npe)?;
            *o.mod_data.borrow_mut() = Some(table);
            Ok(0)
        },
        "transmitModData" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            key(cf)?;
            Ok(0)
        },
        "getSquare" | "getCurrentSquare" | "getMovingSquare" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let at = on_animal(s, key(cf)?, |a| a.current)?;
            ret(cf, square_or_nil(s, at))
        },
        "setSquare" | "setCurrent" | "setCurrentSquare" | "setMovingSquare" => |s, _, cf, n| {
            want_args(n, true, 1)?;
            let at = square_at(cf, 1)?;
            on_animal(s, key(cf)?, |a| a.current = at)?;
            Ok(0)
        },
        "removeFromSquare" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            on_animal(s, key(cf)?, |a| a.current = None)?;
            Ok(0)
        },
        "getVehicle" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let id = on_animal(s, key(cf)?, |a| a.vehicle)?;
            let id = id.and_then(|i| i16::try_from(i).ok());
            let v = id.and_then(|i| s.state.vehicles.by_id(i));
            ret(cf, v.map_or(Object::Nil, ud))
        },
        "getHutch" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let at = on_animal(s, key(cf)?, |a| a.hutch)?;
            ret(cf, super::hutch::object_at(s, at)?)
        },
        "getContainer" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let id = on_animal(s, key(cf)?, |a| a.animal.animal_id)?;
            let item = super::inventory::item_of_animal(s, id);
            let c = item
                .map(|i| item_of(&i).and_then(container_of))
                .transpose()?;
            ret(cf, c.flatten().map_or(Object::Nil, Object::Userdata))
        },
        "getMother" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let mother = on_animal(s, key(cf)?, |a| a.mother)?;
            ret(cf, object_or_nil(s, mother))
        },
        "setMother" => |s, _, cf, n| {
            want_args(n, true, 1)?;
            let (id, mother) = (key(cf)?, arg(cf, 1)?);
            on_all(s, |live| live.set_mother(id, mother))?;
            Ok(0)
        },
        "getBabies" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let babies = on_animal(s, key(cf)?, |a| a.babies.clone())?;
            match babies {
                Some(all) => ret(cf, list(all.iter().map(|k| object(s, *k)).collect())),
                None => ret(cf, Object::Nil),
            }
        },
        "getDZone" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let zone = on_animal(s, key(cf)?, |a| a.d_zone)?;
            ret(cf, super::zones::object_or_nil(s, zone))
        },
        "getConnectedDZone" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let zones = on_animal(s, key(cf)?, |a| a.connected_d_zone.clone())?;
            let all = zones
                .iter()
                .map(|z| super::zones::object_or_nil(s, Some(*z)));
            ret(cf, list(all.collect()))
        },
        "getRandomSquareInZone" => |s, t, cf, n| {
            want_args(n, true, 0)?;
            let id = key(cf)?;
            let at = with_live(s, t, |live, cx| Ok(live.get_random_square_in_zone(id, cx)))?;
            ret(cf, square_or_nil(s, at))
        },
        "getGeneticDisorder" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let all = on_animal(s, key(cf)?, |a| a.animal.genetic_disorder.clone())?;
            ret(cf, list(all.iter().map(|d| Object::str(d)).collect()))
        },
        "hasGeneticDisorder" => |s, _, cf, n| {
            want_args(n, true, 1)?;
            let name = string_arg_nn(cf, 1)?;
            let has = on_animal(s, key(cf)?, |a| a.animal.has_disorder(&name))?;
            ret_bool(cf, has)
        },
        "copyGeneticDisorder" => |s, _, cf, n| {
            want_args(n, true, 1)?;
            let all = super::data::strings_of(&cf.get(1))?;
            on_animal(s, key(cf)?, |a| a.animal.genetic_disorder = all)?;
            Ok(0)
        },
        "getFullGenome" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            super::data::ret_genome(s, cf, key(cf)?)
        },
        "getFullGenomeList" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let id = key(cf)?;
            let names = on_animal(s, id, |a| {
                let all = a.animal.full_genome.values();
                all.map(|g| g.name.clone().unwrap_or_default())
                    .collect::<Vec<_>>()
            })?;
            let all = names
                .into_iter()
                .map(|name| ud(Rc::new(GeneObject::of(id, name))));
            ret(cf, list(all.collect()))
        },
        "getUsedGene" => |s, _, cf, n| {
            want_args(n, true, 1)?;
            let (id, name) = (key(cf)?, string_arg_nn(cf, 1)?);
            let name = crate::java::to_lower_case(&name);
            let first = on_animal(s, id, |a| {
                a.animal.full_genome.get(&name).map(|g| g.allele1.used)
            })?;
            let allele = first.map(|first| ud(super::data::allele(id, &name, first)));
            ret(cf, allele.unwrap_or(Object::Nil))
        },
        "copyGenome" => |s, _, cf, n| {
            want_args(n, true, 1)?;
            let genes = super::data::genes_of(s, &cf.get(1))?;
            // `new AnimalGene(gene)` draws an id before it takes the other's place in the genome
            let ids = super::draw(s, |r| {
                let all = genes.iter();
                all.map(|_| crate::zombie::characters::animals::animal_gene::AnimalGene::new(r).id)
                    .collect::<Vec<_>>()
            })?;
            on_animal(s, key(cf)?, |a| {
                a.animal.full_genome = Default::default();
                for (mut gene, id) in genes.into_iter().zip(ids) {
                    gene.id = id;
                    let name = gene.name.clone().unwrap_or_default();
                    a.animal.full_genome.put(name, gene);
                }
            })?;
            Ok(0)
        },
        "getFullName" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let name = text_of(s, key(cf)?, |a| full_name(s, &a.animal))?;
            ret_str(cf, Some(&name))
        },
        "getAgeText" => |s, _, cf, n| {
            want_args(n, true, 2)?;
            let (cheat, skill) = (bool_arg(cf, 1)?, int_arg(cf, 2)?);
            let text = text_of(s, key(cf)?, |a| age_text(s, &a.animal, cheat, skill))?;
            ret_str(cf, Some(&text))
        },
        "getHealthText" => |s, _, cf, n| {
            want_args(n, true, 2)?;
            let (cheat, skill) = (bool_arg(cf, 1)?, int_arg(cf, 2)?);
            let text = text_of(s, key(cf)?, |a| health_text(s, &a.animal, cheat, skill))?;
            ret_str(cf, Some(&text))
        },
        "getAppearanceText" => |s, _, cf, n| {
            want_args(n, true, 1)?;
            let cheat = bool_arg(cf, 1)?;
            let text = text_of(s, key(cf)?, |a| appearance_text(s, a, cheat))?;
            ret_str(cf, Some(&text))
        },
        "getStressTxt" => |s, _, cf, n| {
            want_args(n, true, 2)?;
            let (id, cheat, skill) = (key(cf)?, bool_arg(cf, 1)?, int_arg(cf, 2)?);
            on_animal(s, id, |_| ())?;
            let (name, debug) = on_all(s, |live| live.get_stress_txt(id, cheat, skill))?;
            ret_str(cf, Some(&(get_text(s, name)? + &debug)))
        },
        "getInventoryIconTexture" => |s, _, cf, n| {
            // Texture.getSharedTexture(getInventoryIconTextureName())
            want_args(n, true, 0)?;
            let name = on_animal(s, key(cf)?, |a| {
                let name = a.animal.get_inventory_icon_texture_name();
                name.map(str::to_string)
            })?;
            match name {
                Some(name) => ret(cf, super::inventory::texture(s, &name)?),
                None => ret(cf, Object::Nil),
            }
        },
        "getEatTypePossibleFromHand" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let all = on_animal(s, key(cf)?, |a| a.animal.get_eat_type_possible_from_hand())?;
            ret(cf, list(all.iter().map(|k| Object::str(k)).collect()))
        },
        _ => return None,
    })
}

fn part(s: &Rc<JavaStatics>, cf: &FrameRef, class: &'static str) -> Result<i32, Fail> {
    let key = key(cf)?;
    on_animal(s, key, |_| ())?;
    ret(cf, ud(PartObject::of(s, key, class)))
}

/// The methods that move the animal, and those that go with a player
fn actions(name: &str) -> Option<Imp> {
    Some(match name {
        "addToWorld" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let id = key(cf)?;
            on_animal(s, id, |a| {
                if a.current.is_none() {
                    a.current = Some(a.tile());
                }
            })?;
            on_all(s, |live| live.add_to_world(id))?;
            Ok(0)
        },
        "removeFromWorld" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let id = key(cf)?;
            on_all(s, |live| live.remove_from_world(id))?;
            Ok(0)
        },
        "delete" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let id = key(cf)?;
            on_all(s, |live| live.delete(id))?;
            Ok(0)
        },
        "remove" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let id = key(cf)?;
            on_all(s, |live| live.remove(id))?;
            Ok(0)
        },
        "stopAllMovementNow" => act!(|live: L, id, cx: C| {
            live.stop_all_movement_now(id, cx);
            Ok(())
        }),
        "cancelLuring" => act!(|live: L, id, cx: C| {
            live.cancel_luring(id, cx);
            Ok(())
        }),
        "forceWanderNow" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let id = key(cf)?;
            on_all(s, |live| live.force_wander_now(id))?;
            Ok(0)
        },
        "update" => act!(|live: L, id, cx: C| live.update(id, cx)),
        "updateLastTimeSinceUpdate" => act!(|live: L, id, cx: C| {
            let now = cx.tick.env.calendar_millis;
            let a = live.get_mut(id).ok_or("the animal is gone")?;
            a.animal.time_since_last_update = now;
            Ok(())
        }),
        "debugForceEgg" => act!(|live: L, id, cx: C| live.debug_force_egg(id, cx)),
        "debugForceSit" => act!(|live: L, id, cx: C| {
            live.debug_force_sit(id, cx);
            Ok(())
        }),
        "debugRandomIdleAnim" => act!(|live: L, id, cx: C| {
            live.debug_random_idle_anim(id, cx);
            Ok(())
        }),
        "debugRandomHappyAnim" => act!(|live: L, id, cx: C| {
            live.debug_random_happy_anim(id, cx);
            Ok(())
        }),
        "playStressedSound" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let id = key(cf)?;
            on_all(s, |live| live.play_stressed_sound(id))?;
            Ok(0)
        },
        "randomizeAge" => act!(|live: L, id, cx: C| {
            let a = live.get_mut(id).ok_or("the animal is gone")?;
            a.animal.randomize_age(&cx.tick.env, cx.rand)
        }),
        "setMaxSizeDebug" => act!(|live: L, id, cx: C| {
            let a = &mut live.get_mut(id).ok_or("the animal is gone")?.animal;
            let age = a.data.age + a.current_age_to_grow()? - 3;
            a.set_age_debug(age, &cx.tick.env)
        }),
        "setAgeDebug" => |s, t, cf, n| {
            want_args(n, true, 1)?;
            let (id, age) = (key(cf)?, int_arg(cf, 1)?);
            let env = env_of(s, t)?;
            on_animal(s, id, |a| a.animal.set_age_debug(age, &env))?.map_err(thrown)?;
            Ok(0)
        },
        "updateStatsAway" => |s, t, cf, n| {
            want_args(n, true, 1)?;
            let (id, hours) = (key(cf)?, int_arg(cf, 1)?);
            with_live(s, t, |live, cx| live.update_stats_away(id, hours, cx))?;
            Ok(0)
        },
        "debugAgeAway" => |s, t, cf, n| {
            want_args(n, true, 1)?;
            let (id, hours) = (key(cf)?, int_arg(cf, 1)?);
            with_live(s, t, |live, cx| live.debug_age_away(id, hours, cx))?;
            Ok(0)
        },
        "setWild" => |s, _, cf, n| {
            want_args(n, true, 1)?;
            let (id, wild) = (key(cf)?, bool_arg(cf, 1)?);
            on_animal(s, id, |_| ())?;
            // the draw is made with the animal's own generator; both are lent apart
            super::draw(s, |r| on_animal(s, id, |a| a.animal.set_wild(wild, r)))??;
            Ok(0)
        },
        "addBaby" => |s, t, cf, n| {
            want_args(n, true, 0)?;
            let id = key(cf)?;
            let baby = with_live(s, t, |live, cx| live.add_baby(id, cx))?;
            ret(cf, object_or_nil(s, baby))
        },
        "addEgg" => |s, t, cf, n| {
            want_args(n, true, 1)?;
            let (id, meta) = (key(cf)?, bool_arg(cf, 1)?);
            let done = with_live(s, t, |live, cx| live.add_egg(id, meta, cx))?;
            ret_bool(cf, done)
        },
        "isInMatingSeason" => |s, t, cf, n| {
            want_args(n, true, 0)?;
            let env = env_of(s, t)?;
            let v = on_animal(s, key(cf)?, |a| a.animal.is_in_mating_season(&env))?;
            ret_bool(cf, v)
        },
        "canBePutInHutch" => |s, t, cf, n| {
            want_args(n, true, 1)?;
            let hutch = super::hutch::arg(s, t, cf, 1)?;
            let kind = on_all(s, |live| {
                live.hutches.get(&hutch).map(|h| h.def.name.clone())
            })?;
            let kind = kind.ok_or_else(npe)?;
            let v = on_animal(s, key(cf)?, |a| {
                let all = a.animal.adef.hutches.as_ref();
                all.is_some_and(|all| all.contains(&kind))
            })?;
            ret_bool(cf, v)
        },
        "DistTo" | "DistToProper" => |s, _, cf, n| {
            // DistTo(IsoMovingObject) and DistTo(int, int): IsoUtils.DistanceTo
            let id = key(cf)?;
            let me = on_animal(s, id, |a| a.at())?;
            let to = if n == 3 {
                (int_arg(cf, 1)? as f32, int_arg(cf, 2)? as f32)
            } else {
                want_args(n, true, 1)?;
                place_of(s, cf, 1)?
            };
            let (dx, dy) = (to.0 - me.0, to.1 - me.1);
            ret_float(cf, (f64::from(dx * dx + dy * dy)).sqrt() as f32)
        },
        "DistToSquared" => |s, _, cf, n| {
            want_args(n, true, 1)?;
            let me = on_animal(s, key(cf)?, |a| a.at())?;
            let to = place_of(s, cf, 1)?;
            let (dx, dy) = (to.0 - me.0, to.1 - me.1);
            ret_float(cf, dx * dx + dy * dy)
        },
        "faceThisObject" | "faceThisObjectAlt" => |s, _, cf, n| {
            want_args(n, true, 1)?;
            let to = place_of(s, cf, 1)?;
            on_animal(s, key(cf)?, |a| a.face(to))?;
            Ok(0)
        },
        "faceLocation" => |s, _, cf, n| {
            want_args(n, true, 2)?;
            let to = (float_arg(cf, 1)? + 0.5, float_arg(cf, 2)? + 0.5);
            on_animal(s, key(cf)?, |a| a.face(to))?;
            Ok(0)
        },
        "setDir" => |s, _, cf, n| {
            want_args(n, true, 1)?;
            let name = match cf.get(1) {
                Object::Userdata(u) => {
                    let e = u.as_any().downcast_ref::<JavaEnum>();
                    e.map(|e| e.name).ok_or_else(npe)?
                }
                Object::Nil => return Err(npe()),
                o => return Err(type_error("zombie.iso.IsoDirections", &o)),
            };
            let dir = IsoDirections::from_string(name).ok_or_else(npe)?;
            on_animal(s, key(cf)?, |a| a.set_dir(dir))?;
            Ok(0)
        },
        "getDir" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let dir = on_animal(s, key(cf)?, |a| a.animal.dir)?;
            ret(cf, s.field("zombie.iso.IsoDirections", dir.name()))
        },
        "setVariable" => |s, _, cf, n| {
            want_args(n, true, 2)?;
            let name = string_arg_nn(cf, 1)?;
            let value = match cf.get(2) {
                Object::Nil => SlotValue::String(None),
                Object::Boolean(v) => SlotValue::Bool(v),
                Object::Number(v) => SlotValue::Float(v as f32),
                Object::String(v) => SlotValue::String(Some(String::from_utf16_lossy(&v))),
                o => return Err(type_error("java.lang.String", &o)),
            };
            on_animal(s, key(cf)?, |a| a.vars.set(&name, value))?;
            Ok(0)
        },
        "getVariableString" => |s, _, cf, n| {
            want_args(n, true, 1)?;
            let name = string_arg_nn(cf, 1)?;
            let v = on_animal(s, key(cf)?, |a| a.vars.string(&name))?;
            ret_str(cf, Some(&v))
        },
        "getVariableBoolean" => |s, _, cf, n| {
            want_args(n, true, 1)?;
            let name = string_arg_nn(cf, 1)?;
            let v = on_animal(s, key(cf)?, |a| a.vars.bool(&name))?;
            ret_bool(cf, v)
        },
        "getAttachmentWorldPos" => |s, _, cf, n| {
            // PLACEHOLDER: the attachment's bone is the client model's; here its own place
            if n != 2 && n != 3 {
                return Err(not_ported(
                    "IsoGameCharacter.getAttachmentWorldPos with these arguments",
                ));
            }
            string_arg_nn(cf, 1)?;
            let (x, y, z) = on_animal(s, key(cf)?, |a| (a.animal.x, a.animal.y, a.animal.z))?;
            let mut v = crate::org::joml::vector3f::Vector3f::default();
            (v.x, v.y, v.z) = (x, y, z);
            ret(cf, ud(Rc::new(Vector3fObject(RefCell::new(v)))))
        },
        "setAttachedItem" => |s, _, cf, n| {
            // PLACEHOLDER: `attachedItems` of an animal: only drawn
            want_args(n, true, 2)?;
            string_arg_nn(cf, 1)?;
            on_animal(s, key(cf)?, |_| ())?;
            Ok(0)
        },
        "playBreedSound" => |s, t, cf, n| {
            want_args(n, true, 1)?;
            let (animal, id) = (key(cf)?, string_arg(cf, 1)?.unwrap_or_default());
            let instance = super::voices::play_breed_sound(s, t, animal, &id)?;
            ret(cf, Object::Number(instance as f64))
        },
        _ => return None,
    })
}

/// The place of an IsoObject or character argument, as faceThisObject and DistTo take it
pub(in crate::zombie::lua) fn place_of(
    s: &Rc<JavaStatics>,
    cf: &FrameRef,
    i: i32,
) -> Result<(f32, f32), Fail> {
    let Object::Userdata(u) = cf.get(i) else {
        return Err(npe());
    };
    if u.as_any().is::<AnimalObject>() {
        return on_animal(s, arg(cf, i)?, |a| a.at());
    }
    if let Ok(p) = as_player(&u) {
        let p = p.player.borrow();
        return Ok((p.character.moving.x, p.character.moving.y));
    }
    let at = map_object(&u)?.at;
    Ok((at.0 as f32 + 0.5, at.1 as f32 + 0.5))
}

/// The methods of a player's care
fn keeping(name: &str) -> Option<Imp> {
    Some(match name {
        "canBePicked" => |s, t, cf, n| {
            want_args(n, true, 1)?;
            let u = a_player(cf, 1)?;
            let mut is = |name| {
                let v = call(s, t, u.class().name, name, &[Object::Userdata(u.clone())])?;
                Ok::<bool, Fail>(matches!(v, Object::Boolean(true)))
            };
            let cheats = is("isUnlimitedCarry")? || is("isGodMod")?;
            let strength = new_game_player::perk_level(as_player(&u)?, "Strength");
            let v = on_animal(s, key(cf)?, |a| a.can_be_picked(cheats, strength))?;
            ret_bool(cf, v)
        },
        "getAcceptanceLevel" | "getPlayerAcceptance" => |s, t, cf, n| {
            want_args(n, true, 1)?;
            a_player(cf, 1)?;
            let id = key(cf)?;
            let v = with_live(s, t, |live, cx| {
                let p = cx.ground.person(Who::Player(PLAYER)).ok_or("no player")?;
                let a = live.get_mut(id).ok_or("the animal is gone")?;
                Ok(a.animal.get_acceptance_level(p.online_id, cx.rand))
            })?;
            ret_float(cf, v)
        },
        "setDebugAcceptance" => |s, t, cf, n| {
            want_args(n, true, 2)?;
            a_player(cf, 1)?;
            let (id, v) = (key(cf)?, float_arg(cf, 2)?);
            with_live(s, t, |live, cx| {
                let p = cx.ground.person(Who::Player(PLAYER)).ok_or("no player")?;
                let a = live.get_mut(id).ok_or("the animal is gone")?;
                a.animal.set_debug_acceptance(p.online_id, v);
                Ok(())
            })?;
            Ok(0)
        },
        "petAnimal" => |s, t, cf, n| {
            want_args(n, true, 1)?;
            a_player(cf, 1)?;
            let id = key(cf)?;
            with_live(s, t, |live, cx| live.pet_animal(id, PLAYER, cx))?;
            Ok(0)
        },
        "feedFromHand" => |s, t, cf, n| {
            want_args(n, true, 2)?;
            a_player(cf, 1)?;
            let food = s.state.live_animals.items.key(&item_arg(cf, 2)?)?;
            let id = key(cf)?;
            with_live(s, t, |live, cx| live.feed_from_hand(id, PLAYER, food, cx))?;
            Ok(0)
        },
        "getPossibleLuringItems" | "getAllPossibleFoodFromInv" => |s, t, cf, n| {
            want_args(n, true, 1)?;
            let player = a_player(cf, 1)?;
            let all = possible_food(s, t, key(cf)?, &player)?;
            ret(cf, list(all.into_iter().map(Object::Userdata).collect()))
        },
        "tryLure" => |s, t, cf, n| {
            want_args(n, true, 2)?;
            lure(s, t, key(cf)?, &a_player(cf, 1)?, &item_arg(cf, 2)?)?;
            Ok(0)
        },
        "successLure" => |s, _, cf, n| {
            // IsoAnimal.successLure: the player now lures it
            want_args(n, true, 1)?;
            a_player(cf, 1)?;
            on_animal(s, key(cf)?, |a| a.lured_by = Some(PLAYER))?;
            Ok(0)
        },
        "eatFromLured" => |s, t, cf, n| {
            want_args(n, true, 2)?;
            a_player(cf, 1)?;
            let item = match cf.get(2) {
                Object::Nil => None,
                _ => Some(s.state.live_animals.items.key(&item_arg(cf, 2)?)?),
            };
            let id = key(cf)?;
            with_live(s, t, |live, cx| live.eat_from_lured(id, PLAYER, item, cx))?;
            Ok(0)
        },
        "fleeTo" => |s, t, cf, n| {
            want_args(n, true, 1)?;
            let (id, at) = (key(cf)?, square_at(cf, 1)?.ok_or_else(npe)?);
            with_live(s, t, |live, cx| {
                live.flee_to_square(id, at, cx);
                Ok(())
            })?;
            Ok(0)
        },
        "setAttackedBy" => |s, _, cf, n| {
            want_args(n, true, 1)?;
            let who = who_arg(cf, 1)?;
            on_animal(s, key(cf)?, |a| a.attacked_by = who)?;
            Ok(0)
        },
        "killed" => |s, t, cf, n| {
            want_args(n, true, 1)?;
            let (id, who) = (key(cf)?, who_arg(cf, 1)?);
            with_live(s, t, |live, cx| live.killed(id, who, cx))?;
            Ok(0)
        },
        // IsoGameCharacter.die; Kill is part of OnDeath and the body, which the host does
        "die" => |s, t, cf, n| {
            want_args(n, true, 0)?;
            let id = key(cf)?;
            with_live(s, t, |live, _| {
                live.die(id);
                Ok(())
            })?;
            Ok(0)
        },
        "getCurrentStateName" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let name = on_animal(s, key(cf)?, |a| a.state.name())?;
            ret_str(cf, Some(name))
        },
        "setHook" => |s, _, cf, n| {
            want_args(n, true, 1)?;
            let at = match cf.get(1) {
                Object::Nil => None,
                Object::Userdata(u) => Some(map_object(&u)?.at),
                o => return Err(type_error("zombie.iso.IsoButcherHook", &o)),
            };
            on_animal(s, key(cf)?, |a| a.animal.hook_square = at)?;
            Ok(0)
        },
        "reattachBackToHook" => |s, t, cf, n| {
            want_args(n, true, 0)?;
            reattach_back_to_hook(s, t, key(cf)?)?;
            Ok(0)
        },
        "shearAnimal" => |s, t, cf, n| {
            want_args(n, true, 2)?;
            a_player(cf, 1)?;
            let (id, shear) = (key(cf)?, item_arg(cf, 2)?);
            let me = Object::Userdata(shear.clone());
            let class = shear.class().name;
            let lower = call(
                s,
                t,
                class,
                "getConditionLowerNormal",
                std::slice::from_ref(&me),
            )?;
            let Object::Number(lower) = lower else {
                return Err(npe());
            };
            let uses = if class.ends_with(".DrainableComboItem") {
                match call(
                    s,
                    t,
                    class,
                    "getCurrentUsesFloat",
                    std::slice::from_ref(&me),
                )? {
                    Object::Number(v) => Some(v as f32),
                    _ => None,
                }
            } else {
                None
            };
            let broken = read_item(&shear, |i| Ok(i.broken == Some(true) || i.condition <= 0))?;
            let shears = Shears {
                broken,
                uses,
                condition_lower: lower as i32,
            };
            let shorn = with_live(s, t, |live, cx| live.shear_animal(id, PLAYER, shears, cx))?;
            let Some(shorn) = shorn else {
                return ret_bool(cf, false);
            };
            if shorn.condition_lost {
                let condition = read_item(&shear, |i| Ok(i.condition))? - 1;
                let v = Object::Number(f64::from(condition));
                call(s, t, class, "setCondition", &[me.clone(), v])?;
            }
            if shorn.used {
                call(s, t, class, "Use", &[me])?;
            }
            ret_bool(cf, true)
        },
        "milkAnimal" => |s, t, cf, n| {
            want_args(n, true, 2)?;
            let (id, player, bucket) = (key(cf)?, a_player(cf, 1)?, item_arg(cf, 2)?);
            let capacity = milk_capacity(s, t, &player, &bucket)?;
            let live = fluid_container::live_of(s, &bucket)?.ok_or_else(npe)?;
            let full = live.is_full();
            let mut fill = |fluid: &str, amount: f32| {
                let of = |s: &Rc<JavaStatics>| fluid_container::live_of(s, &bucket);
                let text = super::ground::text;
                let before = of(s).map_err(text)?.map_or(0.0, |l| l.amount());
                fluid_container::add_fluid(s, &bucket, fluid, Some(amount)).map_err(text)?;
                Ok(of(s).map_err(text)?.map_or(0.0, |l| l.amount()) - before)
            };
            let done = with_live(s, t, |live, cx| {
                live.milk_animal(id, PLAYER, (capacity, full), &mut fill, cx)
            })?;
            ret(
                cf,
                if done {
                    Object::Userdata(bucket)
                } else {
                    Object::Nil
                },
            )
        },
        "addAnimalPart" => |s, t, cf, n| super::corpse::add_animal_part(s, t, cf, n),
        "modifyMeat" => |s, t, cf, n| super::corpse::modify_meat(s, t, cf, n),
        _ => return None,
    })
}

/// zombie.characters.animals.IsoAnimal.reattachBackToHook
pub fn reattach_back_to_hook(
    s: &Rc<JavaStatics>,
    t: &mut KahluaThread,
    animal: Key,
) -> Result<(), Fail> {
    let (to, here) = on_animal(s, animal, |a| (a.animal.attach_back_to_hook, a.current))?;
    if (to.0, to.1) == (0, 0) || here.is_none() {
        return Ok(());
    }
    if let Some(hook) = super::objects::object_of(s, to, "IsoButcherHook")? {
        super::objects::reattach_animal(s, t, &hook, animal)?;
    }
    Ok(())
}

/// `new IsoAnimal(cell, x, y, z, type, breed[, skeleton])`; the breed by name or by itself
fn new_animal(
    s: &Rc<JavaStatics>,
    t: &mut KahluaThread,
    cf: &FrameRef,
    n: i32,
) -> Result<i32, Fail> {
    if !(5..=7).contains(&n) {
        return Err(not_ported("new IsoAnimal with these arguments"));
    }
    let at = (int_arg(cf, 1)?, int_arg(cf, 2)?, int_arg(cf, 3)?);
    let kind = string_arg_nn(cf, 4)?;
    let breed = if n > 5 { cf.get(5) } else { Object::Nil };
    let skeleton = n > 6 && bool_arg(cf, 6)?;
    let name = match &breed {
        Object::Nil => None,
        Object::String(v) => Some(String::from_utf16_lossy(v)),
        Object::Userdata(u) => {
            use crate::zombie::characters::animals::animal_definitions::AnimalBreed;
            let breed = u.as_any().downcast_ref::<AnimalBreed>();
            breed.ok_or_else(npe)?.name.clone()
        }
        o => return Err(type_error("java.lang.String", o)),
    };
    let id = with_live(s, t, |live, cx| {
        let def = cx.defs.get_def(&kind);
        let def = def.ok_or_else(|| format!("java.lang.NullPointerException: no animal {kind}"))?;
        let breed = name
            .as_deref()
            .and_then(|n| def.get_breed_by_name(n))
            .cloned();
        let env: AnimalEnv = cx.tick.env;
        let a = IsoAnimal::new(at, &kind, breed, skeleton, cx.defs, &env, cx.rand)?;
        let id = live.insert(a);
        if let Some(a) = live.get_mut(id) {
            a.current = cx.ground.loaded(at).then_some(at);
        }
        Ok(id)
    })?;
    ret(cf, object(s, id))
}

/// zombie.Lua.LuaManager.GlobalObject.addAnimal: `new IsoAnimal` of its arguments
pub fn global(name: &str) -> Option<Imp> {
    (name == "addAnimal").then_some(new_animal)
}

pub fn static_method(class: &str, name: &str) -> Option<Imp> {
    Some(match (class, name) {
        (ANIMAL, "new") => |s, t, cf, n| new_animal(s, t, cf, n),
        (ANIMAL, "addAnimalPart") => |s, t, cf, n| super::corpse::add_animal_part(s, t, cf, n),
        (ANIMAL, "modifyMeat") => |s, t, cf, n| super::corpse::modify_meat(s, t, cf, n),
        (ANIMAL, "createAnimalFromCorpse") => |s, t, cf, n| {
            want_args(n, false, 1)?;
            let id = super::corpse::animal_of(s, t, &cf.get(0))?;
            ret(cf, object(s, id))
        },
        _ => return None,
    })
}

pub fn instance_method(class: &str, name: &str) -> Option<Imp> {
    if class != ANIMAL {
        return None;
    }
    getters(name)
        .or_else(|| setters(name))
        .or_else(|| others(name))
        .or_else(|| actions(name))
        .or_else(|| keeping(name))
}

/// The items of a container that are of use to an animal, for the host's own questions
pub fn items_of(s: &Rc<JavaStatics>, c: &Rc<dyn Userdata>) -> Vec<Rc<dyn Userdata>> {
    failed(s, values_of(c)).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::two_decimals;

    #[test]
    fn decimal_format_drops_the_zero_before_the_point() {
        assert_eq!(two_decimals(0.0), "0");
        assert_eq!(two_decimals(0.25), ".25");
        assert_eq!(two_decimals(0.5), ".5");
        assert_eq!(two_decimals(12.0), "12");
    }
}
