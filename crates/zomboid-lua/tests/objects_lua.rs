//! The map zone file family (`media/maps/<map>/objects.lua`): the game runs it as Lua (metazoneHandler.lua `reloadLuaFile`s
//! it and walks `objects`), so the oracle is a real Lua interpreter evaluating the real file. Every entry of the real
//! Lua's `objects` must equal, key by key and value by value, what `zomboid_content::zones` reads from the same bytes.
use std::path::Path;

use zomboid_content::zones::{canonical, parse_objects_values, Val};

fn lua_canonical(v: &mlua::Value) -> String {
    match v {
        mlua::Value::Nil => "nil".into(),
        mlua::Value::Boolean(b) => b.to_string(),
        mlua::Value::Integer(i) => (*i as f64).to_string(),
        mlua::Value::Number(n) => n.to_string(),
        mlua::Value::String(s) => format!("{:?}", String::from_utf8_lossy(&s.as_bytes())),
        mlua::Value::Table(t) => {
            let mut e: Vec<(String, String)> = Vec::new();
            for pair in t.clone().pairs::<mlua::Value, mlua::Value>() {
                let Ok((k, v)) = pair else { continue };
                let key = match &k {
                    mlua::Value::String(s) => String::from_utf8_lossy(&s.as_bytes()).into_owned(),
                    mlua::Value::Integer(i) => (*i as f64).to_string(),
                    mlua::Value::Number(n) => n.to_string(),
                    other => format!("{other:?}"),
                };
                e.push((key, lua_canonical(&v)));
            }
            e.sort();
            let body: Vec<String> = e.into_iter().map(|(k, v)| format!("{k}={v}")).collect();
            format!("{{{}}}", body.join(","))
        }
        other => format!("<{}>", other.type_name()),
    }
}

#[test]
fn real_muldraugh_matches_real_lua() {
    let p =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../media/maps/Muldraugh, KY/objects.lua");
    let Ok(bytes) = std::fs::read(&p) else {
        eprintln!("SKIPPED: no {}", p.display());
        return;
    };
    let ours = parse_objects_values(&bytes).expect("parse objects.lua");

    let lua = mlua::Lua::new();
    lua.load(&bytes[..])
        .set_name("objects.lua")
        .exec()
        .expect("real Lua runs objects.lua");
    let objects: mlua::Table = lua.globals().get("objects").expect("objects table");
    // one entry at a time: holding all 37,000 values at once runs out of Lua reference slots
    let n = objects.raw_len();
    assert_eq!(ours.len(), n, "number of zones (#objects)");
    let mut keys = 0usize;
    for (i, a) in ours.iter().enumerate() {
        let b: mlua::Value = objects.raw_get(i + 1).expect("entry");
        let (ca, cb) = (canonical(a), lua_canonical(&b));
        assert_eq!(ca, cb, "zone {} differs", i + 1);
        if let Val::Table(arr, map) = a {
            keys += arr.len() + map.len();
        }
    }
    eprintln!(
        "objects.lua: {} zones, {keys} top-level fields, identical to the real Lua",
        ours.len()
    );
}
