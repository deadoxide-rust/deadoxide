//! `pz-dump cutawaymask <root> <scratch>`: the port's wall cutaway mask choice (zomboid_engine::zombie::iso::
//! iso_grid_square_cutaway) over the real tile definitions, printed as tests/original_probe/CutawayMaskProbe.java prints the
//! original's `DoCutawayShader`, `DoCutawayShaderSprite`, `hasCutawayCapableWallNorth/West` and
//! `calculateCutawayOutlineAlpha`. The sections, their loops and their line formats are the probe's (A, B, B2, C, D1-D4, E, F).
use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::path::Path;

use zomboid_engine::zombie::core::tile_property_alias_map::TilePropertyAliasMap;
use zomboid_engine::zombie::iso::iso_directions::IsoDirections;
use zomboid_engine::zombie::iso::iso_grid_square::IsoGridSquare;
use zomboid_engine::zombie::iso::iso_grid_square_cutaway::{
    calculate_cutaway_outline_alpha, do_cutaway_shader, do_cutaway_shader_sprite,
    has_cutaway_capable_wall_north, has_cutaway_capable_wall_west, CutawayDoorWindow, CutawayEdge,
    CutawayFlags, CutawayGates, CutawayNeighbours, CutawayShaderResult, CutawaySprite,
    CutawaySpritePass, CutawayWallObject,
};
use zomboid_engine::zombie::iso::iso_object::{IsoDoor, IsoObject, IsoThumpable, ObjectKind};
use zomboid_engine::zombie::iso::sprite::iso_sprite_manager::{IsoSpriteManager, SpriteRef};
use zomboid_engine::zombie::iso::sprite_details::iso_flag_type::IsoFlagType;
use zomboid_engine::zombie::iso::sprite_details::iso_object_type::IsoObjectType;

const FLAGS_B: [[i32; 5]; 2] = [[0, 0, 0, 0, 0], [1, 2, 3, 0, 1]];
const CAPS_B: [i32; 2] = [0, 31];

fn flags_of(i: i32) -> [i32; 5] {
    [(i >> 8) & 3, (i >> 6) & 3, (i >> 4) & 3, (i >> 2) & 3, i & 3]
}

fn fl(f: &[i32; 5]) -> String {
    format!("{}{}{}{}{}", f[0], f[1], f[2], f[3], f[4])
}

fn flags(f: &[i32; 5]) -> CutawayFlags {
    CutawayFlags {
        self_: f[0],
        n: f[1],
        s: f[2],
        w: f[3],
        e: f[4],
    }
}

/// The capability bits of the probe's `place`: 0 N-wall of E, 1 N-wall of W, 2 W-wall of N, 3 W-wall of S, 4 N-wall of self.
fn caps(k: i32) -> CutawayNeighbours {
    CutawayNeighbours {
        north_of_e: k & 1 != 0,
        north_of_w: k & 2 != 0,
        west_of_n: k & 4 != 0,
        west_of_s: k & 8 != 0,
        north_of_self: k & 16 != 0,
    }
}

fn b(v: bool) -> &'static str {
    if v {
        "1"
    } else {
        "0"
    }
}

fn esc(s: &str) -> String {
    let mut out = String::new();
    for u in s.encode_utf16() {
        if !(0x20..=0x7e).contains(&u) {
            let _ = write!(out, "\\u{u:04x}");
        } else {
            out.push(u as u8 as char);
        }
    }
    out
}

fn dir_name(d: IsoDirections) -> &'static str {
    d.name()
}

fn join(ev: &[String], compact: bool) -> String {
    let v: Vec<&str> = ev
        .iter()
        .filter(|e| !compact || e.starts_with("tex "))
        .map(String::as_str)
        .collect();
    v.join(" ; ")
}

fn tex_file(path: &str) -> &str {
    path.strip_prefix("media/").unwrap_or(path)
}

fn edge_name(e: CutawayEdge) -> &'static str {
    match e {
        CutawayEdge::N => "N",
        CutawayEdge::W => "W",
        CutawayEdge::SE => "SE",
    }
}

fn shader_events(res: &CutawayShaderResult, dir: IsoDirections) -> Vec<String> {
    let mut ev = Vec::new();
    if !res.cutaway {
        return ev;
    }
    if res.garage_door_prerender {
        ev.push(format!("pre {}", dir_name(dir)));
    }
    for p in &res.passes {
        ev.push(format!(
            "tex {} {} {} {} {}",
            tex_file(p.texture.path()),
            p.x,
            p.y,
            p.w,
            p.h
        ));
        ev.push(format!("depth {}", p.depth_preset.name()));
        ev.push("tex2 0 0 0 0".to_string());
        ev.push(format!("extra {}", p.tex_render.name()));
        if p.outline_alpha_north_south.is_some() {
            ev.push(format!(
                "alpha {}",
                calculate_cutaway_outline_alpha(None).to_bits() as i32
            ));
        }
        ev.push("draw".to_string());
        if let Some(a) = p.attached {
            ev.push(format!("mod {}", edge_name(p.edge)));
            ev.push(format!(
                "attached {} {} {} {} {} {}",
                dir_name(dir),
                a.x,
                a.y,
                a.w,
                a.h,
                a.tex_render.name()
            ));
            ev.push("mod null".to_string());
        }
    }
    ev.push("extra null".to_string());
    ev.push("clear".to_string());
    ev.push("clearverts".to_string());
    ev
}

fn sprite_events(passes: &[CutawaySpritePass], dir: IsoDirections) -> Vec<String> {
    let mut ev = Vec::new();
    for p in passes {
        ev.push(format!("tex wallcutaways.png {} {} {} {}", p.x, p.y, p.w, p.h));
        for d in &p.depth_presets {
            ev.push(format!("depth {}", d.name()));
            ev.push("tex2 0 0 0 0".to_string());
        }
        ev.push(format!("extra {}", p.tex_render.name()));
        ev.push(format!("bind {}", dir_name(dir)));
    }
    ev
}

struct Ctx {
    sm: IsoSpriteManager,
    alias: TilePropertyAliasMap,
}

impl Ctx {
    fn has(&self, s: SpriteRef, f: IsoFlagType) -> bool {
        self.sm.sprite(s).properties.has(f)
    }
    fn prop(&self, s: SpriteRef, name: &str) -> Option<String> {
        self.sm
            .sprite(s)
            .properties
            .get(&self.alias, name)
            .map(str::to_string)
    }
    fn has_prop(&self, s: SpriteRef, name: &str) -> bool {
        self.sm.sprite(s).properties.has_str(&self.alias, name)
    }
    fn is_wall(&self, s: SpriteRef) -> bool {
        self.sm.sprite(s).tile_type == IsoObjectType::wall
    }
    fn new_sprite(&mut self, name: &str, flags: &[IsoFlagType]) -> SpriteRef {
        let r = self.sm.create_sprite(None);
        let sp = self.sm.sprite_mut(r);
        sp.name = Some(name.to_string());
        for f in flags {
            sp.properties.set(*f);
        }
        r
    }
    fn set_prop(&mut self, s: SpriteRef, name: &str, value: &str) {
        let alias = &self.alias;
        self.sm
            .sprite_mut(s)
            .properties
            .set_str(alias, name, value, true);
    }
    fn obj(&self, s: SpriteRef) -> CutawayWallObject<'_> {
        CutawayWallObject::from_sprite(&self.sm, &self.alias, s)
    }
}

/// The probe's `shader(...)`: the events and the ` cut=.. ol=..` suffix.
#[allow(clippy::too_many_arguments)]
fn shader(
    c: &Ctx,
    sprite: SpriteRef,
    dir: IsoDirections,
    f: &[i32; 5],
    k: i32,
    bw: [bool; 4],
    gate: i32,
    tex_loaded: Option<i32>,
) -> (Vec<String>, String) {
    let t = tex_loaded.unwrap_or(15);
    let res = do_cutaway_shader(
        c.obj(sprite),
        dir,
        flags(f),
        caps(k),
        CutawayDoorWindow {
            door_n: bw[0],
            door_w: bw[1],
            window_n: bw[2],
            window_w: bw[3],
        },
        CutawayGates {
            lowest_cutaway_object_n_is_obj: gate != 3,
            lowest_cutaway_object_w_is_obj: gate != 3,
            render_window_frame_outline: gate == 2,
        },
        [t & 1 != 0, t & 2 != 0, t & 4 != 0, t & 8 != 0],
    );
    let ol = res.passes.iter().any(|p| p.outline);
    let ev = shader_events(&res, dir);
    (ev, format!(" cut={} ol={}", b(res.cutaway), b(ol)))
}

struct SpriteCall<'a> {
    c: &'a Ctx,
    sprite: SpriteRef,
    dir: IsoDirections,
    f: [i32; 5],
    k: i32,
    tex: (i32, i32, f32),
    has_tex: bool,
    tex_ok: bool,
}

/// The probe's `sprite(...)`: the events and the ` ; throws ...` suffix.
fn sprite(call: SpriteCall<'_>) -> (Vec<String>, String) {
    let name = call
        .c
        .sm
        .sprite(call.sprite)
        .name
        .clone()
        .unwrap_or_default();
    let r = do_cutaway_shader_sprite(
        CutawaySprite {
            name: &name,
            is_wall_se: call.c.has(call.sprite, IsoFlagType::WallSE),
            texture: call.has_tex.then_some(call.tex),
        },
        call.dir,
        flags(&call.f),
        caps(call.k),
        call.tex_ok,
    );
    let finally = || {
        vec![
            "extra null".to_string(),
            "clear".to_string(),
            "clearverts".to_string(),
        ]
    };
    match r {
        Ok(passes) => {
            let mut ev = sprite_events(&passes, call.dir);
            if call.tex_ok {
                ev.extend(finally());
            }
            (ev, String::new())
        }
        Err(e) => {
            // the ArithmeticException is thrown before the try block; the NumberFormatException inside it
            let ev = if e.starts_with("java.lang.ArithmeticException") {
                Vec::new()
            } else {
                finally()
            };
            (ev, format!(" ; throws {}", esc(&e)))
        }
    }
}

pub fn cutawaymask(root: &Path) -> Result<String, String> {
    let (sm, mut alias) = crate::common::vanilla_sprite_manager(root)?;
    // extra property values (the probe adds the same)
    let extra: [(&str, &[&str]); 2] = [
        (
            "WindowShape",
            &["0", "20", "21", "22", "-1", "abc", " 7 ", "", "+3"],
        ),
        ("CutawayHint", &["Other", "doubledoorleft", "GarageDoorLeft "]),
    ];
    for (name, vals) in extra {
        let id = alias
            .get_id_from_property_name(name)
            .ok_or_else(|| format!("no property {name}"))?;
        let tp = &mut alias.properties[id];
        for v in vals {
            if !tp.id_map.contains_key(*v) {
                tp.possible_values.push((*v).to_string());
                tp.id_map.insert((*v).to_string(), tp.possible_values.len() - 1);
            }
        }
    }
    let mut c = Ctx { sm, alias };
    let mut sb = String::new();

    let mut names: Vec<(String, SpriteRef)> = c
        .sm
        .named_map
        .iter()
        .map(|(k, v)| (k.clone(), *v))
        .collect();
    names.sort_unstable_by(|a, b| a.0.cmp(&b.0));

    let (mut plain_wall, mut wall_w, mut plain_wall_se) = (None, None, None);
    for (_, s) in &names {
        let s = *s;
        if !c.is_wall(s)
            || c.has(s, IsoFlagType::WallSE)
            || c.has_prop(s, "CutawayHint")
            || c.has_prop(s, "WindowShape")
            || c.has_prop(s, "GarageDoor")
        {
            continue;
        }
        if plain_wall.is_none() && c.has(s, IsoFlagType::WallN) && c.sm.sprite(s).cut_n {
            plain_wall = Some(s);
        }
        if wall_w.is_none() && c.has(s, IsoFlagType::WallW) && c.sm.sprite(s).cut_w {
            wall_w = Some(s);
        }
        if plain_wall.is_some() && wall_w.is_some() {
            break;
        }
    }
    for (_, s) in &names {
        if c.has(*s, IsoFlagType::WallSE) {
            plain_wall_se = Some(*s);
            break;
        }
    }
    let (plain_wall, wall_w, plain_wall_se) = (
        plain_wall.ok_or("no plain wall")?,
        wall_w.ok_or("no west wall")?,
        plain_wall_se.ok_or("no WallSE")?,
    );
    let nm = |c: &Ctx, s: SpriteRef| c.sm.sprite(s).name.clone().unwrap_or_default();
    let _ = writeln!(
        sb,
        "plainwall {} wallw {} wallse {}",
        nm(&c, plain_wall),
        nm(&c, wall_w),
        nm(&c, plain_wall_se)
    );

    // the real (garage, hint, shape) combinations
    let mut tuples: BTreeMap<String, SpriteRef> = BTreeMap::new();
    let mut tuple_count: BTreeMap<String, i32> = BTreeMap::new();
    for (_, s) in &names {
        let s = *s;
        let hint = c.prop(s, "CutawayHint");
        let shape = c.prop(s, "WindowShape");
        let g = c.has_prop(s, "GarageDoor");
        if hint.is_none() && shape.is_none() && !g {
            continue;
        }
        let key = format!(
            "g{} h={} s={}",
            b(g),
            hint.as_deref().unwrap_or("-"),
            shape.as_deref().unwrap_or("-")
        );
        tuples.entry(key.clone()).or_insert(s);
        *tuple_count.entry(key).or_insert(0) += 1;
    }
    for (k, s) in &tuples {
        let _ = writeln!(sb, "tuple {} {} {}", k, nm(&c, *s), tuple_count[k]);
    }

    // A
    for dir in [IsoDirections::NW, IsoDirections::SE] {
        for i in 0..1024 {
            let f = flags_of(i);
            for k in 0..32 {
                let (ev, _) = shader(&c, plain_wall, dir, &f, k, [false; 4], 0, None);
                let _ = writeln!(sb, "A {} f={} c={} | {}", dir_name(dir), fl(&f), k, join(&ev, true));
            }
        }
    }

    // B, B2
    for (k, s) in &tuples {
        sweep(&c, &mut sb, "B", k, *s, true);
    }
    let hints: [Option<&str>; 11] = [
        None,
        Some("DoubleDoorLeft"),
        Some("DoubleDoorRight"),
        Some("DoubleWindowLeft"),
        Some("DoubleWindowRight"),
        Some("GarageDoorLeft"),
        Some("GarageDoorMiddle"),
        Some("GarageDoorRight"),
        Some("Other"),
        Some("doubledoorleft"),
        Some("GarageDoorLeft "),
    ];
    let shapes: [Option<&str>; 20] = [
        None,
        Some("0"),
        Some("1"),
        Some("2"),
        Some("5"),
        Some("9"),
        Some("10"),
        Some("11"),
        Some("17"),
        Some("18"),
        Some("19"),
        Some("20"),
        Some("21"),
        Some("22"),
        Some("-1"),
        Some("abc"),
        Some(" 7 "),
        Some(""),
        Some("+3"),
        Some("16"),
    ];
    for h in hints {
        for sh in shapes {
            if h.is_some() && sh.is_some() && sh != Some("5") && sh != Some("20") {
                continue;
            }
            let g = h.is_some_and(|h| h.starts_with("GarageDoor"));
            let s = c.new_sprite("synthetic_wall", &[]);
            if let Some(h) = h {
                c.set_prop(s, "CutawayHint", h);
            }
            if let Some(sh) = sh {
                c.set_prop(s, "WindowShape", sh);
            }
            if g {
                c.set_prop(s, "GarageDoor", "1");
            }
            let key = format!(
                "g{} h={} s={}",
                b(g),
                h.unwrap_or("null"),
                sh.unwrap_or("null")
            );
            sweep(&c, &mut sb, "B2", &key, s, false);
        }
    }

    // C
    for dir in [
        IsoDirections::N,
        IsoDirections::W,
        IsoDirections::NW,
        IsoDirections::SE,
        IsoDirections::S,
    ] {
        for t in 0..16 {
            let (ev, x) = shader(&c, plain_wall, dir, &FLAGS_B[1], 31, [true; 4], 1, Some(t));
            let _ = writeln!(sb, "C {} t={} | {} ;{}", dir_name(dir), t, join(&ev, false), x);
        }
    }

    // D1
    for variant in 0..3 {
        let spr = if variant == 1 { plain_wall_se } else { plain_wall };
        let dir = if variant == 2 {
            IsoDirections::SE
        } else {
            IsoDirections::NW
        };
        for i in 0..1024 {
            let f = flags_of(i);
            for k in 0..32 {
                let (ev, err) = sprite(SpriteCall {
                    c: &c,
                    sprite: spr,
                    dir,
                    f,
                    k,
                    tex: if variant == 1 { (6, 196, 0.0) } else { (66, 226, 0.0) },
                    has_tex: true,
                    tex_ok: true,
                });
                let _ = writeln!(
                    sb,
                    "D1 {} {} f={} c={} | {}{}",
                    variant,
                    dir_name(dir),
                    fl(&f),
                    k,
                    join(&ev, true),
                    err
                );
            }
        }
    }

    // D2
    let mut sprites: Vec<SpriteRef> = Vec::new();
    let mut other = [0, 0];
    for (n, s) in &names {
        let mut pick = false;
        if n.contains("fencing_01_11") || n.contains("carpentry_02_80") || n.contains("spiffos_01_71") {
            pick = true;
        } else if n.contains("location_community_medical") || n.contains("walls_exterior_roofs") {
            let cat = usize::from(!n.contains("location_community_medical"));
            let tail = &n[n.rfind('_').map_or(0, |i| i + 1)..];
            // Integer.parseInt: a name whose tail is not a plain int gets MIN_VALUE (matches no special id)
            let id = zomboid_engine::java::parse_int(tail).unwrap_or(i32::MIN);
            let special = if cat == 0 {
                matches!(id, 45 | 46 | 47 | 147 | 148 | 149)
            } else {
                matches!(id, 4 | 17 | 28 | 41)
            };
            if special {
                pick = true;
            } else if other[cat] < 3 {
                other[cat] += 1;
                pick = true;
            }
        }
        if pick {
            sprites.push(*s);
        }
    }
    let synth = [
        "location_community_medical_01_abc",
        "location_community_medical",
        "location_community_medical_",
        "walls_exterior_roofs_01_",
        "walls_exterior_roofs_01_4",
        "walls_exterior_roofs_01_28",
        "walls_exterior_roofs_03_28",
        "walls_exterior_roofs_01_17",
        "walls_exterior_roofs_01_41",
        "location_community_medical_01_45x",
        "fencing_01_110",
        "spiffos_01_71",
        "walls_exterior_roofs_01_+4",
        "walls_exterior_roofs_01_\u{664}",
        "walls_exterior_roofs_01_99999999999",
        "walls_exterior_roofs_\n_17",
        "location_community_medical_01_-3",
        "plain_name",
    ];
    for sn in synth {
        let s = c.new_sprite(sn, &[]);
        sprites.push(s);
    }
    sprites.push(plain_wall);
    sprites.push(plain_wall_se);
    let synth_se = c.new_sprite("walls_exterior_roofs_01_4", &[IsoFlagType::WallSE]);
    sprites.push(synth_se);
    let texs: [(i32, i32, f32); 2] = [(66, 226, 0.0), (33, 113, 3.7)];
    for s in &sprites {
        for dir in [
            IsoDirections::N,
            IsoDirections::NW,
            IsoDirections::W,
            IsoDirections::SE,
            IsoDirections::S,
        ] {
            for tx in texs {
                for ts in 1..=2 {
                    for k in CAPS_B {
                        let f = FLAGS_B[1];
                        let (ev, err) = sprite(SpriteCall {
                            c: &c,
                            sprite: *s,
                            dir,
                            f,
                            k,
                            tex: tx,
                            has_tex: true,
                            tex_ok: true,
                        });
                        let _ = writeln!(
                            sb,
                            "D2 {} ws={} {} tex={}x{}@{} ts={} f={} c={} | {}{}",
                            esc(&nm(&c, *s)),
                            b(c.has(*s, IsoFlagType::WallSE)),
                            dir_name(dir),
                            tx.0,
                            tx.1,
                            tx.2.to_bits() as i32,
                            ts,
                            fl(&f),
                            k,
                            join(&ev, false),
                            err
                        );
                    }
                }
            }
        }
    }
    // D3, D4
    for g in 0..4 {
        let (ev, err) = sprite(SpriteCall {
            c: &c,
            sprite: plain_wall,
            dir: IsoDirections::NW,
            f: FLAGS_B[1],
            k: 31,
            tex: (66, 226, 0.0),
            has_tex: g != 1,
            tex_ok: g != 2,
        });
        let _ = writeln!(sb, "D3 {} | {}{}", g, join(&ev, false), err);
    }
    for oy in [-3.5f32, -0.5, 2.9, 1.0e10, f32::NAN] {
        let (ev, err) = sprite(SpriteCall {
            c: &c,
            sprite: plain_wall,
            dir: IsoDirections::NW,
            f: FLAGS_B[1],
            k: 31,
            tex: (70, 230, oy),
            has_tex: true,
            tex_ok: true,
        });
        let _ = writeln!(sb, "D4 {} | {}{}", oy.to_bits() as i32, join(&ev, false), err);
    }

    // E
    let kf: [(&str, IsoFlagType); 8] = [
        ("WallN", IsoFlagType::WallN),
        ("WallW", IsoFlagType::WallW),
        ("WallNW", IsoFlagType::WallNW),
        ("DoorWallN", IsoFlagType::DoorWallN),
        ("DoorWallW", IsoFlagType::DoorWallW),
        ("WindowN", IsoFlagType::WindowN),
        ("WindowW", IsoFlagType::WindowW),
        ("WallSE", IsoFlagType::WallSE),
    ];
    let mut kinds: BTreeMap<String, SpriteRef> = BTreeMap::new();
    for (_, s) in &names {
        let s = *s;
        let mut k = String::new();
        for (n, f) in &kf {
            k.push_str(if c.has(s, *f) { n } else { "" });
            k.push('/');
        }
        k.push_str(if c.sm.sprite(s).cut_n { "cutN" } else { "-" });
        k.push('/');
        k.push_str(if c.sm.sprite(s).cut_w { "cutW" } else { "-" });
        k.push_str("/g=");
        k.push_str(c.prop(s, "GarageDoor").as_deref().unwrap_or("-"));
        kinds.entry(k).or_insert(s);
    }
    let mut item_name: Vec<String> = Vec::new();
    let mut item_obj: Vec<(SpriteRef, String)> = Vec::new();
    for (k, s) in &kinds {
        let garage = !k.ends_with("g=-");
        item_name.push(format!("{k}#obj"));
        item_obj.push((*s, "obj".to_string()));
        if garage {
            for v in ["door", "thump"] {
                for north in 0..2 {
                    for open in 0..2 {
                        item_name.push(format!("{k}#{v} n{north} o{open}"));
                        item_obj.push((*s, format!("{v} {north} {open}")));
                    }
                }
            }
        }
    }
    let _ = writeln!(sb, "kinds {} items {}", kinds.len(), item_name.len());
    let _ = writeln!(sb, "E null | N=false W=false");
    cap_line(&c, &mut sb, "E empty", &[], &item_obj);
    for i in 0..item_name.len() {
        cap_line(&c, &mut sb, &format!("E {}", item_name[i]), &[i], &item_obj);
        for j in i..item_name.len() {
            cap_line(
                &c,
                &mut sb,
                &format!("E {} + {}", item_name[i], item_name[j]),
                &[i, j],
                &item_obj,
            );
        }
    }

    // F
    let targets = [0.0f32, 0.05, 0.1, 0.17, 0.25, 0.3, 0.5, 0.75, 1.0, 1.5, -0.1, 0.325];
    for win in ["none", "ns", "ew"] {
        for t in targets {
            for ask in ["NORTH_SOUTH", "EAST_WEST"] {
                let on_edge = (win == "ns" && ask == "NORTH_SOUTH") || (win == "ew" && ask == "EAST_WEST");
                let r = calculate_cutaway_outline_alpha(on_edge.then_some(t));
                let _ = writeln!(
                    sb,
                    "F win={} t={} ask={} | {}",
                    win,
                    t.to_bits() as i32,
                    ask,
                    r.to_bits() as i32
                );
            }
        }
    }
    Ok(sb)
}

fn cap_line(c: &Ctx, sb: &mut String, desc: &str, idx: &[usize], items: &[(SpriteRef, String)]) {
    let mut sq = IsoGridSquare::new(0, 0, 0);
    for &i in idx {
        let (spr, v) = &items[i];
        let kind = if v == "obj" {
            ObjectKind::IsoObject
        } else {
            let p: Vec<&str> = v.split(' ').collect();
            let (north, open) = (p[1] == "1", p[2] == "1");
            if p[0] == "door" {
                ObjectKind::IsoDoor(IsoDoor {
                    north,
                    open,
                    ..IsoDoor::default()
                })
            } else {
                ObjectKind::IsoThumpable(Box::new(IsoThumpable {
                    north,
                    open,
                    ..IsoThumpable::default()
                }))
            }
        };
        sq.objects.push(IsoObject::new(kind, Some(*spr)));
        sq.properties.add_properties(&c.sm.sprite(*spr).properties);
    }
    let show = |r: Result<bool, String>| match r {
        Ok(v) => v.to_string(),
        Err(e) => format!("throws {e}"),
    };
    let n = show(has_cutaway_capable_wall_north(&c.sm, &c.alias, Some(&sq)));
    let w = show(has_cutaway_capable_wall_west(&c.sm, &c.alias, Some(&sq)));
    let _ = writeln!(sb, "{desc} | N={n} W={w}");
}

fn sweep(c: &Ctx, sb: &mut String, tag: &str, key: &str, sprite: SpriteRef, full: bool) {
    for dir in [IsoDirections::N, IsoDirections::W, IsoDirections::NW] {
        let combos = if dir == IsoDirections::NW { 16 } else { 4 };
        for cb in 0..combos {
            let mut bw = [false; 4];
            if dir == IsoDirections::N {
                bw[0] = cb & 1 != 0;
                bw[2] = cb & 2 != 0;
            } else if dir == IsoDirections::W {
                bw[1] = cb & 1 != 0;
                bw[3] = cb & 2 != 0;
            } else {
                bw = [cb & 1 != 0, cb & 2 != 0, cb & 4 != 0, cb & 8 != 0];
            }
            for gate in 0..(if full { 4 } else { 2 }) {
                for flags_b in FLAGS_B.iter().skip(usize::from(!full)) {
                    for cap_b in CAPS_B.iter().skip(usize::from(!full)) {
                        let (ev, x) = shader(c, sprite, dir, flags_b, *cap_b, bw, gate, None);
                        let _ = writeln!(
                            sb,
                            "{} {} o={} bw={}{}{}{} g={} f={} c={} | {} ;{}",
                            tag,
                            dir_name(dir),
                            key,
                            b(bw[0]),
                            b(bw[1]),
                            b(bw[2]),
                            b(bw[3]),
                            gate,
                            fl(flags_b),
                            cap_b,
                            join(&ev, false),
                            x
                        );
                    }
                }
            }
        }
    }
}

pub fn route(a: &[String]) -> Option<Result<String, String>> {
    Some(match a.get(1).map(String::as_str) {
        Some("cutawaymask") if a.len() == 4 => cutawaymask(Path::new(&a[2])),
        _ => return None,
    })
}
