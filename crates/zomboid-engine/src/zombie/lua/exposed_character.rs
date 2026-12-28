//! The objects an IsoGameCharacter's fields hold, as Lua values on the session's players[0]: the field's one object
//! (`characterTraits`, `bodyDamage`, `xp`, ...) is one Lua value, made by its getter's first call and kept on the
//! IsoPlayerObject, so the Lua compares it by identity as the original does. Their methods read and write the loaded
//! IsoPlayer; every method not written here is reported as not ported.
use std::rc::{Rc, Weak};

use super::exposed_methods::{
    hash, npe, ret, ret_bool, ret_float, this, type_error, ud, want_args, ArrayListObject,
};
use super::exposed_player::IsoPlayerObject;
use super::exposer::{class_named, Fail, Imp, JavaObject};
use crate::se::krka::kahlua::vm::coroutine::FrameRef;
use crate::se::krka::kahlua::vm::object::{JavaClass, Object, Userdata};
use crate::zombie::scripting::objects::resource_location::ResourceLocation;

pub const CHARACTER_TRAITS: &str = "zombie.characters.traits.CharacterTraits";
pub const SURVIVOR_DESC: &str = "zombie.characters.SurvivorDesc";
pub const SAFETY: &str = "zombie.characters.Safety";
pub const BODY_DAMAGE: &str = "zombie.characters.BodyDamage.BodyDamage";
pub const NUTRITION: &str = "zombie.characters.BodyDamage.Nutrition";
pub const BODY_PART: &str = "zombie.characters.BodyDamage.BodyPart";
const BODY_PART_TYPE: &str = "zombie.characters.BodyDamage.BodyPartType";
const CHARACTER_TRAIT: &str = "zombie.scripting.objects.CharacterTrait";

/// One object a character's field holds: its owner and its Java class.
pub struct PartObject {
    pub owner: Weak<IsoPlayerObject>,
    pub class: &'static str,
    /// which one of a list field's objects (a BodyPart's BodyPartType index); 0 for a field's one object
    pub index: usize,
}

impl Userdata for PartObject {
    fn class(&self) -> &'static JavaClass {
        class_named(self.class)
    }
    /// Object.toString: none of these classes overrides it
    fn java_to_string(&self) -> String {
        format!("{}@{:x}", self.class, hash(self))
    }
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
}

/// The getter of the field whose object is of `class`: the one Lua value of it, made on the first call.
pub fn part(cf: &FrameRef, p: &IsoPlayerObject, class: &'static str) -> super::exposer::Ret {
    ret(cf, part_object(p, class, 0))
}

/// The one Lua value of the `index`th object of `class` the character holds.
pub(super) fn part_object(p: &IsoPlayerObject, class: &'static str, index: usize) -> Object {
    let o = p
        .parts
        .borrow_mut()
        .entry((class, index))
        .or_insert_with(|| {
            let owner = p.inventory.owner.clone();
            Rc::new(PartObject {
                owner,
                class,
                index,
            })
        })
        .clone();
    Object::Userdata(o)
}

/// The receiver's owner, when the receiver is a PartObject of `class`.
pub(super) fn owner(cf: &FrameRef, class: &str) -> Result<Rc<IsoPlayerObject>, Fail> {
    let u = this::<PartObject>(cf)?;
    let o = u.as_any().downcast_ref::<PartObject>().ok_or_else(npe)?;
    if o.class != class {
        return Err(npe());
    }
    o.owner.upgrade().ok_or_else(npe)
}

/// The registry location of a CharacterTrait argument (null: NullPointerException, as the map lookups unbox null).
pub(super) fn trait_arg(cf: &FrameRef, i: i32) -> Result<ResourceLocation, Fail> {
    match cf.get(i) {
        Object::Userdata(u) if u.class().name == CHARACTER_TRAIT => {
            let o = u.as_any().downcast_ref::<JavaObject>().ok_or_else(npe)?;
            ResourceLocation::of(o.id).map_err(|_| npe())
        }
        Object::Nil => Err(npe()),
        o => Err(type_error("CharacterTrait", &o)),
    }
}

/// Runs `f` on a character's `descriptor` when `u` is that field's object (None: `u` is not one). The SurvivorDesc
/// methods (exposed_boot) use it for a character's descriptor as for a descriptor of their own.
pub fn with_descriptor<T>(
    u: &Rc<dyn Userdata>,
    f: impl FnOnce(&mut crate::zombie::characters::survivor_desc::SurvivorDesc) -> T,
) -> Option<Result<T, Fail>> {
    let o = u.as_any().downcast_ref::<PartObject>()?;
    if o.class != SURVIVOR_DESC {
        return None;
    }
    let Some(p) = o.owner.upgrade() else {
        return Some(Err(npe()));
    };
    let mut player = p.player.borrow_mut();
    Some(player.character.descriptor.as_mut().map(f).ok_or_else(npe))
}

pub fn instance_method(class: &str, name: &str) -> Option<Imp> {
    match class {
        CHARACTER_TRAITS => character_traits_method(name),
        PERK => perk_method(name),
        BODY_DAMAGE => body_damage_method(name),
        BODY_PART => body_part_method(name),
        SAFETY => safety_method(name),
        NUTRITION => nutrition_method(name),
        _ => None,
    }
}

/// SandboxOptions.instance's InjurySeverity
fn injury_severity(
    s: &Rc<super::exposer::JavaStatics>,
    thread: &mut crate::se::krka::kahlua::vm::kahlua_thread::KahluaThread,
) -> Result<i32, Fail> {
    let o = super::exposed_methods::sandbox_options_instance(s, thread)?;
    let v = o.0.borrow().get_int("InjurySeverity");
    v.ok_or_else(npe)
}

/// zombie.characters.BodyDamage.Nutrition of the loaded player.
fn nutrition_method(name: &str) -> Option<Imp> {
    macro_rules! read {
        ($cf:expr, $n:expr, $v:ident, $e:expr) => {{
            want_args($n, true, 0)?;
            let p = owner($cf, NUTRITION)?;
            let player = p.player.borrow();
            let $v = &player.nutrition;
            $e
        }};
    }
    Some(match name {
        "getWeight" => |_, _, cf, n| read!(cf, n, v, ret(cf, Object::Number(v.weight))),
        "getCalories" => |_, _, cf, n| read!(cf, n, v, ret_float(cf, v.calories)),
        "getProteins" => |_, _, cf, n| read!(cf, n, v, ret_float(cf, v.proteins)),
        "getLipids" => |_, _, cf, n| read!(cf, n, v, ret_float(cf, v.lipids)),
        "getCarbohydrates" => |_, _, cf, n| read!(cf, n, v, ret_float(cf, v.carbohydrates)),
        "isIncWeight" => |_, _, cf, n| read!(cf, n, v, ret_bool(cf, v.inc_weight)),
        "isIncWeightLot" => |_, _, cf, n| read!(cf, n, v, ret_bool(cf, v.inc_weight_lot)),
        "isDecWeight" => |_, _, cf, n| read!(cf, n, v, ret_bool(cf, v.dec_weight)),
        _ => return None,
    })
}

/// The static methods this module owns.
pub fn static_method(class: &str, name: &str) -> Option<Imp> {
    Some(match (class, name) {
        // PerkFactory.getPerk(Perk): `return perk`
        ("zombie.characters.skills.PerkFactory", "getPerk") => |_, _, cf, n| {
            super::exposed_client::static_args(n, 1)?;
            match cf.get(0) {
                o @ (Object::Nil | Object::Userdata(_)) => {
                    if let Object::Userdata(u) = &o {
                        if u.class().name != PERK {
                            return Err(type_error("Perk", &o));
                        }
                    }
                    ret(cf, o)
                }
                o => Err(type_error("Perk", &o)),
            }
        },
        // BodyPartType.FromIndex(int): `values[index]`, MAX out of range
        (BODY_PART_TYPE, "FromIndex") => |s, _, cf, n| {
            super::exposed_client::static_args(n, 1)?;
            let i = super::exposed_methods::int_arg(cf, 0)?;
            ret(cf, body_part_type(s, bpt::from_index(i)))
        },
        // BodyPartType.ToIndex(BodyPartType): the ordinal, 0 for null
        (BODY_PART_TYPE, "ToIndex") => |_, _, cf, n| {
            super::exposed_client::static_args(n, 1)?;
            let i = match cf.get(0) {
                Object::Nil => 0,
                o => body_part_type_arg(&o)? as i32,
            };
            super::exposed_methods::ret_int(cf, i)
        },
        // BodyPartType.ToString(BodyPartType): `name`, MAX's for null
        (BODY_PART_TYPE, "ToString") => |_, _, cf, n| {
            super::exposed_client::static_args(n, 1)?;
            let i = match cf.get(0) {
                Object::Nil => bpt::MAX,
                o => body_part_type_arg(&o)?,
            };
            super::exposed_methods::ret_str(cf, Some(bpt::BODY_PART_TYPES[i.min(bpt::MAX)].0))
        },
        // BodyPartType.FromString(String)
        (BODY_PART_TYPE, "FromString") => |s, _, cf, n| {
            super::exposed_client::static_args(n, 1)?;
            let v = super::exposed_methods::string_arg(cf, 0)?;
            // StringUtils.equalsIgnoreCase(name, null) is false for every part
            let i = v.as_deref().map_or(bpt::MAX, bpt::from_string);
            ret(cf, body_part_type(s, i))
        },
        // BodyPartType.getDisplayName(BodyPartType): Translator.getText(displayNameKey), MAX's for null
        (BODY_PART_TYPE, "getDisplayName") => |s, _, cf, n| {
            super::exposed_client::static_args(n, 1)?;
            let i = match cf.get(0) {
                Object::Nil => bpt::MAX,
                o => body_part_type_arg(&o)?,
            };
            let key = bpt::DISPLAY_NAME_KEYS[i.min(bpt::MAX)];
            let text = super::exposed_methods::translator_get_text(s, key, &[])?;
            super::exposed_methods::ret_str(cf, Some(&text))
        },
        _ => return None,
    })
}

use crate::zombie::characters::body_damage::body_part_type as bpt;

/// The BodyPartType constant of ordinal `i` (MAX for 17).
fn body_part_type(s: &Rc<super::exposer::JavaStatics>, i: usize) -> Object {
    let name = if i >= bpt::MAX {
        "MAX"
    } else {
        bpt::BODY_PART_TYPES[i].0
    };
    s.field(BODY_PART_TYPE, name)
}

/// A BodyPartType argument's ordinal (null: NullPointerException).
pub(super) fn body_part_type_arg(o: &Object) -> Result<usize, Fail> {
    match o {
        Object::Userdata(u) if u.class().name == BODY_PART_TYPE => u
            .as_any()
            .downcast_ref::<super::exposer::JavaEnum>()
            .and_then(|e| usize::try_from(e.ordinal).ok())
            .ok_or_else(npe),
        Object::Nil => Err(npe()),
        o => Err(type_error("BodyPartType", o)),
    }
}

/// The receiver's owner and index, when the receiver is a PartObject of `class`.
pub(super) fn owner_index(
    cf: &FrameRef,
    class: &str,
) -> Result<(Rc<IsoPlayerObject>, usize), Fail> {
    let u = this::<PartObject>(cf)?;
    let o = u.as_any().downcast_ref::<PartObject>().ok_or_else(npe)?;
    if o.class != class {
        return Err(npe());
    }
    Ok((o.owner.upgrade().ok_or_else(npe)?, o.index))
}

fn body_damage_method(name: &str) -> Option<Imp> {
    use super::exposed_methods::ret_float;
    Some(match name {
        // BodyDamage.getBodyPart(BodyPartType): `bodyParts.get(BodyPartType.ToIndex(type))` (one object per part)
        "getBodyPart" => |_, _, cf, n| {
            want_args(n, true, 1)?;
            let p = owner(cf, BODY_DAMAGE)?;
            let i = match cf.get(1) {
                Object::Nil => 0,
                o => body_part_type_arg(&o)?,
            };
            if i >= p.player.borrow().character.body_damage.body_parts.len() {
                return Err(Fail::Lua(
                    crate::se::krka::kahlua::vm::object::Throwable::runtime(format!(
                        "java.lang.IndexOutOfBoundsException: Index {i} out of bounds for length {}",
                        bpt::MAX
                    )),
                ));
            }
            ret(cf, part_object(&p, BODY_PART, i))
        },
        "JustTookPill" => |s, thread, cf, n| {
            want_args(n, true, 1)?;
            let p = owner(cf, BODY_DAMAGE)?;
            let pill = super::exposed_inventory_item::item_arg(cf, 1)?;
            super::drink::just_took_pill(s, thread, &p, &pill)?;
            Ok(0)
        },
        // BodyDamage.getBodyParts: the `bodyParts` ArrayList. PLACEHOLDER in identity: a new list of the same
        // BodyPart objects on each call (the original returns its one field)
        "getBodyParts" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            let p = owner(cf, BODY_DAMAGE)?;
            let len = p.player.borrow().character.body_damage.body_parts.len();
            let v = (0..len).map(|i| part_object(&p, BODY_PART, i)).collect();
            ret(cf, ud(Rc::new(ArrayListObject(std::cell::RefCell::new(v)))))
        },
        // BodyDamage.getHealth: getOverallBodyHealth; getOverallBodyHealth: `overallBodyHealth`
        "getHealthFromFoodTimer" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            let p = owner(cf, BODY_DAMAGE)?;
            let v = p
                .player
                .borrow()
                .character
                .body_damage
                .health_from_food_timer;
            ret_float(cf, v)
        },
        "getPainReduction" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            let p = owner(cf, BODY_DAMAGE)?;
            let v = p.player.borrow().character.body_damage.pain_reduction;
            ret_float(cf, v)
        },
        "getColdReduction" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            let p = owner(cf, BODY_DAMAGE)?;
            let v = p.player.borrow().character.body_damage.cold_reduction;
            ret_float(cf, v)
        },
        // BodyDamage.ReduceGeneralHealth: a sleeper almost dead is woken first (IsoGameCharacter.forceAwake)
        "ReduceGeneralHealth" => |_, _, cf, n| {
            want_args(n, true, 1)?;
            let (p, v) = (
                owner(cf, BODY_DAMAGE)?,
                super::exposed_methods::float_arg(cf, 1)?,
            );
            let mut player = p.player.borrow_mut();
            let c = &mut player.character;
            if c.body_damage.overall_body_health <= 10.0 && c.asleep {
                p.sleep.state.borrow_mut().force_wake_up = true;
            }
            c.body_damage.reduce_health_of_all_parts(v);
            Ok(0)
        },
        "getHealth" | "getOverallBodyHealth" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            let p = owner(cf, BODY_DAMAGE)?;
            let v = p.player.borrow().character.body_damage.overall_body_health;
            ret_float(cf, v)
        },
        _ => return None,
    })
}

/// A BodyPart getter that returns one of the part's fields.
macro_rules! bp_getter {
    ($ret:ident, $f:expr) => {
        |_, _, cf, n| {
            want_args(n, true, 0)?;
            let (p, i) = owner_index(cf, BODY_PART)?;
            let v = {
                let player = p.player.borrow();
                let bp = player
                    .character
                    .body_damage
                    .body_parts
                    .get(i)
                    .ok_or_else(npe)?;
                #[allow(clippy::redundant_closure_call)]
                ($f)(bp)
            };
            super::exposed_methods::$ret(cf, v)
        }
    };
}

type Bp = crate::zombie::characters::body_damage::body_part::BodyPart;

fn body_part_method(name: &str) -> Option<Imp> {
    Some(match name {
        // BodyPart.getType: `type`
        "getType" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let (_, i) = owner_index(cf, BODY_PART)?;
            ret(cf, body_part_type(s, i))
        },
        // BodyPart.getIndex: BodyPartType.ToIndex(type)
        "getIndex" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            let (_, i) = owner_index(cf, BODY_PART)?;
            super::exposed_methods::ret_int(cf, i as i32)
        },
        // the BodyPart getters of single fields
        // BodyPart.getPain: with SandboxOptions.damageModel InjurySeverity
        "getPain" => |s, t, cf, n| {
            want_args(n, true, 0)?;
            let severity = injury_severity(s, t)?;
            let (p, i) = owner_index(cf, BODY_PART)?;
            let v = {
                let player = p.player.borrow();
                let parts = &player.character.body_damage.body_parts;
                parts.get(i).ok_or_else(npe)?.get_pain(severity)
            };
            ret_float(cf, v)
        },
        "getHealth" => bp_getter!(ret_float, |b: &Bp| b.health),
        "bandaged" => bp_getter!(ret_bool, |b: &Bp| b.bandaged),
        "bitten" => bp_getter!(ret_bool, |b: &Bp| b.bitten),
        "bleeding" => bp_getter!(ret_bool, |b: &Bp| b.bleeding),
        "scratched" => bp_getter!(ret_bool, |b: &Bp| b.scratched),
        "stitched" => bp_getter!(ret_bool, |b: &Bp| b.stitched),
        "deepWounded" => bp_getter!(ret_bool, |b: &Bp| b.deep_wounded),
        "isCut" => bp_getter!(ret_bool, |b: &Bp| b.cut),
        "IsInfected" => bp_getter!(ret_bool, |b: &Bp| b.is_infected),
        "IsFakeInfected" => bp_getter!(ret_bool, |b: &Bp| b.is_fake_infected),
        "isInfectedWound" => bp_getter!(ret_bool, |b: &Bp| b.infected_wound),
        "isSplint" => bp_getter!(ret_bool, |b: &Bp| b.splint),
        "haveGlass" => bp_getter!(ret_bool, |b: &Bp| b.have_glass),
        "haveBullet" => bp_getter!(ret_bool, |b: &Bp| b.have_bullet),
        "isNeedBurnWash" => bp_getter!(ret_bool, |b: &Bp| b.need_burn_wash),
        // isBandageDirty: `getBandageLife() <= 0.0F`
        "isBandageDirty" => bp_getter!(ret_bool, |b: &Bp| b.bandage_life <= 0.0),
        "getBandageLife" => bp_getter!(ret_float, |b: &Bp| b.bandage_life),
        "getScratchTime" => bp_getter!(ret_float, |b: &Bp| b.scratch_time),
        "getBiteTime" => bp_getter!(ret_float, |b: &Bp| b.bite_time),
        "getDeepWoundTime" => bp_getter!(ret_float, |b: &Bp| b.deep_wound_time),
        "getFractureTime" => bp_getter!(ret_float, |b: &Bp| b.fracture_time),
        "getSplintFactor" => bp_getter!(ret_float, |b: &Bp| b.splint_factor),
        "getBurnTime" => bp_getter!(ret_float, |b: &Bp| b.burn_time),
        "getCutTime" => bp_getter!(ret_float, |b: &Bp| b.cut_time),
        "getWoundInfectionLevel" => bp_getter!(ret_float, |b: &Bp| b.wound_infection_level),
        "getStiffness" => bp_getter!(ret_float, |b: &Bp| b.stiffness),
        "getBleedingTime" => bp_getter!(ret_float, |b: &Bp| b.bleeding_time),
        "getAdditionalPain" => bp_getter!(ret_float, |b: &Bp| b.additional_pain),
        "getStitchTime" => bp_getter!(ret_float, |b: &Bp| b.stitch_time),
        "getPlantainFactor" => bp_getter!(ret_float, |b: &Bp| b.plantain_factor),
        "getComfreyFactor" => bp_getter!(ret_float, |b: &Bp| b.comfrey_factor),
        "getGarlicFactor" => bp_getter!(ret_float, |b: &Bp| b.garlic_factor),
        "getAlcoholLevel" => bp_getter!(ret_float, |b: &Bp| b.alcohol_level),
        "getWetness" => bp_getter!(ret_float, |b: &Bp| b.wetness),
        _ => return None,
    })
}

/// Runs `f` on the receiver Safety.
fn with_safety<T>(
    cf: &FrameRef,
    f: impl FnOnce(&mut crate::zombie::characters::safety::Safety) -> T,
) -> Result<T, Fail> {
    let p = owner(cf, SAFETY)?;
    let mut player = p.player.borrow_mut();
    Ok(f(&mut player.character.safety))
}

/// zombie.characters.Safety's getters and setters (isToggleAllowed / toggleSafety read the server options and
/// the non-PvP zones: not ported).
fn safety_method(name: &str) -> Option<Imp> {
    use super::exposed_methods::{bool_arg, float_arg, ret_bool, ret_float};
    Some(match name {
        "isEnabled" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            let v = with_safety(cf, |s| s.enabled)?;
            ret_bool(cf, v)
        },
        "setEnabled" => |_, _, cf, n| {
            want_args(n, true, 1)?;
            let v = bool_arg(cf, 1)?;
            with_safety(cf, |s| s.enabled = v)?;
            Ok(0)
        },
        "isLast" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            let v = with_safety(cf, |s| s.last)?;
            ret_bool(cf, v)
        },
        "setLast" => |_, _, cf, n| {
            want_args(n, true, 1)?;
            let v = bool_arg(cf, 1)?;
            with_safety(cf, |s| s.last = v)?;
            Ok(0)
        },
        "getCooldown" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            let v = with_safety(cf, |s| s.cooldown)?;
            ret_float(cf, v)
        },
        "setCooldown" => |_, _, cf, n| {
            want_args(n, true, 1)?;
            let v = float_arg(cf, 1)?;
            with_safety(cf, |s| s.cooldown = v)?;
            Ok(0)
        },
        "getToggle" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            let v = with_safety(cf, |s| s.toggle)?;
            ret_float(cf, v)
        },
        "setToggle" => |_, _, cf, n| {
            want_args(n, true, 1)?;
            let v = float_arg(cf, 1)?;
            with_safety(cf, |s| s.toggle = v)?;
            Ok(0)
        },
        // Safety.getCharacter: `character`
        "getCharacter" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            let p = owner(cf, SAFETY)?;
            ret(cf, Object::Userdata(p))
        },
        "getDescription" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            let v = with_safety(cf, |s| s.get_description())?;
            super::exposed_methods::ret_str(cf, Some(&v))
        },
        _ => return None,
    })
}

const PERK: &str = "zombie.characters.skills.PerkFactory$Perk";
const PERKS: &str = "zombie.characters.skills.PerkFactory$Perks";

/// The receiver Perk's id (a PerkFactory.Perks constant).
fn perk_id(cf: &FrameRef) -> Result<&'static str, Fail> {
    match cf.get(0) {
        Object::Userdata(u) if u.class().name == PERK => {
            Ok(u.as_any().downcast_ref::<JavaObject>().ok_or_else(npe)?.id)
        }
        o => Err(type_error("Perk", &o)),
    }
}

/// The receiver Perk after PerkFactory.init (the client's shared PerkFactory): its AddPerk entry, None for the
/// constants init never adds (None, MAX, ...), which keep the constructor's values (`parent` Perks.None, `name` the
/// id, the xp thresholds 0, `passiv` false).
fn with_perk<T>(
    s: &Rc<super::exposer::JavaStatics>,
    cf: &FrameRef,
    f: impl FnOnce(&'static str, Option<&crate::zombie::characters::skills::perk_factory::Perk>) -> T,
) -> Result<T, Fail> {
    let id = perk_id(cf)?;
    let client = s.state.client.borrow().clone();
    let shared = client.as_ref().and_then(|c| c.shared.get());
    Ok(f(
        id,
        shared.and_then(|sh| sh.perks.perk_list.iter().find(|p| p.id == id)),
    ))
}

/// PerkFactory.Perk.getXpForLevel: `xp1`..`xp10` for levels 1 to 10, -1 otherwise.
fn xp_for_level(
    p: Option<&crate::zombie::characters::skills::perk_factory::Perk>,
    level: i32,
) -> f32 {
    if (1..=10).contains(&level) {
        p.map_or(0, |p| p.xp[(level - 1) as usize]) as f32
    } else {
        -1.0
    }
}

/// PerkFactory.Perk.getTotalXpForLevel: the sum, as an int, of getXpForLevel(1..level) other than -1
pub(super) fn total_xp_for_level(
    p: Option<&crate::zombie::characters::skills::perk_factory::Perk>,
    level: i32,
) -> f32 {
    let mut total = 0i32;
    for i in 1..=level {
        let xp = xp_for_level(p, i);
        if xp != -1.0 {
            total = (total as f32 + xp) as i32;
        }
    }
    total as f32
}

/// A PerkFactory.Perk's `xp<level>`, an int.
fn perk_xp(
    s: &Rc<super::exposer::JavaStatics>,
    cf: &FrameRef,
    n: i32,
    level: i32,
) -> super::exposer::Ret {
    want_args(n, true, 0)?;
    let v = with_perk(s, cf, |_, p| xp_for_level(p, level))?;
    super::exposed_methods::ret_int(cf, v as i32)
}

fn perk_method(name: &str) -> Option<Imp> {
    use super::exposed_methods::{int_arg, ret_float, ret_str};
    Some(match name {
        // PerkFactory.Perk.getId / toString: `id`
        "getId" | "toString" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            let id = perk_id(cf)?;
            ret_str(cf, Some(id))
        },
        // PerkFactory.Perk.getType: `this`
        "getType" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            perk_id(cf)?;
            let me = cf.get(0);
            ret(cf, me)
        },
        // PerkFactory.Perk.getParent: `parent` (AddPerk's parent; Perks.None from the field's initialiser)
        "getParent" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let parent = with_perk(s, cf, |_, p| p.map_or("None", |p| p.parent))?;
            ret(cf, s.field(PERKS, parent))
        },
        // PerkFactory.Perk.getName: `name` (init's translated `IGUI_perks_` text, the id before)
        "getName" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let name = with_perk(s, cf, |id, p| p.map_or(id.to_string(), |p| p.name.clone()))?;
            ret_str(cf, Some(&name))
        },
        // PerkFactory.Perk.isPassiv: `passiv`
        "isPassiv" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let v = with_perk(s, cf, |_, p| p.is_some_and(|p| p.passiv))?;
            ret_bool(cf, v)
        },
        // PerkFactory.Perk.getXp1..getXp10: the XP of each level
        "getXp1" => |s, _, cf, n| perk_xp(s, cf, n, 1),
        "getXp2" => |s, _, cf, n| perk_xp(s, cf, n, 2),
        "getXp3" => |s, _, cf, n| perk_xp(s, cf, n, 3),
        "getXp4" => |s, _, cf, n| perk_xp(s, cf, n, 4),
        "getXp5" => |s, _, cf, n| perk_xp(s, cf, n, 5),
        "getXp6" => |s, _, cf, n| perk_xp(s, cf, n, 6),
        "getXp7" => |s, _, cf, n| perk_xp(s, cf, n, 7),
        "getXp8" => |s, _, cf, n| perk_xp(s, cf, n, 8),
        "getXp9" => |s, _, cf, n| perk_xp(s, cf, n, 9),
        "getXp10" => |s, _, cf, n| perk_xp(s, cf, n, 10),
        // PerkFactory.Perk.getXpForLevel(int)
        "getXpForLevel" => |s, _, cf, n| {
            want_args(n, true, 1)?;
            let level = int_arg(cf, 1)?;
            let v = with_perk(s, cf, |_, p| xp_for_level(p, level))?;
            ret_float(cf, v)
        },
        // PerkFactory.Perk.getTotalXpForLevel(int)
        "getTotalXpForLevel" => |s, _, cf, n| {
            want_args(n, true, 1)?;
            let level = int_arg(cf, 1)?;
            let v = with_perk(s, cf, |_, p| total_xp_for_level(p, level))?;
            ret_float(cf, v)
        },
        _ => return None,
    })
}

fn character_traits_method(name: &str) -> Option<Imp> {
    Some(match name {
        // CharacterTraits.getKnownTraits: `new ArrayList<>(this.knownTraits)`, the CharacterTrait constants in the
        // order they were added (CharacterTraits.load adds them in the saved order)
        "getKnownTraits" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let p = owner(cf, CHARACTER_TRAITS)?;
            let known = p.player.borrow().character.traits.known_traits.clone();
            let v = known
                .iter()
                .map(|l| super::exposed_definitions::registry_constant(s, CHARACTER_TRAIT, l))
                .collect();
            ret(cf, ud(Rc::new(ArrayListObject(std::cell::RefCell::new(v)))))
        },
        // CharacterTraits.get: `this.traits.get(characterTrait)` (every registered trait is a key, false until set)
        "get" => |_, _, cf, n| {
            want_args(n, true, 1)?;
            let p = owner(cf, CHARACTER_TRAITS)?;
            let l = trait_arg(cf, 1)?;
            let v = p.player.borrow().character.traits.get(&l);
            ret_bool(cf, v)
        },
        _ => return None,
    })
}
