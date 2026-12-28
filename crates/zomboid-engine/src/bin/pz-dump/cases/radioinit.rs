//! pz-dump radioinit: ZomboidRadio.Init of a client session that continued a save (pairs with RadioInitProbe.java).

use std::fmt::Write as _;
use std::path::Path;

use zomboid_engine::org::uncommons::maths::random::cellular_automaton_rng::CellularAutomatonRng;
use zomboid_engine::se::krka::kahlua::vm::object::Object;
use zomboid_engine::zombie::core::random::rand_abstract::RandAbstract;
use zomboid_engine::zombie::lua::exposed_radio;

use super::luaitems::{run_script, session};

fn radioinit(root: &Path, scratch: &str, save: &Path, script: &Path) -> Result<String, String> {
    let mut s = session(root, scratch, save)?;
    let statics = s.lm.statics.clone();
    let client = statics.state.client.borrow().clone();
    let client = client.ok_or("no client startup")?;
    let mut out = String::from("== radio\n");
    for phase in ["saved", "new", "months"] {
        exposed_radio::reset(&statics);
        if phase == "months" {
            let options = statics.state.sandbox_options.borrow().clone();
            let options = options.ok_or("no sandbox options")?;
            (options.0.borrow_mut()).set_by_name("TimeSinceApo", &Object::Number(4.0));
        }
        if phase != "saved" {
            s.run_lua("getGameTime():getModData().dynamicRadio = nil; DynamicRadio.channels[1].freq = {88000, 108000}")?;
        }
        let rand = |seed| RandAbstract::new(CellularAutomatonRng::new([0, 0, 0, seed]));
        *client.rand_standard.borrow_mut() = rand(11);
        *client.rand_lua.borrow_mut() = rand(12);
        let version = if phase == "saved" { 253 } else { -1 };
        s.world_init_call(&format!("radio.ZomboidRadio.Init({version})"))?;
        {
            let r = statics.state.radio.borrow();
            let file = r.media_file.as_ref().ok_or("no recorded_media.bin")?;
            out.push_str("FILE ");
            for b in file {
                let _ = write!(out, "{b:02x}");
            }
            let m = r.radio.script_manager.as_ref().ok_or("no script manager")?;
            let _ = write!(out, "\nSAVE\n{}", m.save("\n"));
        }
        s.run_lua(&format!("phase = \"{phase}\"; luaitemsOut = {{}}"))?;
        out.push_str(&run_script(&mut s, script)?);
    }
    Ok(out)
}

pub fn route(a: &[String]) -> Option<Result<String, String>> {
    match a {
        [_, case, root, scratch, save, script] if case == "radioinit" => Some(radioinit(
            Path::new(root),
            scratch,
            Path::new(save),
            Path::new(script),
        )),
        _ => None,
    }
}
