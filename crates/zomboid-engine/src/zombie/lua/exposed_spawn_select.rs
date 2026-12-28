//! LuaManager.GlobalObject.createRegionFile and Core/IsoWorld's selected map and spawn-region state.
//! These are the installed MapSpawnSelect.lua route from a world map to SpawnRegionMgr.
use super::exposed_methods::{ret, ret_bool, ret_str, string_arg_nn, type_error, want_args};
use super::exposer::{Fail, Imp};
use crate::se::krka::kahlua::j2se::kahlua_table_impl::KahluaTableImpl;
use crate::se::krka::kahlua::vm::coroutine::FrameRef;
use crate::se::krka::kahlua::vm::object::{Object, Throwable};
use crate::zombie::map_groups::MapGroups;
use crate::zombie::scripting::objects::resource_location::ResourceLocation;
use std::path::{Component, Path};
use std::rc::Rc;

/// Resolve only installed map Lua files. These globals must not become a route into cache or arbitrary user paths.
fn map_lua_file(s: &Rc<super::exposer::JavaStatics>, filename: &str) -> Option<String> {
    if filename.contains("..") || filename.contains('\0') {
        return None;
    }
    let normalized = filename.replace('\\', "/");
    let relative = normalized.strip_prefix("media/maps/")?;
    if !relative.ends_with(".lua") || relative.contains(':') {
        return None;
    }
    let path = Path::new(relative);
    if path
        .components()
        .any(|part| !matches!(part, Component::Normal(_)))
    {
        return None;
    }
    let client = s.state.client.borrow().clone()?;
    let media_path = format!("maps/{relative}");
    Some(
        client
            .fs
            .get_media_file(&media_path)
            .to_string_lossy()
            .replace('\\', "/"),
    )
}

/// The registered object returned by GameMode.get and ChooseGameInfo.Map.getOnlyForGameMode.
pub(super) fn game_mode_object(s: &Rc<super::exposer::JavaStatics>, id: &str) -> Object {
    let Ok(location) = ResourceLocation::of(id) else {
        return Object::Nil;
    };
    let field = match (location.namespace.as_str(), location.path.as_str()) {
        ("base", "apocalypse") => "APOCALYPSE",
        ("base", "outbreak") => "OUTBREAK",
        ("base", "extinction") => "EXTINCTION",
        ("base", "rising") => "RISING",
        ("base", "sandbox") => "SANDBOX",
        ("base", "tutorial") => "TUTORIAL",
        ("base", "challenges") => "CHALLENGES",
        ("base", "multiplayer") => "MULTIPLAYER",
        ("base", "a really cd da") => "A_REALLY_CDDA",
        ("base", "winter is coming") => "WINTER_IS_COMING",
        ("base", "28 minutes later") => "TWENTY_HEIGHT_MINUTES_LATER",
        ("base", "top of the world") => "TOP_OF_THE_WORLD",
        ("base", "in the woods") => "IN_THE_WOODS",
        ("base", "the bunker") => "THE_BUNKER",
        _ => return Object::Nil,
    };
    s.field("zombie.core.GameMode", field)
}

/// `Core.gameMap` "DEFAULT" replaced by the only map group there is (MapGroups.createGroups, then setWorld(0)).
pub(super) fn default_map(s: &Rc<super::exposer::JavaStatics>) -> Result<String, Fail> {
    let client = s.state.client.borrow().clone().ok_or_else(|| {
        Fail::Lua(Throwable::runtime(
            "not ported: the DEFAULT map without a client startup",
        ))
    })?;
    let mods = super::exposed_mods::current_game(s)?;
    let dirs = super::exposed_mods::mod_dirs(s, &mods)?;
    let mut groups = MapGroups::new();
    // MapGroups.createGroups() defaults includeVanilla=true and includeChallenges=false.
    groups.create_groups(&client.fs, &dirs, mods.get_map_order(), true, false);
    if groups.get_number_of_groups() != 1 {
        return Err(Fail::Java(Throwable::runtime(
            "GameMap is DEFAULT but there are multiple worlds to choose from",
        )));
    }
    let dirs = groups
        .get_map_directories_in_group(0)
        .map_err(|e| Fail::Lua(Throwable::runtime(e)))?;
    let resolved = dirs.join(";");
    s.state.game.borrow_mut().game_map = resolved.clone();
    Ok(resolved)
}

fn spawn_regions(s: &Rc<super::exposer::JavaStatics>, cf: &FrameRef) -> Result<i32, Fail> {
    want_args(0, false, 0)?;
    let client = s.state.client.borrow().clone().ok_or_else(|| {
        Fail::Lua(Throwable::runtime(
            "not ported: createRegionFile without a client startup",
        ))
    })?;
    let map = s.state.game.borrow().game_map.clone();
    let maps = if map == "DEFAULT" {
        default_map(s)?
    } else {
        map
    };

    let result = s.platform.new_table();
    let mut index = 1_i32;
    for dir in maps.split(';').map(str::trim).filter(|dir| !dir.is_empty()) {
        let file = format!("maps/{dir}/spawnpoints.lua");
        if !client.fs.get_media_file(&file).is_file() {
            continue;
        }
        let region = s.platform.new_table();
        KahluaTableImpl::rawset(&region, Object::str("name"), Object::str(dir));
        KahluaTableImpl::rawset(
            &region,
            Object::str("file"),
            Object::str(&format!("media/{file}")),
        );
        KahluaTableImpl::rawset_int(&result, index, Object::Table(region));
        index += 1;
    }
    ret(cf, Object::Table(result))
}

/// LuaManager.GlobalObject methods used by single-player MapSpawnSelect.
pub fn global(name: &str) -> Option<Imp> {
    Some(match name {
        "createRegionFile" => |s, _, cf, _| spawn_regions(s, cf),
        // The dedicated server branch is not part of the desktop single-player route.
        "getServerSpawnRegions" => |_, _, cf, n| {
            want_args(n, false, 0)?;
            ret(cf, Object::Nil)
        },
        "setSpawnRegion" => |s, _, cf, n| {
            want_args(n, false, 1)?;
            s.state.game.borrow_mut().spawn_region = Some(string_arg_nn(cf, 0)?);
            Ok(0)
        },
        "fileExists" => |s, _, cf, n| {
            want_args(n, false, 1)?;
            let filename = string_arg_nn(cf, 0)?;
            let exists = map_lua_file(s, &filename).is_some_and(|path| Path::new(&path).is_file());
            ret_bool(cf, exists)
        },
        "reloadLuaFile" => |s, thread, cf, n| {
            want_args(n, false, 1)?;
            let filename = string_arg_nn(cf, 0)?;
            let Some(path) = map_lua_file(s, &filename) else {
                return Ok(0);
            };
            s.loader.borrow_mut().remove_loaded(&path);
            let _ = s.run_lua(thread, &path)?;
            Ok(0)
        },
        // zombie.Lua.LuaManager.GlobalObject.mergeTable: copy each dense array in order into a new table.
        "mergeTable" => |s, _, cf, n| {
            let result = s.platform.new_table();
            let mut index = 1_i32;
            for i in 0..n {
                let table = match cf.get(i) {
                    Object::Table(table) => table,
                    other => return Err(type_error("KahluaTableImpl", &other)),
                };
                let length = KahluaTableImpl::len(&table)?;
                for j in 1..=length {
                    let value = KahluaTableImpl::rawget_int(&table, j)?;
                    if !value.is_nil() {
                        KahluaTableImpl::rawset_int(&result, index, value);
                        index += 1;
                    }
                }
            }
            ret(cf, Object::Table(result))
        },
        _ => return None,
    })
}

/// `zombie.core.GameMode.get(ResourceLocation)`: the registered game-mode object, or null for an unknown id.
pub fn static_method(class: &str, name: &str) -> Option<Imp> {
    if (class, name) != ("zombie.core.GameMode", "get") {
        return None;
    }
    Some(|s, _, cf, n| {
        want_args(n, false, 1)?;
        let id = super::exposed_boot::resource_location_id(cf, 0)?;
        ret(cf, game_mode_object(s, &id))
    })
}

/// `Core` and `IsoWorld` map selection metadata used when the user clicks a region.
pub fn instance_method(class: &str, name: &str) -> Option<Imp> {
    Some(match (class, name) {
        ("zombie.core.Core", "setSelectedMap") => |s, _, cf, n| {
            want_args(n, true, 1)?;
            s.state.game.borrow_mut().selected_map = Some(string_arg_nn(cf, 1)?);
            Ok(0)
        },
        ("zombie.core.Core", "getSelectedMap") => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let map = s.state.game.borrow().selected_map.clone();
            ret_str(cf, map.as_deref())
        },
        ("zombie.iso.IsoWorld", "setSpawnRegion") => |s, _, cf, n| {
            want_args(n, true, 1)?;
            s.state.game.borrow_mut().spawn_region = Some(string_arg_nn(cf, 1)?);
            Ok(0)
        },
        ("zombie.iso.IsoWorld", "getSpawnRegion") => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let region = s.state.game.borrow().spawn_region.clone();
            ret_str(cf, region.as_deref())
        },
        _ => return None,
    })
}
