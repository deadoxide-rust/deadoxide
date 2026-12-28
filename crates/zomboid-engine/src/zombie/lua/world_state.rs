//! The state of the running world that Lua keeps or reads by name: the global mod data (`ModData`), the text templates
//! (`TemplateText`) and the annotated-map stashes (`StashSystem`).
//! NOT PORTED for Lua: `TemplateText.CreateBlanc` / `CreateCopy` / `RandNext` and building with a Java replace provider;
//! the parts of `StashSystem` that change items and buildings (`checkStashItem`, `doStashItem`, `prepareBuildingStash`,
//! `doBuildingStash`, `visitedBuilding`...), and `Stash.applyAnnotations`.
use std::rc::Rc;

use super::exposed_methods::{
    npe, ret, ret_bool, ret_int, ret_str, string_arg, string_arg_nn, type_error, ud, want_args,
    with_this, ArrayListObject,
};
use super::exposed_world::{state_object, table_impl_arg};
use super::exposer::{class_named, Fail, Imp, JavaStatics, Ret};
use crate::se::krka::kahlua::j2se::kahlua_table_impl::KahluaTableImpl;
use crate::se::krka::kahlua::vm::coroutine::FrameRef;
use crate::se::krka::kahlua::vm::object::{
    rstr, JavaClass, Object, TableRef, Throwable, Userdata, R,
};
use crate::zombie::core::stash::stash::{Stash, StashHost};
use crate::zombie::core::stash::stash_system::{StashBuilding, StashSystem};
use crate::zombie::text::{SurvivorNames, TemplateText};
use crate::zombie::world::moddata::global_mod_data::GlobalModData;
use std::cell::RefCell;

const MOD_DATA: &str = "zombie.world.moddata.ModData";
const TEMPLATE_TEXT: &str = "zombie.text.templating.TemplateText";
const STASH_SYSTEM: &str = "zombie.core.stash.StashSystem";
const STASH: &str = "zombie.core.stash.Stash";

state_object!(StashObject, Stash, "zombie.core.stash.Stash");
state_object!(
    StashBuildingObject,
    StashBuilding,
    "zombie.core.stash.StashBuilding"
);

/// zombie.core.stash.StashSystem's statics. `possibleTrap` is not kept: only the unported traps read it.
#[derive(Default)]
pub struct StashStatics {
    /// allStashes, of StashObject
    pub all_stashes: Option<Rc<ArrayListObject>>,
    /// possibleStashes, of StashBuildingObject
    pub possible_stashes: Option<Rc<ArrayListObject>>,
    pub buildings_to_do: Option<Vec<StashBuilding>>,
    /// alreadyReadMap, of strings
    pub already_read_map: Rc<ArrayListObject>,
}

/// The statics of the three classes.
#[derive(Default)]
pub struct WorldState {
    pub template_text: TemplateText,
    /// GlobalModData.instance
    pub mod_data: GlobalModData<TableRef>,
    /// ModData.temp_list
    table_names: Rc<ArrayListObject>,
    pub stash: StashStatics,
}

fn list(items: Vec<Object>) -> Rc<ArrayListObject> {
    Rc::new(ArrayListObject(RefCell::new(items)))
}

/// DebugLog.log / DebugType.General lines
fn log(s: &Rc<JavaStatics>, lines: impl IntoIterator<Item = String>) {
    s.loader
        .borrow_mut()
        .log
        .extend(lines.into_iter().map(|l| format!("General: {l}")));
}

impl StashStatics {
    fn stash_buildings(v: Vec<StashBuilding>) -> Rc<ArrayListObject> {
        list(
            v.into_iter()
                .map(|b| ud(Rc::new(StashBuildingObject(RefCell::new(b)))))
                .collect(),
        )
    }

    /// zombie.core.stash.StashSystem.load, after its `init()`: the three lists of `map_meta.bin` replace init's.
    pub fn load(&mut self, saved: &StashSystem) {
        self.already_read_map = list(
            saved
                .already_read_map
                .iter()
                .map(|s| Object::str(s))
                .collect(),
        );
        self.possible_stashes = Some(Self::stash_buildings(saved.possible_stashes.clone()));
        self.buildings_to_do = Some(saved.buildings_to_do.clone());
    }

    /// The lists as StashSystem.save writes them; None: allStashes is null.
    pub fn saved(&self) -> Option<StashSystem> {
        self.all_stashes.as_ref()?;
        let mut saved = StashSystem {
            buildings_to_do: self.buildings_to_do.clone().unwrap_or_default(),
            ..StashSystem::default()
        };
        for o in self
            .possible_stashes
            .iter()
            .flat_map(|l| l.0.borrow().clone())
        {
            if let Object::Userdata(u) = o {
                let building = u.as_any().downcast_ref::<StashBuildingObject>();
                saved
                    .possible_stashes
                    .extend(building.map(|b| b.0.borrow().clone()));
            }
        }
        for o in self.already_read_map.0.borrow().iter() {
            if let Object::String(name) = o {
                saved.already_read_map.push(rstr(name));
            }
        }
        Some(saved)
    }

    /// zombie.core.stash.StashSystem.prepareBuildingStash: the map is read and its building is to be filled. NOT PORTED:
    /// StashSystem.doBuildingStash, that fills it (here for a building already loaded, else as its chunks load).
    pub fn prepare_building_stash(&mut self, name: &str) {
        let all = self.all_stashes.as_ref().map(|l| l.0.borrow().clone());
        let stash = all.into_iter().flatten().find_map(|o| {
            let Object::Userdata(u) = o else {
                return None;
            };
            let s = u.as_any().downcast_ref::<StashObject>()?.0.borrow();
            (s.name.as_deref() == Some(name)).then(|| StashBuilding {
                stash_name: name.to_string(),
                building_x: s.building_x,
                building_y: s.building_y,
            })
        });
        let mut read = self.already_read_map.0.borrow_mut();
        let known = |o: &Object| matches!(o, Object::String(v) if rstr(v) == name);
        if let Some(b) = stash.filter(|_| !read.iter().any(known)) {
            read.push(Object::str(name));
            self.buildings_to_do.get_or_insert_default().push(b);
        }
    }

    /// zombie.core.stash.StashSystem.Reset
    pub fn reset(&mut self) {
        self.all_stashes = None;
        self.possible_stashes = None;
        self.buildings_to_do = None;
        self.already_read_map.0.borrow_mut().clear();
    }
}

/// zombie.core.stash.StashSystem.init: nothing when there are possibleStashes already, else every stash of the Lua table
/// `StashDescriptions`, and no building to do.
pub fn stash_init(s: &Rc<JavaStatics>) -> R<()> {
    if s.state
        .world_state
        .borrow()
        .stash
        .possible_stashes
        .is_some()
    {
        return Ok(());
    }
    init_all_stashes(s)?;
    s.state.world_state.borrow_mut().stash.buildings_to_do = Some(Vec::new());
    Ok(())
}

/// zombie.core.stash.StashSystem.initAllStashes (a failing description leaves both lists empty here, where the original
/// keeps the ones before it).
fn init_all_stashes(s: &Rc<JavaStatics>) -> R<()> {
    let env = s.env.upgrade().ok_or_else(|| Throwable::npe("env"))?;
    let Object::Table(table) = KahluaTableImpl::rawget(&env, &Object::str("StashDescriptions"))?
    else {
        return Err(Throwable::npe("stashTable is null"));
    };
    let client = s.state.client.borrow().clone();
    let mut host = StashHost {
        get_text: &mut |key| {
            let key = key.ok_or_else(|| Throwable::npe("desc is null"))?;
            super::exposed_methods::translator_get_text(s, key, &[]).map_err(|e| match e {
                Fail::Java(t) | Fail::Lua(t) => t,
            })
        },
        item_exists: &|name| client.as_ref().is_some_and(|c| c.find_item(name).is_some()),
        log: Vec::new(),
    };
    let r = Stash::init_all_stashes(&table, &mut host);
    log(s, std::mem::take(&mut host.log));
    let mut w = s.state.world_state.borrow_mut();
    w.stash.all_stashes = Some(Rc::default());
    w.stash.possible_stashes = Some(Rc::default());
    let (all, possible) = r?;
    w.stash.all_stashes = Some(list(
        all.into_iter()
            .map(|x| ud(Rc::new(StashObject(RefCell::new(x)))))
            .collect(),
    ));
    w.stash.possible_stashes = Some(StashStatics::stash_buildings(possible));
    Ok(())
}

/// SurvivorFactory's random names, for the template replacers.
struct Names<'a>(&'a Rc<JavaStatics>);

impl SurvivorNames for Names<'_> {
    fn get_random_surname(&mut self) -> Result<String, String> {
        let client = self.0.state.client.borrow().clone().ok_or("no client")?;
        let r = super::exposed_boot::survivor_factory(self.0)
            .get_random_surname(&mut client.rand_standard.borrow_mut());
        r
    }
    fn get_random_forename(&mut self, female: bool) -> Result<String, String> {
        let client = self.0.state.client.borrow().clone().ok_or("no client")?;
        let r = super::exposed_boot::survivor_factory(self.0)
            .get_random_forename(female, &mut client.rand_standard.borrow_mut());
        r
    }
}

/// The key of a ModData table. PLACEHOLDER: a null tag, which the original's HashMap takes, is refused.
fn tag(cf: &FrameRef) -> Result<String, Fail> {
    string_arg(cf, 0)?.ok_or_else(|| {
        Fail::Lua(Throwable::runtime(
            "not ported: ModData with a nil table name",
        ))
    })
}

/// java.util.UUID.randomUUID().toString(): version 4, from the process' random hasher keys (the original's SecureRandom).
fn random_uuid() -> String {
    use std::hash::{BuildHasher, Hasher};
    let next = || {
        std::collections::hash_map::RandomState::new()
            .build_hasher()
            .finish()
    };
    let hi = next() & !0xF000 | 0x4000;
    let lo = next() & !(3 << 62) | (2 << 62);
    format!(
        "{:08x}-{:04x}-{:04x}-{:04x}-{:012x}",
        hi >> 32,
        hi >> 16 & 0xFFFF,
        hi & 0xFFFF,
        lo >> 48,
        lo & 0xFFFF_FFFF_FFFF
    )
}

fn ret_table(cf: &FrameRef, t: Option<TableRef>) -> Ret {
    ret(cf, t.map_or(Object::Nil, Object::Table))
}

/// zombie.world.moddata.GlobalModData.create(String): null, with a log line, when the tag has a table already.
fn create(s: &Rc<JavaStatics>, tag: &str) -> Option<TableRef> {
    let mut w = s.state.world_state.borrow_mut();
    if w.mod_data.exists(tag) {
        drop(w);
        log(
            s,
            [format!(
                "GlobalModData -> Cannot create table '{tag}', already exists. Returning null."
            )],
        );
        return None;
    }
    let t = KahluaTableImpl::new_ref();
    w.mod_data.add(tag.to_string(), t.clone());
    Some(t)
}

pub fn static_method(class: &str, name: &str) -> Option<Imp> {
    Some(match (class, name) {
        (MOD_DATA, "getTableNames") => |s, _, cf, n| {
            want_args(n, false, 0)?;
            let w = s.state.world_state.borrow();
            let names = w.mod_data.collect_table_names();
            *w.table_names.0.borrow_mut() = names.iter().map(|n| Object::str(n)).collect();
            ret(cf, ud(w.table_names.clone()))
        },
        (MOD_DATA, "exists") => |s, _, cf, n| {
            want_args(n, false, 1)?;
            let tag = tag(cf)?;
            ret_bool(cf, s.state.world_state.borrow().mod_data.exists(&tag))
        },
        (MOD_DATA, "getOrCreate") => |s, _, cf, n| {
            want_args(n, false, 1)?;
            let tag = tag(cf)?;
            let t = s.state.world_state.borrow().mod_data.get(&tag).cloned();
            ret_table(cf, t.or_else(|| create(s, &tag)))
        },
        (MOD_DATA, "get") => |s, _, cf, n| {
            want_args(n, false, 1)?;
            let tag = tag(cf)?;
            let t = s.state.world_state.borrow().mod_data.get(&tag).cloned();
            ret_table(cf, t)
        },
        // create() makes a table under a new random name and gives the name; create(String) gives the table
        (MOD_DATA, "create") => |s, _, cf, n| {
            if n == 0 {
                let uuid = random_uuid();
                create(s, &uuid);
                return ret_str(cf, Some(&uuid));
            }
            want_args(n, false, 1)?;
            let tag = tag(cf)?;
            ret_table(cf, create(s, &tag))
        },
        (MOD_DATA, "remove") => |s, _, cf, n| {
            want_args(n, false, 1)?;
            let tag = tag(cf)?;
            let t = s.state.world_state.borrow_mut().mod_data.remove(&tag);
            ret_table(cf, t)
        },
        (MOD_DATA, "add") => |s, _, cf, n| {
            want_args(n, false, 2)?;
            let tag = tag(cf)?;
            // PLACEHOLDER: a null table, which the original's HashMap takes, is refused
            let t = table_impl_arg(cf, 1)?.ok_or_else(|| {
                Fail::Lua(Throwable::runtime("not ported: ModData.add of a nil table"))
            })?;
            s.state.world_state.borrow_mut().mod_data.add(tag, t);
            Ok(0)
        },
        // GlobalModData.transmit: single player sends nothing
        (MOD_DATA, "transmit") => |s, _, cf, n| {
            want_args(n, false, 1)?;
            let tag = tag(cf)?;
            if !s.state.world_state.borrow().mod_data.exists(&tag) {
                log(
                    s,
                    [format!(
                        "GlobalModData -> cannot transmit moddata not found: {tag}"
                    )],
                );
            }
            Ok(0)
        },
        (MOD_DATA, "request") => |s, _, cf, n| {
            want_args(n, false, 1)?;
            string_arg(cf, 0)?;
            log(
                s,
                ["GlobalModData -> can only request from Client.".to_string()],
            );
            Ok(0)
        },
        (TEMPLATE_TEXT, "RegisterKey") => |s, _, cf, n| {
            want_args(n, false, 2)?;
            let key = string_arg_nn(cf, 0)?;
            // the other overload takes an IReplace, which Lua cannot get here
            let Object::Table(t) = cf.get(1) else {
                return Err(type_error("KahluaTableImpl", &cf.get(1)));
            };
            let r = s
                .state
                .world_state
                .borrow_mut()
                .template_text
                .register_key(&key, &t);
            log(s, r.unwrap_or_else(|e| Some(format!("{e:?}"))));
            Ok(0)
        },
        (TEMPLATE_TEXT, "Build") => |s, _, cf, n| {
            if n != 1 {
                want_args(n, false, 2)?;
            }
            let input = string_arg_nn(cf, 0)?;
            let table = match (n, cf.get(1)) {
                (1, _) => None,
                (_, Object::Table(t)) => Some(t),
                (_, o) => return Err(type_error("KahluaTableImpl", &o)),
            };
            let mut lines = Vec::new();
            let r = s.state.world_state.borrow_mut().template_text.build(
                &input,
                table.as_ref(),
                &mut Names(s),
                &mut lines,
            );
            let text = match r {
                Ok(t) => t,
                Err(e) if table.is_some() => {
                    lines.push(e);
                    input
                }
                Err(e) => return Err(Fail::Java(Throwable::runtime(e))),
            };
            log(s, lines);
            ret_str(cf, Some(&text))
        },
        (TEMPLATE_TEXT, "Reset") => |s, _, _, n| {
            want_args(n, false, 0)?;
            s.state.world_state.borrow_mut().template_text.reset();
            Ok(0)
        },
        (STASH_SYSTEM, "init") => |s, _, _, n| {
            want_args(n, false, 0)?;
            stash_init(s).map_err(Fail::Java)?;
            Ok(0)
        },
        (STASH_SYSTEM, "initAllStashes") => |s, _, _, n| {
            want_args(n, false, 0)?;
            init_all_stashes(s).map_err(Fail::Java)?;
            Ok(0)
        },
        // StashSystem.reinit: possibleStashes = null, a new alreadyReadMap, init()
        (STASH_SYSTEM, "reinit") => |s, _, _, n| {
            want_args(n, false, 0)?;
            {
                let mut w = s.state.world_state.borrow_mut();
                w.stash.possible_stashes = None;
                w.stash.already_read_map = Rc::default();
            }
            stash_init(s).map_err(Fail::Java)?;
            Ok(0)
        },
        (STASH_SYSTEM, "Reset") => |s, _, _, n| {
            want_args(n, false, 0)?;
            s.state.world_state.borrow_mut().stash.reset();
            Ok(0)
        },
        (STASH_SYSTEM, "getAllStashes") => |s, _, cf, n| {
            want_args(n, false, 0)?;
            let l = s.state.world_state.borrow().stash.all_stashes.clone();
            ret(cf, l.map_or(Object::Nil, ud))
        },
        (STASH_SYSTEM, "getPossibleStashes") => |s, _, cf, n| {
            want_args(n, false, 0)?;
            let l = s.state.world_state.borrow().stash.possible_stashes.clone();
            ret(cf, l.map_or(Object::Nil, ud))
        },
        (STASH_SYSTEM, "getAlreadyReadMap") => |s, _, cf, n| {
            want_args(n, false, 0)?;
            let l = s.state.world_state.borrow().stash.already_read_map.clone();
            ret(cf, ud(l))
        },
        (STASH_SYSTEM, "getStash") => |s, _, cf, n| {
            want_args(n, false, 1)?;
            let name = string_arg(cf, 0)?;
            let l = s
                .state
                .world_state
                .borrow()
                .stash
                .all_stashes
                .clone()
                .ok_or_else(npe)?;
            let found =
                l.0.borrow()
                    .iter()
                    .find(|o| match o {
                        Object::Userdata(u) => u
                            .as_any()
                            .downcast_ref::<StashObject>()
                            .is_some_and(|x| name.is_some() && x.0.borrow().name == name),
                        _ => false,
                    })
                    .cloned();
            ret(cf, found.unwrap_or(Object::Nil))
        },
        _ => return None,
    })
}

pub fn instance_method(class: &str, name: &str) -> Option<Imp> {
    Some(match (class, name) {
        (STASH, "getName") => |_, _, cf, n| {
            want_args(n, true, 0)?;
            let v = with_this!(cf, StashObject, o, o.0.borrow().name.clone());
            ret_str(cf, v.as_deref())
        },
        (STASH, "applyAnnotations") => |s, _, cf, n| {
            want_args(n, true, 1)?;
            let all = with_this!(cf, StashObject, o, o.0.borrow().annotations.clone());
            super::exposed_map_symbols::apply_annotations(s, cf, &all.unwrap_or_default())
        },
        (STASH, "getItem") => |_, _, cf, n| {
            want_args(n, true, 0)?;
            let v = with_this!(cf, StashObject, o, o.0.borrow().item.clone());
            ret_str(cf, v.as_deref())
        },
        (STASH, "getBuildingX") => |_, _, cf, n| {
            want_args(n, true, 0)?;
            ret_int(cf, with_this!(cf, StashObject, o, o.0.borrow().building_x))
        },
        (STASH, "getBuildingY") => |_, _, cf, n| {
            want_args(n, true, 0)?;
            ret_int(cf, with_this!(cf, StashObject, o, o.0.borrow().building_y))
        },
        ("zombie.core.stash.StashBuilding", "getName") => |_, _, cf, n| {
            want_args(n, true, 0)?;
            let v = with_this!(cf, StashBuildingObject, o, o.0.borrow().stash_name.clone());
            ret_str(cf, Some(&v))
        },
        _ => return None,
    })
}
