//! pz-dump luaitems: the Lua script LuaItemsProbe.java ran on a loaded player's items, run here in a client session that
//! continued the save the probe wrote. luasprites (LuaSpritesProbe.java) and forageinit
//! (ForageInitProbe.java, on freshly seeded generators) and itemtooltip (ItemTooltipProbe.java) run their scripts the same way.

use std::path::Path;
use std::rc::Rc;
use zomboid_engine::org::uncommons::maths::random::cellular_automaton_rng::CellularAutomatonRng;
use zomboid_engine::se::krka::kahlua::j2se::kahlua_table_impl::KahluaTableImpl;
use zomboid_engine::se::krka::kahlua::vm::coroutine::FrameRef;
use zomboid_engine::se::krka::kahlua::vm::kahlua_thread::KahluaThread;
use zomboid_engine::se::krka::kahlua::vm::object::{
    classes, JavaClass, JavaFunction, Object, Throwable,
};
use zomboid_engine::zombie::core::random::rand_abstract::RandAbstract;
use zomboid_engine::zombie::game_window::{ClientStartup, RAND_LUA_SEED, RAND_STANDARD_SEED};
use zomboid_engine::zombie::lua::animals;
use zomboid_engine::zombie::lua::client_boot::MenuSession;
use zomboid_engine::zombie::lua::exposed_player::IsoPlayerObject;
use zomboid_engine::zombie::lua::exposer::JavaStatics;

/// `emit` keeps its lines in a table: the script is the same text on both sides.
const EMIT: &str = "luaitemsOut = {} function emit(s) table.insert(luaitemsOut, s) end";

/// Copies what the probe did not write into its save folder: a folder's files, and those of its folders.
fn copy_missing(from: &Path, to: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(to)?;
    for e in std::fs::read_dir(from)? {
        let e = e?;
        let dest = to.join(e.file_name());
        if e.file_type()?.is_dir() {
            copy_missing(&e.path(), &dest)?;
        } else if !dest.exists() {
            std::fs::copy(e.path(), dest)?;
        }
    }
    Ok(())
}

/// The two generators as the game starts them.
fn reseed(client: &ClientStartup) {
    let rand = |seed| RandAbstract::new(CellularAutomatonRng::new(seed));
    *client.rand_standard.borrow_mut() = rand(RAND_STANDARD_SEED);
    *client.rand_lua.borrow_mut() = rand(RAND_LUA_SEED);
}

/// itemtooltip's `drawn(full)`, `ready()` and `train(player)` (ItemTooltipProbe.java's), luatreatment's and luacraft's `reseed()`.
struct Global(&'static str, Rc<JavaStatics>);

impl JavaFunction for Global {
    fn call(&self, _: &mut KahluaThread, frame: &FrameRef, _: i32) -> Result<i32, Throwable> {
        if self.0 == "ready" {
            if let Some(c) = self.1.state.client.borrow().as_ref() {
                c.textures.borrow_mut().finish_loading();
            }
            return Ok(0);
        }
        if self.0 == "reseed" {
            if let Some(c) = self.1.state.client.borrow().as_ref() {
                reseed(c);
            }
            // the animals draw from a generator of their own; the original's from RandStandard
            self.1.state.live_animals.seed(RAND_STANDARD_SEED);
            return Ok(0);
        }
        if self.0 == "saved" {
            // the hex of what IsoAnimal.save writes, as LuaAnimalsProbe.java's
            let bytes = animals::saved_bytes(&self.1, &frame.get(0)).map_err(Throwable::runtime)?;
            let hex: String = bytes.iter().map(|b| format!("{b:02x}")).collect();
            frame.push(Object::str(&hex))?;
            return Ok(1);
        }
        if self.0 == "train" {
            let Object::Userdata(u) = frame.get(0) else {
                return Err(Throwable::runtime("no player"));
            };
            let p = u.as_any().downcast_ref::<IsoPlayerObject>();
            let mut p = p
                .ok_or_else(|| Throwable::runtime("no player"))?
                .player
                .borrow_mut();
            let client = self.1.state.client.borrow().clone();
            let shared = client.as_ref().and_then(|c| c.shared.get());
            for perk in shared.iter().flat_map(|s| &s.perks.perk_list) {
                // PerkFactory.PerkList is the perks AddPerk made
                let list = &mut p.character.xp.perk_list;
                list.retain(|(id, _)| id != perk.id);
                list.push((perk.id.to_string(), 7));
            }
            p.character.known_recipes.push("Nutritionist".into());
            return Ok(0);
        }
        let mut sb = String::new();
        let mut sr = self.1.state.sprite_renderer.borrow_mut();
        let count = sr.populating.main.num_sprites;
        crate::common::menudraw_dump(&mut sb, "main", &sr.populating.main, false);
        sr.populating.main.num_sprites = 0;
        // the probe writes every path with '/' too
        let sb = sb.replace('\\', "/");
        frame.push(match frame.get(0) {
            Object::Boolean(true) => Object::str(&sb),
            _ => Object::str(&format!(
                "{count} {}",
                zomboid_engine::java::string_hash_code(&sb)
            )),
        })?;
        Ok(1)
    }
    fn java_to_string(&self) -> String {
        self.0.into()
    }
    fn class(&self) -> &'static JavaClass {
        &classes::OBJECT
    }
}

/// A client session that continued a copy of `save`, with `emit` defined.
pub fn session(root: &Path, scratch: &str, save: &Path) -> Result<MenuSession, String> {
    let io = |e: std::io::Error| e.to_string();
    let cache = Path::new(scratch);
    copy_missing(save, &cache.join("Saves/Sandbox/saved-player")).map_err(io)?;
    std::fs::write(cache.join("latestSave.ini"), "saved-player\nSandbox\n").map_err(io)?;
    let mut s = MenuSession::boot(root, scratch, 0, true)?;
    {
        let mut game = s.lm.statics.state.game.borrow_mut();
        game.game_mode = "Sandbox".into();
        game.game_save_world = "saved-player".into();
    }
    s.start_loading();
    for _ in 0..4 {
        s.frame(false)?;
    }
    if s.loading.game.unexpected_error {
        return Err("the save did not load".into());
    }
    if s.world_load.player0.is_none() {
        return Err(format!(
            "the player did not load: {:?}",
            s.world_load.logged
        ));
    }
    s.run_lua(EMIT)?;
    Ok(s)
}

/// The click on "click to start": the world's own UI (UIManager.init, OnGameStart) and a frame of it.
fn enter_world(s: &mut MenuSession) -> Result<(), String> {
    for _ in 0..2100 {
        if s.loading.game.showed_click_to_skip {
            break;
        }
        s.frame(false)?;
    }
    let mut buttons = [false; 8];
    for down in [true, false] {
        buttons[0] = down;
        s.mouse(0, 0, buttons, 100);
        s.frame(false)?;
    }
    if s.ingame.is_none() {
        return Err("the world did not start".into());
    }
    s.run_lua("setGameSpeed(1)")
}

fn luaitems(
    case: &str,
    root: &Path,
    scratch: &str,
    save: &Path,
    script: &Path,
) -> Result<String, String> {
    let mut s = session(root, scratch, save)?;
    if case == "forageinit" {
        let client = s.lm.statics.state.client.borrow().clone();
        let client = client.ok_or("no client startup")?;
        reseed(&client);
    }
    if matches!(
        case,
        "luatreatment"
            | "luacraft"
            | "luabuild"
            | "luaitemfields"
            | "luabreak"
            | "luameal"
            | "luafood"
            | "luaanimals"
    ) {
        let f = Object::Function(Rc::new(Global("reseed", s.lm.statics.clone())));
        KahluaTableImpl::rawset(&s.lm.env, Object::str("reseed"), f);
    }
    if case == "luaanimals" {
        let f = Object::Function(Rc::new(Global("saved", s.lm.statics.clone())));
        KahluaTableImpl::rawset(&s.lm.env, Object::str("saved"), f);
    }
    if case == "luamenu" {
        enter_world(&mut s)?;
    }
    if case == "itemtooltip" {
        s.lm.statics
            .state
            .sprite_renderer
            .borrow_mut()
            .populating
            .main
            .num_sprites = 0;
        for name in ["drawn", "ready", "train"] {
            let f = Object::Function(Rc::new(Global(name, s.lm.statics.clone())));
            KahluaTableImpl::rawset(&s.lm.env, Object::str(name), f);
        }
    }
    if case == "luaticks" {
        return run_ticks(&mut s, script);
    }
    run_script(&mut s, script)
}

/// The script, then the world's frames until it sets `luaticksDone` (its `Events.OnTick` does the steps, as it does in
/// the original's window); what the frames could not do is told at the end.
fn run_ticks(s: &mut MenuSession, script: &Path) -> Result<String, String> {
    enter_world(s)?;
    let text = std::fs::read_to_string(script).map_err(|e| e.to_string())?;
    let result = s.run_lua(&text);
    let mut frames = 0;
    while result.is_ok() && frames < 20000 {
        let done = KahluaTableImpl::rawget(&s.lm.env, &Object::str("luaticksDone"));
        if matches!(done, Ok(Object::Boolean(true))) {
            break;
        }
        s.frame(false)?;
        // the world scene takes the clock each frame, which runs what goes with it (the toxic air and a mask)
        s.world_time();
        frames += 1;
    }
    let mut out = output(s, result)?;
    for e in &s.ingame_errors {
        out.push_str(&format!("INGAME {e}\n"));
    }
    Ok(out)
}

/// What the script emitted, then its failure.
pub fn run_script(s: &mut MenuSession, script: &Path) -> Result<String, String> {
    let script = std::fs::read_to_string(script).map_err(|e| e.to_string())?;
    let result = s.run_lua(&script);
    output(s, result)
}

fn output(s: &mut MenuSession, result: Result<(), String>) -> Result<String, String> {
    let table = KahluaTableImpl::rawget(&s.lm.env, &Object::str("luaitemsOut"));
    let Ok(Object::Table(t)) = table else {
        return Err("no output table".into());
    };
    let mut out = String::new();
    let mut i = 1.0;
    while let Ok(o @ Object::String(_)) = KahluaTableImpl::rawget(&t, &Object::Number(i)) {
        out.push_str(&o.java_to_string());
        out.push('\n');
        i += 1.0;
    }
    if let Err(e) = result {
        out.push_str(&format!("ERROR {e}\n"));
    }
    Ok(out)
}

pub fn route(a: &[String]) -> Option<Result<String, String>> {
    match a {
        [_, case, root, scratch, save, script]
            if matches!(
                case.as_str(),
                "luaitems"
                    | "luasprites"
                    | "luadoors"
                    | "luameal"
                    | "luafood"
                    | "luaanimals"
                    | "luamenu"
                    | "luaticks"
                    | "luabody"
                    | "luatreatment"
                    | "luacraft"
                    | "luabuild"
                    | "luaexercise"
                    | "luabreak"
                    | "luaitemfields"
                    | "luamapstyle"
                    | "luarole"
                    | "forageinit"
                    | "itemtooltip"
            ) =>
        {
            Some(luaitems(
                case,
                Path::new(root),
                scratch,
                Path::new(save),
                Path::new(script),
            ))
        }
        _ => None,
    }
}
