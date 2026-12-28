//! zombie.characters.animals as the Lua reaches it: AnimalDefinitions, AnimalBreed and AnimalGenomeDefinitions. Same
//! conventions as `exposed_methods`. NOT PORTED: getAnimalDefs (a HashMap), AnimalGrowStage and AnimalBreed.Sound as
//! Lua objects, getDef of an IsoAnimal, and canBeSkeleton (whether the skeleton's model loaded).
use std::rc::Rc;

use super::exposed_methods::{
    hash, npe, ret, ret_bool, ret_float, ret_int, ret_opt, ret_str, string_arg, string_arg_nn, ud,
    want_args, with_this, ArrayListObject,
};
use super::exposer::{class_named, Fail, Imp, JavaStatics};
use crate::java::JavaHashMap;
use crate::se::krka::kahlua::j2se::kahlua_table_impl::KahluaTableImpl;
use crate::se::krka::kahlua::vm::object::{JavaClass, Object, TableRef, Throwable, Userdata};
use crate::zombie::characters::animals::animal_definitions::{
    load_animal_definitions, AnimalBreed, AnimalDefinitions,
};
use crate::zombie::characters::animals::animal_genome_definitions::{
    load_genome_definition, Genome,
};

const DEFINITIONS: &str = "zombie.characters.animals.AnimalDefinitions";
const BREED: &str = "zombie.characters.animals.datas.AnimalBreed";
const GENOME: &str = "zombie.characters.animals.AnimalGenomeDefinitions";

/// `AnimalDefinitions.animalDefs` and AnimalGenomeDefinitions' statics, null until they are asked for.
#[derive(Default)]
pub struct AnimalState {
    pub animal_defs: Option<JavaHashMap<Rc<AnimalDefinitions>>>,
    pub genome: Option<Genome>,
}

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
userdata!(AnimalDefinitions, DEFINITIONS);
userdata!(AnimalBreed, BREED);

/// `(KahluaTableImpl) LuaManager.env.rawget(name)`
fn global_table(s: &Rc<JavaStatics>, name: &str) -> Result<Option<TableRef>, String> {
    let env = s.env().map_err(|e| format!("{e:?}"))?;
    KahluaTableImpl::rawget_table(&env, name).map_err(|e| format!("{e:?}"))
}

/// zombie.characters.animals.AnimalGenomeDefinitions.loadGenomeDefinition
fn load_genome(s: &Rc<JavaStatics>) -> Result<(), String> {
    let genome = load_genome_definition(global_table(s, "AnimalGenomeDefinitions")?.as_ref())?;
    s.state.animals.borrow_mut().genome = Some(genome);
    Ok(())
}

/// zombie.characters.animals.AnimalDefinitions.loadAnimalDefinitions
pub fn load(s: &Rc<JavaStatics>) -> Result<(), String> {
    if s.state.animals.borrow().genome.is_none() {
        load_genome(s)?;
    }
    let defs = load_animal_definitions(global_table(s, "AnimalDefinitions")?.as_ref())?;
    s.state.animals.borrow_mut().animal_defs = Some(defs);
    Ok(())
}

/// zombie.characters.animals.AnimalDefinitions.getAnimalDefs: loaded by the first call
pub fn ensure_loaded(s: &Rc<JavaStatics>) -> Result<(), String> {
    if s.state.animals.borrow().animal_defs.is_some() {
        return Ok(());
    }
    load(s)
}

/// zombie.characters.animals.AnimalDefinitions.Reset: `geneticDisorder` stays in the original, but the next load, which
/// comes before its readers, writes it again.
pub fn reset(s: &Rc<JavaStatics>) {
    *s.state.animals.borrow_mut() = AnimalState::default();
}

fn thrown(e: String) -> Fail {
    Fail::Java(Throwable::runtime(e))
}

/// AnimalDefinitions.getAnimalDefsArray
const DEFS_ARRAY: Imp = |s, _, cf, n| {
    want_args(n, false, 0)?;
    ensure_loaded(s).map_err(thrown)?;
    let state = s.state.animals.borrow();
    let defs = state.animal_defs.iter().flat_map(JavaHashMap::values);
    let list: Vec<Object> = defs.map(|d| ud(d.clone())).collect();
    ret(cf, ud(Rc::new(ArrayListObject(list.into()))))
};

/// The global functions this module owns.
pub fn global(name: &str) -> Option<Imp> {
    (name == "getAllAnimalsDefinitions").then_some(DEFS_ARRAY)
}

/// The statics.
pub fn static_method(class: &str, name: &str) -> Option<Imp> {
    Some(match (class, name) {
        (DEFINITIONS, "getAnimalDefsArray") => DEFS_ARRAY,
        (DEFINITIONS, "loadAnimalDefinitions") => |s, _, _, n| {
            want_args(n, false, 0)?;
            load(s).map_err(thrown)?;
            Ok(0)
        },
        (DEFINITIONS, "Reset") => |s, _, _, n| {
            want_args(n, false, 0)?;
            reset(s);
            Ok(0)
        },
        // getDef(String): null for a type there is not
        (DEFINITIONS, "getDef") => |s, _, cf, n| {
            want_args(n, false, 1)?;
            let name = string_arg(cf, 0)?;
            let state = s.state.animals.borrow();
            let defs = state.animal_defs.as_ref().ok_or_else(npe)?;
            ret_opt(cf, name.and_then(|n| defs.get(&n).cloned()))
        },
        (GENOME, "loadGenomeDefinition") => |s, _, _, n| {
            want_args(n, false, 0)?;
            load_genome(s).map_err(thrown)?;
            Ok(0)
        },
        (GENOME, "getGeneticDisorderList") => |s, _, cf, n| {
            want_args(n, false, 0)?;
            let state = s.state.animals.borrow();
            let list = state
                .genome
                .as_ref()
                .and_then(|g| g.genetic_disorder.as_ref());
            let list = list.map(|l| l.iter().map(|d| Object::str(d)).collect::<Vec<_>>());
            ret_opt(cf, list.map(|l| Rc::new(ArrayListObject(l.into()))))
        },
        _ => return None,
    })
}

/// The methods of a definition and of a breed.
pub fn instance_method(class: &str, name: &str) -> Option<Imp> {
    match class {
        DEFINITIONS => definition_method(name),
        BREED => breed_method(name),
        _ => None,
    }
}

fn definition_method(name: &str) -> Option<Imp> {
    macro_rules! get {
        ($ret:ident, |$d:ident| $e:expr) => {
            |_, _, cf, n| {
                want_args(n, true, 0)?;
                with_this!(cf, AnimalDefinitions, $d, $ret(cf, $e))
            }
        };
    }
    Some(match name {
        "getBreedByName" => |_, _, cf, n| {
            want_args(n, true, 1)?;
            let name = string_arg_nn(cf, 1)?;
            with_this!(cf, AnimalDefinitions, d, {
                ret_opt(cf, d.get_breed_by_name(&name).cloned())
            })
        },
        "getRandomBreed" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            with_this!(cf, AnimalDefinitions, d, {
                let client = s.state.client.borrow().clone().ok_or_else(npe)?;
                let i = (client.rand_standard.borrow_mut()).next_range(0, d.breeds.len() as i32);
                let breed = d.breeds.get(i as usize).cloned();
                ret(cf, ud(breed.ok_or_else(npe)?))
            })
        },
        "getBreeds" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            with_this!(cf, AnimalDefinitions, d, {
                let list: Vec<Object> = d.breeds.iter().map(|b| ud(b.clone())).collect();
                ret(cf, ud(Rc::new(ArrayListObject(list.into()))))
            })
        },
        "getAnimalType" => get!(ret_str, |d| d.animal_type_str.as_deref()),
        "getBodyModelStr" => get!(ret_str, |d| d.body_model_str.as_deref()),
        "getGroup" => get!(ret_str, |d| d.group.as_deref()),
        "getBabyType" => get!(ret_str, |d| d.baby_type.as_deref()),
        "getMinBaby" => get!(ret_int, |d| d.min_baby),
        "getMaxBaby" => get!(ret_int, |d| d.max_baby),
        "getWildFleeTimeUntilDeadTimer" => {
            get!(ret_float, |d| d.wild_flee_time_until_dead_timer)
        }
        "isBaby" => get!(ret_bool, |d| d.is_baby()),
        _ => return None,
    })
}

fn breed_method(name: &str) -> Option<Imp> {
    macro_rules! get {
        ($field:ident) => {
            |_, _, cf, n| {
                want_args(n, true, 0)?;
                with_this!(cf, AnimalBreed, b, ret_str(cf, b.$field.as_deref()))
            }
        };
    }
    Some(match name {
        "getName" => get!(name),
        "getMilkType" => get!(milk_type),
        "getWoolType" => get!(wool_type),
        "getFeatherItem" => get!(feather_item),
        "getRottenTexture" => get!(rotten_texture),
        "isSoundDefined" => |_, _, cf, n| {
            want_args(n, true, 1)?;
            let id = string_arg(cf, 1)?;
            with_this!(cf, AnimalBreed, b, {
                ret_bool(cf, b.get_sound(id.as_deref()).is_some())
            })
        },
        "isSoundUndefined" => |_, _, cf, n| {
            want_args(n, true, 1)?;
            let id = string_arg(cf, 1)?;
            with_this!(cf, AnimalBreed, b, {
                ret_bool(cf, b.get_sound(id.as_deref()).is_none())
            })
        },
        _ => return None,
    })
}
