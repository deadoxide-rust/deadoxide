//! What hangs on an animal as Lua values: zombie.characters.animals.datas.AnimalData, BaseAnimalBehavior and
//! AnimalVisual (a [`PartObject`] each), AnimalGene and AnimalAllele. NOT PORTED: `getDebugBehaviorString`.
use std::cell::RefCell;
use std::rc::Rc;

use super::super::exposed_doors::player_arg;
use super::super::exposed_methods::{
    bool_arg, float_arg, hash, int_arg, npe, ret, ret_bool, ret_float, ret_int, ret_str,
    string_arg, this, type_error, ud, want_args, ArrayListObject,
};
use super::super::exposer::{class_named, Fail, Imp, JavaStatics};
use super::animal::{player_object, PLAYER};
use super::{env_of, on_all, on_animal, with_live};
use crate::se::krka::kahlua::vm::coroutine::FrameRef;
use crate::se::krka::kahlua::vm::object::{JavaClass, Object, Userdata};
use crate::zombie::characters::animals::animal_allele::AnimalAllele;
use crate::zombie::characters::animals::animal_data::AnimalEnv;
use crate::zombie::characters::animals::animal_gene::{AnimalGene, FullGenome};
use crate::zombie::characters::animals::iso_animal::IsoAnimal;
use crate::zombie::characters::animals::live::ground::{Key, Who};
use crate::zombie::characters::animals::live::LiveAnimal;

pub const DATA: &str = "zombie.characters.animals.datas.AnimalData";
pub const BEHAVIOR: &str = "zombie.characters.animals.behavior.BaseAnimalBehavior";
const VISUAL: &str = "zombie.core.skinnedmodel.visual.AnimalVisual";
const GENE: &str = "zombie.characters.animals.AnimalGene";
const ALLELE: &str = "zombie.characters.animals.AnimalAllele";

/// `getData()`, `getBehavior()` or `getAnimalVisual()` of an animal.
/// shortcut: a new Lua value each call where Java gives the same object; keep one per animal once a script compares
/// or keys by them.
pub struct PartObject {
    key: Key,
    class: &'static str,
}

impl PartObject {
    pub fn of(_: &JavaStatics, key: Key, class: &'static str) -> Rc<Self> {
        Rc::new(PartObject { key, class })
    }
}

impl Userdata for PartObject {
    fn class(&self) -> &'static JavaClass {
        class_named(self.class)
    }
    fn java_to_string(&self) -> String {
        format!("{}@{:x}", self.class, hash(self))
    }
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
}

/// Where a gene is: in a live animal, or on its own (a corpse's)
#[derive(Clone)]
enum GeneAt {
    Live(Key, String),
    Own(Rc<RefCell<AnimalGene>>),
}

impl GeneAt {
    fn with<R>(
        &self,
        s: &Rc<JavaStatics>,
        f: impl FnOnce(&mut AnimalGene) -> R,
    ) -> Result<R, Fail> {
        match self {
            GeneAt::Live(key, name) => {
                on_animal(s, *key, |a| a.animal.full_genome.get_mut(name).map(f))?.ok_or_else(npe)
            }
            GeneAt::Own(g) => Ok(f(&mut g.borrow_mut())),
        }
    }
}

pub struct GeneObject(GeneAt);

impl GeneObject {
    pub fn of(key: Key, name: String) -> Self {
        GeneObject(GeneAt::Live(key, name))
    }
    pub fn own(gene: AnimalGene) -> Self {
        GeneObject(GeneAt::Own(Rc::new(RefCell::new(gene))))
    }
}

pub struct AlleleObject {
    gene: GeneAt,
    /// `allele1`, else `allele2`
    first: bool,
}

pub fn allele(key: Key, name: &str, first: bool) -> Rc<AlleleObject> {
    Rc::new(AlleleObject {
        gene: GeneAt::Live(key, name.to_string()),
        first,
    })
}

/// A `HashMap<String, AnimalGene>`, which Lua only hands from an animal to another
pub struct GenomeObject(FullGenome);

macro_rules! userdata {
    ($t:ty, $class:expr) => {
        impl Userdata for $t {
            fn class(&self) -> &'static JavaClass {
                class_named($class)
            }
            fn java_to_string(&self) -> String {
                format!("{}@{:x}", $class, hash(self))
            }
            fn as_any(&self) -> &dyn std::any::Any {
                self
            }
        }
    };
}
userdata!(GeneObject, GENE);
userdata!(AlleleObject, ALLELE);
userdata!(GenomeObject, "java.util.HashMap");

/// `getFullGenome()`: a copy, which the original shares
pub fn ret_genome(s: &Rc<JavaStatics>, cf: &FrameRef, key: Key) -> Result<i32, Fail> {
    let genome = on_animal(s, key, |a| a.animal.full_genome.clone())?;
    ret(cf, ud(Rc::new(GenomeObject(genome))))
}

/// The genes of a `Collection<AnimalGene>` argument
pub fn genes_of(s: &Rc<JavaStatics>, o: &Object) -> Result<Vec<AnimalGene>, Fail> {
    let Object::Userdata(u) = o else {
        return Err(npe());
    };
    let l = u.as_any().downcast_ref::<ArrayListObject>();
    let l = l.ok_or_else(|| type_error("java.util.Collection", o))?;
    let all = l.0.borrow().clone();
    let gene = |o: &Object| {
        let Object::Userdata(u) = o else {
            return Err(npe());
        };
        let g = u.as_any().downcast_ref::<GeneObject>();
        let g = g.ok_or_else(|| type_error(GENE, o))?;
        g.0.with(s, |g| g.clone())
    };
    all.iter().map(gene).collect()
}

/// The strings of an `ArrayList<String>` argument
pub fn strings_of(o: &Object) -> Result<Vec<String>, Fail> {
    let Object::Userdata(u) = o else {
        return Err(npe());
    };
    let l = u.as_any().downcast_ref::<ArrayListObject>();
    let l = l.ok_or_else(|| type_error("java.util.ArrayList", o))?;
    let all = l.0.borrow();
    let text = |o: &Object| match o {
        Object::String(v) => Some(String::from_utf16_lossy(v)),
        _ => None,
    };
    Ok(all.iter().filter_map(text).collect())
}

fn key(cf: &FrameRef) -> Result<Key, Fail> {
    let u = this::<PartObject>(cf)?;
    let o = u.as_any().downcast_ref::<PartObject>().ok_or_else(npe)?;
    Ok(o.key)
}

macro_rules! get {
    ($ret:ident, $f:expr) => {
        |s, _, cf, n| {
            want_args(n, true, 0)?;
            let v = on_animal(s, key(cf)?, |a: &mut LiveAnimal| $f(&mut a.animal))?;
            $ret(cf, v)
        }
    };
}
/// What also reads the clock and the sandbox options
macro_rules! get_env {
    ($ret:ident, $f:expr) => {
        |s, t, cf, n| {
            want_args(n, true, 0)?;
            let env = env_of(s, t)?;
            let v = on_animal(s, key(cf)?, |a: &mut LiveAnimal| $f(a, &env))?;
            $ret(cf, v)
        }
    };
}
macro_rules! set {
    ($arg:ident, $f:expr) => {
        |s, _, cf, n| {
            want_args(n, true, 1)?;
            let v = $arg(cf, 1)?;
            on_animal(s, key(cf)?, |a: &mut LiveAnimal| $f(&mut a.animal, v))?;
            Ok(0)
        }
    };
}

type D<'a> = &'a mut IsoAnimal;
type A<'a> = &'a mut LiveAnimal;

fn data_method(name: &str) -> Option<Imp> {
    Some(match name {
        "getMilkQuantity" => get!(ret_float, |d: D| d.data.milk_qty),
        "getWoolQuantity" => get!(ret_float, |d: D| d.data.wool_qty),
        "getSize" => get!(ret_float, |d: D| d.data.size),
        "getOriginalSize" => get!(ret_float, |d: D| d.data.original_size),
        "getMinSize" => get!(ret_float, |d: D| d.get_min_size()),
        "getMaxSize" => get!(ret_float, |d: D| d.get_max_size()),
        "getWeight" => get!(ret_float, |d: D| d.data.weight),
        "getMinWeight" => get!(ret_float, |d: D| d.get_min_weight()),
        "getMaxWeight" => get!(ret_float, |d: D| d.get_max_weight()),
        "getMaxMilk" => get!(ret_float, |d: D| d.get_max_milk()),
        "getMinMilk" => get!(ret_float, |d: D| d.get_min_milk()),
        "getMaxMilkActual" => get!(ret_float, |d: D| d.data.max_milk_actual),
        "getMaxWool" => get!(ret_float, |d: D| d.get_max_wool()),
        "getMaxAgeGeriatric" => get!(ret_float, |d: D| d.get_max_age_geriatric()),
        "getGeriatricPercentage" => get!(ret_float, |d: D| d.get_geriatric_percentage()),
        "getPregnancyTime" => get!(ret_int, |d: D| d.data.pregnant_time),
        "getFertilizedTime" => get!(ret_int, |d: D| d.data.fertilized_time),
        "getDaysSurvived" => get!(ret_int, |d: D| d.get_days_survived()),
        "getClutchSize" => get!(ret_int, |d: D| d.data.clutch_size),
        "getAge" => get!(ret_int, |d: D| d.data.age),
        "getHutchPosition" => get!(ret_int, |d: D| d.data.hutch_position),
        "getPreferredHutchPosition" => get!(ret_int, |d: D| d.data.preferred_hutch_position),
        "getAttachedTreeX" => get!(ret_int, |d: D| d.data.attached_tree.map_or(0, |t| t.0)),
        "getAttachedTreeY" => get!(ret_int, |d: D| d.data.attached_tree.map_or(0, |t| t.1)),
        "isPregnant" => get!(ret_bool, |d: D| d.data.pregnant),
        "isFertilized" => get!(ret_bool, |d: D| d.data.fertilized),
        "canHaveMilk" => get!(ret_bool, |d: D| d.data.can_have_milk),
        "canHaveBaby" => get!(ret_bool, |d: D| d.can_have_baby()),
        "reduceHealthDueToMilk" => get!(ret_bool, |d: D| d.reduce_health_due_to_milk()),
        // the calendar argument is not read
        "getLastImpregnatePeriod" => |s, _, cf, n| {
            want_args(n, true, 1)?;
            let v = on_animal(s, key(cf)?, |a| a.animal.get_last_impregnate_period())?;
            ret_int(cf, v)
        },
        "getMilkInc" => get_env!(ret_float, |a: A, e: &AnimalEnv| a.animal.get_milk_inc(e)),
        "getWoolInc" => get_env!(ret_float, |a: A, e: &AnimalEnv| a.animal.get_wool_inc(e)),
        "getPregnantPeriod" => get_env!(ret_int, |a: A, e: &AnimalEnv| {
            a.animal.get_pregnant_period(e)
        }),
        "getTimeBeforeNextPregnancy" => get_env!(ret_int, |a: A, e: &AnimalEnv| {
            a.animal.get_time_before_next_pregnancy(e)
        }),
        "getLastTimeMilkedInHour" => get_env!(ret_float, |a: A, e: &AnimalEnv| {
            a.animal.get_last_time_milked_in_hour(e)
        }),
        "canBePregnant" => get_env!(ret_bool, |a: A, e: &AnimalEnv| {
            let on_square = a.current.is_some();
            a.animal.can_be_pregnant(e, on_square)
        }),
        "haveLayingEggPeriod" => get_env!(ret_bool, |a: A, e: &AnimalEnv| {
            a.animal.have_laying_egg_period(e)
        }),
        // the only calendar Lua has to give is the game's
        "isInLayingEggPeriod" => |s, t, cf, n| {
            want_args(n, true, 1)?;
            let env = env_of(s, t)?;
            let v = on_animal(s, key(cf)?, |a| {
                a.animal.is_in_laying_egg_period(&env, env.month)
            })?;
            ret_bool(cf, v)
        },
        "getLastPregnancyPeriod" => |s, t, cf, n| {
            want_args(n, true, 0)?;
            let env = env_of(s, t)?;
            let v = on_animal(s, key(cf)?, |a| a.animal.get_last_pregnancy_period(&env))?;
            ret_str(cf, v.as_deref())
        },
        "getBreed" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let breed = on_animal(s, key(cf)?, |a| a.animal.data.breed.clone())?;
            ret(cf, ud(breed))
        },
        "getInventoryIconTextureName" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let name = on_animal(s, key(cf)?, |a| {
                let name = a.animal.get_inventory_icon_texture_name();
                name.map(str::to_string)
            })?;
            ret_str(cf, name.as_deref())
        },
        "getAttachedPlayer" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let p = on_animal(s, key(cf)?, |a| a.attached_player)?;
            ret(cf, player_object(s, p))
        },
        "setAttachedPlayer" => |s, _, cf, n| {
            want_args(n, true, 1)?;
            let p = player_arg(cf, 1)?.map(|_| PLAYER);
            let id = key(cf)?;
            on_animal(s, id, |_| ())?;
            on_all(s, |live| live.set_attached_player(id, p))?;
            Ok(0)
        },
        "getAttachedTree" => |s, _, cf, n| {
            // the tree itself: the first object of its square an animal can be tied to
            want_args(n, true, 0)?;
            let id = key(cf)?;
            let at = on_animal(s, id, |a| {
                let tree = a.animal.data.attached_tree;
                tree.map(|(x, y)| (x, y, a.tile().2))
            })?;
            let Some(at) = at else {
                return ret(cf, Object::Nil);
            };
            let index = super::super::exposed_player::with_tables(s, |g, t| {
                use crate::zombie::iso::iso_grid_square::GetSquare;
                let q = g.get_grid_square(at.0, at.1, at.2);
                Ok(q.and_then(|q| {
                    q.objects.iter().position(|o| {
                        o.kind.class_name() == "IsoTree"
                            || o.sprite.is_some_and(|r| {
                                let p = &t.sprites.sprite(r).properties;
                                p.has_str(&t.alias, "CanAttachAnimal")
                            })
                    })
                }))
            })?;
            ret(cf, super::super::exposed_doors::object_at(s, at, index)?)
        },
        "setAttachedTree" => |s, _, cf, n| {
            want_args(n, true, 1)?;
            let tree = match cf.get(1) {
                Object::Nil => None,
                Object::Userdata(u) => {
                    let at = super::super::exposed_doors::map_object(&u)?.at;
                    Some((at.0, at.1))
                }
                o => return Err(type_error("zombie.iso.IsoObject", &o)),
            };
            let id = key(cf)?;
            on_animal(s, id, |_| ())?;
            on_all(s, |live| live.set_attached_tree(id, tree))?;
            Ok(0)
        },
        "getRegionHutch" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let id = key(cf)?;
            on_animal(s, id, |_| ())?;
            let at = on_all(s, |live| live.get_region_hutch(id))?;
            ret(cf, super::hutch::object_at(s, at)?)
        },
        "setSize" => set!(float_arg, |d: D, v| d.set_size(v)),
        "setSizeForced" => set!(float_arg, |d: D, v| d.set_size_forced(v)),
        "setWeight" => set!(float_arg, |d: D, v| d.set_weight(v)),
        "setMaxMilkActual" => set!(float_arg, |d: D, v| d.data.max_milk_actual = v),
        "setPregnant" => set!(bool_arg, |d: D, v| d.data.pregnant = v),
        "setPregnancyTime" => set!(int_arg, |d: D, v| d.data.pregnant_time = v),
        "setFertilized" => set!(bool_arg, |d: D, v| d.data.fertilized = v),
        "setAge" => set!(int_arg, |d: D, v| d.data.age = v),
        "setHutchPosition" => set!(int_arg, |d: D, v| d.data.hutch_position = v),
        "setPreferredHutchPosition" => set!(int_arg, |d: D, v| d.data.preferred_hutch_position = v),
        "setFertilizedTime" => |s, _, cf, n| {
            // `return this.fertilizedTime = period`
            want_args(n, true, 1)?;
            let v = int_arg(cf, 1)?;
            on_animal(s, key(cf)?, |a| a.animal.data.fertilized_time = v)?;
            ret_int(cf, v)
        },
        "setWoolQuantity" => |s, _, cf, n| {
            let force = match n {
                2 => false,
                _ => {
                    want_args(n, true, 2)?;
                    bool_arg(cf, 2)?
                }
            };
            let v = float_arg(cf, 1)?;
            on_animal(s, key(cf)?, |a| a.animal.set_wool_quantity(v, force))?;
            Ok(0)
        },
        "setMilkQuantity" => |s, t, cf, n| {
            want_args(n, true, 1)?;
            let (id, v) = (key(cf)?, float_arg(cf, 1)?);
            with_live(s, t, |live, cx| {
                let a = live.get_mut(id).ok_or("the animal is gone")?;
                a.animal.set_milk_quantity(&cx.tick.env, v, cx.rand);
                Ok(())
            })?;
            Ok(0)
        },
        "setCanHaveMilk" => |s, t, cf, n| {
            want_args(n, true, 1)?;
            let (env, v) = (env_of(s, t)?, bool_arg(cf, 1)?);
            on_animal(s, key(cf)?, |a| a.animal.set_can_have_milk(&env, v))?;
            Ok(0)
        },
        "setMaleGenome" => |s, _, cf, n| {
            want_args(n, true, 1)?;
            let genome = match cf.get(1) {
                Object::Nil => None,
                Object::Userdata(u) => match u.as_any().downcast_ref::<GenomeObject>() {
                    Some(g) => Some(g.0.clone()),
                    None => {
                        return Err(type_error(
                            "java.util.HashMap",
                            &Object::Userdata(u.clone()),
                        ))
                    }
                },
                o => return Err(type_error("java.util.HashMap", &o)),
            };
            on_animal(s, key(cf)?, |a| a.animal.data.male_genome = genome)?;
            Ok(0)
        },
        "updateHungerAndThirst" => |s, t, cf, n| {
            want_args(n, true, 1)?;
            let (env, meta) = (env_of(s, t)?, bool_arg(cf, 1)?);
            on_animal(s, key(cf)?, |a| {
                let resting = a.is_animal_sitting();
                // the stats are the animal's: AnimalData.updateHungerAndThirst raises them through `parent`
                a.animal.update_hunger_and_thirst(&env, meta, resting);
            })?;
            Ok(0)
        },
        "updateHealth" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let id = key(cf)?;
            on_animal(s, id, |_| ())?;
            on_all(s, |live| live.update_health(id))?;
            Ok(0)
        },
        "update" => |s, t, cf, n| {
            want_args(n, true, 0)?;
            let id = key(cf)?;
            with_live(s, t, |live, cx| live.update_data(id, cx))?;
            Ok(0)
        },
        "growUp" => |s, t, cf, n| {
            want_args(n, true, 1)?;
            let (id, meta) = (key(cf)?, bool_arg(cf, 1)?);
            with_live(s, t, |live, cx| live.grow_up(id, meta, cx))?;
            Ok(0)
        },
        "checkPoop" => |s, t, cf, n| {
            // shortcut: the item it returns is not given back: no Lua of the game reads it
            want_args(n, true, 2)?;
            let (id, meta, force) = (key(cf)?, bool_arg(cf, 1)?, bool_arg(cf, 2)?);
            with_live(s, t, |live, cx| live.check_poop(id, meta, force, cx))?;
            ret(cf, Object::Nil)
        },
        _ => return None,
    })
}

fn behavior_method(name: &str) -> Option<Imp> {
    Some(match name {
        "canBeAttached" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let v = on_animal(s, key(cf)?, |a| a.animal.adef.can_be_attached)?;
            ret_bool(cf, v)
        },
        "isWildAndHurt" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let v = on_animal(s, key(cf)?, |a| a.behavior.wild_and_hurt)?;
            ret_bool(cf, v)
        },
        "setBlockMovement" => |s, t, cf, n| {
            want_args(n, true, 1)?;
            let (id, block) = (key(cf)?, bool_arg(cf, 1)?);
            with_live(s, t, |live, cx| {
                live.get(id).ok_or("the animal is gone")?;
                live.set_block_movement(id, block, cx);
                Ok(())
            })?;
            Ok(0)
        },
        "setDoingBehavior" => |s, _, cf, n| {
            want_args(n, true, 1)?;
            let (id, doing) = (key(cf)?, bool_arg(cf, 1)?);
            on_animal(s, id, |_| ())?;
            on_all(s, |live| live.set_doing_behavior(id, doing))?;
            Ok(0)
        },
        "setHourBeforeLeavingHutch" => |s, t, cf, n| {
            want_args(n, true, 1)?;
            let hours = int_arg(cf, 1)?;
            let now = env_of(s, t)?.calendar_millis;
            on_animal(s, key(cf)?, |a| {
                a.behavior.set_hour_before_leaving_hutch(hours, now);
            })?;
            Ok(0)
        },
        "goAttack" => |s, t, cf, n| {
            want_args(n, true, 1)?;
            let who = match super::animal::arg_or_nil(cf, 1) {
                Ok(animal) => animal.map(Who::Animal),
                Err(_) => player_arg(cf, 1)?.map(|_| Who::Player(PLAYER)),
            };
            let id = key(cf)?;
            with_live(s, t, |live, cx| {
                live.go_attack(id, who, cx);
                Ok(())
            })?;
            Ok(0)
        },
        "callToHutch" => |s, t, cf, n| {
            want_args(n, true, 2)?;
            let hutch = match cf.get(1) {
                Object::Nil => None,
                _ => Some(super::hutch::arg(s, t, cf, 1)?),
            };
            let (id, force) = (key(cf)?, bool_arg(cf, 2)?);
            let done = with_live(
                s,
                t,
                |live, cx| Ok(live.call_to_hutch(id, hutch, force, cx)),
            )?;
            ret_bool(cf, done)
        },
        "forceEatFromMom" => |s, t, cf, n| {
            want_args(n, true, 0)?;
            let id = key(cf)?;
            with_live(s, t, |live, cx| {
                live.force_eat_from_mom(id, cx);
                Ok(())
            })?;
            Ok(0)
        },
        _ => return None,
    })
}

fn visual_method(name: &str) -> Option<Imp> {
    Some(match name {
        "getSkinTexture" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let v = on_animal(s, key(cf)?, |a| a.animal.skin_texture.clone())?;
            ret_str(cf, v.as_deref())
        },
        "setSkinTextureName" => |s, _, cf, n| {
            want_args(n, true, 1)?;
            let v = string_arg(cf, 1)?;
            on_animal(s, key(cf)?, |a| a.animal.skin_texture = v)?;
            Ok(0)
        },
        "copyFrom" => |s, _, cf, n| {
            // AnimalVisual.copyFrom: the skin and the rot stage
            want_args(n, true, 1)?;
            let from = match cf.get(1) {
                Object::Userdata(u) => {
                    let look = super::corpse::look_of(s, &u)?;
                    match u.as_any().downcast_ref::<PartObject>() {
                        Some(p) => on_animal(s, p.key, |a| {
                            (a.animal.skin_texture.clone(), a.animal.animal_rot_stage)
                        })?,
                        None => look.ok_or_else(npe)?,
                    }
                }
                _ => return Err(npe()),
            };
            on_animal(s, key(cf)?, |a| {
                (a.animal.skin_texture, a.animal.animal_rot_stage) = from;
            })?;
            Ok(0)
        },
        _ => return None,
    })
}

fn gene_method(name: &str) -> Option<Imp> {
    fn at(cf: &FrameRef) -> Result<GeneAt, Fail> {
        let u = this::<GeneObject>(cf)?;
        let o = u.as_any().downcast_ref::<GeneObject>().ok_or_else(npe)?;
        Ok(o.0.clone())
    }
    fn give(cf: &FrameRef, gene: GeneAt, first: bool) -> Result<i32, Fail> {
        ret(cf, ud(Rc::new(AlleleObject { gene, first })))
    }
    Some(match name {
        "getName" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let v = at(cf)?.with(s, |g| g.name.clone())?;
            ret_str(cf, v.as_deref())
        },
        "getAllele1" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            give(cf, at(cf)?, true)
        },
        "getAllele2" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            give(cf, at(cf)?, false)
        },
        "getUsedGene" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let gene = at(cf)?;
            let first = gene.with(s, |g| g.allele1.used)?;
            give(cf, gene, first)
        },
        _ => return None,
    })
}

fn allele_method(name: &str) -> Option<Imp> {
    fn with<R>(
        s: &Rc<JavaStatics>,
        cf: &FrameRef,
        f: impl FnOnce(&mut AnimalAllele) -> R,
    ) -> Result<R, Fail> {
        let u = this::<AlleleObject>(cf)?;
        let o = u.as_any().downcast_ref::<AlleleObject>().ok_or_else(npe)?;
        o.gene.with(s, |g| {
            f(if o.first {
                &mut g.allele1
            } else {
                &mut g.allele2
            })
        })
    }
    Some(match name {
        "getName" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let v = with(s, cf, |a| a.name.clone())?;
            ret_str(cf, v.as_deref())
        },
        "getGeneticDisorder" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let v = with(s, cf, |a| a.genetic_disorder.clone())?;
            ret_str(cf, v.as_deref())
        },
        "setGeneticDisorder" => |s, _, cf, n| {
            want_args(n, true, 1)?;
            let v = string_arg(cf, 1)?;
            with(s, cf, |a| a.genetic_disorder = v)?;
            Ok(0)
        },
        "getCurrentValue" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            ret_float(cf, with(s, cf, |a| a.current_value)?)
        },
        "setCurrentValue" => |s, _, cf, n| {
            want_args(n, true, 1)?;
            let v = float_arg(cf, 1)?;
            with(s, cf, |a| a.current_value = v)?;
            Ok(0)
        },
        "getTrueRatioValue" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            ret_float(cf, with(s, cf, |a| a.true_ratio_value)?)
        },
        "setTrueRatioValue" => |s, _, cf, n| {
            want_args(n, true, 1)?;
            let v = float_arg(cf, 1)?;
            with(s, cf, |a| a.true_ratio_value = v)?;
            Ok(0)
        },
        "isDominant" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            ret_bool(cf, with(s, cf, |a| a.dominant)?)
        },
        "setDominant" => |s, _, cf, n| {
            want_args(n, true, 1)?;
            let v = bool_arg(cf, 1)?;
            with(s, cf, |a| a.dominant = v)?;
            Ok(0)
        },
        "isUsed" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            ret_bool(cf, with(s, cf, |a| a.used)?)
        },
        "setUsed" => |s, _, cf, n| {
            want_args(n, true, 1)?;
            let v = bool_arg(cf, 1)?;
            with(s, cf, |a| a.used = v)?;
            Ok(0)
        },
        _ => return None,
    })
}

pub fn instance_method(class: &str, name: &str) -> Option<Imp> {
    match class {
        DATA => data_method(name),
        BEHAVIOR => behavior_method(name),
        VISUAL => visual_method(name),
        GENE => gene_method(name),
        ALLELE => allele_method(name),
        _ => None,
    }
}
