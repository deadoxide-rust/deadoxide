//! A Lua state that is over goes back to the allocator (`LuaManager::release`): the JVM collects it, `Rc` cycles do not.
use std::path::Path;
use std::rc::Rc;
use zomboid_engine::zombie::game_window::ClientStartup;
use zomboid_engine::zombie::lua::exposed_game;
use zomboid_engine::zombie::lua::lua_manager::LuaManager;

#[test]
fn a_released_state_is_freed_with_the_scripts_it_loaded() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../..");
    if !root.join("media/lua/shared").is_dir() {
        eprintln!("skipped: no game folder");
        return;
    }
    let startup = Rc::new(ClientStartup::init(&root).expect("startup"));
    let mut lua = LuaManager::init_after(&root, Some(startup.clone())).expect("LuaManager");
    exposed_game::init_shared(&lua.statics).expect("initShared");
    lua.load_dir_base("shared").expect("shared Lua");

    let scripts = std::sync::Arc::downgrade(&startup.shared.get().expect("shared").scripts);
    let (env, statics) = (Rc::downgrade(&lua.env), Rc::downgrade(&lua.statics));
    lua.release();
    drop((lua, startup));
    assert!(env.upgrade().is_none(), "LuaManager.env is still held");
    assert!(statics.upgrade().is_none(), "the statics are still held");
    assert!(scripts.upgrade().is_none(), "the scripts are still held");
}
