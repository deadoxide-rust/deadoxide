//! zombie.core.stash.Stash, StashAnnotation and StashContainer: one annotated map as `StashDescriptions` (the Lua of
//! `media/lua/shared/StashDescriptions/`) describes it. `applyAnnotations` is in `lua/exposed_map_symbols.rs`.
use super::stash_system::StashBuilding;
use crate::java;
use crate::se::krka::kahlua::j2se::kahlua_table_impl::KahluaTableImpl;
use crate::se::krka::kahlua::vm::object::{rstr, Object, TableRef, Throwable, R};

/// zombie.core.stash.StashAnnotation: a symbol or a text drawn on the map (a missing number is -1; a missing anchor or
/// rotation is NaN).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct StashAnnotation {
    pub symbol: Option<String>,
    pub text: Option<String>,
    pub x: f32,
    pub y: f32,
    pub r: f32,
    pub g: f32,
    pub b: f32,
    pub anchor_x: f32,
    pub anchor_y: f32,
    pub rotation: f32,
}

impl StashAnnotation {
    /// zombie.core.stash.StashAnnotation.fromLua
    fn from_lua(lua: &TableRef) -> R<Self> {
        let text = |key| -> R<Option<String>> {
            Ok(match KahluaTableImpl::rawget(lua, &Object::str(key))? {
                Object::String(s) => Some(rstr(&s)),
                _ => None,
            })
        };
        // KahluaTableImpl.tryGetFloat(key, Float.NaN)
        let try_float = |key| -> R<f32> {
            Ok(match KahluaTableImpl::rawget(lua, &Object::str(key))? {
                Object::Number(d) => d as f32,
                _ => f32::NAN,
            })
        };
        let float = |key| KahluaTableImpl::rawget_float(lua, key);
        Ok(StashAnnotation {
            symbol: text("symbol")?,
            text: text("text")?,
            x: float("x")?,
            y: float("y")?,
            r: float("r")?,
            g: float("g")?,
            b: float("b")?,
            anchor_x: try_float("anchorX")?,
            anchor_y: try_float("anchorY")?,
            rotation: try_float("rotation")?,
        })
    }
}

/// zombie.core.stash.StashContainer
#[derive(Clone, Debug, Default, PartialEq)]
pub struct StashContainer {
    /// "all" when the description names none
    pub room: String,
    pub container_sprite: Option<String>,
    pub container_type: Option<String>,
    pub cont_x: i32,
    pub cont_y: i32,
    pub cont_z: i32,
    pub container_item: Option<String>,
}

/// zombie.core.stash.Stash
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Stash {
    pub name: Option<String>,
    pub type_: Option<String>,
    pub item: Option<String>,
    pub custom_name: String,
    pub building_x: i32,
    pub building_y: i32,
    pub spawn_table: Option<String>,
    pub annotations: Option<Vec<StashAnnotation>>,
    pub spawn_only_on_zed: bool,
    pub min_day_to_spawn: i32,
    pub max_day_to_spawn: i32,
    pub min_trap_to_spawn: i32,
    pub max_trap_to_spawn: i32,
    pub zombies: i32,
    pub containers: Option<Vec<StashContainer>>,
    pub barricades: i32,
}

/// What `Stash.load` asks of Translator and ScriptManager, and its log lines.
pub struct StashHost<'a> {
    /// Translator.getText of a key (null: the original's NullPointerException is the caller's)
    pub get_text: &'a mut dyn FnMut(Option<&str>) -> R<String>,
    /// `ScriptManager.instance.getItem(type) != null`
    pub item_exists: &'a dyn Fn(&str) -> bool,
    pub log: Vec<String>,
}

fn parse_int(s: &str) -> R<i32> {
    java::parse_int(s).ok_or_else(|| Throwable::Java {
        class: "java.lang.NumberFormatException",
        message: Some(format!("For input string: \"{s}\"")),
    })
}

/// `String.split("-")`: trailing empty parts dropped (an empty text is one empty part).
fn split_dash(s: &str) -> Vec<&str> {
    let mut parts = java::split_char(s, '-');
    while parts.len() > 1 && parts.last().is_some_and(|p| p.is_empty()) {
        parts.pop();
    }
    parts
}

/// The tables of a list (`(KahluaTableImpl) it.getValue()`).
fn tables(t: &TableRef) -> R<Vec<TableRef>> {
    KahluaTableImpl::iterate_snapshot(t)
        .into_iter()
        .map(|(_, v)| match v {
            Object::Table(t) => Ok(t),
            v => Err(Throwable::class_cast(
                &v,
                "se.krka.kahlua.j2se.KahluaTableImpl",
            )),
        })
        .collect()
}

impl Stash {
    /// zombie.core.stash.Stash.load over a new Stash of the description's name; `possible_stashes` takes its building.
    pub fn load(
        desc: &TableRef,
        possible_stashes: &mut Vec<StashBuilding>,
        host: &mut StashHost,
    ) -> R<Self> {
        let str_of = |t: &TableRef, key| KahluaTableImpl::rawget_str(t, key);
        let int_of = |t: &TableRef, key| KahluaTableImpl::rawget_int_of(t, key);
        let mut s = Stash {
            name: str_of(desc, "name")?,
            type_: str_of(desc, "type")?,
            item: str_of(desc, "item")?,
            building_x: int_of(desc, "buildingX")?,
            building_y: int_of(desc, "buildingY")?,
            min_day_to_spawn: -1,
            max_day_to_spawn: -1,
            min_trap_to_spawn: -1,
            max_trap_to_spawn: -1,
            ..Stash::default()
        };
        possible_stashes.push(StashBuilding {
            stash_name: s.name.clone().unwrap_or_default(),
            building_x: s.building_x,
            building_y: s.building_y,
        });
        s.spawn_table = str_of(desc, "spawnTable")?;
        s.custom_name = (host.get_text)(str_of(desc, "customName")?.as_deref())?;
        s.zombies = int_of(desc, "zombies")?;
        s.barricades = int_of(desc, "barricades")?;
        s.spawn_only_on_zed = KahluaTableImpl::rawget_bool(desc, "spawnOnlyOnZed")?;
        if let Some(days) = str_of(desc, "daysToSpawn")? {
            let days = split_dash(&days);
            s.min_day_to_spawn = parse_int(days[0])?;
            if days.len() == 2 {
                s.max_day_to_spawn = parse_int(days[1])?;
            }
        }
        if let Some(traps) = str_of(desc, "traps")? {
            let traps = split_dash(&traps);
            s.min_trap_to_spawn = parse_int(traps[0])?;
            s.max_trap_to_spawn = if traps.len() == 2 {
                parse_int(traps[1])?
            } else {
                s.min_trap_to_spawn
            };
        }
        if let Some(lua) = KahluaTableImpl::rawget_table(desc, "containers")? {
            let mut containers = Vec::new();
            for t in tables(&lua)? {
                let c = StashContainer {
                    room: str_of(&t, "room")?.unwrap_or_else(|| "all".into()),
                    container_sprite: str_of(&t, "containerSprite")?,
                    container_type: str_of(&t, "containerType")?,
                    cont_x: int_of(&t, "contX")?,
                    cont_y: int_of(&t, "contY")?,
                    cont_z: int_of(&t, "contZ")?,
                    container_item: str_of(&t, "containerItem")?,
                };
                if let Some(item) = &c.container_item {
                    if !(host.item_exists)(item) {
                        host.log
                            .push(format!("Stash containerItem \"{item}\" doesn't exist."));
                    }
                }
                containers.push(c);
            }
            s.containers = Some(containers);
        }
        if s.type_.as_deref() == Some("Map") {
            if let Some(lua) = KahluaTableImpl::rawget_table(desc, "annotations")? {
                s.annotations = Some(
                    tables(&lua)?
                        .iter()
                        .map(StashAnnotation::from_lua)
                        .collect::<R<_>>()?,
                );
            }
        }
        Ok(s)
    }

    /// zombie.core.stash.StashSystem.initAllStashes: every description of the Lua global `StashDescriptions`, in table
    /// order, and `possibleStashes`, a building for each.
    pub fn init_all_stashes(
        stash_table: &TableRef,
        host: &mut StashHost,
    ) -> R<(Vec<Stash>, Vec<StashBuilding>)> {
        let mut possible = Vec::new();
        let all = tables(stash_table)?
            .iter()
            .map(|desc| Stash::load(desc, &mut possible, host))
            .collect::<R<_>>()?;
        Ok((all, possible))
    }
}
