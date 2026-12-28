//! `ItemPickerJava` and what the rolls read beside it, made from the game's own Lua.
use super::{LootMedia, StashInfo};
use crate::zombie::characters::survivor_factory::SurvivorFactory;
use std::path::Path;

/// zombie.worldMap.MapDefinitions.initDefinitionsFromLua: the string keys of `LootMaps.Init`, in table order.
pub(crate) fn map_definition_ids(
    env: &crate::se::krka::kahlua::vm::object::TableRef,
) -> Result<Vec<String>, crate::se::krka::kahlua::vm::object::Throwable> {
    use crate::se::krka::kahlua::j2se::kahlua_table_impl::KahluaTableImpl;
    use crate::se::krka::kahlua::vm::object::Object;
    let Object::Table(maps) = KahluaTableImpl::rawget(env, &Object::str("LootMaps"))? else {
        return Ok(Vec::new());
    };
    let Object::Table(init) = KahluaTableImpl::rawget(&maps, &Object::str("Init"))? else {
        return Ok(Vec::new());
    };
    Ok(KahluaTableImpl::iterate_snapshot(&init)
        .into_iter()
        .filter(|(k, _)| matches!(k, Object::String(_)))
        .map(|(k, _)| k.java_to_string())
        .collect())
}

/// The state the loot rolls start from, as the game makes it with its own shared and server Lua.
pub struct LootTables {
    pub startup: std::rc::Rc<crate::zombie::game_window::ClientStartup>,
    pub picker: crate::zombie::inventory::item_picker_java::ItemPickerJava,
    pub sandbox: std::rc::Rc<crate::zombie::lua::exposed_methods::SandboxOptionsObject>,
    pub stash: StashInfo,
    /// The recorded media of the Lua `RecMedia` table, registered as ISRecordedMedia.init does.
    pub media: LootMedia,
    /// `SurvivorFactory`'s female forenames, male forenames and surnames, counted.
    pub survivor_names: Option<[i32; 3]>,
    /// `VehicleType.vehicles` and `specialVehicles` after `VehicleType.init`.
    pub vehicle_types: crate::zombie::vehicles::vehicle_type::VehicleTypes,
}

impl LootTables {
    /// The client's startup, LoadDirBase of shared and server, IsoWorld.init's distribution merge events, then
    /// `ItemPickerJava.Parse` and `InitSandboxLootSettings` (with the default sandbox options: a world with others calls
    /// `picker.init_sandbox_loot_settings` again). `scripts`: ScriptManager.instance when this process already loaded it.
    pub fn load(
        root: &Path,
        cache_dir: &str,
        scripts: Option<std::sync::Arc<crate::zombie::scripting::script_manager::ScriptManager>>,
    ) -> Result<LootTables, String> {
        Self::from_lua(root, Self::lua_state(root, cache_dir, scripts)?)
    }

    /// The client's startup and LoadDirBase of shared and server: the part of `load` a WorldGenRuntime reads its
    /// tables from too (the original has one Lua state for both).
    pub fn lua_state(
        root: &Path,
        cache_dir: &str,
        scripts: Option<std::sync::Arc<crate::zombie::scripting::script_manager::ScriptManager>>,
    ) -> Result<crate::zombie::lua::lua_manager::LuaManager, String> {
        use crate::zombie::game_window::ClientStartup;
        use crate::zombie::lua::lua_manager::LuaManager;
        use std::rc::Rc;

        let startup = ClientStartup::init(root).map_err(|e| format!("startup: {e}"))?;
        if let Some(s) = scripts {
            let _ = startup.loaded_scripts.set(s);
        }
        let mut lm = LuaManager::init_after(root, Some(Rc::new(startup)))
            .map_err(|e| format!("init: {e:?}"))?;
        *lm.statics.cache_dir.borrow_mut() = Some(cache_dir.to_string());
        crate::zombie::lua::exposed_game::init_shared(&lm.statics)
            .map_err(|e| format!("initShared: {e}"))?;
        for dir in ["shared", "server"] {
            lm.load_dir_base(dir)
                .map_err(|e| format!("LoadDirBase {dir}: {e:?}"))?;
        }
        Ok(lm)
    }

    /// `load` after `lua_state`; the state is over when this returns.
    pub fn from_lua(
        root: &Path,
        mut lm: crate::zombie::lua::lua_manager::LuaManager,
    ) -> Result<LootTables, String> {
        use crate::se::krka::kahlua::j2se::kahlua_table_impl::KahluaTableImpl;
        use crate::se::krka::kahlua::vm::object::Object;
        use crate::zombie::inventory::item_picker_java::ItemPickerJava;

        for e in [
            "OnPreDistributionMerge",
            "OnDistributionMerge",
            "OnPostDistributionMerge",
        ] {
            lm.events
                .trigger_event(e, &lm.env, &mut lm.thread, &[])
                .map_err(|e| format!("event: {e:?}"))?;
        }
        let startup = lm
            .statics
            .state
            .client
            .borrow()
            .clone()
            .ok_or("no client startup")?;
        let mut picker = ItemPickerJava::default();
        picker
            .parse(&lm.env, &startup)
            .map_err(|e| format!("ItemPickerJava.Parse: {e:?}"))?;
        let so = crate::zombie::lua::exposed_methods::sandbox_options_instance(
            &lm.statics,
            &mut lm.thread,
        )
        .map_err(|e| format!("SandboxOptions.instance: {e:?}"))?;
        picker.init_sandbox_loot_settings(&so.0.borrow());

        // StashSystem.initAllStashes: one possible stash building per `StashDescriptions` entry
        let mut stash = StashInfo::default();
        if let Object::Table(t) =
            KahluaTableImpl::rawget(&lm.env, &Object::str("StashDescriptions"))
                .map_err(|e| format!("StashDescriptions: {e:?}"))?
        {
            for (_, v) in KahluaTableImpl::iterate_snapshot(&t) {
                if let Object::Table(d) = v {
                    stash.possible += 1;
                    if let Some(item) = KahluaTableImpl::rawget_str(&d, "item")
                        .map_err(|e| format!("stash item: {e:?}"))?
                    {
                        stash.items.insert(item);
                    }
                }
            }
        }
        // MapDefinitions.definitions: the `LootMaps.Init` keys of the Lua environment (the client Lua defines them)
        stash.map_definitions =
            map_definition_ids(&lm.env).map_err(|e| format!("LootMaps.Init: {e:?}"))?;

        let mut entries = Vec::new();
        if let Object::Table(t) = KahluaTableImpl::rawget(&lm.env, &Object::str("RecMedia"))
            .map_err(|e| format!("RecMedia: {e:?}"))?
        {
            for (k, v) in KahluaTableImpl::iterate_snapshot(&t) {
                if let Object::Table(d) = v {
                    let category = KahluaTableImpl::rawget_str(&d, "category")
                        .map_err(|e| format!("RecMedia category: {e:?}"))?
                        .unwrap_or_default();
                    let spawning = match KahluaTableImpl::rawget(&d, &Object::str("spawning")) {
                        Ok(Object::Number(n)) => n as i32,
                        _ => 0,
                    };
                    entries.push((category, k.java_to_string(), spawning));
                }
            }
        }
        entries.sort_by(|a, b| a.1.encode_utf16().cmp(b.1.encode_utf16()));
        let media = LootMedia::new(Vec::new(), &entries);
        let lua =
            std::fs::read_to_string(root.join("media/lua/shared/NPCs/MainCreationMethods.lua"))
                .map_err(|e| format!("MainCreationMethods.lua: {e}"))?;
        let f = SurvivorFactory::from_main_creation_methods(&lua, &mut |k| Ok(k.to_string()))?;
        let names = [&f.female_forenames, &f.male_forenames, &f.surnames].map(|l| l.len() as i32);
        let vehicle_types = {
            use crate::zombie::vehicles::vehicle_type::VehicleTypes;
            let shared = startup.shared.get().ok_or("no scripts loaded")?;
            let vehicles = &shared.scripts.vehicles;
            let known =
                |name: &str| crate::zombie::vehicles::vehicle_script_of(vehicles, name).is_some();
            VehicleTypes::init(&lm.env, &known).map_err(|e| format!("VehicleType.init: {e:?}"))?
        };
        lm.release();
        Ok(LootTables {
            startup,
            picker,
            sandbox: so,
            stash,
            media,
            survivor_names: Some(names),
            vehicle_types,
        })
    }
}
