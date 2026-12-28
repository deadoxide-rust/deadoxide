//! zombie.basements.BasementsV1: the Lua API through which a map's `basements.lua` and the "Basement" objects of its
//! `objects.lua` register the basement layouts and where they may go, with the per-map table of Basements it fills
//! (here in registration order; the original's is a HashMap).
use super::{BasementDefinition, BasementSpawnLocation, BasementsPerMap};
use crate::java;
use crate::se::krka::kahlua::j2se::kahlua_table_impl::KahluaTableImpl;
use crate::se::krka::kahlua::vm::object::{Object, TableRef, Throwable, R};
use crate::zombie::util::string_utils;

fn npe() -> Throwable {
    Throwable::Java {
        class: "java.lang.NullPointerException",
        message: None,
    }
}

/// zombie.basements.Basements.getOrCreatePerMap, with getPerMap.
pub fn get_or_create_per_map<'a>(
    per_map: &'a mut Vec<BasementsPerMap>,
    map_id: Option<&str>,
) -> R<&'a mut BasementsPerMap> {
    if string_utils::is_null_or_whitespace(map_id) {
        return Err(Throwable::Java {
            class: "java.lang.IllegalArgumentException",
            message: Some(format!("invalid mapID \"{}\"", map_id.unwrap_or("null"))),
        });
    }
    let map_id = java::trim(map_id.unwrap_or_default());
    let i = match per_map.iter().position(|m| m.map_id == map_id) {
        Some(i) => i,
        None => {
            per_map.push(BasementsPerMap {
                map_id: map_id.to_string(),
                ..Default::default()
            });
            per_map.len() - 1
        }
    };
    Ok(&mut per_map[i])
}

/// `((Double) table.rawget(key)).intValue()`
fn int(table: &TableRef, key: &str) -> R<i32> {
    match KahluaTableImpl::rawget(table, &Object::str(key))? {
        Object::Number(d) => Ok(d as i32),
        Object::Nil => Err(npe()),
        o => Err(Throwable::class_cast(&o, "java.lang.Double")),
    }
}

/// `"N".equals(table.rawget(key))`
fn is_n(table: &TableRef, key: &str) -> R<bool> {
    let o = KahluaTableImpl::rawget(table, &Object::str(key))?;
    Ok(matches!(o, Object::String(_)) && o.java_to_string() == "N")
}

/// `(KahluaTable) iterator.getValue()`, then dereferenced.
fn table_value(o: Object) -> R<TableRef> {
    match o {
        Object::Table(t) => Ok(t),
        Object::Nil => Err(npe()),
        o => Err(Throwable::class_cast(&o, "se.krka.kahlua.vm.KahluaTable")),
    }
}

/// The common loop of zombie.basements.BasementsV1.addAccessDefinitions and addBasementDefinitions: each entry is added
/// as it is read, so an entry that throws leaves the earlier ones.
fn add_definitions(list: &mut Vec<BasementDefinition>, table: Option<&TableRef>) -> R<()> {
    for (key, value) in KahluaTableImpl::iterate_snapshot(table.ok_or_else(npe)?) {
        let Object::String(_) = key else {
            return Err(Throwable::class_cast(&key, "java.lang.String"));
        };
        let t = table_value(value)?;
        list.push(BasementDefinition {
            width: int(&t, "width")?,
            height: int(&t, "height")?,
            stairx: int(&t, "stairx")?,
            stairy: int(&t, "stairy")?,
            north: is_n(&t, "stairDir")?,
            name: key.java_to_string(),
            header: None,
        });
    }
    Ok(())
}

/// zombie.basements.BasementsV1.addAccessDefinitions
pub fn add_access_definitions(
    per_map: &mut Vec<BasementsPerMap>,
    map_id: Option<&str>,
    table: Option<&TableRef>,
) -> R<()> {
    let m = get_or_create_per_map(per_map, map_id)?;
    add_definitions(&mut m.basement_access_definitions, table)
}

/// zombie.basements.BasementsV1.addBasementDefinitions
pub fn add_basement_definitions(
    per_map: &mut Vec<BasementsPerMap>,
    map_id: Option<&str>,
    table: Option<&TableRef>,
) -> R<()> {
    let m = get_or_create_per_map(per_map, map_id)?;
    add_definitions(&mut m.basement_definitions, table)
}

/// zombie.basements.BasementsV1.addSpawnLocations
pub fn add_spawn_locations(
    per_map: &mut Vec<BasementsPerMap>,
    map_id: Option<&str>,
    table: Option<&TableRef>,
) -> R<()> {
    let m = get_or_create_per_map(per_map, map_id)?;
    for (_, value) in KahluaTableImpl::iterate_snapshot(table.ok_or_else(npe)?) {
        let t = table_value(value)?;
        let mut bsl = BasementSpawnLocation {
            x: int(&t, "x")?,
            y: int(&t, "y")?,
            north: is_n(&t, "stairDir")?,
            w: 1,
            h: 1,
            ..Default::default()
        };
        if let Object::Number(z) = KahluaTableImpl::rawget(&t, &Object::str("z"))? {
            bsl.z = z as i32;
        }
        if let Object::Table(choices) = KahluaTableImpl::rawget(&t, &Object::str("choices"))? {
            bsl.specific_basement = Some(
                KahluaTableImpl::iterate_snapshot(&choices)
                    .into_iter()
                    .filter(|(_, v)| matches!(v, Object::String(_)))
                    .map(|(_, v)| java::trim(&v.java_to_string()).to_string())
                    .filter(|s| !s.is_empty())
                    .collect(),
            );
        }
        bsl.access = KahluaTableImpl::rawget_str(&t, "access")?;
        m.basement_spawn_locations.push(bsl);
    }
    Ok(())
}

/// zombie.basements.BasementsV1.registerBasementSpawnLocation (name and type are not used); `r` is x, y, z, width,
/// height.
pub fn register_basement_spawn_location(
    per_map: &mut Vec<BasementsPerMap>,
    map_id: Option<&str>,
    r: [i32; 5],
    properties: Option<&TableRef>,
) -> R<()> {
    let m = get_or_create_per_map(per_map, map_id)?;
    let mut bsl = BasementSpawnLocation {
        x: r[0],
        y: r[1],
        z: r[2],
        w: r[3],
        h: r[4],
        north: true,
        ..Default::default()
    };
    if let Some(p) = properties {
        let get = |key: &str| KahluaTableImpl::rawget(p, &Object::str(key));
        if let Object::Number(d) = get("StairX")? {
            bsl.stair_x = d as i32;
        }
        if let Object::Number(d) = get("StairY")? {
            bsl.stair_y = d as i32;
        }
        if let Object::String(_) = get("StairDirection")? {
            bsl.north = is_n(p, "StairDirection")?;
        }
        if let Object::String(_) = get("Access")? {
            bsl.access = KahluaTableImpl::rawget_str(p, "Access")?;
        }
    }
    m.basement_spawn_locations.push(bsl);
    Ok(())
}
