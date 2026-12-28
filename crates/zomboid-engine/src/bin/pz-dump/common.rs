//! Helpers shared by several pz-dump cases (moved out of pz-dump.rs; add here only what two or more cases use).

#[allow(unused_imports)]
use std::fmt::Write as _;
#[allow(unused_imports)]
use std::io::Write as _;
use std::path::Path;
use zomboid_engine::java;
use zomboid_engine::zombie::core::random::rand_abstract::RandAbstract;
use zomboid_engine::zombie::core::tile_property_alias_map::TilePropertyAliasMap;
use zomboid_engine::zombie::iso::cell_loader;
use zomboid_engine::zombie::iso::cell_loader::LoadContext;
use zomboid_engine::zombie::iso::iso_chunk::IsoChunk;
use zomboid_engine::zombie::iso::iso_grid_square::line_clear;
use zomboid_engine::zombie::iso::iso_grid_square::GetSquare;
use zomboid_engine::zombie::iso::iso_grid_square::IsoGridSquare;
use zomboid_engine::zombie::iso::iso_meta_grid::AlarmSettings;
use zomboid_engine::zombie::iso::iso_meta_grid::IsoMetaGrid;
use zomboid_engine::zombie::iso::iso_object::ObjectKind;
use zomboid_engine::zombie::iso::iso_world;
use zomboid_engine::zombie::iso::iso_world::IsoWorld;
use zomboid_engine::zombie::iso::iso_world::TileDefinitions;
use zomboid_engine::zombie::iso::iso_world::VANILLA_TILE_DEFINITION_FILES;
use zomboid_engine::zombie::iso::sprite::iso_sprite_manager::IsoSpriteManager;
use zomboid_engine::zombie::iso::sprite_details::iso_flag_type::IsoFlagType;

/// The vanilla tile-definition sequence of IsoWorld.init (TileDefsProbe's): property strings of the seven files,
/// SetCustomPropertyValues, GenerateTilePropertyLookupTables, LoadTileDefinitions, registerFakeJumboTree.
pub fn vanilla_sprite_manager(
    root: &Path,
) -> Result<(IsoSpriteManager, TilePropertyAliasMap), String> {
    let mut files = Vec::new();
    for (f, n) in VANILLA_TILE_DEFINITION_FILES {
        let p = root.join("media").join(f);
        files.push((
            f,
            n,
            std::fs::read(&p).map_err(|e| format!("{}: {e}", p.display()))?,
        ));
    }
    let mut defs = TileDefinitions::default();
    let mut alias = TilePropertyAliasMap::default();
    let mut sm = IsoSpriteManager::new();
    for (f, n, data) in &files {
        if let Err(e) = defs.load_tile_definitions_property_strings(data, f, *n) {
            eprintln!("PROBE strings {f}: {e}");
        }
    }
    defs.set_custom_property_values()?;
    defs.generate_tile_property_lookup_tables(&mut alias, &[]);
    for (f, n, data) in &files {
        if let Err(e) = iso_world::load_tile_definitions(&mut sm, &alias, data, f, *n) {
            eprintln!("PROBE load {f}: {e}");
        }
    }
    iso_world::register_fake_jumbo_tree(&mut sm, &alias, 7);
    Ok((sm, alias))
}

pub const NO_WORLD_GEN: (i32, i32, i32, i32) = (10000000, 10000000, -10000000, -10000000);

pub fn mix(h: &mut u64, v: i32) {
    for b in v.to_le_bytes() {
        *h ^= b as u64;
        *h = h.wrapping_mul(0x100000001b3);
    }
}
pub fn mix_long(h: &mut u64, v: i64) {
    mix(h, v as i32);
    mix(h, (v >> 32) as i32);
}

/// Tile definitions as IsoWorld.init loads them (vanilla files, no mods, no entity scripts).
pub fn load_tile_definitions(
    root: &Path,
) -> Result<(IsoSpriteManager, TilePropertyAliasMap, TileDefinitions), String> {
    let mut files = Vec::new();
    for (f, n) in VANILLA_TILE_DEFINITION_FILES {
        let p = root.join("media").join(f);
        files.push((
            f,
            n,
            std::fs::read(&p).map_err(|e| format!("{}: {e}", p.display()))?,
        ));
    }
    let mut defs = TileDefinitions::default();
    let mut alias = TilePropertyAliasMap::default();
    let mut sm = IsoSpriteManager::new();
    for (f, n, data) in &files {
        if let Err(e) = defs.load_tile_definitions_property_strings(data, f, *n) {
            eprintln!("PROBE strings {f}: {e}");
        }
    }
    defs.set_custom_property_values()?;
    defs.generate_tile_property_lookup_tables(&mut alias, &[]);
    for (f, n, data) in &files {
        if let Err(e) = iso_world::load_tile_definitions(&mut sm, &alias, data, f, *n) {
            eprintln!("PROBE load {f}: {e}");
        }
    }
    iso_world::register_fake_jumbo_tree(&mut sm, &alias, 7);
    Ok((sm, alias, defs))
}

pub struct ChunkGrid<'a>(pub std::collections::HashMap<(i32, i32, i32), &'a IsoGridSquare>);
impl GetSquare for ChunkGrid<'_> {
    fn get_grid_square(&self, x: i32, y: i32, z: i32) -> Option<&IsoGridSquare> {
        self.0.get(&(x, y, z)).copied()
    }
}

/// mode 0: collision objects, 1: line of sight (LosProbe.java), 2: stair heights (StairsProbe.java).
pub fn specialcollide_mode(root: &Path, cell: &[String], mode: u8) -> Result<String, String> {
    let los = mode == 1;
    let toggle = cell.len() == 3;
    let c: Vec<i32> = cell[..2]
        .iter()
        .map(|s| s.parse::<i32>().map_err(|e| e.to_string()))
        .collect::<Result<_, _>>()?;
    let mut rand = RandAbstract::new(java::Random::new(12345));
    let alarm = AlarmSettings {
        last_stand: false,
        power_grid_exists: true,
        alarm: 1,
        alarm_decay: 1,
    };
    let mut world = IsoWorld::init(root, "Muldraugh, KY", &|_| false, &alarm, None, &mut rand)?;
    let mut chunks = Vec::new();
    {
        let IsoWorld {
            sprites,
            alias,
            tile_definitions,
            meta_grid,
            ..
        } = &mut world;
        let mut ctx = LoadContext {
            sprites,
            alias,
            glass_removed_window_sprite_map: &tile_definitions.glass_removed_window_sprite_map,
            smashed_window_sprite_map: &tile_definitions.smashed_window_sprite_map,
            meta_grid,
            rand: &mut rand,
            locked_houses: 6,
            missing_tiles: Vec::new(),
            lotpack_cache: None,
        };
        for cx in 0..8 {
            for cy in 0..8 {
                *ctx.rand = RandAbstract::new(java::Random::new(12345));
                let (wx, wy) = (c[0] * 8 + cx, c[1] * 8 + cy);
                let mut ch = IsoChunk::new(wx, wy);
                cell_loader::load_cell_binary_chunk(&mut ctx, wx, wy, &mut ch, &mut Vec::new());
                chunks.push(ch);
            }
        }
    }
    for ch in &mut chunks {
        for z in ch.get_min_level()..=ch.get_max_level() {
            for i in 0..64 {
                if let Some(sq) = ch.get_grid_square_mut(i % 8, i / 8, z) {
                    if toggle {
                        for o in &mut sq.objects {
                            o.toggle_door_silent();
                        }
                    }
                    sq.recalc_properties(&world.sprites);
                }
            }
        }
    }
    if los {
        // Store the vision matrices (RecalcAllWithNeighbours), which testVisionAdjacent reads.
        let mut vm = Vec::new();
        {
            let mut all = Vec::new();
            for ch in &chunks {
                for z in ch.get_min_level()..=ch.get_max_level() {
                    for i in 0..64 {
                        all.extend(ch.get_grid_square(i % 8, i / 8, z));
                    }
                }
            }
            let grid = ChunkGrid(all.iter().map(|s| ((s.x, s.y, s.z), *s)).collect());
            for sq in &all {
                vm.push(sq.calculate_matrices(&world.alias, &grid).2);
            }
        }
        let mut it = vm.into_iter();
        for ch in &mut chunks {
            for z in ch.get_min_level()..=ch.get_max_level() {
                for i in 0..64 {
                    if let Some(sq) = ch.get_grid_square_mut(i % 8, i / 8, z) {
                        sq.vision_matrix = it.next().unwrap_or(0);
                    }
                }
            }
        }
    }
    let mut all = Vec::new();
    for ch in &chunks {
        for z in ch.get_min_level()..=ch.get_max_level() {
            for y in 0..8 {
                for x in 0..8 {
                    all.extend(ch.get_grid_square(x, y, z));
                }
            }
        }
    }
    let grid = ChunkGrid(all.iter().map(|s| ((s.x, s.y, s.z), *s)).collect());
    if mode == 2 {
        let mut sb = String::from("F true\n");
        for sq in &all {
            if !sq.has_stairs() && sq.get_sloped_surface_direction(&world.alias).is_none() {
                continue;
            }
            let (cm, _, _) = sq.calculate_matrices(&world.alias, &grid);
            let _ = write!(
                sb,
                "Z {} {} {} {} {cm:x}",
                sq.x,
                sq.y,
                sq.z,
                sq.get_stairs().name()
            );
            for py in [0.0f32, 0.25, 0.5, 0.75, 1.0] {
                for px in [0.0f32, 0.25, 0.5, 0.75, 1.0] {
                    let _ = write!(
                        sb,
                        " {:x}",
                        sq.get_apparent_z(&world.alias, px, py, true).to_bits()
                    );
                }
            }
            sb.push('\n');
        }
        return Ok(sb);
    }
    if los {
        let mut sb = String::new();
        for sq in &all {
            if sq.z != 0 || sq.x % 8 != 3 || sq.y % 8 != 3 {
                continue;
            }
            let _ = write!(sb, "L {} {} ", sq.x, sq.y);
            for z in 0..=1 {
                for dy in -10..=10 {
                    for dx in -10..=10 {
                        let r = line_clear(
                            &world.sprites,
                            &world.alias,
                            &grid,
                            sq.x,
                            sq.y,
                            0,
                            sq.x + dx,
                            sq.y + dy,
                            z,
                            false,
                            10000,
                            true,
                        );
                        let _ = write!(sb, "{}", r as u8);
                    }
                }
            }
            sb.push('\n');
        }
        return Ok(sb);
    }
    let mut sb = String::new();
    for sq in &all {
        let (cm, _, _) = sq.calculate_matrices(&world.alias, &grid);
        let _ = write!(sb, "P {} {} {} {cm:x}", sq.x, sq.y, sq.z);
        for (dx, dy) in [
            (0, -1),
            (-1, -1),
            (-1, 0),
            (-1, 1),
            (0, 1),
            (1, 1),
            (1, 0),
            (1, -1),
        ] {
            let next = grid.get_grid_square(sq.x + dx, sq.y + dy, sq.z);
            match sq.test_collide_special_objects(&world.sprites, &world.alias, next, &grid) {
                None => sb.push_str(" -"),
                Some((x, y, z, i)) => {
                    let o = &grid
                        .get_grid_square(x, y, z)
                        .ok_or("object square")?
                        .objects[i];
                    let name = o
                        .sprite
                        .and_then(|s| world.sprites.sprite(s).name.clone())
                        .unwrap_or_else(|| "null".into());
                    let _ = write!(sb, " {}:{name}@{x},{y}", o.kind.class_name());
                }
            }
        }
        sb.push('\n');
    }
    Ok(sb)
}

/// The meta grid with procedural basements merged in for the oracle seed; pairs with BasementsProbe.java.
pub fn basements(root: &Path, range: &[String]) -> Result<String, String> {
    use zomboid_engine::zombie::basements::Basements;
    let r: Vec<i32> = range
        .iter()
        .map(|s| s.parse::<i32>().map_err(|e| e.to_string()))
        .collect::<Result<_, _>>()?;
    let media = root.join("media");
    let mut g = IsoMetaGrid::default();
    let dirs = IsoMetaGrid::lot_directories(&media, "Muldraugh, KY");
    g.create_step1(&media, &dirs, (-250, -250, 250, 250))?;
    for e in g.load_all_cells(&mut |_| 1, &mut |_, _| Vec::new()) {
        eprintln!("{e}");
    }
    let alarm = AlarmSettings {
        last_stand: false,
        power_grid_exists: true,
        alarm: 1,
        alarm_decay: 1,
    };
    g.create_step2(&alarm, &mut |_| 1, &mut |a, _| a);
    // WorldGenParams.setSeedString: the seed is the Java hash of the seed text.
    let seed = java::string_hash_code("DeadOxideOracle") as i64;
    let b = Basements::before_load_meta_grid(&media, &mut g, &dirs, seed)?;
    for l in &b.log {
        eprintln!("{l}");
    }
    let mut sb = String::new();
    let _ = writeln!(sb, "SEED {seed}");
    for p in &b.basement_placements {
        let _ = writeln!(sb, "P {} {} {} {} {} {}", p.name, p.x, p.y, p.z, p.w, p.h);
    }
    let mut h: u64 = 0xcbf29ce484222325;
    for bd in &g.buildings {
        mix_long(&mut h, g.building(*bd).id);
    }
    let _ = writeln!(sb, "B {} {h:x}", g.buildings.len());
    for cx in r[0]..=r[2] {
        for cy in r[1]..=r[3] {
            if g.get_header(cx, cy).is_none() {
                continue;
            }
            let Some(cell) = g.get_cell_data(cx, cy) else {
                continue;
            };
            let _ = writeln!(
                sb,
                "C {cx} {cy} {} {}",
                cell.room_list.len(),
                cell.buildings.len()
            );
            for rr in &cell.room_list {
                let room = g.room(*rr);
                let _ = writeln!(
                    sb,
                    "R {} {} {} {} {} {} {} {} [{}]",
                    room.id,
                    room.meta_id,
                    room.level,
                    room.x,
                    room.y,
                    room.x2,
                    room.y2,
                    room.building.map_or(-1, |b| g.building(b).id),
                    room.name
                );
            }
            for bd in &cell.buildings {
                let d = g.building(*bd);
                let _ = writeln!(
                    sb,
                    "D {} {} {} {} {} {} {} {}",
                    d.id,
                    d.meta_id,
                    d.x,
                    d.y,
                    d.x2,
                    d.y2,
                    d.rooms.len(),
                    d.emptyoutside.len()
                );
            }
            for ly in 0..32 {
                for lx in 0..32 {
                    let Some(ch) = cell.chunk((ly * 32 + lx) as usize) else {
                        continue;
                    };
                    if ch.get_rooms_size() == 0 {
                        continue;
                    }
                    let mut ids: Vec<i64> = ch.rooms().iter().map(|rr| g.room(*rr).id).collect();
                    ids.sort_unstable();
                    let _ = write!(sb, "K {cx} {cy} {lx} {ly}");
                    for id in ids {
                        let _ = write!(sb, " {id}");
                    }
                    sb.push('\n');
                }
            }
            let mut h: u64 = 0xcbf29ce484222325;
            for z in -32..=8 {
                for y in cy * 256..cy * 256 + 256 {
                    for x in cx * 256..cx * 256 + 256 {
                        mix_long(
                            &mut h,
                            g.get_room_at(x, y, z).map_or(-1, |rr| g.room(rr).id),
                        );
                        mix_long(
                            &mut h,
                            g.get_empty_outside_at(x, y, z)
                                .map_or(-1, |rr| g.room(rr).id),
                        );
                    }
                }
            }
            let _ = writeln!(sb, "H {cx} {cy} {h:x}");
        }
    }
    Ok(sb)
}

/// Sandbox options at their defaults and after loading a save's map_sand.bin; pairs with SandboxProbe.java.
pub fn sandbox(root: &Path, file: &Path) -> Result<String, String> {
    use zomboid_engine::zombie::sandbox_options::{Kind, SandboxOptions};
    let mut s = SandboxOptions::new();
    let preset = std::fs::read_to_string(root.join("media/lua/shared/Sandbox/Apocalypse.lua"))
        .map_err(|e| e.to_string())?;
    s.load_game_file(&preset);
    let mut sb = String::new();
    let dump = |sb: &mut String, tag: &str, s: &SandboxOptions| {
        for (i, d) in s.defs().iter().enumerate() {
            let ty = match d.kind {
                Kind::Boolean(_) => "boolean",
                Kind::Double { .. } => "double",
                Kind::Integer { .. } => "integer",
                Kind::Enum { .. } => "enum",
                Kind::Str { .. } => "string",
            };
            let _ = writeln!(sb, "{tag}\t{}\t{ty}\t{}", d.name, s.value_as_string(i));
        }
    };
    dump(&mut sb, "D", &s);
    s.load(&std::fs::read(file).map_err(|e| e.to_string())?)?;
    for l in &s.log {
        eprintln!("{l}");
    }
    dump(&mut sb, "L", &s);
    let _ = writeln!(sb, "P\t{}", s.preset);
    Ok(sb)
}

/// zombie.scripting.objects.VehicleScript / VehicleTemplate as the server loads them, pairs with VehiclesProbe.java:
/// every vehicle script sorted by full name, then every vehicle template sorted by full type with the script its
/// getScript() built (if any); every field in declaration order, one line each.
pub fn vehicles(root: &Path) -> Result<String, String> {
    use zomboid_engine::org::joml::vector2f::Vector2f;
    use zomboid_engine::org::joml::vector3f::Vector3f;
    use zomboid_engine::se::krka::kahlua::j2se::kahlua_table_impl::{KahluaTable, LuaValue};
    use zomboid_engine::zombie::core::immutable_color::ImmutableColor;
    use zomboid_engine::zombie::scripting::objects::vehicle_script::{
        Anim, Area, Model, Part, Passenger, PhysicsShape, Position, Skin, SwitchSeat,
        VehicleScript, Wheel,
    };
    use zomboid_engine::zombie::scripting::script_manager::ScriptManager;
    /// VehiclesProbe.esc: '\\', tab, LF, CR and every UTF-16 unit outside 0x20..0x7e escaped.
    fn esc(s: Option<&str>) -> String {
        let Some(s) = s else {
            return "null".into();
        };
        let mut sb = String::new();
        for u in s.encode_utf16() {
            match u {
                0x5c => sb.push_str("\\\\"),
                0x09 => sb.push_str("\\t"),
                0x0a => sb.push_str("\\n"),
                0x0d => sb.push_str("\\r"),
                0x20..=0x7e => sb.push(char::from(u as u8)),
                _ => {
                    let _ = write!(sb, "\\u{u:04x}");
                }
            }
        }
        sb
    }
    fn o(s: &Option<String>) -> String {
        esc(s.as_deref())
    }
    fn f(x: f32) -> String {
        java::float_to_string(x)
    }
    fn v3(v: &Vector3f) -> String {
        format!("({}, {}, {})", f(v.x), f(v.y), f(v.z))
    }
    fn v2(v: &Vector2f) -> String {
        format!("({}, {})", f(v.x), f(v.y))
    }
    fn color(c: &Option<ImmutableColor>) -> String {
        match c {
            None => "null".into(),
            Some(c) => format!("rgba({}, {}, {}, {})", f(c.r), f(c.g), f(c.b), f(c.a)),
        }
    }
    fn floats(v: &[f32]) -> String {
        let l: Vec<String> = v.iter().map(|x| f(*x)).collect();
        format!("[{}]", l.join(", "))
    }
    fn strs(v: &[String]) -> String {
        let l: Vec<String> = v.iter().map(|x| esc(Some(x))).collect();
        format!("[{}]", l.join(", "))
    }
    fn ostrs(v: &Option<Vec<String>>) -> String {
        v.as_ref().map_or("null".into(), |v| strs(v))
    }
    /// VehiclesProbe.val of a Set: the escaped elements, sorted.
    fn set(v: &[String]) -> String {
        let mut l: Vec<String> = v.iter().map(|x| esc(Some(x))).collect();
        l.sort();
        format!("[{}]", l.join(", "))
    }
    /// VehiclesProbe.val of a Map: "k=v" entries, sorted.
    fn map(v: &[(String, String)]) -> String {
        let mut l: Vec<String> = v
            .iter()
            .map(|(k, x)| format!("{}={}", esc(Some(k)), esc(Some(x))))
            .collect();
        l.sort();
        format!("{{{}}}", l.join(", "))
    }
    /// VehiclesProbe.table: "n:" + Double.toString or "s:" + the escaped key, "=", the value; sorted.
    fn table(t: &KahluaTable) -> String {
        let mut l: Vec<String> = t
            .entries
            .iter()
            .map(|(k, v)| {
                let ks = match k {
                    LuaValue::Number(d) => format!("n:{}", java::double_to_string(*d)),
                    LuaValue::String(s) => format!("s:{}", esc(Some(s))),
                    LuaValue::Boolean(b) => format!("s:{b}"),
                    LuaValue::Table(_) => "s:table".into(),
                };
                let vs = match v {
                    LuaValue::String(s) => esc(Some(s)),
                    LuaValue::Number(d) => java::double_to_string(*d),
                    LuaValue::Boolean(b) => b.to_string(),
                    LuaValue::Table(t) => table(t),
                };
                format!("{ks}={vs}")
            })
            .collect();
        l.sort();
        format!("{{{}}}", l.join(", "))
    }
    fn line(sb: &mut String, path: &str, field: &str, value: &str) {
        let _ = writeln!(sb, "{path}\t{field}\t{value}");
    }
    /// VehiclesProbe.dump of a list of objects: "[]" when empty, else "size N" and one block per element.
    fn objs<T>(
        sb: &mut String,
        path: &str,
        field: &str,
        list: &[T],
        each: fn(&mut String, &str, &T),
    ) {
        if list.is_empty() {
            line(sb, path, field, "[]");
            return;
        }
        line(sb, path, field, &format!("size {}", list.len()));
        for (i, x) in list.iter().enumerate() {
            each(sb, &format!("{path}\t{field}[{i}]"), x);
        }
    }
    fn oobjs<T>(
        sb: &mut String,
        path: &str,
        field: &str,
        list: &Option<Vec<T>>,
        each: fn(&mut String, &str, &T),
    ) {
        match list {
            None => line(sb, path, field, "null"),
            Some(l) => objs(sb, path, field, l, each),
        }
    }
    fn model(sb: &mut String, p: &str, m: &Model) {
        line(sb, p, "id", &o(&m.id));
        line(sb, p, "file", &o(&m.file));
        line(sb, p, "scale", &f(m.scale));
        line(sb, p, "offset", &v3(&m.offset));
        line(sb, p, "rotate", &v3(&m.rotate));
        line(sb, p, "attachmentNameParent", &o(&m.attachment_name_parent));
        line(sb, p, "attachmentNameSelf", &o(&m.attachment_name_self));
        line(
            sb,
            p,
            "ignoreVehicleScale",
            &m.ignore_vehicle_scale.to_string(),
        );
    }
    fn anim(sb: &mut String, p: &str, a: &Anim) {
        line(sb, p, "id", &o(&a.id));
        line(sb, p, "anim", &o(&a.anim));
        line(sb, p, "rate", &f(a.rate));
        line(sb, p, "animate", &a.animate.to_string());
        line(sb, p, "loop", &a.r#loop.to_string());
        line(sb, p, "reverse", &a.reverse.to_string());
        line(sb, p, "offset", &v3(&a.offset));
        line(sb, p, "angle", &v3(&a.angle));
        line(sb, p, "sound", &o(&a.sound));
    }
    fn switch_seat(sb: &mut String, p: &str, s: &SwitchSeat) {
        line(sb, p, "id", &o(&s.id));
        line(sb, p, "seat", &s.seat.to_string());
        line(sb, p, "anim", &o(&s.anim));
        line(sb, p, "rate", &f(s.rate));
        line(sb, p, "sound", &o(&s.sound));
    }
    fn position(sb: &mut String, p: &str, x: &Position) {
        line(sb, p, "id", &o(&x.id));
        line(sb, p, "offset", &v3(&x.offset));
        line(sb, p, "rotate", &v3(&x.rotate));
        line(sb, p, "area", &o(&x.area));
    }
    fn passenger(sb: &mut String, p: &str, x: &Passenger) {
        line(sb, p, "id", &o(&x.id));
        objs(sb, p, "anims", &x.anims, anim);
        objs(sb, p, "switchSeats", &x.switch_seats, switch_seat);
        line(sb, p, "hasRoof", &x.has_roof.to_string());
        line(sb, p, "showPassenger", &x.show_passenger.to_string());
        line(sb, p, "door", &o(&x.door));
        line(sb, p, "door2", &o(&x.door2));
        line(sb, p, "area", &o(&x.area));
        objs(sb, p, "positions", &x.positions, position);
    }
    fn physics(sb: &mut String, p: &str, x: &PhysicsShape) {
        line(sb, p, "type", &x.r#type.to_string());
        line(sb, p, "offset", &v3(&x.offset));
        line(sb, p, "rotate", &v3(&x.rotate));
        line(sb, p, "extents", &v3(&x.extents));
        line(sb, p, "radius", &f(x.radius));
        line(sb, p, "physicsShapeScript", &o(&x.physics_shape_script));
    }
    fn wheel(sb: &mut String, p: &str, x: &Wheel) {
        line(sb, p, "id", &o(&x.id));
        line(sb, p, "model", &o(&x.model));
        line(sb, p, "front", &x.front.to_string());
        line(sb, p, "offset", &v3(&x.offset));
        line(sb, p, "radius", &f(x.radius));
        line(sb, p, "width", &f(x.width));
    }
    fn skin(sb: &mut String, p: &str, x: &Skin) {
        line(sb, p, "texture", &o(&x.texture));
        line(sb, p, "textureRust", &o(&x.texture_rust));
        line(sb, p, "textureMask", &o(&x.texture_mask));
        line(sb, p, "textureLights", &o(&x.texture_lights));
        line(
            sb,
            p,
            "textureDamage1Overlay",
            &o(&x.texture_damage1_overlay),
        );
        line(sb, p, "textureDamage1Shell", &o(&x.texture_damage1_shell));
        line(
            sb,
            p,
            "textureDamage2Overlay",
            &o(&x.texture_damage2_overlay),
        );
        line(sb, p, "textureDamage2Shell", &o(&x.texture_damage2_shell));
        line(sb, p, "textureShadow", &o(&x.texture_shadow));
        // The Texture objects, never loaded on a server.
        for t in [
            "textureData",
            "textureDataRust",
            "textureDataMask",
            "textureDataLights",
            "textureDataDamage1Overlay",
            "textureDataDamage1Shell",
            "textureDataDamage2Overlay",
            "textureDataDamage2Shell",
            "textureDataShadow",
        ] {
            line(sb, p, t, "null");
        }
    }
    fn area(sb: &mut String, p: &str, x: &Area) {
        line(sb, p, "id", &o(&x.id));
        line(sb, p, "x", &f(x.x));
        line(sb, p, "y", &f(x.y));
        line(sb, p, "w", &f(x.w));
        line(sb, p, "h", &f(x.h));
    }
    fn part(sb: &mut String, p: &str, x: &Part) {
        line(sb, p, "id", &o(&x.id));
        line(sb, p, "parent", &o(&x.parent));
        line(sb, p, "itemType", &ostrs(&x.item_type));
        match &x.container {
            None => line(sb, p, "container", "null"),
            Some(c) => {
                line(sb, p, "container", "object");
                let q = format!("{p}\tcontainer");
                line(sb, &q, "capacity", &c.capacity.to_string());
                line(sb, &q, "seat", &c.seat.to_string());
                line(sb, &q, "seatId", &o(&c.seat_id));
                line(sb, &q, "luaTest", &o(&c.lua_test));
                line(sb, &q, "contentType", &o(&c.content_type));
                line(
                    sb,
                    &q,
                    "conditionAffectsCapacity",
                    &c.condition_affects_capacity.to_string(),
                );
                line(sb, &q, "soundMap", &map(&c.sound_map));
            }
        }
        line(sb, p, "area", &o(&x.area));
        line(sb, p, "mechanicArea", &o(&x.mechanic_area));
        line(sb, p, "wheel", &o(&x.wheel));
        match &x.tables {
            None => line(sb, p, "tables", "null"),
            Some(t) if t.is_empty() => line(sb, p, "tables", "{}"),
            Some(t) => {
                line(sb, p, "tables", &format!("size {}", t.len()));
                let mut keys: Vec<&(Option<String>, KahluaTable)> = t.iter().collect();
                keys.sort_by(|a, b| {
                    java::string_compare_to(
                        a.0.as_deref().unwrap_or(""),
                        b.0.as_deref().unwrap_or(""),
                    )
                });
                for (k, v) in keys {
                    let _ = writeln!(sb, "{p}\ttables[{}]\t{}", o(k), table(v));
                }
            }
        }
        line(
            sb,
            p,
            "luaFunctions",
            &x.lua_functions.as_ref().map_or("null".into(), |m| map(m)),
        );
        oobjs(sb, p, "models", &x.models, model);
        line(
            sb,
            p,
            "setAllModelsVisible",
            &x.set_all_models_visible.to_string(),
        );
        line(
            sb,
            p,
            "door",
            if x.door.is_some() { "object" } else { "null" },
        );
        match &x.window {
            None => line(sb, p, "window", "null"),
            Some(w) => {
                line(sb, p, "window", "object");
                line(
                    sb,
                    &format!("{p}\twindow"),
                    "openable",
                    &w.openable.to_string(),
                );
            }
        }
        oobjs(sb, p, "anims", &x.anims, anim);
        line(sb, p, "category", &o(&x.category));
        line(sb, p, "specificItem", &x.specific_item.to_string());
        line(
            sb,
            p,
            "mechanicRequireKey",
            &x.mechanic_require_key.to_string(),
        );
        line(sb, p, "repairMechanic", &x.repair_mechanic.to_string());
        line(sb, p, "hasLightsRear", &x.has_lights_rear.to_string());
        line(sb, p, "durability", &f(x.durability));
    }
    fn base(sb: &mut String, p: &str, s: &VehicleScript) {
        let _ = writeln!(
            sb,
            "{p}\tmodule\t{}\tenabled\t{}\tdebugOnly\t{}\tscriptVersion\t{:x}\tbodies\t{}",
            esc(Some(&s.module)),
            s.enabled,
            s.debug_only,
            s.script_version as u64,
            s.loaded_script_bodies.len() * 2
        );
    }
    fn dump(sb: &mut String, p: &str, s: &VehicleScript) {
        line(sb, p, "fileName", &o(&s.file_name));
        line(sb, p, "name", &o(&s.name));
        objs(sb, p, "models", &s.models, model);
        if s.attachments.is_empty() {
            line(sb, p, "attachments", "[]");
        } else {
            line(
                sb,
                p,
                "attachments",
                &format!("size {}", s.attachments.len()),
            );
            for (i, a) in s.attachments.iter().enumerate() {
                let q = format!("{p}\tattachments[{i}]");
                line(sb, &q, "owner", if a.owned { "self" } else { "null" });
                line(sb, &q, "id", &esc(Some(&a.id)));
                line(sb, &q, "offset", &v3(&a.offset));
                line(sb, &q, "rotate", &v3(&a.rotate));
                line(sb, &q, "scale", &f(a.scale));
                line(sb, &q, "bone", &o(&a.bone));
                line(sb, &q, "canAttach", &ostrs(&a.can_attach));
                line(sb, &q, "zoffset", &f(a.zoffset));
                line(sb, &q, "updateConstraint", &a.update_constraint.to_string());
            }
        }
        line(sb, p, "mass", &f(s.mass));
        line(sb, p, "centerOfMassOffset", &v3(&s.center_of_mass_offset));
        for (k, v) in [
            ("engineForce", s.engine_force),
            ("engineIdleSpeed", s.engine_idle_speed),
            ("steeringIncrement", s.steering_increment),
            ("steeringClamp", s.steering_clamp),
            ("steeringClampMax", s.steering_clamp_max),
            ("wheelFriction", s.wheel_friction),
            ("stoppingMovementForce", s.stopping_movement_force),
            ("animalTrailerSize", s.animal_trailer_size),
            ("suspensionStiffness", s.suspension_stiffness),
            ("suspensionDamping", s.suspension_damping),
            ("suspensionCompression", s.suspension_compression),
            ("suspensionRestLength", s.suspension_rest_length),
            ("maxSuspensionTravelCm", s.max_suspension_travel_cm),
            ("rollInfluence", s.roll_influence),
        ] {
            line(sb, p, k, &f(v));
        }
        line(sb, p, "extents", &v3(&s.extents));
        line(sb, p, "shadowExtents", &v2(&s.shadow_extents));
        line(sb, p, "shadowOffset", &v2(&s.shadow_offset));
        line(
            sb,
            p,
            "hadShadowOExtents",
            &s.had_shadow_o_extents.to_string(),
        );
        line(sb, p, "hadShadowOffset", &s.had_shadow_offset.to_string());
        line(sb, p, "extentsOffset", &v2(&s.extents_offset));
        line(sb, p, "physicsChassisShape", &v3(&s.physics_chassis_shape));
        objs(sb, p, "physicsShapes", &s.physics_shapes, physics);
        objs(sb, p, "wheels", &s.wheels, wheel);
        objs(sb, p, "crawlThroughWheels", &s.crawl_through_wheels, wheel);
        objs(sb, p, "passengers", &s.passengers, passenger);
        line(sb, p, "maxSpeed", &f(s.max_speed));
        line(
            sb,
            p,
            "useChassisPhysicsCollision",
            &s.use_chassis_physics_collision.to_string(),
        );
        line(sb, p, "maxSpeedReverse", &f(s.max_speed_reverse));
        line(sb, p, "isSmallVehicle", &s.is_small_vehicle.to_string());
        for (k, v) in [
            ("frontEndHealth", s.front_end_health),
            ("rearEndHealth", s.rear_end_health),
            ("storageCapacity", s.storage_capacity),
            ("engineLoudness", s.engine_loudness),
            ("engineQuality", s.engine_quality),
            ("seats", s.seats),
            ("mechanicType", s.mechanic_type),
            ("engineRepairLevel", s.engine_repair_level),
        ] {
            line(sb, p, k, &v.to_string());
        }
        for (k, v) in [
            ("playerDamageProtection", s.player_damage_protection),
            ("forcedHue", s.forced_hue),
            ("forcedSat", s.forced_sat),
            ("forcedVal", s.forced_val),
        ] {
            line(sb, p, k, &f(v));
        }
        line(sb, p, "leftSirenCol", &color(&s.left_siren_col));
        line(sb, p, "rightSirenCol", &color(&s.right_siren_col));
        line(sb, p, "engineRpmType", &esc(Some(&s.engine_rpm_type)));
        line(sb, p, "offroadEfficiency", &f(s.offroad_efficiency));
        line(sb, p, "crawlOffsets", &floats(&s.crawl_offsets));
        line(sb, p, "zombieType", &ostrs(&s.zombie_type));
        line(sb, p, "specialKeyRing", &ostrs(&s.special_key_ring));
        line(sb, p, "notKillCrops", &s.not_kill_crops.to_string());
        line(sb, p, "hasLighter", &s.has_lighter.to_string());
        line(sb, p, "carMechanicsOverlay", &o(&s.car_mechanics_overlay));
        line(sb, p, "carModelName", &o(&s.car_model_name));
        line(
            sb,
            p,
            "specialLootChance",
            &s.special_loot_chance.to_string(),
        );
        line(
            sb,
            p,
            "specialKeyRingChance",
            &s.special_key_ring_chance.to_string(),
        );
        line(sb, p, "neverSpawnKey", &s.never_spawn_key.to_string());
        line(sb, p, "gearRatioCount", &s.gear_ratio_count.to_string());
        line(sb, p, "gearRatio", &floats(&s.gear_ratio));
        line(sb, p, "textures", "object");
        skin(sb, &format!("{p}\ttextures"), &s.textures);
        objs(sb, p, "skins", &s.skins, skin);
        objs(sb, p, "areas", &s.areas, area);
        objs(sb, p, "parts", &s.parts, part);
        line(sb, p, "hasSiren", &s.has_siren.to_string());
        line(sb, p, "lightbar", "object");
        let q = format!("{p}\tlightbar");
        line(sb, &q, "enable", &s.lightbar.enable.to_string());
        line(sb, &q, "soundSiren0", &esc(Some(&s.lightbar.sound_siren0)));
        line(sb, &q, "soundSiren1", &esc(Some(&s.lightbar.sound_siren1)));
        line(sb, &q, "soundSiren2", &esc(Some(&s.lightbar.sound_siren2)));
        line(sb, p, "sound", "object");
        let q = format!("{p}\tsound");
        let so = &s.sound;
        line(sb, &q, "alarmEnable", &so.alarm_enable.to_string());
        line(sb, &q, "alarm", &strs(&so.alarm));
        line(sb, &q, "alarmLoop", &strs(&so.alarm_loop));
        line(sb, &q, "hornEnable", &so.horn_enable.to_string());
        line(sb, &q, "horn", &o(&so.horn));
        line(
            sb,
            &q,
            "backSignalEnable",
            &so.back_signal_enable.to_string(),
        );
        line(sb, &q, "backSignal", &o(&so.back_signal));
        line(sb, &q, "engine", &o(&so.engine));
        line(sb, &q, "engineStart", &o(&so.engine_start));
        line(sb, &q, "engineTurnOff", &o(&so.engine_turn_off));
        line(sb, &q, "handBrake", &o(&so.hand_brake));
        line(sb, &q, "ignitionFail", &o(&so.ignition_fail));
        line(
            sb,
            &q,
            "ignitionFailNoPower",
            &o(&so.ignition_fail_no_power),
        );
        line(sb, &q, "specified", &set(&so.specified));
        line(
            sb,
            p,
            "textureMaskEnable",
            &s.texture_mask_enable.to_string(),
        );
    }

    let m = ScriptManager::load(root)?;
    for (n, e) in &m.vehicle_errors {
        eprintln!("dropped {n}: {e}");
    }
    for l in &m.vehicle_log {
        eprintln!("log: {l}");
    }
    let mut sb = String::new();
    let mut vehicles: Vec<&VehicleScript> = m.vehicles.iter().collect();
    vehicles.sort_by(|a, b| java::string_compare_to(&a.get_full_name(), &b.get_full_name()));
    for v in vehicles {
        let p = esc(Some(&v.get_full_name()));
        base(&mut sb, &p, v);
        dump(&mut sb, &p, v);
    }
    let mut templates: Vec<_> = m.vehicle_templates.iter().collect();
    templates.sort_by(|a, b| {
        java::string_compare_to(
            &a.get_script_object_full_type(),
            &b.get_script_object_full_type(),
        )
    });
    for t in templates {
        let p = format!("template:{}", esc(Some(&t.get_script_object_full_type())));
        let _ = writeln!(
            sb,
            "{p}\tname\t{}\tbody\t{}\t{}\tscript\t{}",
            esc(Some(&t.name)),
            t.body.encode_utf16().count(),
            java::string_hash_code(&t.body),
            if t.script.is_some() { "built" } else { "null" }
        );
        if let Some(s) = &t.script {
            base(&mut sb, &p, s);
            dump(&mut sb, &p, s);
        }
    }
    Ok(sb)
}

/// `pz-dump choosegameinfo <game> <scratch> <cases>`: ChooseGameInfoProbe's commands over
/// zombie::game_states::choose_game_info, with `<scratch>/rust` as the cache dir (made afresh).
pub fn choose_game_info(root: &Path, scratch: &Path, commands: &Path) -> Result<String, String> {
    use zomboid_engine::zombie::core::textures::texture::{TextureRef, Textures};
    use zomboid_engine::zombie::core::translator::Translator;
    use zomboid_engine::zombie::game_states::choose_game_info::{
        ChooseGameInfo, ChooseGameInfoHost, SpawnOrigin,
    };
    use zomboid_engine::zombie::zomboid_file_system::ZomboidFileSystem;

    // the probe's textures: the ones `put`/`fail` placed and `white`; any other name is null
    struct Host {
        root: std::path::PathBuf,
        shared: std::collections::HashMap<String, TextureRef>,
        failed: Vec<TextureRef>,
    }
    impl Host {
        fn fake(&self, name: &str) -> Option<TextureRef> {
            let t = Textures::new(&self.root).get_white(true)?;
            t.borrow_mut().name = name.to_string();
            Some(t)
        }
    }
    impl ChooseGameInfoHost for Host {
        fn shared_texture(&mut self, _fs: &ZomboidFileSystem, name: &str) -> Option<TextureRef> {
            self.shared.get(name).cloned()
        }
        fn is_failure(&mut self, texture: &TextureRef) -> bool {
            self.failed.iter().any(|t| std::rc::Rc::ptr_eq(t, texture))
        }
        fn white(&mut self) -> Option<TextureRef> {
            self.fake("white")
        }
    }
    struct Out {
        sb: String,
        cache: String,
        base: String,
    }
    impl Out {
        fn line(&mut self, s: String) {
            self.sb.push_str(&s);
            self.sb.push('\n');
        }
        fn p(&self, s: Option<&str>) -> String {
            let Some(s) = s else {
                return "null".into();
            };
            let s = s.replace(&self.cache, "$S").replace(&self.base, "$G");
            let mut b = String::from("\"");
            for c in s.encode_utf16() {
                if (0x20..0x7f).contains(&c) && c != 0x22 && c != 0x5c {
                    b.push(c as u8 as char);
                } else {
                    let _ = write!(b, "\\u{c:04x}");
                }
            }
            b.push('"');
            b
        }
        fn list(&self, l: Option<&[String]>) -> String {
            let Some(l) = l else {
                return "null".into();
            };
            let items: Vec<String> = l.iter().map(|s| self.p(Some(s))).collect();
            format!("[{}]", items.join(", "))
        }
        fn tex(&self, t: Option<&TextureRef>) -> String {
            self.p(t.map(|t| t.borrow().name.clone()).as_deref())
        }
    }
    fn unescape(s: &str) -> Vec<u8> {
        let mut out = Vec::new();
        let mut it = s.chars();
        let utf8 = |out: &mut Vec<u8>, c: char| {
            let mut buf = [0u8; 4];
            out.extend_from_slice(c.encode_utf8(&mut buf).as_bytes());
        };
        while let Some(c) = it.next() {
            if c != '\\' {
                utf8(&mut out, c);
                continue;
            }
            match it.next() {
                Some('n') => out.push(b'\n'),
                Some('t') => out.push(b'\t'),
                Some('r') => out.push(b'\r'),
                Some('\\') => out.push(b'\\'),
                Some('x') => {
                    let h: String = it.by_ref().take(2).collect();
                    out.push(u8::from_str_radix(&h, 16).unwrap_or(0));
                }
                Some('u') => {
                    let h: String = it.by_ref().take(4).collect();
                    let u = u32::from_str_radix(&h, 16).unwrap_or(0);
                    utf8(&mut out, char::from_u32(u).unwrap_or('?'));
                }
                Some(e) => {
                    out.push(b'\\');
                    utf8(&mut out, e);
                }
                None => out.push(b'\\'),
            }
        }
        out
    }

    let io = |e: std::io::Error| e.to_string();
    let cache_path = scratch.join("rust");
    if cache_path.exists() {
        std::fs::remove_dir_all(&cache_path).map_err(io)?;
    }
    std::fs::create_dir_all(&cache_path).map_err(io)?;
    let mut fs = ZomboidFileSystem::init(root)?;
    fs.set_cache_dir(&cache_path.to_string_lossy());
    let mut tr = Translator::new(fs.base());
    let base_path = fs.base().to_path_buf();
    tr.languages.init(&base_path);
    let mut cgi = ChooseGameInfo::new();
    let mut host = Host {
        root: base_path.clone(),
        shared: Default::default(),
        failed: Vec::new(),
    };
    let mut o = Out {
        sb: String::new(),
        cache: fs.get_cache_dir().unwrap_or_default().to_string(),
        // ChooseGameInfoProbe's base: base.canonicalFile.getPath(), this platform's separator
        base: base_path
            .to_string_lossy()
            .replace('/', zomboid_engine::java::FILE_SEPARATOR),
    };

    macro_rules! map {
        ($dir:expr) => {{
            let dir: &str = $dir;
            match cgi
                .get_map_details(&mut fs, &mut tr, &mut host, dir)
                .map(|m| m.clone())
            {
                None => {
                    let s = format!("MAP {} -> null", o.p(Some(dir)));
                    o.line(s);
                }
                Some(m) => {
                    let lines = [
                        format!("MAP {}", o.p(Some(dir))),
                        format!(" dir {}", o.p(Some(m.get_directory()))),
                        format!(" title {}", o.p(Some(m.get_title()))),
                        format!(" lots {}", o.list(Some(m.get_lot_directories()))),
                        format!(
                            " thumb {} worldmap {}",
                            o.tex(m.get_thumbnail()),
                            o.tex(m.get_worldmap())
                        ),
                        format!(" pyramid {}", o.p(m.get_spawn_select_image_pyramid())),
                        format!(
                            " zoom {} {} {}",
                            m.get_zoom_x().to_bits() as i32,
                            m.get_zoom_y().to_bits() as i32,
                            m.get_zoom_s().to_bits() as i32
                        ),
                        format!(
                            " demoVideo {} mode {}",
                            o.p(m.get_demo_video()),
                            o.p(m.get_only_for_game_mode())
                        ),
                        format!(" desc {}", o.p(m.get_description())),
                        format!(" fixed2x {}", m.is_fixed2x()),
                    ];
                    for s in lines {
                        o.line(s);
                    }
                }
            }
        }};
    }

    let text = std::fs::read_to_string(commands).map_err(io)?;
    let cache = o.cache.clone();
    for l in java::buffered_reader_lines(&text) {
        if l.is_empty() || l.starts_with('#') {
            continue;
        }
        let f: Vec<&str> = l.split('\t').collect();
        let a1 = f.get(1).copied().unwrap_or("");
        match f[0] {
            "file" => {
                let path = cache_path.join(a1);
                if let Some(parent) = path.parent() {
                    std::fs::create_dir_all(parent).map_err(io)?;
                }
                std::fs::write(&path, unescape(f.get(2).copied().unwrap_or(""))).map_err(io)?;
                continue;
            }
            "dir" => {
                std::fs::create_dir_all(cache_path.join(a1)).map_err(io)?;
                continue;
            }
            _ => {}
        }
        let a1 = a1.replace("$S", &cache);
        let a1 = a1.as_str();
        match f[0] {
            "lang" => {
                let l = tr.languages.get_by_name(Some(a1));
                tr.set_language(l);
            }
            "map" => map!(a1),
            "put" | "fail" => {
                let name = a1.replace("$G", &o.base);
                let t = host.fake(&name).ok_or("no texture")?;
                if f[0] == "fail" {
                    host.failed.push(t.clone());
                }
                host.shared.insert(name, t);
            }
            "vanilla" => {
                for sub in ["", "challengemaps/"] {
                    let mut names = Vec::new();
                    for e in
                        std::fs::read_dir(base_path.join("media/maps").join(sub)).map_err(io)?
                    {
                        names.push(e.map_err(io)?.file_name().to_string_lossy().into_owned());
                    }
                    names.sort_by(|a, b| java::string_compare_to(a, b));
                    for n in names {
                        map!(&format!("{sub}{n}"));
                    }
                }
            }
            "mapset" => {
                let m = cgi
                    .get_map_details(&mut fs, &mut tr, &mut host, a1)
                    .ok_or("mapset: no map")?;
                m.set_directory("d");
                m.set_title("t");
                m.set_worldmap(m.get_thumbnail().cloned());
                m.set_thumbnail(None);
                m.set_zoom_x(3.0);
                m.set_zoom_y(4.0);
                m.set_zoom_s(5.0);
                m.set_demo_video(Some("v"));
                m.set_description(Some("x"));
                m.set_fixed2x(!m.is_fixed2x());
            }
            "cached" => {
                let mut keys: Vec<String> = cgi.maps.keys().cloned().collect();
                keys.sort_by(|a, b| java::string_compare_to(a, b));
                let s = format!("CACHED {}", o.list(Some(&keys)));
                o.line(s);
            }
            "reset" => cgi.reset(),
            "load" => {
                fs.set_mod_folders_order("mods");
                fs.reset_mod_folders();
                let ids: Vec<String> = a1.split(',').map(str::to_string).collect();
                fs.load_mods(&mut cgi, &mut tr, &ids);
                let s = format!("LOAD {}", o.list(Some(fs.get_mod_ids())));
                o.line(s);
            }
            "mod" => {
                let Some(h) = cgi.get_mod_details(&mut fs, &mut tr, a1) else {
                    let s = format!("MOD {} -> null", o.p(Some(a1)));
                    o.line(s);
                    continue;
                };
                let available = cgi.is_available(&mut fs, &mut tr, h);
                let m = fs.mod_info(h);
                let posters: String = (-1..=m.get_poster_count())
                    .map(|i| format!(" {}", o.p(m.get_poster(i))))
                    .collect();
                let packs: String = m
                    .get_packs()
                    .iter()
                    .map(|f| format!(" {}:{}", o.p(Some(&f.name)), f.flags))
                    .collect();
                let defs: String = m
                    .get_tile_defs()
                    .iter()
                    .map(|d| format!(" {}:{}", o.p(Some(&d.name)), d.file_number))
                    .collect();
                let (min, max) = (
                    m.get_version_min().map(ToString::to_string),
                    m.get_version_max().map(ToString::to_string),
                );
                let lines = [
                    format!("MOD {}", o.p(Some(a1))),
                    format!(
                        " dir {} common {} version {}",
                        o.p(Some(m.get_dir())),
                        o.p(Some(m.get_common_dir())),
                        o.p(Some(m.get_version_dir()))
                    ),
                    format!(
                        " name {} id {} desc {}",
                        o.p(Some(m.get_name())),
                        o.p(Some(m.get_id())),
                        o.p(Some(m.get_description()))
                    ),
                    format!(" posters {}{posters}", m.get_poster_count()),
                    format!(
                        " require {} incompatible {}",
                        o.list(m.get_require()),
                        o.list(m.get_incompatible())
                    ),
                    format!(
                        " loadAfter {} loadBefore {}",
                        o.list(m.get_load_after()),
                        o.list(m.get_load_before())
                    ),
                    format!(
                        " url {} author {} modVersion {}",
                        o.p(Some(m.get_url())),
                        o.p(Some(m.get_author())),
                        o.p(Some(m.get_mod_version()))
                    ),
                    format!(
                        " icon {} category {}",
                        o.p(Some(m.get_icon())),
                        o.p(Some(m.get_category()))
                    ),
                    format!(
                        " versionMin {} versionMax {}",
                        o.p(min.as_deref()),
                        o.p(max.as_deref())
                    ),
                    format!(" packs{packs} tileDefs{defs}"),
                    format!(
                        " source {} workshop {} available {available}",
                        o.p(Some(m.get_source())),
                        o.p(Some(m.get_workshop_id()))
                    ),
                ];
                for s in lines {
                    o.line(s);
                }
            }
            "modset" => {
                let h = cgi
                    .get_mod_details(&mut fs, &mut tr, a1)
                    .ok_or("modset: no mod")?;
                let two = |a: &str, b: &str| Some(vec![a.to_string(), b.to_string()]);
                let m = fs.mod_info_mut(h);
                m.set_name("n");
                m.set_description("d");
                m.set_require(two("a", "b"));
                m.set_incompatible(two("c", "d"));
                m.set_load_after(two("e", "f"));
                m.set_load_before(None);
                m.set_available(false);
                m.set_url("http://example.org");
                m.set_url("https://projectzomboid.com");
                m.set_author("au");
                m.set_mod_version("mv");
                m.set_icon("ic");
                m.set_category("ca");
                m.add_pack("pk", 7);
                m.add_tile_def("td", 5);
                m.set_id("renamed");
            }
            "tex" | "notex" => {
                let h = cgi
                    .get_mod_details(&mut fs, &mut tr, a1)
                    .ok_or("tex: no mod")?;
                if f[0] == "notex" {
                    fs.mod_info_mut(h).set_texture(None);
                    continue;
                }
                let t = match ChooseGameInfo::get_texture(&mut fs, &mut host, h) {
                    Some(t) => o.tex(Some(&t)),
                    None => "throws".into(),
                };
                let s = format!("TEX {} {t}", o.p(Some(a1)));
                o.line(s);
            }
            "origin" => {
                let s = SpawnOrigin::new(1, -2, 3, 4);
                o.line(format!("ORIGIN {} {} {} {}", s.x, s.y, s.w, s.h));
            }
            other => return Err(format!("unknown command {other}")),
        }
    }
    Ok(o.sb)
}

/// The radio on the port, driven by the commands of tests/radio_cases.txt as RadioProbe.java drives the original
/// (see the header of that file for the commands). The Lua handler of `OnLoadRadioScripts` that the original runs
/// (media/lua/server/radio/ISDynamicRadio.lua, which registers the Automated Emergency Broadcast System) is a stand-in
/// here: its state is `dyn_freq` and `dyn_saved`, set by the `dynamic` commands.
pub fn radio(
    root: &Path,
    cases: &Path,
    crafted: &Path,
    real_save: Option<&Path>,
) -> Result<String, String> {
    use zomboid_engine::zombie::core::random::rand_abstract::RandAbstract;
    use zomboid_engine::zombie::core::translator::Translator;
    use zomboid_engine::zombie::radio::channel_category::{ChannelCategory, GameMode};
    use zomboid_engine::zombie::radio::radio_data::RadioData;
    use zomboid_engine::zombie::radio::radio_translation_data::RadioTranslationData;
    use zomboid_engine::zombie::radio::scripting::radio_broad_cast::{BroadcastId, Broadcasts};
    use zomboid_engine::zombie::radio::scripting::radio_channel::RadioChannel;
    use zomboid_engine::zombie::radio::zomboid_radio::{
        weather_interference, InitInputs, ZomboidRadio,
    };

    /// The probe's `esc`: printable ASCII except quote and backslash stays, any other UTF-16 unit is `\uXXXX`.
    fn esc(s: &str) -> String {
        let mut o = String::from("\"");
        for u in s.encode_utf16() {
            if (0x20..0x7f).contains(&u) && u != u16::from(b'"') && u != u16::from(b'\\') {
                o.push(char::from(u as u8));
            } else {
                let _ = write!(o, "\\u{u:04x}");
            }
        }
        o.push('"');
        o
    }
    fn hx(f: f32) -> String {
        format!("{:x}", f.to_bits())
    }
    fn opt(s: Option<&str>) -> String {
        s.unwrap_or("null").to_string()
    }
    fn id_of(b: &Broadcasts, i: Option<BroadcastId>) -> String {
        i.map_or("null".to_string(), |i| b.get(i).id.clone())
    }
    fn line(sb: &mut String, tag: &str, label: &str, rest: &str) {
        let _ = writeln!(sb, "{tag} {label} {rest}");
    }
    fn dump_broadcast(
        sb: &mut String,
        label: &str,
        wh: &str,
        b: &Broadcasts,
        id: BroadcastId,
        depth: i32,
    ) {
        let bc = b.get(id);
        let (donepre, donepost) = bc.segment_flags();
        line(
            sb,
            "BC",
            label,
            &format!(
                "{wh} id={} start={} end={} pre={} post={} lines={} lc={} donepre={donepre} donepost={donepost}",
                bc.id,
                bc.start_stamp,
                bc.end_stamp,
                id_of(b, bc.pre_segment),
                id_of(b, bc.post_segment),
                bc.lines.len(),
                bc.current_line_number()
            ),
        );
        for (j, l) in bc.lines.iter().enumerate() {
            line(
                sb,
                "LN",
                label,
                &format!(
                    "{wh} {j} r={} g={} b={} air={} fx={} text={}",
                    hx(l.r),
                    hx(l.g),
                    hx(l.b),
                    hx(l.air_time()),
                    esc(&l.effects),
                    esc(&l.text)
                ),
            );
        }
        if depth < 2 {
            if let Some(p) = bc.pre_segment {
                dump_broadcast(sb, label, &format!("{wh}/pre"), b, p, depth + 1);
            }
            if let Some(p) = bc.post_segment {
                dump_broadcast(sb, label, &format!("{wh}/post"), b, p, depth + 1);
            }
        }
    }
    fn channel_line(sb: &mut String, label: &str, c: &RadioChannel, b: &Broadcasts) {
        let cur = c.current_script();
        let air = c.airing_broadcast;
        line(
            sb,
            "CH",
            label,
            &format!(
                "{} id={} name={} cat={} tv={} vanilla={} rd={} dynamic={} obf={} synced={} listening={} cur={} loop={} max={} airing={}@{} counter={} lastline={} lastbc={} mult={} minmax={},{}",
                c.frequency,
                c.guid,
                esc(&c.name),
                c.category.name(),
                c.is_tv,
                c.is_vanilla(),
                c.radio_data.as_ref().map_or("null".to_string(), |d| d.is_vanilla.to_string()),
                c.dynamic,
                c.louisville_obfuscate,
                c.is_time_synced,
                c.player_is_listening,
                opt(cur.map(|s| s.name.as_str())),
                c.current_script_loop,
                c.current_script_max_loops,
                id_of(b, air),
                air.map_or(-1, |a| b.get(a).current_line_number()),
                hx(c.air_counter),
                esc(&c.last_aired_line),
                opt(c.last_broadcast_id.as_deref()),
                hx(c.air_counter_multiplier()),
                hx(c.minmod),
                hx(c.maxmod)
            ),
        );
    }
    fn script_line(
        sb: &mut String,
        label: &str,
        c: &RadioChannel,
        s: &zomboid_engine::zombie::radio::scripting::radio_script::RadioScript,
        b: &Broadcasts,
    ) {
        let ex: Vec<String> = s
            .exit_options
            .iter()
            .map(|o| format!("{}:{}:{}", o.scriptname, o.chance, o.start_delay))
            .collect();
        line(
            sb,
            "SC",
            label,
            &format!(
                "{} {} guid={} loops={}-{} startday={} stamp={} internal={} curbc={} aired={} exits=[{}] bcs={}",
                c.frequency,
                s.name,
                s.guid,
                s.loop_min,
                s.loop_max,
                s.start_day,
                s.start_day_stamp,
                s.internal_stamp(),
                id_of(b, s.current_broadcast),
                s.current_has_aired(),
                ex.join(","),
                s.broadcasts.len()
            ),
        );
    }
    fn dump_channel(sb: &mut String, label: &str, c: &RadioChannel, b: &Broadcasts) {
        channel_line(sb, label, c, b);
        let mut names: Vec<&String> = c.scripts.keys().collect();
        names.sort_by(|a, b| java::string_compare_to(a, b));
        for n in names {
            let s = &c.scripts[n];
            script_line(sb, label, c, s, b);
            for (i, &bid) in s.broadcasts.iter().enumerate() {
                dump_broadcast(
                    sb,
                    label,
                    &format!("{} {} {i}", c.frequency, s.name),
                    b,
                    bid,
                    0,
                );
            }
        }
    }
    fn compact_channel(sb: &mut String, label: &str, c: &RadioChannel, b: &Broadcasts) {
        channel_line(sb, label, c, b);
        if let Some(s) = c.current_script() {
            script_line(sb, label, c, s, b);
        }
    }
    fn state(sb: &mut String, label: &str, zr: &ZomboidRadio, rand_id: i32) {
        let m = zr.script_manager.as_ref();
        line(
            sb,
            "ST",
            label,
            &format!(
                "days={} lastHour={} silence={} disable={} louis={} mode={} mgr={} time={} rand={rand_id}",
                zr.days_since_start,
                zr.last_recorded_hour,
                zr.post_radio_silence,
                zr.disable_broadcasting,
                zr.louisville_obfuscation,
                match zr.get_game_mode() {
                    GameMode::SinglePlayer => "SinglePlayer",
                    GameMode::Server => "Server",
                    GameMode::Client => "Client",
                },
                m.is_some(),
                m.map_or(-1, |m| m.current_time_stamp)
            ),
        );
        let kn: Vec<String> = zr
            .names
            .known_frequencies
            .iter()
            .map(i32::to_string)
            .collect();
        line(sb, "KN", label, &format!("[{}]", kn.join(", ")));
        let mut names: Vec<(&i32, &String)> = zr.names.channel_names.iter().collect();
        names.sort();
        let mut s = String::new();
        for (k, v) in names {
            let _ = write!(s, "{k}:{} ", esc(v));
        }
        line(sb, "NM", label, &s);
        let mut cats: Vec<(&String, &std::collections::HashMap<i32, String>)> =
            zr.names.categorized_channels.iter().collect();
        cats.sort_by(|a, b| java::string_compare_to(a.0, b.0));
        for (cat, m) in cats {
            let mut es: Vec<(&i32, &String)> = m.iter().collect();
            es.sort();
            let mut cb = String::new();
            for (k, v) in es {
                let _ = write!(cb, "{k}:{} ", esc(v));
            }
            line(sb, "CT", label, &format!("{cat} {cb}"));
        }
        if let Some(m) = m {
            for (_, c) in &m.channels {
                compact_channel(sb, label, c, &m.broadcasts);
            }
        }
    }
    fn read_save(sb: &mut String, label: &str, content: Option<&str>) {
        let Some(text) = content else {
            line(sb, "SAVE", label, "unchanged");
            return;
        };
        let mut h: i32 = 1;
        for &b in text.as_bytes() {
            h = h.wrapping_mul(31).wrapping_add(i32::from(b as i8));
        }
        line(
            sb,
            "SAVE",
            label,
            &format!("bytes={} hash={:x}", text.len(), h as u32),
        );
        for (n, l) in text.split('\n').enumerate() {
            line(sb, "SL", label, &format!("{n} {}", esc(l)));
        }
    }
    /// `GameTime.getHour()`
    fn hour_of(tod: f32) -> i32 {
        let sec = f64::from(tod * 3600.0f32).floor();
        (sec / 3600.0).floor() as i32
    }
    /// `String.split("\\s+", limit)`: at most `limit` pieces, the last one the rest of the line.
    fn split_n(l: &str, limit: usize) -> Vec<&str> {
        let mut parts = Vec::new();
        let mut rest = l;
        while parts.len() + 1 < limit {
            match rest.find([' ', '\t', '\n', '\u{0B}', '\u{0C}', '\r']) {
                Some(i) => {
                    parts.push(&rest[..i]);
                    rest =
                        rest[i..].trim_start_matches([' ', '\t', '\n', '\u{0B}', '\u{0C}', '\r']);
                }
                None => break,
            }
        }
        parts.push(rest);
        parts
    }
    enum DynFreq {
        Range(i32, i32),
        Fixed(i32),
    }

    let mut sb = String::new();
    let mut tr = Translator::start(root, "EN").map_err(|e| e.to_string())?;
    let mut rand = RandAbstract::new(java::Random::new(0));
    let mut zr = ZomboidRadio::new(GameMode::Server, 0);
    let mut sandbox = 1;
    let mut game_mode = String::from("Sandbox");
    let mut nights = 0;
    let mut time_of_day = 0.0f32;
    let mut wi = 0.0f32;
    let mut multiplier = 1.0f32;
    let mut dyn_freq = DynFreq::Range(88000, 108000);
    let mut dyn_saved: Option<i32> = None;
    let mut radio_save: Option<Vec<u8>> = None;
    // the files "saveto name" wrote (the probe keeps them as files next to its scratch folder)
    let mut generated: std::collections::HashMap<String, Vec<u8>> =
        std::collections::HashMap::new();
    let mut xml_channels: Vec<RadioChannel> = Vec::new();
    let mut xml_broadcasts = Broadcasts::default();
    let text = std::fs::read_to_string(cases).map_err(|e| format!("{}: {e}", cases.display()))?;
    let mut step = 0;
    for raw in java::buffered_reader_lines(&text) {
        let l = java::trim(raw);
        if l.is_empty() || l.starts_with('#') {
            continue;
        }
        step += 1;
        let _ = writeln!(sb, "CMD {step} {l}");
        let p: Vec<&str> = l.split_whitespace().collect();
        let rest = l.split_once(' ').map_or("", |(_, r)| r);
        let st = step.to_string();
        match p[0] {
            "seed" => {
                rand = RandAbstract::new(java::Random::new(
                    p[1].parse::<i64>().map_err(|e| e.to_string())?,
                ));
            }
            "sandbox" => {
                sandbox = p[1]
                    .parse()
                    .map_err(|e: std::num::ParseIntError| e.to_string())?
            }
            "gamemode" => game_mode = rest.to_string(),
            "nights" => {
                nights = p[1]
                    .parse()
                    .map_err(|e: std::num::ParseIntError| e.to_string())?
            }
            "hour" => {
                time_of_day = p[1]
                    .parse()
                    .map_err(|e: std::num::ParseFloatError| e.to_string())?
            }
            "weather" => {
                wi = weather_interference(
                    p[1] == "1",
                    java::parse_float(p[2]).ok_or("weather strength")?,
                    p[3] == "1",
                    p[4] == "1",
                    p[5] == "1",
                );
                zr.weather_interference = wi;
                line(&mut sb, "WI", &st, &hx(wi));
            }
            "flags" => {
                zr.disable_broadcasting = p[1] == "1";
                zr.louisville_obfuscation = p[2] == "1";
            }
            "multiplier" => {
                multiplier = java::parse_float(p[1]).ok_or("multiplier")?;
                // GameTime.getMultiplier on a server that is not fast-forwarding, with the other factors at 1
                let mut m = 1.0f32;
                m *= multiplier;
                m *= 1.0;
                m *= 1.0;
                m *= 1.0;
                m *= 1.0;
                multiplier = m * 0.8f32;
                line(&mut sb, "MULT", &st, &hx(multiplier));
            }
            "dynamic" => {
                dyn_freq = DynFreq::Range(88000, 108000);
                dyn_saved = if p[1] == "reset" {
                    None
                } else {
                    Some(
                        p[2].parse()
                            .map_err(|e: std::num::ParseIntError| e.to_string())?,
                    )
                };
            }
            "radiosave" => {
                radio_save = if p[1] == "none" {
                    None
                } else if p[1] == "@real" {
                    let dir = real_save.ok_or("radiosave @real needs the save folder argument")?;
                    Some(
                        std::fs::read(dir.join("radio/data/RADIO_SAVE.txt"))
                            .map_err(|e| format!("@real: {e}"))?,
                    )
                } else if let Some(g) = p[1].strip_prefix('@') {
                    let f = generated.get(g).cloned();
                    if f.is_none() {
                        line(&mut sb, "RS", &st, "no such generated file");
                    }
                    f
                } else {
                    Some(std::fs::read(crafted.join(p[1])).map_err(|e| format!("{}: {e}", p[1]))?)
                };
            }
            "init" => {
                let v: i32 = p[1]
                    .parse()
                    .map_err(|e: std::num::ParseIntError| e.to_string())?;
                let old = std::mem::replace(
                    &mut zr,
                    ZomboidRadio::new(GameMode::Server, hour_of(time_of_day)),
                );
                zr.disable_broadcasting = old.disable_broadcasting;
                zr.louisville_obfuscation = old.louisville_obfuscation;
                zr.weather_interference = wi;
                let inp = InitInputs {
                    saved_world_version: v,
                    time_since_apo: sandbox,
                    nights_survived: nights,
                    hour: hour_of(time_of_day),
                    game_mode: &game_mode,
                    radio_save: radio_save.as_deref(),
                };
                let mut handler =
                    |radio: &mut ZomboidRadio,
                     _new: bool,
                     rand: &mut RandAbstract<java::Random>| {
                        // media/lua/server/radio/ISDynamicRadio.lua, DynamicRadio.OnLoadRadioScripts
                        if let Some(f) = dyn_saved.take() {
                            dyn_freq = DynFreq::Fixed(f);
                        }
                        if let DynFreq::Range(a, b) = dyn_freq {
                            dyn_freq = DynFreq::Fixed(if a == b {
                                a
                            } else {
                                radio.names.get_random_frequency(a, b, rand)
                            });
                        }
                        if let DynFreq::Fixed(f) = dyn_freq {
                            let mut ch = RadioChannel::new_dynamic(
                                "Automated Emergency Broadcast System",
                                f,
                                ChannelCategory::Emergency,
                                "EMRG-711984",
                            );
                            ch.set_air_counter_multiplier(1.0);
                            radio.add_channel(ch, false);
                        }
                    };
                let _ = zr.init(root, &inp, &mut tr, &mut rand, &mut handler);
                line(&mut sb, "INIT", &st, &format!("v={v} rand={}", rand.id()));
            }
            "state" => state(&mut sb, &st, &zr, rand.id()),
            "fulldump" => {
                state(&mut sb, &st, &zr, rand.id());
                if let Some(m) = zr.script_manager.as_ref() {
                    for (_, c) in &m.channels {
                        dump_channel(&mut sb, &st, c, &m.broadcasts);
                    }
                }
            }
            "updatescripts" => {
                let h: i32 = p[1]
                    .parse()
                    .map_err(|e: std::num::ParseIntError| e.to_string())?;
                let m: i32 = p[2]
                    .parse()
                    .map_err(|e: std::num::ParseIntError| e.to_string())?;
                // the probe deletes the file first, so the file is the text that Save wrote, or none
                let c = zr.update_scripts(h, m, "RADIO_SAVE.txt", &mut rand);
                radio_save = c.as_ref().map(|c| c.clone().into_bytes());
                read_save(&mut sb, &st, c.as_deref());
                if let (Some(c), Some(name)) = (c.as_ref(), p.get(3)) {
                    generated.insert((*name).to_string(), c.clone().into_bytes());
                }
                line(&mut sb, "US", &st, &format!("rand={}", rand.id()));
            }
            "listen" => {
                let f: i32 = p[1]
                    .parse()
                    .map_err(|e: std::num::ParseIntError| e.to_string())?;
                zr.player_listens_channel(f, p[2] == "1", p[3] == "1");
            }
            "tick" => {
                let n: i32 = p[1]
                    .parse()
                    .map_err(|e: std::num::ParseIntError| e.to_string())?;
                for i in 0..n {
                    zr.update(multiplier, &mut rand);
                    if let Some(m) = zr.script_manager.as_ref() {
                        for (_, c) in &m.channels {
                            if let Some(a) = c.airing_broadcast {
                                line(
                                    &mut sb,
                                    "TK",
                                    &st,
                                    &format!(
                                        "{i} {} counter={} lc={} last={}",
                                        c.frequency,
                                        hx(c.air_counter),
                                        m.broadcasts.get(a).current_line_number(),
                                        esc(&c.last_aired_line)
                                    ),
                                );
                            }
                        }
                    }
                }
                line(
                    &mut sb,
                    "TKEND",
                    &st,
                    &format!("rand={} silence={}", rand.id(), zr.post_radio_silence),
                );
            }
            "saveto" => {
                let c = zr.save("RADIO_SAVE.txt", zomboid_engine::java::line_separator());
                radio_save = c.as_ref().map(|c| c.clone().into_bytes());
                read_save(&mut sb, &st, c.as_deref());
                if let Some(c) = c {
                    generated.insert(p[1].to_string(), c.into_bytes());
                }
            }
            "randcheck" => {
                let v = rand.next(1000000);
                line(&mut sb, "RC", &st, &format!("{v} rand={}", rand.id()));
            }
            "scramble" => {
                let parts = split_n(l, 5);
                let custom = if p[3] == "-" { None } else { Some(p[3]) };
                let r = zr.scramble_string(
                    parts[4],
                    p[1].parse()
                        .map_err(|e: std::num::ParseIntError| e.to_string())?,
                    p[2] == "1",
                    custom,
                    &mut rand,
                );
                line(
                    &mut sb,
                    "SCR",
                    &st,
                    &format!("{} rand={}", esc(&r), rand.id()),
                );
            }
            "computerize" => {
                let r = ZomboidRadio::computerize(rest, &mut rand);
                line(
                    &mut sb,
                    "CMP",
                    &st,
                    &format!("{} rand={}", esc(&r), rand.id()),
                );
            }
            "bzzt" => {
                let r = ZomboidRadio::get_random_bzzt_fzzt(&mut rand);
                line(&mut sb, "BZ", &st, &format!("{r} rand={}", rand.id()));
            }
            "randfreq" => {
                let r = zr.names.get_random_frequency(
                    p[1].parse()
                        .map_err(|e: std::num::ParseIntError| e.to_string())?,
                    p[2].parse()
                        .map_err(|e: std::num::ParseIntError| e.to_string())?,
                    &mut rand,
                );
                line(&mut sb, "RF", &st, &format!("{r} rand={}", rand.id()));
            }
            "addname" => zr.names.add_channel_name(
                &p[1].replace('_', " "),
                p[2].parse()
                    .map_err(|e: std::num::ParseIntError| e.to_string())?,
                p[3],
                p[4] == "1",
            ),
            "removename" => zr.names.remove_channel_name(
                p[1].parse()
                    .map_err(|e: std::num::ParseIntError| e.to_string())?,
            ),
            "xml" => {
                let name = p[1];
                let path = crafted.join(name);
                let data = std::fs::read(&path).map_err(|e| format!("{}: {e}", path.display()))?;
                xml_channels = Vec::new();
                xml_broadcasts = Broadcasts::default();
                match RadioData::read_file_bytes(&path.to_string_lossy(), &data) {
                    None => line(
                        &mut sb,
                        "XML",
                        name,
                        &format!("read=null rand={}", rand.id()),
                    ),
                    Some(mut rd) => {
                        line(
                            &mut sb,
                            "XML",
                            name,
                            &format!(
                                "read={},{} rand={}",
                                rd.guid.clone().unwrap_or_default(),
                                rd.version,
                                rand.id()
                            ),
                        );
                        let res =
                            match rd.load_radio_scripts(&mut xml_broadcasts, &mut tr, &mut rand) {
                                Ok(b) => b.to_string(),
                                Err(e) => format!("exception {e}"),
                            };
                        line(
                            &mut sb,
                            "XML",
                            name,
                            &format!("load={res} rand={}", rand.id()),
                        );
                        xml_channels = rd.radio_channels.clone();
                        for (i, c) in xml_channels.iter().enumerate() {
                            dump_channel(&mut sb, &format!("{name}#{i}"), c, &xml_broadcasts);
                        }
                    }
                }
            }
            "xtrans" => {
                let (k, v) = rest.split_once('=').ok_or("xtrans needs key=value")?;
                tr.radio_data_mut().insert(k.to_string(), v.to_string());
            }
            "xchan" => {
                let i: usize = p[1]
                    .parse()
                    .map_err(|e: std::num::ParseIntError| e.to_string())?;
                let c = xml_channels.get_mut(i).ok_or("xchan: no such channel")?;
                match p[2] {
                    "time" => c.update_scripts(
                        p[3].parse()
                            .map_err(|e: std::num::ParseIntError| e.to_string())?,
                        p[4].parse()
                            .map_err(|e: std::num::ParseIntError| e.to_string())?,
                        &xml_broadcasts,
                        &mut rand,
                    ),
                    "listen" => c.set_player_is_listening(p[3] == "1", &mut xml_broadcasts),
                    "update" => {
                        let n: i32 = p[3]
                            .parse()
                            .map_err(|e: std::num::ParseIntError| e.to_string())?;
                        for k in 0..n {
                            let t = c.update(
                                multiplier,
                                zr.disable_broadcasting,
                                zr.louisville_obfuscation,
                                &mut xml_broadcasts,
                            );
                            if let Some(mut t) = t {
                                if t.scramble {
                                    let tmp = t.text.clone();
                                    t.text = zr.scramble_string(&tmp, 85, true, None, &mut rand);
                                }
                                zr.send_transmission(&t, &mut rand);
                            }
                            line(
                                &mut sb,
                                "XK",
                                &st,
                                &format!(
                                    "{k} counter={} last={} airing={}",
                                    hx(c.air_counter),
                                    esc(&c.last_aired_line),
                                    id_of(&xml_broadcasts, c.airing_broadcast)
                                ),
                            );
                        }
                    }
                    _ => return Err(format!("unknown xchan command {l}")),
                }
                compact_channel(&mut sb, &format!("x{i}"), c, &xml_broadcasts);
                line(&mut sb, "XR", &st, &format!("rand={}", rand.id()));
            }
            "charmap" => {
                use zomboid_engine::java_chars;
                let mut start: Option<u32> = None;
                for c in 0..=0x10000u32 {
                    let l = c < 0x10000 && java_chars::is_letter(c as u16);
                    if l && start.is_none() {
                        start = Some(c);
                    }
                    if !l {
                        if let Some(s) = start.take() {
                            line(&mut sb, "LT", &st, &format!("{s:04x} {:04x}", c - 1));
                        }
                    }
                }
                for c in 0..0x10000u32 {
                    if let Some(d) = java_chars::digit10(c as u16) {
                        line(&mut sb, "DG", &st, &format!("{c:04x} {d}"));
                    }
                    if let Some(ch) = char::from_u32(c) {
                        let (lo, up) = (
                            java_chars::to_lower_char(ch) as u32,
                            java_chars::to_upper_char(ch) as u32,
                        );
                        if lo != c || up != c {
                            line(&mut sb, "CM", &st, &format!("{c:04x} {lo:04x} {up:04x}"));
                        }
                    }
                }
            }
            "trans" => {
                let name = p[1];
                let path = crafted.join(name);
                let data = std::fs::read(&path).ok();
                match RadioTranslationData::read_file(
                    &path.to_string_lossy(),
                    data.as_deref(),
                    &mut tr,
                ) {
                    None => line(&mut sb, "TR", name, "read=null"),
                    Some(mut d) => {
                        line(
                            &mut sb,
                            "TR",
                            name,
                            &format!(
                                "guid={} language={} enum={} version={} translators=[{}] valid={}",
                                d.guid.as_deref().map_or("null".to_string(), esc),
                                d.language.as_deref().map_or("null".to_string(), esc),
                                opt(d.language_enum.as_deref()),
                                d.version,
                                d.translators.join(", "),
                                d.validate()
                            ),
                        );
                        let ok = d.load_translations(data.as_deref(), &mut tr);
                        line(
                            &mut sb,
                            "TR",
                            name,
                            &format!("load={ok} count={}", d.translation_count()),
                        );
                        let mut tt: Vec<(&String, &String)> = d.translations.iter().collect();
                        tt.sort_by(|a, b| java::string_compare_to(a.0, b.0));
                        for (k, v) in tt {
                            line(&mut sb, "TT", name, &format!("{}={}", esc(k), esc(v)));
                        }
                    }
                }
            }
            _ => return Err(format!("unknown command {l}")),
        }
    }
    Ok(sb)
}

pub mod save_dump {
    use std::fmt::Write as _;

    use zomboid_engine::se::krka::kahlua::j2se::kahlua_table_impl::{KahluaTable, LuaValue};
    use zomboid_engine::zombie::core::skinnedmodel::visual::human_visual::HumanVisual;
    use zomboid_engine::zombie::inventory::inventory_item::{InventoryItem, ItemKind, ItemType};
    use zomboid_engine::zombie::inventory::item_container::ItemContainer;
    use zomboid_engine::zombie::inventory::types::alarm_clock::AlarmClockSave;
    use zomboid_engine::zombie::inventory::types::clothing::ClothingSave;
    use zomboid_engine::zombie::inventory::types::moveable::MoveableSave;
    use zomboid_engine::zombie::iso::chunk_save::{ClassSave, ObjectSave};
    use zomboid_engine::zombie::iso::iso_chunk::IsoChunk;
    use zomboid_engine::zombie::iso::iso_grid_square::IsoGridSquare;
    use zomboid_engine::zombie::iso::iso_object::{IsoObject, ObjectKind};
    use zomboid_engine::zombie::iso::objects::iso_dead_body::IsoDeadBody;
    use zomboid_engine::zombie::iso::sprite::iso_sprite_manager::{IsoSpriteManager, SpriteRef};
    use zomboid_engine::zombie::world::dictionary_data::DictionaryData;
    use zomboid_engine::zombie::world_map::symbols::world_map_symbols::WorldMapSymbol;

    /// `Integer.toHexString(Float.floatToRawIntBits(f))`
    pub fn fh(f: f32) -> String {
        format!("{:x}", f.to_bits())
    }
    pub fn dh(d: f64) -> String {
        format!("{:x}", d.to_bits())
    }
    fn b(v: bool) -> char {
        if v {
            '1'
        } else {
            '0'
        }
    }
    fn s(v: Option<&str>) -> &str {
        v.unwrap_or("null")
    }
    /// `sp == null ? "-" : String.valueOf(sp.name)`
    fn sn(sm: &IsoSpriteManager, sp: Option<SpriteRef>) -> String {
        sp.map_or("-".to_string(), |r| {
            s(sm.sprite(r).name.as_deref()).to_string()
        })
    }
    fn lua(v: &LuaValue) -> String {
        match v {
            LuaValue::String(x) => format!("s:{x}"),
            LuaValue::Number(x) => format!("n:{}", dh(*x)),
            LuaValue::Boolean(x) => format!("b:{x}"),
            LuaValue::Table(t) => table(t),
        }
    }
    pub fn table(t: &KahluaTable) -> String {
        let mut l: Vec<String> = t
            .entries
            .iter()
            .map(|(k, v)| format!("{}={}", lua(k), lua(v)))
            .collect();
        l.sort();
        format!("{{{}}}", l.join(","))
    }
    /// `hasModData() ? lua(getModData()) : "-"`
    fn mod_data(t: Option<&KahluaTable>) -> String {
        t.filter(|t| !t.entries.is_empty())
            .map_or("-".to_string(), table)
    }
    fn color(c: Option<[i32; 3]>) -> String {
        c.map_or("null".to_string(), |c| {
            c.map(|v| fh(v as f32 / 255.0)).join(",")
        })
    }
    fn bytes(a: Option<&[i8]>) -> String {
        a.map_or("null".to_string(), |a| {
            a.iter()
                .map(|v| v.to_string())
                .collect::<Vec<_>>()
                .join(",")
        })
    }
    fn human_visual(sb: &mut String, v: &HumanVisual) {
        let white = Some([255, 255, 255]);
        let _ = writeln!(
            sb,
            "HV\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}",
            color(v.skin_color.or(white)),
            v.skin_texture,
            s(v.skin_texture_name.as_deref()),
            v.zombie_rot_stage,
            color(v.hair_color),
            color(v.beard_color),
            color(v.natural_hair_color),
            color(v.natural_beard_color),
            s(v.hair_model.as_deref()),
            s(v.beard_model.as_deref()),
            v.body_hair,
            bytes(Some(&v.blood)),
            bytes(Some(&v.dirt)),
            bytes(Some(&v.holes)),
            s(v.non_attached_hair.as_deref())
        );
        for iv in &v.body_visuals {
            let _ = write!(
                sb,
                "IV\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}",
                iv.full_type,
                iv.alternate_model_name,
                iv.clothing_item_name,
                color(iv.tint),
                iv.base_texture,
                iv.texture_choice,
                fh(iv.hue),
                s(iv.decal.as_deref())
            );
            for a in [
                &iv.blood,
                &iv.dirt,
                &iv.holes,
                &iv.basic_patches,
                &iv.denim_patches,
                &iv.leather_patches,
            ] {
                let _ = write!(sb, "\t{}", bytes(a.as_ref().map(|a| &a[..])));
            }
            sb.push('\n');
        }
    }
    thread_local! {
        /// The byte ranges of the containers and items the dump prints, while `invcorpus` collects them:
        /// (`CONT` or `ITEM`, hex of the bytes the original wrote), first seen first.
        static CORPUS: std::cell::RefCell<Option<Vec<(&'static str, String)>>> =
            const { std::cell::RefCell::new(None) };
    }
    pub fn corpus_begin() {
        CORPUS.with(|c| *c.borrow_mut() = Some(Vec::new()));
    }
    pub fn corpus_take() -> Vec<(&'static str, String)> {
        CORPUS.with(|c| c.borrow_mut().take().unwrap_or_default())
    }
    fn corpus_add(kind: &'static str, raw: &[u8]) {
        if raw.is_empty() {
            return;
        }
        CORPUS.with(|c| {
            if let Some(v) = c.borrow_mut().as_mut() {
                let hex: String = raw.iter().map(|x| format!("{x:02x}")).collect();
                v.push((kind, hex));
            }
        });
    }

    fn container(sb: &mut String, dict: &DictionaryData, c: &ItemContainer) {
        corpus_add("CONT", &c.raw);
        let _ = write!(
            sb,
            "C\t{}\t{}\t{}\t{}",
            c.r#type,
            b(c.explored),
            b(c.has_been_looted),
            c.capacity
        );
        for it in &c.items {
            let _ = write!(sb, "\t{}:{}", it.full_type, it.id);
        }
        sb.push('\n');
        for it in &c.items {
            item(sb, dict, it);
        }
    }

    /// `o == null ? "null" : "s:" + o`
    fn st(v: Option<&str>) -> String {
        v.map_or("null".to_string(), |v| format!("s:{v}"))
    }
    /// java.util.List.toString
    fn list(v: Option<&[String]>) -> String {
        v.map_or("null".to_string(), |v| format!("[{}]", v.join(", ")))
    }

    /// The rest of the V line, the W line, the key and the P lines ChunkSaveProbe.java prints for a loaded vehicle.
    pub fn vehicle(
        sb: &mut String,
        dict: &DictionaryData,
        v: &zomboid_engine::zombie::vehicles::base_vehicle::BaseVehicle,
    ) {
        let m = &v.moving;
        let _ = writeln!(
            sb,
            "\t{},{},{}\t{},{}\t{}\t{}",
            fh(m.x),
            fh(m.y),
            fh(m.z),
            fh(m.offset_x),
            fh(m.offset_y),
            m.dir & 7,
            mod_data(m.table.as_ref())
        );
        let blood: Vec<String> = v
            .blood_intensity
            .iter()
            .map(|(k, b)| format!("{k}={b}"))
            .collect();
        let mut by_id: Vec<String> = v
            .parts
            .parts_by_id
            .iter()
            .map(|(k, i)| format!("{k}={i}"))
            .collect();
        by_id.sort();
        let idx = |i: Option<usize>| i.map_or(-1, |i| i as i64);
        let q = v.saved_rot;
        let _ = writeln!(
            sb,
            "W\t{}\t{},{},{},{}\t{}\t{}\t{},{},{},{}\t{}\t{}\t{}{}{}{}\t{},{}\t{}{}{}{}\t{},{},{},{}\t{}\t{}\t{}\t{}\t{}\t[{}]\t{},{},{},{}\t{}\t{}{}\t{}\t{}\t{},{}\t[{}]",
            fh(v.saved_physics_z),
            fh(q[0]),
            fh(q[1]),
            fh(q[2]),
            fh(q[3]),
            v.script_name,
            v.skin_index,
            v.front_end_durability,
            v.rear_end_durability,
            v.current_front_end_durability,
            v.current_rear_end_durability,
            v.key_id,
            v.key_spawned,
            b(v.headlights_on),
            b(v.created),
            b(v.sound_horn_on),
            b(v.sound_back_move_on),
            v.lightbar_lights_mode,
            v.lightbar_siren_mode,
            b(v.key_is_on_door),
            b(v.hotwired),
            b(v.hotwired_broken),
            b(v.keys_in_ignition),
            fh(v.rust),
            fh(v.color_hue),
            fh(v.color_saturation),
            fh(v.color_value),
            v.mechanical_id,
            b(v.alarmed),
            dh(v.vehicle_alarm.start_time),
            s(v.vehicle_alarm.chosen_sound.as_deref()),
            dh(v.siren_start_time),
            blood.join(", "),
            v.vehicle_towing_id,
            s(v.tow_attachment_self.as_deref()),
            s(v.tow_attachment_other.as_deref()),
            fh(v.row_constraint_z_offset),
            fh(v.regulator_speed),
            b(v.previously_entered),
            b(v.previously_moved),
            b(v.do_damage_overlay),
            v.parts.parts.len(),
            idx(v.parts.engine),
            idx(v.parts.battery),
            by_id.join(", ")
        );
        if let Some(k) = &v.current_key {
            sb.push_str("KEY\n");
            item(sb, dict, k);
        }
        for (i, p) in v.parts.parts.iter().enumerate() {
            let light = p.light.as_ref().map_or("-".to_string(), |l| {
                format!(
                    "{},{},{},{},{},{}",
                    b(l.active),
                    fh(l.offset_x),
                    fh(l.offset_y),
                    fh(l.intensity),
                    fh(l.dist),
                    l.focusing
                )
            });
            let door = p.door.map_or("-".to_string(), |d| {
                format!("{},{},{}", b(d.open), b(d.locked), b(d.lock_broken))
            });
            let window = p.window.map_or("-".to_string(), |w| {
                format!("{},{}", b(w.open), fh(w.open_delta))
            });
            let engine = p.engine.map_or("-".to_string(), |e| {
                format!("{},{},{},{}", b(e.running), e.quality, e.loudness, e.power)
            });
            let device = p.device_data.as_ref().map_or("-".to_string(), |d| {
                format!(
                    "{},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{}",
                    d.device_name,
                    b(d.two_way),
                    d.transmit_range,
                    d.mic_range,
                    b(d.mic_is_muted),
                    fh(d.base_volume_range),
                    fh(d.device_volume),
                    b(d.is_portable),
                    b(d.is_television),
                    b(d.is_high_tier),
                    b(d.is_turned_on),
                    d.channel,
                    d.min_channel_range,
                    d.max_channel_range,
                    b(d.is_battery_powered),
                    b(d.has_battery),
                    fh(d.power_delta),
                    fh(d.use_delta),
                    d.headphone_type,
                    d.media_index,
                    d.media_type,
                    s(d.media_item.as_deref()),
                    b(d.no_transmit)
                )
            });
            let mut comps: Vec<i16> = p.components.iter().flatten().map(|(id, _)| *id).collect();
            comps.sort();
            let comps: Vec<String> = comps.iter().map(|c| c.to_string()).collect();
            let it = p.item.as_ref().map_or("-".to_string(), |it| {
                format!(
                    "{}:{},{}",
                    it.full_type,
                    it.id,
                    b(it.broken.unwrap_or(false))
                )
            });
            let _ = writeln!(
                sb,
                "P\t{i}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{light}\t{door}\t{window}\t{engine}\t{device}\t[{}]\t{it}",
                p.part_id,
                b(p.created),
                fh(p.last_updated),
                p.condition,
                fh(p.wheel_friction),
                p.mechanic_skill_installer,
                fh(p.suspension_compression),
                fh(p.suspension_damping),
                mod_data(p.mod_data.as_ref()),
                comps.join(", ")
            );
            if let Some(it) = &p.item {
                item(sb, dict, it);
            }
            if let Some(c) = &p.container {
                container(sb, dict, c);
            }
        }
    }

    /// `"s:" + v` / "null", as ChunkSaveProbe.v prints a String.
    fn sv(v: Option<&str>) -> String {
        v.map_or("null".to_string(), |v| format!("s:{v}"))
    }
    fn sorted(mut l: Vec<String>) -> String {
        l.sort();
        format!("[{}]", l.join(", "))
    }

    /// The rest of the PL line and the SD, HV, C/I, SI, CH, XP, BD, BP, TH, TN and PLY lines ChunkSaveProbe.java prints
    /// for a loaded local player.
    pub fn player(
        sb: &mut String,
        dict: &DictionaryData,
        p: &zomboid_engine::zombie::characters::iso_player::IsoPlayer,
        remaining: usize,
    ) {
        let c = &p.character;
        let m = &c.moving;
        let _ = writeln!(
            sb,
            "\t{remaining}\t{},{},{}\t{},{}\t{}\t{}",
            fh(m.x),
            fh(m.y),
            fh(m.z),
            fh(m.offset_x),
            fh(m.offset_y),
            m.dir & 7,
            mod_data(m.table.as_ref())
        );
        if let Some(desc) = &c.descriptor {
            let _ = writeln!(
                sb,
                "SD\t{}\t{}\t{}\t{}\t{}\t[{}]\t{}\t{}\t{}",
                desc.id,
                desc.forename,
                desc.surname,
                desc.torso,
                b(desc.female),
                desc.extra.join(", "),
                desc.voice_prefix,
                fh(desc.voice_pitch),
                desc.voice_type
            );
        }
        human_visual(sb, &c.visual);
        container(sb, dict, &c.inventory);
        let _ = write!(sb, "SI\t{}", c.saved_items.len());
        for (i, it) in c.saved_items.iter().enumerate() {
            if it.is_none() {
                let _ = write!(sb, "\t{i}");
            }
        }
        sb.push('\n');
        let stats: Vec<String> = c.stats.values.iter().map(|v| fh(*v)).collect();
        let hand = |h: Option<usize>| {
            h.filter(|&i| c.saved_items[i].is_some())
                .map_or(-1, |i| i as i64)
        };
        let effects = [
            c.depress_effect,
            c.depress_first_take_time,
            c.beta_effect,
            c.beta_delta,
            c.pain_effect,
            c.pain_delta,
            c.sleeping_tablet_effect,
            c.sleeping_tablet_delta,
        ]
        .map(fh)
        .join(",");
        let books: Vec<String> = c
            .read_books
            .iter()
            .map(|(t, n)| format!("{t}:{n}"))
            .collect();
        let lit: Vec<String> = c
            .read_literature
            .iter()
            .map(|(k, v)| format!("{k}={v}"))
            .collect();
        let media: Vec<String> = c.read_print_media.iter().cloned().collect();
        let cheats: Vec<String> = c.cheats.cheats.iter().map(|i| i.to_string()).collect();
        let _ = writeln!(
            sb,
            "CH\t{},{}\t{}\t{},{}\t{effects}\t[{}]\t{}\t[{}]\t{},{},{},{},{},{}\t{}\t{}\t{}\t[{}]",
            b(c.asleep),
            fh(c.force_wake_up_time),
            stats.join(","),
            hand(c.left_hand),
            hand(c.right_hand),
            books.join(", "),
            fh(c.reduce_infection_power),
            c.known_recipes.join(", "),
            c.last_hour_sleeped,
            fh(c.time_since_last_smoke),
            fh(c.beard_grow_timing),
            fh(c.hair_grow_timing),
            b(c.sneaking),
            b(c.death_drag_down),
            sorted(lit),
            sorted(media),
            c.last_animal_pet,
            cheats.join(", ")
        );
        let traits: Vec<String> = c
            .traits
            .known_traits
            .iter()
            .map(|t| t.to_string())
            .collect();
        let xp_map: Vec<String> =
            c.xp.xp_map
                .iter()
                .map(|(k, v)| format!("{k}={}", fh(*v)))
                .collect();
        let perks: Vec<String> =
            c.xp.perk_list
                .iter()
                .map(|(k, v)| format!("{k}={v}"))
                .collect();
        let mult: Vec<String> =
            c.xp.xp_map_multiplier
                .iter()
                .map(|(k, x)| format!("{k}={},{},{}", fh(x.multiplier), x.min_level, x.max_level))
                .collect();
        let _ = writeln!(
            sb,
            "XP\t[{}]\t{},{},{}\t{}\t[{}]\t{}",
            traits.join(", "),
            fh(c.xp.total_xp),
            c.xp.level,
            c.xp.lastlevel,
            sorted(xp_map),
            perks.join(", "),
            sorted(mult)
        );
        let bd = &c.body_damage;
        let _ = writeln!(
            sb,
            "BD\t{},{},{},{},{},{},{},{},{},{},{},{}",
            fh(bd.catch_a_cold),
            b(bd.has_a_cold),
            fh(bd.cold_strength),
            fh(bd.time_to_sneeze_or_cough),
            b(bd.reduce_fake_infection),
            fh(bd.health_from_food_timer),
            fh(bd.pain_reduction),
            fh(bd.cold_reduction),
            fh(bd.infection_time),
            fh(bd.infection_mortality_duration),
            fh(bd.cold_damage_stage),
            fh(bd.overall_body_health)
        );
        for (i, q) in bd.body_parts.iter().enumerate() {
            let f = [
                fh(q.health),
                b(q.bandaged).to_string(),
                b(q.bitten).to_string(),
                b(q.bleeding).to_string(),
                b(q.is_bleeding_stemmed).to_string(),
                b(q.is_cauterized).to_string(),
                b(q.scratched).to_string(),
                b(q.stitched).to_string(),
                b(q.deep_wounded).to_string(),
                b(q.is_infected).to_string(),
                b(q.is_fake_infected).to_string(),
                fh(q.bandage_life),
                fh(q.scratch_time),
                fh(q.bite_time),
                b(q.alcoholic_bandage).to_string(),
                fh(q.stiffness),
                fh(q.wound_infection_level),
                b(q.infected_wound).to_string(),
                fh(q.bleeding_time),
                fh(q.deep_wound_time),
                b(q.have_glass).to_string(),
                fh(q.stitch_time),
                fh(q.alcohol_level),
                fh(q.additional_pain),
                sv(q.bandage_type.as_deref()),
                b(q.get_bandage_xp).to_string(),
                b(q.get_stitch_xp).to_string(),
                b(q.get_splint_xp).to_string(),
                fh(q.fracture_time),
                b(q.splint).to_string(),
                fh(q.splint_factor),
                b(q.have_bullet).to_string(),
                fh(q.burn_time),
                b(q.need_burn_wash).to_string(),
                fh(q.last_time_burn_wash),
                sv(q.splint_item.as_deref()),
                fh(q.plantain_factor),
                fh(q.comfrey_factor),
                fh(q.garlic_factor),
                fh(q.cut_time),
                b(q.cut).to_string(),
                fh(q.wetness),
            ];
            let _ = writeln!(sb, "BP\t{i}\t{}", f.join(","));
        }
        if let Some(t) = &bd.thermoregulator {
            let _ = writeln!(
                sb,
                "TH\t{},{},{},{},{},{},{},{},{}",
                fh(t.set_point),
                fh(t.metabolic_rate),
                fh(t.metabolic_rate_real),
                fh(t.metabolic_target),
                fh(t.body_heat_delta),
                fh(t.core_heat_delta),
                fh(t.thermal_damage),
                fh(t.damage_counter),
                fh(t.thermal_duration)
            );
            for (i, n) in &t.nodes {
                let _ = writeln!(
                    sb,
                    "TN\t{i}\t{}",
                    [
                        n.celcius,
                        n.skin_celcius,
                        n.heat_delta,
                        n.primary_delta,
                        n.secondary_delta,
                        n.insulation,
                        n.windresist,
                        n.body_wetness,
                        n.clothing_wetness
                    ]
                    .map(fh)
                    .join(",")
                );
            }
        }
        let worn: Vec<String> = p
            .worn_items
            .iter()
            .map(|(l, i)| format!("{l}={i}"))
            .collect();
        let n = &p.nutrition;
        let sv_ = p.saved_vehicle;
        let mech: Vec<String> = p
            .mechanics_item
            .iter()
            .map(|(k, v)| format!("{k}={v}"))
            .collect();
        let f = &p.fitness;
        let fit = format!(
            "{}{}{}[{}]{}",
            sorted(
                f.stiffness_inc_map
                    .iter()
                    .map(|(k, v)| format!("{k}={}", fh(*v)))
                    .collect()
            ),
            sorted(
                f.stiffness_timer_map
                    .iter()
                    .map(|(k, v)| format!("{k}={v}"))
                    .collect()
            ),
            sorted(
                f.regularity_map
                    .iter()
                    .map(|(k, v)| format!("{k}={}", fh(*v)))
                    .collect()
            ),
            f.bodypart_to_inc_stiffness.join(", "),
            sorted(
                f.exe_timer
                    .iter()
                    .map(|(k, v)| format!("{k}={v}"))
                    .collect()
            )
        );
        let craft: Vec<String> = p
            .craft_history
            .craft_history
            .iter()
            .map(|(k, e)| format!("{k}=s:{},{}", e.craft_count, dh(e.last_craft_time)))
            .collect();
        let known: Vec<String> = p.known_media_lines.iter().cloned().collect();
        let _ = writeln!(
            sb,
            "PLY\t{},{},{}\t{}\t{},{},{},{},{}\t{},s:{}\t{},{},{}\t{},{},{},{},{},{},{},{}\t{}\t{fit}\t[{}]\t{}\t{}",
            dh(p.hours_survived),
            p.zombie_kills,
            p.survivor_kills,
            sorted(worn),
            fh(n.calories),
            fh(n.proteins),
            fh(n.lipids),
            fh(n.carbohydrates),
            dh(n.weight),
            b(p.all_chat_muted),
            p.tag_prefix,
            fh(p.tag_color[0]),
            fh(p.tag_color[1]),
            fh(p.tag_color[2]),
            sv(Some(&p.display_name)),
            b(p.show_tag),
            b(p.faction_pvp),
            b(p.auto_drink.unwrap_or(true)),
            fh(sv_.map_or(0.0, |v| v.x)),
            fh(sv_.map_or(0.0, |v| v.y)),
            sv_.map_or(-1, |v| i32::from(v.seat)),
            b(sv_.is_some_and(|v| v.running)),
            sorted(mech),
            p.already_read_book.join(", "),
            sorted(known),
            sorted(craft)
        );
    }

    /// The I and J lines ChunkSaveProbe.java prints for an item (and its bag's contents).
    pub fn item(sb: &mut String, dict: &DictionaryData, it: &InventoryItem) {
        corpus_add("ITEM", &it.raw);
        let cls = it.item_type.class_name().unwrap_or("?");
        let tinted = matches!(
            it.item_type,
            ItemType::Clothing | ItemType::AlarmClockClothing | ItemType::Container
        );
        let moveable = matches!(it.item_type, ItemType::Moveable | ItemType::Radio);
        let names: Vec<String> = it
            .extra_items
            .iter()
            .map(|id| {
                dict.items
                    .get(id)
                    .map_or("null".to_string(), |i| i.full_type.clone())
            })
            .collect();
        let extra = format!("[{}]", names.join(", "));
        let _ = write!(
            sb,
            "I\t{}:{}\t{cls}\t{}\t{}/{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{extra}\t{}\t{}\t{}\t{},{}\t{},{},{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{},{},{}\t{}\t{}",
            it.full_type,
            it.id,
            it.uses,
            it.condition,
            it.condition_max,
            b(it.custom_color),
            if tinted { "~".to_string() } else { it.col.map(fh).join(",") },
            fh(it.item_capacity),
            b(it.activated),
            it.have_been_repaired,
            if moveable || it.recorded_media_id.is_some() {
                "~".to_string()
            } else {
                it.name.as_deref().map_or("=".to_string(), |n| format!("s:{n}"))
            },
            it.byte_data.as_ref().map_or("-".to_string(), |d| d.len().to_string()),
            b(it.custom_name),
            if moveable { "~".to_string() } else { it.custom_weight.map_or("-".to_string(), fh) },
            it.key_id,
            it.remote_control_id,
            it.remote_range,
            fh(it.color_red),
            fh(it.color_green),
            fh(it.color_blue),
            st(it.worker.as_deref()),
            fh(it.wet_cooldown),
            b(it.favorite),
            st(it.stash_map.as_deref()),
            b(it.zombie_infected),
            it.current_ammo_count,
            it.attached_slot,
            st(it.attached_slot_type.as_deref()),
            st(it.attached_to_model.as_deref()),
            it.max_capacity,
            it.recorded_media_id.as_deref().map_or(it.recorded_media_index.to_string(), |id| format!(
                "{}={id}",
                it.recorded_media_index
            )),
            fh(it.world_x_rotation),
            fh(it.world_y_rotation),
            fh(it.world_z_rotation),
            fh(it.world_scale),
            b(it.is_initialised)
        );
        // `customName` has a column of its own
        let mut table = it.table.clone();
        if let Some(t) = &mut table {
            t.entries
                .retain(|(k, _)| *k != LuaValue::String("customName".into()));
        }
        let _ = writeln!(
            sb,
            "\t{}\t{}",
            mod_data(table.as_ref()),
            it.custom_name_entry.as_ref().map_or("-".to_string(), |n| {
                if moveable {
                    "~".to_string()
                } else {
                    n.as_deref().map_or("=".to_string(), |n| format!("s:{n}"))
                }
            })
        );
        let mut x = String::from("J");
        match &it.kind {
            ItemKind::Plain | ItemKind::Animal(_) => {}
            ItemKind::Key(k) => {
                let _ = write!(x, "\t{}", k.number_of_key);
            }
            ItemKind::AlarmClock(a) => alarm(&mut x, a),
            ItemKind::Clothing(c, a) => {
                clothing(&mut x, c);
                if let Some(a) = a {
                    alarm(&mut x, a);
                }
            }
            ItemKind::Container(c) => {
                let _ = write!(x, "\t{}", c.weight_reduction);
            }
            ItemKind::Food(f) => {
                let la = if f.last_aged == -1.0 {
                    "W".to_string()
                } else {
                    fh(f.last_aged)
                };
                let _ = write!(x, "\t{}\t{la}", fh(f.age));
                for v in [
                    f.calories,
                    f.proteins,
                    f.lipids,
                    f.carbohydrates,
                    f.hung_change,
                    f.base_hunger,
                    f.unhappy_change,
                    f.boredom_change,
                    f.thirst_change,
                    f.heat,
                ] {
                    let _ = write!(x, "\t{}", fh(v));
                }
                let _ = write!(
                    x,
                    "\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}",
                    f.last_cook_minute,
                    fh(f.cooking_time),
                    b(f.cooked),
                    b(f.burnt),
                    b(f.is_cookable),
                    b(f.dangerous_uncooked),
                    f.poison_detection_level,
                    list(f.spices.as_deref()),
                    f.poison_power,
                    st(f.chef.as_deref()),
                    f.off_age,
                    f.off_age_max,
                    fh(f.pain_reduction),
                    f.flu_reduction,
                    f.food_sickness_change,
                    b(f.poison),
                    f.use_for_poison,
                    fh(f.freezing_time),
                    b(f.frozen),
                    fh(f.last_frozen_update),
                    fh(f.rotten_time),
                    fh(f.compost_time),
                    b(f.cooked_in_microwave),
                    fh(f.fatigue_change),
                    fh(f.end_change),
                    f.milk.as_ref().map_or(0, |m| m.0),
                    st(f.milk.as_ref().map(|m| m.1.as_str())),
                    fh(f.stress_change)
                );
            }
            ItemKind::Literature(l) => {
                let pages = l.custom_pages.as_ref().map_or(String::new(), |p| {
                    p.iter()
                        .enumerate()
                        .map(|(i, t)| format!("{}={t}", i + 1))
                        .collect::<Vec<_>>()
                        .join(", ")
                });
                let _ = write!(
                    x,
                    "\t{}\t{}\t{}\t{{{pages}}}\t{}\t{}",
                    l.number_of_pages,
                    l.already_read_pages,
                    b(l.can_be_write),
                    st(l.locked_by.as_deref()),
                    list(l.learned_recipes.as_deref())
                );
            }
            ItemKind::Weapon(w) => {
                let _ = write!(
                    x,
                    "\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t",
                    fh(w.max_range),
                    fh(w.min_range_ranged),
                    w.clip_size,
                    fh(w.min_damage),
                    fh(w.max_damage),
                    w.recoil_delay,
                    w.aiming_time,
                    w.reload_time,
                    w.hit_chance,
                    fh(w.min_angle),
                    w.explosion_timer,
                    fh(w.max_angle),
                    fh(w.blood_level),
                    b(w.is_jammed)
                );
                for p in &w.parts {
                    let _ = write!(x, "{p};");
                }
            }
            ItemKind::Moveable(m) => moveable_fields(&mut x, m),
            ItemKind::Radio(m, r) => {
                moveable_fields(&mut x, m);
                let d = r.device_data.clone().unwrap_or_default();
                let _ = write!(
                    x,
                    "\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}",
                    d.device_name,
                    b(d.two_way),
                    d.transmit_range,
                    d.mic_range,
                    b(d.mic_is_muted),
                    fh(d.base_volume_range),
                    fh(d.device_volume),
                    b(d.is_portable),
                    b(d.is_television),
                    b(d.is_high_tier),
                    b(d.is_turned_on),
                    d.channel,
                    d.min_channel_range,
                    d.max_channel_range,
                    b(d.is_battery_powered),
                    b(d.has_battery),
                    fh(d.power_delta),
                    fh(d.use_delta),
                    d.headphone_type,
                    d.media_index,
                    d.media_type,
                    s(d.media_item.as_deref()),
                    b(d.no_transmit)
                );
            }
            ItemKind::Map(m) => {
                let _ = write!(x, "\t{}", st(Some(&m.map_id)));
                for sy in &m.symbols.symbols().expect("symbols").symbols {
                    let (name, base) = match sy {
                        WorldMapSymbol::Text { base, .. } => ("WorldMapTextSymbol", base),
                        WorldMapSymbol::Texture { base, .. } => ("WorldMapTextureSymbol", base),
                    };
                    let _ = write!(x, "\t{name}");
                    for v in [
                        base.x,
                        base.y,
                        base.anchor_x,
                        base.anchor_y,
                        base.scale,
                        base.rotation,
                        base.r,
                        base.g,
                        base.b,
                        base.a,
                    ] {
                        let _ = write!(x, ",{}", fh(v));
                    }
                    let _ = write!(
                        x,
                        ",{}{}{},{},{}",
                        b(base.collide),
                        b(base.match_perspective),
                        b(base.apply_zoom),
                        fh(base.min_zoom.unwrap_or(0.0)),
                        fh(base.max_zoom.unwrap_or(24.0))
                    );
                    match sy {
                        WorldMapSymbol::Text {
                            text,
                            translated,
                            layer_id,
                            ..
                        } => {
                            let _ = write!(
                                x,
                                ",s:{text},{},{}",
                                b(*translated),
                                layer_id.as_deref().unwrap_or("text-note")
                            );
                        }
                        WorldMapSymbol::Texture { symbol_id, .. } => {
                            let _ = write!(x, ",s:{symbol_id}");
                        }
                    }
                }
            }
        }
        if x.len() > 1 {
            sb.push_str(&x);
            sb.push('\n');
        }
        if let ItemKind::Container(c) = &it.kind {
            container(sb, dict, &c.container);
        }
    }

    fn alarm(x: &mut String, a: &AlarmClockSave) {
        let _ = write!(
            x,
            "\t{}\t{}\t{}\t{}\t{}",
            a.alarm_hour,
            a.alarm_minutes,
            b(a.alarm_set),
            dh(f64::from(a.ring_since)),
            a.force_dont_ring
        );
    }

    fn clothing(x: &mut String, c: &ClothingSave) {
        let _ = write!(x, "\t{}\t", fh(c.wetness));
        for (k, p) in c.patches.iter().flatten() {
            let _ = write!(
                x,
                "{k}:{}/{}/{}/{}/{}/{};",
                p.tailor_lvl,
                p.fabric_type,
                p.scratch_defense,
                p.bite_defense,
                b(p.has_hole),
                p.condition_gain
            );
        }
    }

    fn moveable_fields(x: &mut String, m: &MoveableSave) {
        let _ = write!(
            x,
            "\t{}\t{}",
            st(Some(&m.world_sprite)),
            b(m.light.is_some())
        );
        if let Some(l) = &m.light {
            let _ = write!(
                x,
                "\t{}\t{}\t{}",
                b(l.use_battery),
                b(l.has_battery),
                st(Some(l.bulb_item.as_deref().unwrap_or("Base.LightBulb")))
            );
            for v in [l.power, l.delta, l.r, l.g, l.b] {
                let _ = write!(x, "\t{}", fh(v));
            }
        }
    }

    fn object(
        sb: &mut String,
        sm: &IsoSpriteManager,
        dict: &DictionaryData,
        sq: &IsoGridSquare,
        index: usize,
        o: &IsoObject,
    ) {
        let default = ObjectSave::default();
        let os = o.save.as_deref().unwrap_or(&default);
        let world = sq
            .save
            .as_ref()
            .is_some_and(|s| s.world_objects.contains(&index));
        let key_id = match &os.class {
            ClassSave::Door { key_id, .. } => *key_id,
            _ => os.key_id,
        };
        let mut comps: Vec<String> = os.components.iter().map(|(id, _)| id.to_string()).collect();
        comps.sort_by_key(|c| c.parse::<i32>().unwrap_or(0));
        let _ = writeln!(
            sb,
            "O\t{index}\t{}\t{}\t{}\t{}\t{}{}\t{}{}{}{}{}\t{}\t{key_id}\t{}\t{}\t{}\t{}\t{}\t[{}]\t{}",
            o.kind.class_name(),
            sn(sm, o.sprite),
            s(os.name.as_deref()),
            s(os.sprite_name.as_deref()),
            b(o.special),
            b(world),
            b(o.outline_on_mouseover),
            b(os.do_not_sync),
            b(os.special_tooltip),
            b(os.uses_external_water_source),
            b(os.moved_thumpable),
            fh(o.render_y_offset),
            os.custom_color.map_or("-".to_string(), |c| c.map(fh).join(",")),
            os.sheet_rope_health.map_or("-".to_string(), fh),
            sn(sm, os.overlay_sprite),
            os.overlay_sprite_color.map_or("-".to_string(), |c| c.map(fh).join(",")),
            s(os.sprite_model_name.as_deref()),
            comps.join(", "),
            mod_data(os.mod_data.as_ref())
        );
        for (spr, a) in o.attached_anim_sprite.iter().flatten().zip(&os.attached) {
            let d = a.data.unwrap_or([0.0, 0.0, 0.0, 1.0, 1.0, 1.0]);
            let _ = writeln!(
                sb,
                "A\t{}\t{}{}{}\t{},{},{}\t{},{},{}\t{}",
                sn(sm, Some(*spr)),
                b(a.flip),
                b(a.copy_target_alpha),
                b(a.multiply_object_alpha),
                fh(d[0]),
                fh(d[1]),
                fh(d[2]),
                fh(d[3]),
                fh(d[4]),
                fh(d[5]),
                fh(a.alpha.unwrap_or(1.0))
            );
        }
        for w in &os.wall_blood_splats {
            let _ = writeln!(sb, "W\t{}", sn(sm, w.sprite));
        }
        for c in &os.containers {
            container(sb, dict, c);
        }
        let mut x = String::from("X");
        match (&o.kind, &os.class) {
            (
                ObjectKind::IsoDoor(d),
                ClassSave::Door {
                    health,
                    max_health,
                    key_id,
                    has_curtain,
                    curtain_open,
                    curtain_inside,
                },
            ) => {
                let _ = write!(
                    x,
                    "\t{}\t{}\t{}\t{health}\t{max_health}\t{}\t{}\t{key_id}\t{}\t{}\t{}\t{}",
                    b(d.open),
                    b(d.locked),
                    b(d.north),
                    sn(sm, d.closed_sprite),
                    sn(sm, d.open_sprite),
                    b(d.locked_by_key),
                    b(*has_curtain),
                    b(*curtain_open),
                    b(*curtain_inside)
                );
            }
            (ObjectKind::IsoWindow(w), ClassSave::Window { health, max_health }) => {
                let _ = write!(
                    x,
                    "\t{}\t{}\t{health}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{max_health}",
                    b(w.open),
                    b(w.north),
                    b(w.locked),
                    b(w.perma_locked),
                    b(w.smashed),
                    b(w.glass_removed),
                    sn(sm, w.open_sprite),
                    sn(sm, w.closed_sprite),
                    sn(sm, w.smashed_sprite),
                    sn(sm, w.glass_removed_sprite)
                );
            }
            (
                ObjectKind::IsoCurtain(c),
                ClassSave::Curtain {
                    health,
                    barricade_strength,
                },
            ) => {
                let _ = write!(
                    x,
                    "\t{}\t{}\t{health}\t{barricade_strength}\t{}\t{}",
                    b(c.open),
                    b(c.north),
                    sn(sm, c.closed_sprite),
                    sn(sm, c.open_sprite)
                );
            }
            (ObjectKind::IsoWindowFrame { north }, _) => {
                let _ = write!(x, "\t{}", b(*north));
            }
            (ObjectKind::IsoTree(t), _) => {
                let _ = write!(x, "\t{}\t{}\t{}", t.size, t.log_yield, t.damage);
            }
            (_, ClassSave::LightSwitch(l)) => {
                let activated = if l.activated_from_room {
                    "?".to_string()
                } else {
                    b(l.activated).to_string()
                };
                let _ = write!(
                    x,
                    "\t{}\t{}\t{activated}\t{}\t{}\t{}\t{}",
                    b(l.light_room),
                    l.room_id,
                    b(l.can_be_modified),
                    b(l.use_battery),
                    b(l.has_battery),
                    s(l.bulb_item.as_deref())
                );
                for f in [l.power, l.delta, l.primary[0], l.primary[1], l.primary[2]] {
                    let _ = write!(x, "\t{}", fh(f));
                }
                let _ = write!(
                    x,
                    "\t{}\t{}\t{}",
                    l.last_minute_stamp,
                    l.bulb_burn_minutes,
                    b(l.street_light)
                );
            }
            (
                ObjectKind::IsoBarbecue {
                    has_propane_tank,
                    fuel_amount_minutes,
                },
                ClassSave::Barbecue {
                    lit,
                    last_update_time,
                    minutes_since_extinguished,
                    normal,
                    no_tank,
                },
            ) => {
                let _ = write!(
                    x,
                    "\t{}\t{fuel_amount_minutes}\t{}\t{}\t{minutes_since_extinguished}\t{}\t{}",
                    b(*has_propane_tank),
                    b(*lit),
                    fh(*last_update_time),
                    sn(sm, *normal),
                    sn(sm, *no_tank)
                );
            }
            (
                _,
                ClassSave::Fireplace {
                    fuel_amount_minutes,
                    lit,
                    last_update_time,
                    minutes_since_extinguished,
                },
            ) => {
                let _ = write!(
                    x,
                    "\t{fuel_amount_minutes}\t{}\t{}\t{minutes_since_extinguished}",
                    b(*lit),
                    fh(*last_update_time)
                );
            }
            (_, ClassSave::Generator(g)) => {
                let _ = write!(
                    x,
                    "\t{}\t{}\t{}\t{}\t{}\t{}",
                    b(g.connected),
                    b(g.activated),
                    fh(g.fuel),
                    g.condition,
                    g.last_hour,
                    fh(g.total_power_using)
                );
            }
            (
                _,
                ClassSave::Stove {
                    activated,
                    seconds_timer,
                    max_temperature,
                    first_turn_on,
                    broken,
                },
            ) => {
                let _ = write!(
                    x,
                    "\t{}\t{seconds_timer}\t{}\t{}\t{}",
                    b(*activated),
                    fh(*max_temperature),
                    b(*first_turn_on),
                    b(*broken)
                );
            }
            (
                _,
                ClassSave::Washer {
                    activated,
                    last_update,
                },
            ) => {
                let _ = write!(x, "\t{}\t{}", b(*activated), fh(*last_update));
            }
            (_, ClassSave::Dryer { activated }) => {
                let _ = write!(x, "\t{}", b(*activated));
            }
            (
                _,
                ClassSave::Compost {
                    compost,
                    last_updated,
                    health,
                    max_health,
                },
            ) => {
                let _ = write!(
                    x,
                    "\t{}\t{}\t{health}\t{max_health}",
                    fh(*compost),
                    fh(*last_updated)
                );
            }
            (
                _,
                ClassSave::WasherDryer {
                    dryer,
                    washer_activated,
                    washer_last_update,
                    dryer_activated,
                },
            ) => {
                let _ = write!(
                    x,
                    "\t{}\t{}\t{}\t{}",
                    b(*dryer),
                    b(*washer_activated),
                    fh(*washer_last_update),
                    b(*dryer_activated)
                );
            }
            (_, ClassSave::WaveSignal(d)) => {
                let d = d.clone().unwrap_or_default();
                let _ = write!(
                    x,
                    "\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}",
                    d.device_name,
                    b(d.two_way),
                    d.transmit_range,
                    d.mic_range,
                    b(d.mic_is_muted),
                    fh(d.base_volume_range),
                    fh(d.device_volume),
                    b(d.is_portable),
                    b(d.is_television),
                    b(d.is_high_tier),
                    b(d.is_turned_on),
                    d.channel,
                    d.min_channel_range,
                    d.max_channel_range,
                    b(d.is_battery_powered),
                    b(d.has_battery),
                    fh(d.power_delta),
                    fh(d.use_delta),
                    d.headphone_type,
                    d.media_index,
                    d.media_type,
                    s(d.media_item.as_deref()),
                    b(d.no_transmit)
                );
                let p = d.presets.unwrap_or_default();
                let _ = write!(
                    x,
                    "\t{}",
                    if p.max_presets == 0 && p.presets.is_empty() {
                        10
                    } else {
                        p.max_presets
                    }
                );
                for (name, freq) in &p.presets {
                    let _ = write!(x, "\t{name}:{freq}");
                }
            }
            (_, ClassSave::Mannequin(m)) => {
                let _ = write!(
                    x,
                    "\t{}\t{}\t{}\t{}\t{}\t{}\t{}",
                    m.dir & 7,
                    b(m.init),
                    b(m.female),
                    b(m.zombie),
                    b(m.skeleton),
                    m.mannequin_script_name,
                    m.pose
                );
            }
            (_, ClassSave::WorldInventory(w)) => {
                let (ft, id) = w
                    .item
                    .as_ref()
                    .map_or(("null".to_string(), 0), |i| (i.full_type.clone(), i.id));
                let _ = write!(
                    x,
                    "\t{}\t{}\t{}\t{ft}:{id}\t{}\t{}\t{}",
                    fh(w.xoff),
                    fh(w.yoff),
                    fh(w.zoff),
                    dh(w.drop_time),
                    b(w.ignore_remove_sandbox),
                    b(w.extended_placement)
                );
            }
            _ => {}
        }
        if x.len() > 1 {
            sb.push_str(&x);
            sb.push('\n');
        }
        if let ClassSave::Mannequin(m) = &os.class {
            human_visual(sb, &m.human_visual);
        }
        if let ClassSave::WorldInventory(w) = &os.class {
            if let Some(i) = &w.item {
                item(sb, dict, i);
            }
        }
    }

    fn corpse(sb: &mut String, dict: &DictionaryData, d: &IsoDeadBody) {
        let _ = write!(
            sb,
            "D\t{},{},{}\t{}{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}",
            fh(d.moving.x),
            fh(d.moving.y),
            fh(d.moving.z),
            b(d.female),
            b(d.was_zombie),
            d.object_id.0,
            d.persistent_outfit_id,
            fh(d.death_time),
            fh(d.reanimate_time),
            b(d.fall_on_front),
            b(d.killed_by_fall),
            b(d.was_skeleton),
            fh(d.angle),
            d.zombie_rot_stage_at_death,
            d.animal_rot_stage_at_death,
            s(d.rotten_texture.as_deref()),
            s(d.skel_inv_icon.as_deref())
        );
        let _ = writeln!(
            sb,
            "\t{}\t{}\t{}\t{}",
            b(d.crawling),
            b(d.fake_dead),
            b(d.ragdoll_fall),
            mod_data(d.moving.table.as_ref())
        );
        if let Some(desc) = &d.desc {
            let _ = writeln!(
                sb,
                "SD\t{}\t{}\t{}\t{}\t{}\t[{}]\t{}\t{}\t{}",
                desc.id,
                desc.forename,
                desc.surname,
                desc.torso,
                b(desc.female),
                desc.extra.join(", "),
                desc.voice_prefix,
                fh(desc.voice_pitch),
                desc.voice_type
            );
        }
        human_visual(sb, &d.human_visual);
        if let Some(c) = &d.container {
            container(sb, dict, c);
        }
        sb.push_str("DW");
        let items = d.container.as_ref().map_or(&[][..], |c| &c.items);
        for (location, i) in &d.worn_items {
            if let Some(it) = usize::try_from(*i).ok().and_then(|i| items.get(i)) {
                let _ = write!(sb, "\t{location}={}", it.id);
            }
        }
        sb.push('\n');
        // what `IsoDeadBody.save` writes for the corpse just loaded, without its items
        let mut d = d.clone();
        d.container = None;
        let mut w = zomboid_engine::java_nio::ByteBufferWriter::new();
        let _ = match d.save(&mut w) {
            Ok(()) => {
                let hex: String = w.bytes().iter().map(|v| format!("{v:02x}")).collect();
                writeln!(sb, "DB\t{hex}")
            }
            Err(e) => writeln!(sb, "DB\tFAIL\t{e}"),
        };
    }

    /// The text ChunkSaveProbe.java prints for one loaded chunk.
    pub fn chunk(sb: &mut String, sm: &IsoSpriteManager, dict: &DictionaryData, ch: &IsoChunk) {
        let Some(c) = ch.save.as_deref() else { return };
        let _ = write!(
            sb,
            "K\t{}\t{}\t{}\t{}\t{}{}",
            ch.wx,
            ch.wy,
            ch.get_min_level(),
            ch.get_max_level(),
            b(c.blending_done_full),
            b(c.blending_done_partial)
        );
        for f in c.blending_modified {
            sb.push(b(f));
        }
        let _ = write!(
            sb,
            "\t{}\t{}",
            bytes(Some(&c.blending_depth)),
            b(c.attachments_done_full)
        );
        for f in c.attachments_state {
            sb.push(b(f));
        }
        let e = &c.erosion;
        let _ = write!(
            sb,
            "\t{}\t{},{},{},{},{},{}\t{}\t{}",
            c.attachments_partial
                .as_ref()
                .map_or("-".to_string(), |v| v.len().to_string()),
            b(e.init),
            e.e_tick_stamp,
            e.epoch,
            fh(e.moisture),
            fh(e.minerals),
            e.soil,
            c.generators_touching_this_chunk
                .as_ref()
                .map_or("-".to_string(), |v| v.len().to_string()),
            c.loot_respawn_hour
        );
        for (i, r) in c.spawned_rooms.iter().enumerate() {
            let _ = write!(sb, "{}{r}", if i == 0 { '\t' } else { ',' });
        }
        sb.push('\n');
        for s in &c.floor_blood_splats {
            let _ = writeln!(
                sb,
                "B\t{},{},{}\t{}\t{}",
                fh(s.x),
                fh(s.y),
                fh(s.z),
                s.r#type,
                s.index
            );
        }
        for z in ch.get_min_level()..=ch.get_max_level() {
            for i in 0..64 {
                let Some(sq) = ch.get_grid_square(i % 8, i / 8, z) else {
                    continue;
                };
                let default = Default::default();
                let ss = sq.save.as_deref().unwrap_or(&default);
                let es = &ss.erosion;
                let _ = write!(
                    sb,
                    "Q\t{}\t{}\t{}\t{}\t{}{}\t{}{}{}{}\t{}{},{},{},{}",
                    sq.x,
                    sq.y,
                    sq.z,
                    sq.room_id,
                    b(sq.room_id != -1 && sq.room.is_some()),
                    b(sq.roof_hide_building.is_some()),
                    b(ss.overlay_done),
                    b(sq.have_roof),
                    b(ss.burnt_out),
                    b(ss.have_sheet_rope),
                    b(es.init),
                    b(es.do_nothing),
                    es.noise_main_byte,
                    es.soil,
                    es.magic_num_byte
                );
                for r in &es.regions {
                    let _ = write!(
                        sb,
                        ",{}/{}/{}{}{}/{}/{}/{}",
                        r.region_id,
                        r.category_id,
                        b(r.do_nothing),
                        b(r.has_spawned),
                        b(r.disp_bloom),
                        r.stage,
                        r.disp_season,
                        r.game_obj
                    );
                }
                let _ = writeln!(sb, "\t{}", mod_data(ss.mod_data.as_ref()));
                for (oi, o) in sq.objects.iter().enumerate() {
                    object(sb, sm, dict, sq, oi, o);
                }
                for d in &ss.static_moving_objects {
                    corpse(sb, dict, d);
                }
            }
        }
    }
}

pub fn chunksave(root: &Path, save: &Path) -> Result<String, String> {
    saved_chunks(root, save, SavedChunks::Print)
}

/// Every chunk of a save, loaded and written again unchanged by `IsoChunk::save_to_buffer` into `out/map/<wx>/<wy>.bin`,
/// for the original to read (ChunkResaveProbe.java).
pub fn chunkresave(root: &Path, save: &Path, out: &Path) -> Result<String, String> {
    saved_chunks(root, save, SavedChunks::Resave(out))
}

/// `IsoObject.save` of new mannequins and a jukebox, then of every mannequin of a save (MannequinProbe.java).
pub fn saved_mannequins(root: &Path, save: &Path) -> Result<String, String> {
    saved_chunks(root, save, SavedChunks::Mannequins)
}

#[derive(Clone, Copy, PartialEq)]
enum SavedChunks<'a> {
    Print,
    Mannequins,
    Resave(&'a Path),
}

fn saved_chunks(root: &Path, save: &Path, what: SavedChunks) -> Result<String, String> {
    let mannequins = what == SavedChunks::Mannequins;
    use zomboid_engine::zombie::basements::Basements;
    use zomboid_engine::zombie::inventory::inventory_item_factory::InventoryItemFactory;
    use zomboid_engine::zombie::iso::chunk_save::SaveLoadContext;
    use zomboid_engine::zombie::iso::chunk_save_writer::native_object_record;
    use zomboid_engine::zombie::iso::iso_object::{IsoObject, ObjectKind};
    use zomboid_engine::zombie::radio::media::recorded_media::RecordedMedia;
    use zomboid_engine::zombie::scripting::script_manager::ScriptManager;
    use zomboid_engine::zombie::world::dictionary_data::DictionaryData;

    let media = root.join("media");
    let (mut sm, alias, mut defs) = load_tile_definitions(root)?;
    sm.add_sprite("media/ui/missing-tile.png");
    defs.loaded_tile_definitions(&mut sm, &alias, &|_| false)?;
    let mut g = IsoMetaGrid::default();
    let dirs = IsoMetaGrid::lot_directories(&media, "Muldraugh, KY");
    g.create_step1(&media, &dirs, (-250, -250, 250, 250))?;
    for e in g.load_all_cells(&mut |_| 1, &mut |_, _| Vec::new()) {
        eprintln!("{e}");
    }
    let alarm = AlarmSettings {
        last_stand: false,
        power_grid_exists: true,
        alarm: 1,
        alarm_decay: 1,
    };
    g.create_step2(&alarm, &mut |_| 1, &mut |a, _| a);
    let seed = java::string_hash_code("DeadOxideOracle") as i64;
    Basements::before_load_meta_grid(&media, &mut g, &dirs, seed)?;
    let dict_path = save.join("WorldDictionary.bin");
    let dictionary = DictionaryData::load_from_byte_buffer(
        &std::fs::read(&dict_path).map_err(|e| format!("{}: {e}", dict_path.display()))?,
    )?;
    let scripts = ScriptManager::load(root)?;
    let media_path = save.join("recorded_media.bin");
    let recorded_media = RecordedMedia::load(
        &std::fs::read(&media_path).map_err(|e| format!("{}: {e}", media_path.display()))?,
    )?;
    let lua_path = media.join("lua/shared/RecordedMedia/recorded_media.lua");
    let mut factory = InventoryItemFactory::new(
        &dictionary,
        &scripts,
        recorded_media,
        &std::fs::read_to_string(&lua_path).map_err(|e| format!("{}: {e}", lua_path.display()))?,
    );
    // what the item creation draws read: the flatpack sprites and the oracle server's radio channels
    factory.set_flatpack_sprites(&sm, &alias);
    factory.set_radio_channels(&crate::cases::chunkload::oracle_radio_channels(root)?);
    let mut files = std::collections::BTreeMap::new();
    let map = save.join("map");
    for xd in std::fs::read_dir(&map).map_err(|e| format!("{}: {e}", map.display()))? {
        let xd = xd.map_err(|e| e.to_string())?.path();
        let Some(wx) = xd
            .file_name()
            .and_then(|n| n.to_str())
            .and_then(|n| n.parse::<i32>().ok())
        else {
            continue;
        };
        for yf in std::fs::read_dir(&xd).map_err(|e| format!("{}: {e}", xd.display()))? {
            let yf = yf.map_err(|e| e.to_string())?.path();
            let Some(wy) = yf
                .file_name()
                .and_then(|n| n.to_str())
                .and_then(|n| n.strip_suffix(".bin"))
                .and_then(|n| n.parse::<i32>().ok())
            else {
                continue;
            };
            files.insert((wx, wy), yf);
        }
    }
    let mut rand = RandAbstract::new(java::Random::new(0));
    let mut sb = String::new();
    let hex = |b: &[u8]| b.iter().map(|b| format!("{b:02x}")).collect::<String>();
    if mannequins {
        let news = (65..=70).chain(73..=78);
        let names = news.map(|n| format!("location_shop_mall_01_{n}"));
        for name in names.chain(["recreational_01_0".to_string()]) {
            let kind = if name.starts_with("rec") {
                ObjectKind::IsoJukebox
            } else {
                ObjectKind::IsoMannequin
            };
            let obj = IsoObject::new(kind, Some(sm.get_sprite(&name)));
            let bytes = native_object_record(&obj, &sm, Some(&dictionary))?;
            let _ = writeln!(sb, "new\t{name}\t{}", hex(&bytes));
        }
    }
    for ((wx, wy), path) in files {
        let data = std::fs::read(&path).map_err(|e| format!("{}: {e}", path.display()))?;
        let has_lot_header = g.get_header(wx * 8 / 256, wy * 8 / 256).is_some();
        let mut ctx = SaveLoadContext {
            sprites: &mut sm,
            alias: &alias,
            dictionary: &dictionary,
            items: &factory,
            meta_grid: &mut g,
            rand: &mut rand,
            has_lot_header,
        };
        match IsoChunk::load_from_disk_or_buffer(&data, wx, wy, &mut ctx) {
            Ok(ch) if mannequins => {
                for z in ch.get_min_level()..=ch.get_max_level() {
                    for i in 0..64 {
                        let Some(sq) = ch.get_grid_square(i % 8, i / 8, z) else {
                            continue;
                        };
                        for (n, o) in sq.objects.iter().enumerate() {
                            if matches!(o.kind, ObjectKind::IsoMannequin) {
                                let bytes =
                                    native_object_record(o, ctx.sprites, Some(&dictionary))?;
                                let own = o.save.as_ref().and_then(|s| s.containers.first());
                                let own = own.map(|c| hex(&c.raw)).unwrap_or_default();
                                let _ = writeln!(
                                    sb,
                                    "{},{},{}\t{n}\t{}",
                                    sq.x,
                                    sq.y,
                                    sq.z,
                                    hex(&bytes).replacen(&own, "C", 1)
                                );
                            }
                        }
                    }
                }
            }
            Ok(ch) if matches!(what, SavedChunks::Resave(_)) => {
                let SavedChunks::Resave(out) = what else {
                    continue;
                };
                match ch.writes_back(ctx.sprites, Some(&dictionary)) {
                    Ok(bytes) => IsoChunk::rewrite_chunk(out, wx, wy, &bytes)?,
                    Err(e) => {
                        let _ = writeln!(sb, "{wx},{wy}\tFAIL\t{e}");
                    }
                }
            }
            Ok(ch) => save_dump::chunk(&mut sb, ctx.sprites, &dictionary, &ch),
            Err(e) => {
                let _ = writeln!(sb, "K\t{wx}\t{wy}\tFAIL\t{e}");
            }
        }
    }
    if what != SavedChunks::Print {
        return Ok(sb);
    }
    // zombie.vehicles.VehiclesDB2: every chunk that holds vehicles, its rows as SQLStore.loadChunk reads them.
    use zomboid_engine::zombie::vehicles::vehicles_db2::SqlStore;
    let store = SqlStore::open(&save.join("vehicles.db"))?;
    for (wx, wy) in store.chunks()? {
        for vb in store.load_chunk(wx, wy)? {
            let _ = write!(
                sb,
                "V\t{}\t{wx}\t{wy}\t{},{}\t{}\t{}",
                vb.id,
                save_dump::fh(vb.x),
                save_dump::fh(vb.y),
                vb.world_version,
                u8::from(vb.in_meta)
            );
            match vb.load_vehicle(&factory) {
                Ok(v) => save_dump::vehicle(&mut sb, &dictionary, &v),
                Err(e) => {
                    let _ = writeln!(sb, "\tFAIL\t{e}");
                }
            }
        }
    }
    // zombie.savefile.PlayerDB: every local player, as PlayerDB.loadPlayer reads it.
    use zomboid_engine::java_nio::ByteBuffer;
    use zomboid_engine::zombie::characters::body_damage::body_part::BodySandbox;
    use zomboid_engine::zombie::characters::iso_player::{load_rand, player_db, IsoPlayer};
    let sandbox = zomboid_engine::zombie::sandbox_options::SandboxOptions::new();
    let opt = |n: &str| sandbox.get_int(n).unwrap_or(0);
    let body_sandbox = BodySandbox {
        transmission: opt("ZombieLore.Transmission"),
        mortality: opt("ZombieLore.Mortality"),
        injury_severity: opt("InjurySeverity"),
    };
    for pd in player_db::load_local_players(&save.join("players.db"))? {
        let _ = write!(
            sb,
            "PL\t{}\t{}\t{},{},{}\t{}\t{}",
            pd.sql_id,
            pd.name.as_deref().unwrap_or("null"),
            save_dump::fh(pd.x),
            save_dump::fh(pd.y),
            save_dump::fh(pd.z),
            pd.world_version,
            u8::from(pd.is_dead)
        );
        let mut b = ByteBuffer::wrap(&pd.data);
        match IsoPlayer::load(
            &mut b,
            pd.world_version,
            &factory,
            &dictionary,
            &body_sandbox,
            &mut load_rand(),
        ) {
            Ok(p) => save_dump::player(&mut sb, &dictionary, &p, b.remaining()),
            Err(e) => {
                let _ = writeln!(sb, "\tFAIL\t{e}");
            }
        }
    }
    Ok(sb)
}

/// java.util.UUID.toString of (most, least) significant bits.
pub fn uuid_string(id: (i64, i64)) -> String {
    let (m, l) = (id.0 as u64, id.1 as u64);
    format!(
        "{:08x}-{:04x}-{:04x}-{:04x}-{:012x}",
        m >> 32,
        (m >> 16) & 0xffff,
        m & 0xffff,
        l >> 48,
        l & 0xffff_ffff_ffff
    )
}

use zomboid_engine::java::{double_to_string, float_to_string};
use zomboid_engine::zombie::iso::weather::climate_manager::ClimateManager;

fn clim_bool(v: bool) -> u8 {
    u8::from(v)
}

fn clim_col(
    c: &zomboid_engine::zombie::iso::weather::climate_color_info::ClimateColorInfo,
) -> String {
    let all: Vec<String> = c
        .interior
        .iter()
        .chain(&c.exterior)
        .map(|v| float_to_string(*v))
        .collect();
    all.join(" ")
}

fn clim_front(fr: &zomboid_engine::zombie::iso::weather::climate_manager::AirFront) -> String {
    let f = float_to_string;
    format!(
        "{} {} {} {} {} {} {} {}",
        fr.type_,
        f(fr.strength),
        f(fr.days),
        f(fr.max_noise),
        f(fr.total_noise),
        f(fr.noise_cache[0]),
        f(fr.noise_cache[1]),
        f(fr.front_wind_angle_degrees)
    )
}

/// The 40 forecasts, as ClimateProbe.forecasts prints them.
pub(crate) fn climate_forecasts(sb: &mut String, cm: &ClimateManager) {
    use zomboid_engine::zombie::iso::weather::climate_forecaster::ForecastValue;
    use zomboid_engine::zombie::iso::weather::weather_period::WeatherPeriod;
    let (d, f) = (double_to_string, float_to_string);
    let (b, front) = (clim_bool, clim_front);
    let fv = |v: &ForecastValue| {
        [
            v.day_min,
            v.day_max,
            v.day_mean,
            v.night_min,
            v.night_max,
            v.night_mean,
            v.total_min,
            v.total_max,
            v.total_mean,
        ]
        .iter()
        .map(|x| f(*x))
        .collect::<Vec<_>>()
        .join(",")
    };
    let stages = |wp: &WeatherPeriod| {
        let l: Vec<String> = wp
            .weather_stages
            .iter()
            .map(|s| s.stage_id.to_string())
            .collect();
        format!("[{}]", l.join(","))
    };
    let fc = &cm.climate_forecaster;
    for (i, &id) in fc.forecasts.iter().enumerate() {
        let df = &fc.days[id];
        let wp = &df.weather_period;
        let list: Vec<String> = df.weather_stages.iter().map(|x| x.to_string()).collect();
        let _ = writeln!(
            sb,
            "FC {i} offset={} starts={} start={} end={} snow={} front={} fog={} fogStr={} fogDur={} overlap={} heavy={} storm={} tropical={} blizzard={} dawn={} dusk={} daylight={} stages=[{}]",
            df.index_offset,
            b(df.weather_starts),
            f(df.weather_start_time),
            f(df.weather_end_time),
            b(df.chance_on_snow),
            df.air_front_string,
            b(df.has_fog),
            f(df.fog_strength),
            f(df.fog_duration),
            fc.index_of(df.weather_overlap),
            b(df.has_heavy_rain),
            b(df.has_storm),
            b(df.has_tropical_storm),
            b(df.has_blizzard),
            f(df.dawn),
            f(df.dusk),
            f(df.day_light_hours),
            list.join(", ")
        );
        let _ = writeln!(
            sb,
            " FCA {} wp={} dur={} str={} angle={} {}",
            front(&df.air_front),
            b(wp.is_running),
            d(wp.duration),
            f(wp.get_total_strength()),
            f(wp.get_wind_angle_degrees()),
            stages(wp)
        );
        let _ = writeln!(
            sb,
            " FCV t={} h={} wd={} wp={} c={}",
            fv(&df.temperature),
            fv(&df.humidity),
            fv(&df.wind_direction),
            fv(&df.wind_power),
            fv(&df.cloudiness)
        );
    }
}

/// The colours OnClimateManagerInit sets, as ClimateProbe.colours prints them.
pub(crate) fn climate_colours(sb: &mut String, cm: &ClimateManager) -> Result<(), String> {
    let col = clim_col;
    let _ = writeln!(
        sb,
        "COL night {} | noMoon {} | moon {}",
        col(&cm.col_night),
        col(&cm.col_night_no_moon),
        col(&cm.col_night_moon)
    );
    let _ = writeln!(
        sb,
        "COL fog {} | legacy {} | new {}",
        col(&cm.col_fog),
        col(&cm.col_fog_legacy),
        col(&cm.col_fog_new)
    );
    let _ = writeln!(
        sb,
        "COL storm {} | tropical {}",
        col(&cm.fog_tint_storm),
        col(&cm.fog_tint_tropical)
    );
    let wpm = &cm.weather_period;
    let _ = writeln!(
        sb,
        "COL clouds {} | {} | {} | {} | {} | {}",
        col(&wpm.cloud_color_reddish),
        col(&wpm.cloud_color_greenish),
        col(&wpm.cloud_color_blueish),
        col(&wpm.cloud_color_purplish),
        col(&wpm.cloud_color_tropical),
        col(&wpm.cloud_color_blizzard)
    );
    for seg in 0..3i32 {
        for temp in 0..3usize {
            for s in 0..4usize {
                let c = cm
                    .get_season_color(seg, temp, s)
                    .ok_or("season colour out of range")?;
                let _ = writeln!(sb, "SEASONCOL {seg} {temp} {s} {}", col(c));
            }
        }
    }
    Ok(())
}

/// ClimateProbe.java's scenarios on the ported ClimateManager: the same clock core, season timer and
/// `ClimateManager.update` per tick, printing the same lines (floats as `Float.toString`).
///
/// The inputs the probe reads from the booted original dedicated server and prints in its SETUP line (the sandbox's
/// Rain, climate and fog cycles, day/night cycle, fog quality, the meta grid bounds of the harness's world, the game
/// mode) are fixed here to what that line shows; the diff checks them against the original.
pub fn climate(root: &Path, scenarios: &[String]) -> Result<String, String> {
    use zomboid_engine::java::{double_to_string as d, float_to_string as f};
    use zomboid_engine::zombie::erosion::season::erosion_season::erosion_main_season;
    use zomboid_engine::zombie::game_time::GameTime;
    use zomboid_engine::zombie::iso::weather::climate_main_lua::apply_climate_main;
    use zomboid_engine::zombie::iso::weather::climate_manager::{
        ClimateEnv, BOOL_IS_SNOW, COLOR_GLOBAL_LIGHT, COLOR_NEW_FOG, FLOAT_MAX,
    };

    let lua_path = root.join("media/lua/server/Climate/ClimateMain.lua");
    let lua =
        std::fs::read_to_string(&lua_path).map_err(|e| format!("{}: {e}", lua_path.display()))?;
    let b = clim_bool;
    let col = clim_col;
    let front = clim_front;
    let forecasts = climate_forecasts;

    let mut sb = String::new();
    for spec in scenarios {
        let p: Vec<&str> = spec.split(':').collect();
        if p.len() != 6 && p.len() != 7 {
            return Err(format!(
                "scenario {spec}: seed:year:month:day:hour:days[:options]"
            ));
        }
        let num = |s: &str| s.parse::<i64>().map_err(|e| format!("{s}: {e}"));
        let seed = num(p[0])?;
        let (year, month, day) = (num(p[1])? as i32, num(p[2])? as i32, num(p[3])? as i32);
        let hour: f32 = p[4].parse().map_err(|e| format!("{}: {e}", p[4]))?;
        let days = num(p[5])?;
        let _ = writeln!(sb, "SCENARIO {spec}");

        let mut rand = RandAbstract::new(java::Random::new(seed));
        let mut gt = GameTime {
            year,
            month,
            day,
            time_of_day: hour,
            nights_survived: 0,
            minutes_per_day: 60.0,
            multiplier: 1.0,
            fps_multiplier: 2.0,
            multiplier_bias: 1.0,
            per_object_multiplier: 1.0,
            ..GameTime::default()
        };
        gt.set_minutes_stamp();

        // The optional options field (rain, climate, fog, daynight, mode), as ClimateProbe reads it.
        let mut env = ClimateEnv {
            server: true,
            client: false,
            debug: false,
            rain_modifier: 3,
            climate_cycle: 1,
            fog_cycle: 1,
            day_night_cycle: 1,
            fog_quality: 0,
            weather_shader: false,
            no_players: true,
            disable_lightning_during_storms: false,
        };
        let mut mode = "Multiplayer".to_string();
        if let Some(opts) = p.get(6) {
            for kv in opts.split(',') {
                let (k, v) = kv.split_once('=').ok_or(format!("option {kv}"))?;
                let n = || v.parse::<i32>().map_err(|e| format!("{kv}: {e}"));
                match k {
                    "rain" => env.rain_modifier = n()?,
                    "climate" => env.climate_cycle = n()?,
                    "fog" => env.fog_cycle = n()?,
                    "daynight" => env.day_night_cycle = n()?,
                    "mode" => {
                        use zomboid_engine::zombie::game_states::choose_game_info::base_game_mode;
                        use zomboid_engine::zombie::scripting::objects::resource_location::ResourceLocation;
                        mode = ResourceLocation::of(v)
                            .ok()
                            .and_then(|id| base_game_mode(&id))
                            .unwrap_or_else(|| "null".into());
                    }
                    _ => return Err(format!("option {kv}")),
                }
            }
        }
        let grid = [-250, 250, -250, 250];

        // ErosionMain's season (temperature option 3 = normal), set to the date as ErosionMain.mainTimer does.
        let mut season = erosion_main_season(3, env.day_night_cycle);
        let mut e_date = [gt.day, gt.month, gt.year];
        season.set_day(e_date[0], e_date[1], e_date[2]);
        let _ = writeln!(
            sb,
            "SETUP server=1 fogQuality={} multiplier={} unmodded={} rain={} climateCycle={} fogCycle={} dayNight={} gameMode={} weatherShader={} offscreen=0 debug={} forceSnow=0 grid={},{},{},{}",
            env.fog_quality,
            f(gt.get_multiplier()),
            f(gt.get_unmodded_multiplier()),
            env.rain_modifier,
            env.climate_cycle,
            env.fog_cycle,
            env.day_night_cycle,
            mode,
            b(env.weather_shader),
            b(env.debug),
            grid[0],
            grid[1],
            grid[2],
            grid[3]
        );
        let _ = writeln!(
            sb,
            "SEASONCFG {} {} {} {} {} {} {} {} {} {}",
            season.get_lat(),
            season.get_temp_max(),
            season.get_temp_min(),
            season.get_temp_diff(),
            season.get_season_lag(),
            f(season.get_high_noon()),
            season.get_seed_a(),
            season.get_seed_b(),
            season.get_seed_c(),
            f(season.get_rain_year_average())
        );

        let mut cm = ClimateManager::new(&mut rand);
        apply_climate_main(&mut cm, &lua)?;
        cm.init(season, grid[0], grid[1], grid[2], grid[3], &mode, &gt, &env);
        let ts = &cm.thunder_storm;
        let _ = writeln!(
            sb,
            "OFFSETS {} {} {} {} map={},{},{},{} rand={}",
            d(cm.simplex_offset_a),
            d(cm.simplex_offset_b),
            d(cm.simplex_offset_c),
            d(cm.simplex_offset_d),
            ts.map_min_x,
            ts.map_max_x,
            ts.map_min_y,
            ts.map_max_y,
            rand.id()
        );
        climate_colours(&mut sb, &cm)?;
        forecasts(&mut sb, &cm);

        let mut minutes_mod = ((gt.time_of_day - gt.time_of_day as i32 as f32) * 60.0) as i32 / 10;
        let mut last_start = f64::NAN;
        let mut last_running = false;
        let mut last_event = "0 0 000".to_string();
        let ticks = days * 108_000;
        for t in 1..=ticks {
            if gt.update_clock(&mut minutes_mod) {
                if gt.day != e_date[0] || gt.month != e_date[1] || gt.year != e_date[2] {
                    e_date = [gt.day, gt.month, gt.year];
                    cm.season.set_day(e_date[0], e_date[1], e_date[2]);
                }
                cm.update_every_ten_mins();
            }
            cm.update(&mut gt, &env, &mut rand);
            if !cm.tick_is_climate_tick {
                continue;
            }
            let _ = writeln!(
                sb,
                "T {t} {}-{}-{} {} age={} stamp={} hour={} day={} rand={}",
                gt.year,
                gt.month,
                gt.day,
                f(gt.time_of_day),
                d(gt.get_world_age_hours()),
                gt.minutes_stamp,
                b(cm.tick_is_hour_change),
                b(cm.tick_is_day_change),
                rand.id()
            );
            let mut v = String::from("V");
            let mut i_ = String::from("I");
            for i in 0..FLOAT_MAX {
                let cf = cm.get_climate_float(i);
                v.push(' ');
                v.push_str(&f(cf.final_value));
                i_.push(' ');
                i_.push_str(&f(cf.internal_value));
            }
            let _ = writeln!(sb, "{v}");
            let _ = writeln!(sb, "{i_}");
            let _ = writeln!(
                sb,
                "G {} | {} | {} | snow={}{}",
                col(&cm.get_climate_color(COLOR_GLOBAL_LIGHT).final_value),
                col(&cm.get_climate_color(COLOR_GLOBAL_LIGHT).internal_value),
                col(&cm.get_climate_color(COLOR_NEW_FOG).final_value),
                b(cm.get_climate_bool(BOOL_IS_SNOW).final_value),
                b(cm.get_climate_bool(BOOL_IS_SNOW).internal_value)
            );
            let cs = cm.get_season();
            let _ = writeln!(
                sb,
                "X {} {} {} {} {} {} {} {} {} {} {} {} {} {} {} season={},{} moon={} view={},{} front={}",
                f(cm.air_mass),
                f(cm.air_mass_daily),
                f(cm.air_mass_temperature),
                f(cm.base_temperature),
                f(cm.snow_fall),
                f(cm.snow_strength),
                f(cm.snow_melt_strength),
                f(cm.snow_frac_now),
                b(cm.can_do_winter_sprites),
                b(cm.day_do_fog),
                f(cm.day_fog_strength),
                f(cm.fog_lerp_value),
                f(cm.wind_power),
                f(cm.day_light_lagged),
                f(cm.night_lagged),
                cs.get_season(),
                f(cs.get_season_progression()),
                cm.moon.get_current_moon_phase(),
                f(gt.view_dist_min),
                f(gt.view_dist_max),
                front(&cm.current_front)
            );
            let wp = &cm.weather_period;
            let start = wp.start_time;
            if wp.is_running != last_running || start != last_start {
                last_running = wp.is_running;
                last_start = start;
                let _ = writeln!(
                    sb,
                    "WP start={} running={} dur={} front={} dirMod={} cloud={}",
                    d(start),
                    b(wp.is_running),
                    d(wp.duration),
                    front(&wp.front_cache),
                    f(wp.wind_angle_dir_mod),
                    col(wp.cloud_color())
                );
                for (i, s) in wp.weather_stages.iter().enumerate() {
                    let _ = writeln!(
                        sb,
                        " WS {i} {} {} {} {} {} {} {} {} {} {}",
                        s.stage_id,
                        d(s.stage_start),
                        d(s.stage_end),
                        d(s.stage_duration),
                        f(s.entry_strength),
                        f(s.exit_strength),
                        f(s.target_strength),
                        s.lerp_mid_val.map_or("null", |v| v.name()),
                        s.lerp_end_val.map_or("null", |v| v.name()),
                        f(s.fog_strength)
                    );
                }
            }
            if wp.is_running {
                let cur = wp.current_stage.map(|i| &wp.weather_stages[i]);
                let stage = match cur {
                    None => "null".to_string(),
                    Some(s) => format!(
                        "{} {} {} {} {} {} {}",
                        s.stage_id,
                        f(s.linear_t),
                        f(s.parabolic_t),
                        b(s.is_cycle_first_half),
                        b(s.has_started_cloud),
                        f(s.entry_strength),
                        f(s.exit_strength)
                    ),
                };
                let _ = writeln!(
                    sb,
                    "W {} {} str={} rain={} noise={} total={} stage={} precip={} tinf={} flags={}{}{} cloud={}",
                    wp.weather_stage_index,
                    stage,
                    f(wp.current_strength),
                    f(wp.rain_threshold),
                    d(f64::from(wp.weather_noise)),
                    f(wp.total_progress),
                    f(wp.stage_progress),
                    f(wp.precipitation_final),
                    f(wp.temperature_influence),
                    b(wp.is_thunder_storm),
                    b(wp.is_tropical_storm),
                    b(wp.is_blizzard),
                    col(wp.cloud_color())
                );
            }
            let ts = &cm.thunder_storm;
            for (i, c) in ts.clouds.iter().enumerate() {
                if !c.is_running && c.start_time == 0.0 {
                    continue;
                }
                let st = &c.suspend_timer;
                let _ = writeln!(
                    sb,
                    "TC {i} {} {} {} {} {} {} {} {} {} {} {} {} {} {} {} {} timer={},{},{},{} strike={}",
                    b(c.is_running),
                    c.current_x,
                    c.current_y,
                    c.start_x,
                    c.start_y,
                    c.end_x,
                    c.end_y,
                    d(c.start_time),
                    d(c.end_time),
                    d(c.duration),
                    f(c.strength),
                    f(c.angle),
                    f(c.radius),
                    f(c.event_frequency),
                    f(c.thunder_ratio),
                    f(c.percentage_offset),
                    f(st.elapsed),
                    f(st.duration),
                    b(st.finished),
                    st.ticks,
                    ts.strike_radius
                );
            }
            let ne = &ts.network_thunder_event;
            let te = format!(
                "{} {} {}{}{}",
                ne.event_x,
                ne.event_y,
                b(ne.do_strike),
                b(ne.do_lightning),
                b(ne.do_rumble)
            );
            if te != last_event {
                let _ = writeln!(sb, "TE {te}");
                last_event = te;
            }
            if cm.tick_is_day_change {
                forecasts(&mut sb, &cm);
            }
        }
        let _ = writeln!(sb, "END {spec} rand={}", rand.id());
    }
    Ok(sb)
}

/// The original ErosionMain (with ErosionWorld, the eight categories, ErosionObj*, ErosionIceQueen and ErosionSeason)
/// run over chunks of the real map the way a dedicated server runs it: chunk load, `LoadGridsquare` and `ChunkLoaded`,
/// then simulated days of 144 ten-minute `EveryTenMinutes`; in ErosionProbe.java's format. The probe's draw counter of
/// the global Rand is 0 on the Rust side by construction: the erosion code takes no Rand.
pub fn erosion(root: &Path, scenarios: &[String]) -> Result<String, String> {
    use zomboid_engine::java::float_to_string as f;
    use zomboid_engine::zombie::erosion::erosion_data::{self, Square};
    use zomboid_engine::zombie::erosion::erosion_main::{ErosionMain, ErosionOptions};
    use zomboid_engine::zombie::game_time::GameTime;
    use zomboid_engine::zombie::iso::server_map::ServerMap;

    let mut rand = RandAbstract::new(java::Random::new(12345));
    let alarm = AlarmSettings {
        last_stand: false,
        power_grid_exists: true,
        alarm: 1,
        alarm_decay: 1,
    };
    let mut world = IsoWorld::init(root, "Muldraugh, KY", &|_| false, &alarm, None, &mut rand)?;
    let rands = erosion_data::load_rands(root)?;
    // zombie.erosion.ErosionGlobals.Boot (called by IsoWorld.init): the server's own ErosionMain, made before any
    // probe runs; it leaves the 90 winter sprites the ice queen makes in the sprite manager (the scenarios' ErosionMain
    // then finds them there).
    let _boot = ErosionMain::new(
        ErosionOptions::default(),
        None,
        &GameTime::default(),
        &mut world.sprites,
        &world.alias,
        rands.clone(),
    );
    // the Lua of OnServerStarted runs after the world is booted
    apply_custom_tile_props(root, &mut world.sprites, &world.alias)?;
    let mut sb = String::new();
    // the erosion.ini of the save: what the last ErosionMain.mainTimer wrote
    let mut saved_ini: Option<String> = None;
    for spec in scenarios {
        let p: Vec<&str> = spec.split(':').collect();
        if p.len() < 6 {
            return Err(format!("bad scenario {spec}"));
        }
        let int = |s: &str| s.parse::<i32>().map_err(|e| format!("{spec}: {e}"));
        let rc: Vec<i32> = p[0].split(',').map(int).collect::<Result<_, _>>()?;
        if rc.len() != 4 {
            return Err(format!("bad chunk range in {spec}"));
        }
        let (year, month, day, days) = (int(p[1])?, int(p[2])?, int(p[3])?, int(p[4])?);
        let dumps: Vec<i32> = p[5].split('/').map(int).collect::<Result<_, _>>()?;
        let mut opts = ErosionOptions::default();
        let mut keep = false;
        if p.len() > 6 {
            for kv in p[6].split(',') {
                let (k, v) = kv.split_once('=').unwrap_or((kv, ""));
                match k {
                    "speed" => opts.erosion_speed = int(v)?,
                    "edays" => opts.erosion_days = int(v)?,
                    "apo" => opts.time_since_apo = int(v)?,
                    "temp" => opts.temperature_modifier = int(v)?,
                    "keep" => keep = int(v)? != 0,
                    _ => return Err(format!("bad option {kv}")),
                }
            }
        }
        let _ = writeln!(sb, "SCENARIO {spec}");
        if !keep {
            saved_ini = None;
        }
        let mut gt = GameTime {
            year,
            month,
            day,
            time_of_day: 12.0,
            nights_survived: 0,
            ..GameTime::default()
        };
        let sprites_before = world.sprites.named_map.len();
        let mut em = ErosionMain::new(
            opts,
            saved_ini.as_deref(),
            &gt,
            &mut world.sprites,
            &world.alias,
            rands.clone(),
        );
        let describe = |em: &ErosionMain| {
            format!(
                "ticks={} eTicks={} epoch={} tickUnit={} date={}-{}-{} season={} seasonDay={} seasonDays={} progression={} snow={}",
                em.ticks,
                em.e_ticks,
                em.epoch,
                em.tick_unit,
                em.year,
                em.month,
                em.day,
                em.season.get_season(),
                f(em.season.get_season_day()),
                f(em.season.get_season_days()),
                f(em.season.get_season_progression()),
                u8::from(em.is_snow)
            )
        };
        let mut map = ServerMap::new();
        let _ = writeln!(
            sb,
            "SETUP server=1 speed={} edays={} apo={} temp={} loadedCells={} {} newSprites={}",
            opts.erosion_speed,
            opts.erosion_days,
            opts.time_since_apo,
            opts.temperature_modifier,
            map.loaded_cells.len(),
            describe(&em),
            world.sprites.named_map.len() - sprites_before
        );

        let mut keys = Vec::new();
        {
            let IsoWorld {
                sprites,
                alias,
                tile_definitions,
                meta_grid,
                ..
            } = &mut world;
            let mut ctx = LoadContext {
                sprites,
                alias,
                glass_removed_window_sprite_map: &tile_definitions.glass_removed_window_sprite_map,
                smashed_window_sprite_map: &tile_definitions.smashed_window_sprite_map,
                meta_grid,
                rand: &mut rand,
                locked_houses: 6,
                missing_tiles: Vec::new(),
                lotpack_cache: None,
            };
            for wx in rc[0]..=rc[2] {
                for wy in rc[1]..=rc[3] {
                    *ctx.rand = RandAbstract::new(java::Random::new(12345));
                    let mut ch = IsoChunk::new(wx, wy);
                    cell_loader::load_cell_binary_chunk(&mut ctx, wx, wy, &mut ch, &mut Vec::new());
                    let rand = &mut *ctx.rand;
                    ch.load_in_world_streamer_thread(
                        &*ctx.sprites,
                        &mut *ctx.meta_grid,
                        ctx.alias,
                        &mut |n| rand.next(n),
                    );
                    map.add_chunk(ch);
                    keys.push((wx, wy));
                }
            }
        }
        map.set_all_cells_loaded();
        for ch in map.chunks.values_mut() {
            ch.set_loaded();
        }

        let _ = writeln!(sb, "RAND before=0");
        let mut cells: Vec<(i32, i32)> = map.loaded_cells.iter().map(|c| (c.wx, c.wy)).collect();
        cells.sort();
        for (cwx, cwy) in cells {
            for x in 0..8 {
                for y in 0..8 {
                    let key = (cwx * 8 + x, cwy * 8 + y);
                    if !map.chunks.contains_key(&key) {
                        continue;
                    }
                    let mut zz = map.chunks[&key].get_min_level();
                    while zz <= map.chunks[&key].get_max_level() {
                        for sx in 0..8 {
                            for sy in 0..8 {
                                let pos = map.chunks[&key]
                                    .get_grid_square(sx, sy, zz)
                                    .filter(|s| !s.objects.is_empty())
                                    .map(|s| (s.x, s.y, s.z));
                                if let Some(pos) = pos {
                                    em.load_gridsquare(
                                        &gt,
                                        &mut map,
                                        &mut world.sprites,
                                        &world.alias,
                                        pos,
                                    )?;
                                }
                            }
                        }
                        zz += 1;
                    }
                    em.load_chunk(&mut map, key.0, key.1)?;
                }
            }
        }
        let _ = writeln!(sb, "RAND after load=0");

        let mut dumped = 0;
        let do_dump =
            |sb: &mut String, em: &ErosionMain, map: &ServerMap, world: &IsoWorld, d: i32| {
                let _ = writeln!(
                    sb,
                    "DUMP {d} {} newSprites={}",
                    describe(em),
                    world.sprites.named_map.len() - sprites_before
                );
                let mut all: Vec<(i32, i32, i32)> = Vec::new();
                for ((wx, wy), ch) in &map.chunks {
                    let mut bb = Vec::new();
                    ch.erosion.save(&mut bb);
                    let _ = writeln!(
                        sb,
                        "C {wx} {wy} {} moisture={} minerals={}",
                        hex(&bb),
                        f(ch.erosion.moisture),
                        f(ch.erosion.minerals)
                    );
                    for z in ch.get_min_level()..=ch.get_max_level() {
                        for y in 0..8 {
                            for x in 0..8 {
                                if let Some(sq) = ch.get_grid_square(x, y, z) {
                                    if !sq.objects.is_empty() {
                                        all.push((sq.x, sq.y, sq.z));
                                    }
                                }
                            }
                        }
                    }
                }
                all.sort();
                for (x, y, z) in all {
                    let Some(sq) = map.get_grid_square(x, y, z) else {
                        continue;
                    };
                    let default_ed = Square::default();
                    let ed = sq.erosion.as_deref().unwrap_or(&default_ed);
                    let mut bb = Vec::new();
                    ed.save(&mut bb);
                    let flags: Vec<&str> = sq
                        .properties
                        .get_flags_list()
                        .iter()
                        .map(|fl| fl.name())
                        .collect();
                    let _ = write!(
                        sb,
                        "S {x} {y} {z} {} kudzu={:x} {} {} {:x}",
                        hex(&bb),
                        ed.noise_kudzu.to_bits(),
                        u8::from(sq.have_roof),
                        flags.join(","),
                        sq.has_types
                    );
                    for o in &sq.objects {
                        let sprite_name =
                        |r: zomboid_engine::zombie::iso::sprite::iso_sprite_manager::SpriteRef| {
                            world
                                .sprites
                                .sprite(r)
                                .name
                                .clone()
                                .unwrap_or_else(|| "null".to_string())
                        };
                        let _ = write!(
                            sb,
                            " {}:{}:{}",
                            o.kind.class_name(),
                            o.name.as_deref().unwrap_or("null"),
                            o.sprite.map_or_else(|| "null".to_string(), sprite_name)
                        );
                        if let Some(att) = &o.attached_anim_sprite {
                            for a in att {
                                let _ = write!(sb, "+{}", sprite_name(*a));
                            }
                        }
                        if let ObjectKind::IsoTree(t) = &o.kind {
                            let _ = write!(sb, "{{s{}}}", t.size);
                        }
                    }
                    sb.push('\n');
                }
            };
        if dumps.contains(&0) {
            do_dump(&mut sb, &em, &map, &world, 0);
            dumped += 1;
        }
        for d in 1..=days {
            gt.advance_one_day();
            for _ in 0..144 {
                em.main_timer(&gt, &mut map, &mut world.sprites, &world.alias)?;
            }
            if dumps.contains(&d) {
                do_dump(&mut sb, &em, &map, &world, d);
                dumped += 1;
            }
        }
        let _ = writeln!(sb, "RAND end=0 dumps={dumped}");
        let ini = em
            .ini_file
            .clone()
            .or(if keep { saved_ini.clone() } else { None });
        let _ = writeln!(sb, "INI exists={}", u8::from(ini.is_some()));
        if let Some(text) = &ini {
            for line in text.lines() {
                let _ = writeln!(sb, "INI {line}");
            }
        }
        saved_ini = ini;
        let _ = writeln!(sb, "END {spec}");
    }
    Ok(sb)
}

/// What `media/lua/shared/Util/CustomTileProps.lua` does at `OnServerStarted` (the server has run it before a probe
/// does): for every tile of its `CustomTileProps_SetPair`, `_RemovePair` and `_SetFlag` tables, in that order,
/// `IsoSpriteManager.instance:getSprite(tile):getProperties()` gets `set(key, value)`, `unset(value)` or `set(flag)`.
/// The ported Lua VM does not expose the sprite manager yet, so the file (read from the install, not copied) is read
/// as the three table constructors it consists of; any other statement shape is an error, so a changed file cannot be
/// half applied unnoticed. UNKNOWN: whether other Lua of the install changes sprites at server start.
pub fn apply_custom_tile_props(
    root: &Path,
    sm: &mut IsoSpriteManager,
    alias: &TilePropertyAliasMap,
) -> Result<usize, String> {
    use std::collections::BTreeMap;
    let path = root.join("media/lua/shared/Util/CustomTileProps.lua");
    let text = std::fs::read_to_string(&path).map_err(|e| format!("{}: {e}", path.display()))?;
    let mut code = String::new();
    for line in text.lines() {
        let mut in_str = false;
        let b = line.as_bytes();
        let mut end = line.len();
        for i in 0..b.len() {
            if b[i] == b'"' {
                in_str = !in_str;
            } else if !in_str && b[i] == b'-' && b.get(i + 1) == Some(&b'-') {
                end = i;
                break;
            }
        }
        code.push_str(&line[..end]);
        code.push('\n');
    }
    // the tables end where the handler `OnGameStart` (also run at `OnServerStarted`) begins
    let code = code
        .split_once("local function OnGameStart()")
        .map(|(tables, _)| tables.to_string())
        .ok_or("CustomTileProps.lua: no OnGameStart handler")?;
    let mut pairs: BTreeMap<String, Vec<(String, String)>> = BTreeMap::new();
    let mut removes: BTreeMap<String, Vec<String>> = BTreeMap::new();
    let mut flags: BTreeMap<String, Vec<String>> = BTreeMap::new();
    let mut rest = code.as_str();
    while let Some(i) = rest.find("CustomTileProps_") {
        rest = &rest[i + "CustomTileProps_".len()..];
        let kind_end = rest
            .find(|c: char| !c.is_ascii_alphabetic())
            .ok_or("CustomTileProps.lua: truncated")?;
        let kind = &rest[..kind_end];
        rest = rest[kind_end..].trim_start();
        if let Some(r) = rest.strip_prefix('=') {
            // `CustomTileProps_SetPair = {}`
            if r.trim_start().starts_with("{}") {
                continue;
            }
            return Err(format!(
                "CustomTileProps.lua: unexpected statement after {kind}"
            ));
        }
        let r = rest
            .strip_prefix("[\"")
            .ok_or_else(|| format!("CustomTileProps.lua: unexpected text after {kind}"))?;
        let q = r.find("\"]").ok_or("CustomTileProps.lua: bad tile name")?;
        let tile = r[..q].to_string();
        let r = r[q + 2..].trim_start();
        let r = r
            .strip_prefix('=')
            .ok_or("CustomTileProps.lua: missing =")?
            .trim_start();
        let r = r
            .strip_prefix('{')
            .ok_or("CustomTileProps.lua: missing {")?;
        let close = r.find('}').ok_or("CustomTileProps.lua: missing }")?;
        let body = &r[..close];
        rest = &r[close + 1..];
        let items: Vec<&str> = body
            .split(',')
            .map(str::trim)
            .filter(|x| !x.is_empty())
            .collect();
        match kind {
            "SetPair" => {
                let mut v: Vec<(String, String)> = Vec::new();
                for it in items {
                    let (k, val) = it
                        .split_once('=')
                        .ok_or_else(|| format!("CustomTileProps.lua: bad pair {it}"))?;
                    let val = val
                        .trim()
                        .strip_prefix('"')
                        .and_then(|x| x.strip_suffix('"'))
                        .ok_or_else(|| format!("CustomTileProps.lua: bad value {it}"))?;
                    let k = k.trim().to_string();
                    v.retain(|(ek, _)| *ek != k);
                    v.push((k, val.to_string()));
                }
                pairs.insert(tile, v);
            }
            "RemovePair" => {
                let mut v = Vec::new();
                for it in items {
                    let val = it
                        .strip_prefix('"')
                        .and_then(|x| x.strip_suffix('"'))
                        .ok_or_else(|| format!("CustomTileProps.lua: bad value {it}"))?;
                    v.push(val.to_string());
                }
                removes.insert(tile, v);
            }
            "SetFlag" => {
                let mut v = Vec::new();
                for it in items {
                    let name = it
                        .strip_prefix("IsoFlagType.")
                        .ok_or_else(|| format!("CustomTileProps.lua: bad flag {it}"))?;
                    v.push(name.to_string());
                }
                flags.insert(tile, v);
            }
            _ => return Err(format!("CustomTileProps.lua: unknown table {kind}")),
        }
    }
    let mut n = 0;
    for (tile, values) in &pairs {
        let r = sm.get_sprite(tile);
        for (k, v) in values {
            sm.sprite_mut(r).properties.set_str(alias, k, v, true);
        }
        n += 1;
    }
    for (tile, values) in &removes {
        let r = sm.get_sprite(tile);
        for v in values {
            sm.sprite_mut(r).properties.unset_str(alias, v);
        }
        n += 1;
    }
    for (tile, values) in &flags {
        let r = sm.get_sprite(tile);
        for v in values {
            let f = IsoFlagType::from_string(v);
            if f == IsoFlagType::MAX {
                return Err(format!("CustomTileProps.lua: unknown flag {v}"));
            }
            sm.sprite_mut(r).properties.set(f);
        }
        n += 1;
    }
    Ok(n)
}

/// ZombieProbe's survivor name lists: the game's own translations and the name lists of `MainCreationMethods.lua` (a
/// stand-in for the `OnGameBoot` Lua, see `SurvivorFactory::from_main_creation_methods`).
pub fn zombie_survivors(
    root: &Path,
) -> Result<zomboid_engine::zombie::characters::survivor_factory::SurvivorFactory, String> {
    use zomboid_engine::zombie::characters::survivor_factory::SurvivorFactory;
    use zomboid_engine::zombie::core::translator::Translator;
    let mut tr = Translator::new(root);
    tr.languages.init(root);
    tr.load_files()
        .map_err(|e| format!("Translator.loadFiles: {e:?}"))?;
    let lua_path = root.join("media/lua/shared/NPCs/MainCreationMethods.lua");
    let lua =
        std::fs::read_to_string(&lua_path).map_err(|e| format!("{}: {e}", lua_path.display()))?;
    SurvivorFactory::from_main_creation_methods(&lua, &mut |k| tr.get_text(k, &[]))
}

/// The lore options of a ZombieProbe scenario: the fixed base of ZombieProbe.BASE, then the scenario's overrides
/// ("Key=value,..."), set the way the probe sets them.
pub fn zombie_sandbox(
    overrides: Option<&str>,
) -> Result<zomboid_engine::zombie::sandbox_options::SandboxOptions, String> {
    use zomboid_engine::zombie::sandbox_options::SandboxOptions;
    const BASE: [(&str, i32); 12] = [
        ("Speed", 2),
        ("SprinterPercentage", 33),
        ("Strength", 2),
        ("Toughness", 2),
        ("Cognition", 3),
        ("DoorOpeningPercentage", 33),
        ("CrawlUnderVehicle", 5),
        ("Memory", 2),
        ("Sight", 2),
        ("Hearing", 2),
        ("ActiveOnly", 1),
        ("DisableFakeDead", 1),
    ];
    let mut sandbox = SandboxOptions::new();
    let mut want: Vec<(String, i32)> = BASE.iter().map(|(k, v)| (k.to_string(), *v)).collect();
    if let Some(opts) = overrides.filter(|o| !o.is_empty()) {
        for kv in opts.split(',') {
            let (k, v) = kv
                .split_once('=')
                .ok_or_else(|| format!("bad option {kv}"))?;
            let v: i32 = v.parse().map_err(|e| format!("{kv}: {e}"))?;
            match want.iter_mut().find(|(wk, _)| wk == k) {
                Some(e) => e.1 = v,
                None => want.push((k.to_string(), v)),
            }
        }
    }
    for (k, v) in &want {
        let name = format!("ZombieLore.{k}");
        let i = sandbox
            .defs()
            .iter()
            .position(|d| d.name == name)
            .ok_or_else(|| format!("no sandbox option {name}"))?;
        sandbox.parse(i, &v.to_string());
    }
    Ok(sandbox)
}

/// ZombieProbe.dump: a zombie as its constructor left it.
pub fn zombie_dump(
    sb: &mut String,
    z: &zomboid_engine::zombie::characters::iso_zombie::IsoZombie,
) -> Result<(), String> {
    use zomboid_engine::java::float_to_string as fl;
    let b = |v: bool| u8::from(v);
    let d = z
        .character
        .descriptor
        .as_ref()
        .ok_or("a zombie has no descriptor")?;
    let _ = writeln!(
        sb,
        " desc id+{} forename={} surname={} female={} torso={} voice={} type={}",
        d.id,
        d.forename,
        d.surname,
        b(d.female),
        d.torso,
        d.voice_prefix,
        d.survivor_type.name()
    );
    let _ = writeln!(
        sb,
        " stats bravery={} aggressiveness={} compassion={} loner={} temper={} friendliness={} favourindoors={} loyalty={}",
        fl(d.bravery),
        fl(d.aggressiveness),
        fl(d.compassion),
        fl(d.loner),
        fl(d.temper),
        fl(d.friendliness),
        fl(d.favourindoors),
        fl(d.loyalty)
    );
    let c = &z.character;
    let _ = writeln!(
        sb,
        " body health={} weight={} width={} patience={} dir={} fwd={},{}",
        fl(c.health),
        fl(c.moving.weight),
        fl(c.moving.width),
        c.patience,
        c.forward_iso_direction().name(),
        fl(c.forward_direction.x),
        fl(c.forward_direction.y)
    );
    let _ = writeln!(
        sb,
        " look palette={} sprite={} tint={},{},{} zombieId={} hurt={}",
        z.palette,
        z.sprite_name,
        fl(z.tint[0]),
        fl(z.tint[1]),
        fl(z.tint[2]),
        z.zombie_id,
        z.hurt_sound
    );
    let _ = writeln!(
        sb,
        " stats2 speedType={} strength={} cognition={} memory={} sight={} hearing={} walkType={} walkVariant={} speedMod={} lunger={} running={} crawling={} inactive={} canCrawlUnder={} turnDelta={}",
        z.speed_type,
        z.strength,
        z.cognition,
        z.memory,
        z.sight,
        z.hearing,
        z.walk_type.as_deref().unwrap_or("null"),
        z.walk_variant,
        fl(z.speed_mod),
        b(z.lunger),
        b(z.running),
        b(z.crawling),
        b(z.inactive),
        b(z.can_crawl_under_vehicle),
        fl(c.turn_delta_normal)
    );
    let _ = write!(sb, " blood");
    for v in &c.human_visual.blood {
        let _ = write!(sb, " {}", *v as u8);
    }
    sb.push('\n');
    Ok(())
}

/// ZombieProbe's output for the port: `zombie.characters.IsoZombie` constructed over the same fixed lore options, global
/// `Rand` (java.util.Random(seed), draw counter at 0) and OutfitRNG seed. The name lists come from running the effect
/// of `MainCreationMethods.lua` (a stand-in for the `OnGameBoot` Lua, see `SurvivorFactory::from_main_creation_methods`)
/// with the game's own translations. Scenario "seed:count:ticks[:Key=value,...]" as in ZombieProbe.java.
pub fn zombie(root: &Path, scenarios: &[String]) -> Result<String, String> {
    use zomboid_engine::java::Random;
    use zomboid_engine::zombie::characters::iso_zombie::{IsoZombie, Lore, ZombieWorld};
    use zomboid_engine::zombie::core::skinnedmodel::population::outfit_rng::OutfitRng;

    let survivors = zombie_survivors(root)?;

    let mut sb = String::new();
    let _ = writeln!(
        sb,
        "NAMES female={} male={} surnames={}",
        survivors.female_forenames.len(),
        survivors.male_forenames.len(),
        survivors.surnames.len()
    );
    for (name, list) in [
        ("female", &survivors.female_forenames),
        ("male", &survivors.male_forenames),
        ("surname", &survivors.surnames),
    ] {
        let n = list.len();
        if n == 0 {
            return Err(format!("empty {name} list"));
        }
        let _ = writeln!(
            sb,
            "NAME {name} 0={} {}={} {}={}",
            list[0],
            n / 2,
            list[n / 2],
            n - 1,
            list[n - 1]
        );
    }
    for spec in scenarios {
        let p: Vec<&str> = spec.split(':').collect();
        if p.len() < 3 {
            return Err(format!("bad scenario {spec}"));
        }
        let seed: i64 = p[0].parse().map_err(|e| format!("{spec}: {e}"))?;
        let count: usize = p[1].parse().map_err(|e| format!("{spec}: {e}"))?;
        let ticks: i32 = p[2].parse().map_err(|e| format!("{spec}: {e}"))?;
        let sandbox = zombie_sandbox(p.get(3).copied())?;
        let _ = writeln!(sb, "SCENARIO {spec}");
        let lore = Lore::from_sandbox(&sandbox)?;
        let get = |n: &str| sandbox.get_int(&format!("ZombieLore.{n}")).unwrap_or(-1);
        let _ = writeln!(
            sb,
            "LORE speed={} sprinterPercentage={} strength={} toughness={} cognition={} doorOpeningPercentage={} crawlUnderVehicle={} memory={} sight={} hearing={} activeOnly={} disableFakeDead={}",
            get("Speed"),
            get("SprinterPercentage"),
            get("Strength"),
            get("Toughness"),
            get("Cognition"),
            get("DoorOpeningPercentage"),
            get("CrawlUnderVehicle"),
            get("Memory"),
            get("Sight"),
            get("Hearing"),
            get("ActiveOnly"),
            get("DisableFakeDead")
        );
        if ticks != 0 && count != 1 {
            return Err(format!(
                "{spec}: a scenario with ticks makes exactly one zombie"
            ));
        }
        let mut outfit_rng = OutfitRng::default();
        outfit_rng.set_seed(seed);
        let mut world = ZombieWorld {
            player_combat: None,
            floor_blood: Vec::new(),
            giblets: Vec::new(),
            rand: RandAbstract::new(Random::new(seed)),
            outfit_rng,
            lore,
            survivors: survivors.clone(),
            survivor_id_count: 0,
            // ZombieProbe's ENV line: the booted server's GameTime multiplier and RainManager.isRaining()
            multiplier: 0.8,
            raining: false,
            anim_assets: if ticks > 0 {
                Some(zombie_anim_assets(root, false)?)
            } else {
                None
            },
            sp: None,
        };
        for i in 0..count {
            let mut z = IsoZombie::new(&mut world)?;
            let _ = writeln!(
                sb,
                "ZOMBIE {i} draws={} outfitSeed={}",
                world.rand.id(),
                world.outfit_rng.get_seed()
            );
            zombie_dump(&mut sb, &z)?;
            if ticks > 0 {
                let chunks = zombie_chunks(root)?;
                let grid = ZombieGrid::new(&chunks);
                zombie_ticks(&mut sb, &mut z, &mut world, &grid, ticks)?;
            }
        }
    }
    Ok(sb)
}

/// The game's own zombie action group, "zombie" animation set and the human skeleton's animation clips.
///
/// `keyframes`: the clips load their bone keyframes on demand (the deferred movement needs them; the `zombie` case's
/// server zombie does not move by animation).
pub fn zombie_anim_assets(
    root: &Path,
    keyframes: bool,
) -> Result<zomboid_engine::zombie::characters::iso_zombie::ZombieAnimAssets, String> {
    use zomboid_engine::zombie::characters::action::action_group::ActionGroups;
    use zomboid_engine::zombie::core::skinnedmodel::advancedanimation::animation_set::AnimationSets;
    use zomboid_engine::zombie::core::skinnedmodel::animation::animation_clips::AnimationClips;
    use zomboid_engine::zombie::zomboid_file_system::ZomboidFileSystem;
    let fs = ZomboidFileSystem::init(root)?;
    let mut groups = ActionGroups::default();
    let mut sets = AnimationSets::default();
    let (mut clips, _dups) = AnimationClips::load(&fs, "Human")?;
    if keyframes {
        clips = clips.with_keyframes(&fs, "Human")?;
    }
    let (motion_scale, rotation_scale) =
        zomboid_engine::zombie::core::skinnedmodel::advancedanimation::advanced_animator::load_defaults(&fs)?;
    Ok(
        zomboid_engine::zombie::characters::iso_zombie::ZombieAnimAssets {
            action_group: groups.get_action_group_rc(&fs, "zombie"),
            anim_set: sets.get_animation_set_rc(&fs, "zombie", false)?,
            crawler_action_group: groups.get_action_group_rc(&fs, "zombie-crawler"),
            crawler_anim_set: sets.get_animation_set_rc(&fs, "zombie-crawler", false)?,
            clips: std::rc::Rc::new(clips),
            motion_scale,
            rotation_scale,
        },
    )
}

/// BodyProbe's scenarios on the port: "seed:ticks:run:every:show[:options]" (see tests/original_probe/BodyProbe.java).
/// The probe's player stands on a real square and is built by the game's constructors; the port's body is built from
/// the same defaults and the options set the same fields.
/// `ZomboidGlobals.Load` of the real `defines.lua` (the table the game reads them from).
pub fn zomboid_globals(
    root: &Path,
) -> Result<zomboid_engine::zombie::zomboid_globals::ZomboidGlobals, String> {
    use zomboid_engine::zombie::lua::lua_manager::{run_lua, LuaManager};
    let mut lm = LuaManager::init(root).map_err(|e| format!("lua: {e:?}"))?;
    let defines = root.join("media/lua/shared/defines.lua");
    run_lua(
        &lm.loader,
        &lm.platform,
        &lm.env,
        &mut lm.thread,
        &defines.to_string_lossy(),
    )
    .map_err(|e| format!("defines.lua: {e:?}"))?;
    let mut g = zomboid_engine::zombie::zomboid_globals::ZomboidGlobals::default();
    g.load(&lm.env)
        .map_err(|e| format!("ZomboidGlobals.Load: {e:?}"))?;
    Ok(g)
}

pub fn body(root: &Path, cases: &Path) -> Result<String, String> {
    use zomboid_engine::se::krka::kahlua::vm::object::Object;
    use zomboid_engine::zombie::ai::sadistic_ai_director::sleeping_event::{
        is_waking_up, wake_up, SleepingEventData,
    };
    use zomboid_engine::zombie::characters::body_damage::body_fields::{
        body_field, char_field, node_field, part_field, thermo_field, BODY_FIELDS, CHAR_FIELDS,
        EFFECT_FIELDS, NODE_FIELDS, PART_FIELDS, THERMO_FIELDS,
    };
    use zomboid_engine::zombie::characters::body_damage::body_part_type::NECK;
    use zomboid_engine::zombie::characters::body_damage::body_sim::{BodyWorld, PlayerBody};
    use zomboid_engine::zombie::characters::clothing_wetness::WornCloth;
    use zomboid_engine::zombie::characters::stats::{CharacterStat, ALL_STATS};
    use zomboid_engine::zombie::game_time::GameTime;
    use zomboid_engine::zombie::iso::weather::climate_manager::{
        FLOAT_HUMIDITY, FLOAT_PRECIPITATION_INTENSITY, FLOAT_TEMPERATURE,
    };
    use zomboid_engine::zombie::sandbox_options::SandboxOptions;
    use zomboid_engine::zombie::scripting::item::Value as ScriptValue;
    use zomboid_engine::zombie::scripting::objects::resource_location::ResourceLocation;

    fn hx(v: f32) -> String {
        format!("{:x}", v.to_bits())
    }
    fn parse_f(v: &str) -> Result<f32, String> {
        v.parse::<f32>().map_err(|e| format!("float {v}: {e}"))
    }
    use zomboid_engine::zombie::characters::body_damage::body_sim::SquareFacts;
    use zomboid_engine::zombie::iso::weather::climate_manager::ClimateManager;
    use zomboid_engine::zombie::scripting::objects::moodle_type::ALL_MOODLE_TYPES;
    let text = std::fs::read_to_string(cases).map_err(|e| format!("{}: {e}", cases.display()))?;
    let mut sb = String::new();
    let scripts = text
        .contains("wear=")
        .then(|| zomboid_engine::zombie::scripting::script_manager::ScriptManager::load(root))
        .transpose()?;
    let globals = zomboid_globals(root)?;
    for (name, bits) in globals.fields() {
        let _ = writeln!(sb, "GLOBALS {name} {bits}");
    }
    for spec in text
        .lines()
        .filter(|l| !l.trim().is_empty() && !l.starts_with('#'))
        .map(str::trim)
    {
        let p: Vec<&str> = spec.splitn(6, ':').collect();
        if p.len() < 5 {
            return Err(format!("body scenario {spec}"));
        }
        let seed: i64 = p[0].parse().map_err(|e| format!("seed: {e}"))?;
        let ticks: i32 = p[1].parse().map_err(|e| format!("ticks: {e}"))?;
        let run: Vec<&str> = p[2].split('+').collect();
        let every: i32 = p[3].parse().map_err(|e| format!("every: {e}"))?;
        let show: Vec<&str> = p[4].split('+').collect();
        let mut o: Vec<(String, String)> = Vec::new();
        if p.len() > 5 && !p[5].is_empty() {
            for kv in p[5].split(',') {
                let (k, v) = kv.split_once('=').ok_or_else(|| format!("option {kv}"))?;
                o.push((k.to_string(), v.to_string()));
            }
        }
        let opt = |name: &str, default: &str| -> String {
            o.iter()
                .find(|(k, _)| k == name)
                .map(|(_, v)| v.clone())
                .unwrap_or_else(|| default.to_string())
        };
        let _ = writeln!(sb, "SCENARIO {spec}");
        let mut multiplier = parse_f(&opt("mult", "1.0"))?;
        if opt("asleep", "0") == "1" && opt("sp", "0") == "1" {
            // GameTime.getMultiplier while every player sleeps: 200 * (30 / 60)
            multiplier = 125.0;
        }
        let gt = GameTime {
            multiplier,
            minutes_per_day: parse_f(&opt("mpd", "30.0"))?,
            // the booted server's clock stands at 9:00 of night 0
            time_of_day: parse_f(&opt("tod", "9.0"))?,
            nights_survived: opt("nights", "0")
                .parse()
                .map_err(|e| format!("nights: {e}"))?,
            ..GameTime::default()
        };
        let mut sandbox = SandboxOptions::new();
        for (name, v) in [
            ("Nutrition", 1.0),
            ("MuscleStrainFactor", 0.7),
            ("WoundInfectionFactor", 1.0),
        ] {
            if !sandbox.set_by_name(name, &Object::Number(v)) {
                return Err(format!("sandbox option {name}"));
            }
        }
        for (k, v) in &o {
            if let Some(name) = k.strip_prefix("sb.") {
                let d: f64 = v.parse().map_err(|e| format!("sandbox {k}: {e}"))?;
                if !sandbox.set_by_name(name, &Object::Number(d)) {
                    return Err(format!("sandbox option {name}"));
                }
            }
        }
        let mut climate = ClimateManager::default();
        let mut world = BodyWorld::new(gt, sandbox, globals.clone(), climate.clone(), seed);
        world.hydro_power_on = true;
        for (k, v) in &o {
            match k.as_str() {
                "temp" => climate.climate_floats[FLOAT_TEMPERATURE].final_value = parse_f(v)?,
                "wind" => climate.wind_power = parse_f(v)?,
                "daylight" => climate.day_light_lagged = parse_f(v)?,
                "night" => climate.night_lagged = parse_f(v)?,
                "rain" => {
                    climate.climate_floats[FLOAT_PRECIPITATION_INTENSITY].final_value = parse_f(v)?
                }
                "humidity" => climate.climate_floats[FLOAT_HUMIDITY].final_value = parse_f(v)?,
                _ => {}
            }
        }
        world.climate = climate.into();
        let mut pl = PlayerBody::new(world);
        let mut names: Vec<&str> = Vec::new();
        // the headless player the probe builds: outdoors on (8280, 11670, 0), no `square` field, nothing carried
        pl.ch.current_square = Some(SquareFacts {
            in_room: false,
            have_roof: false,
            z: 0,
        });
        pl.ch.bed_type = "averageBed".to_string();
        let single_player = opt("sp", "0") == "1";
        pl.world.server = !single_player;
        pl.ch.is_local_instance = single_player;
        pl.ch.sleep_blocked = !single_player;
        pl.ch.all_players_asleep = single_player && opt("asleep", "0") == "1";
        for (k, v) in &o {
            match k.as_str() {
                _ if k.starts_with("stat.") => {
                    let st = CharacterStat::by_id(&k[5..]).ok_or_else(|| format!("stat {k}"))?;
                    pl.stats.set(st, parse_f(v)?);
                }
                "weight" => {
                    let _ = pl
                        .nutrition
                        .set_weight(v.parse().map_err(|e| format!("weight: {e}"))?);
                }
                "cal" => pl.nutrition.set_calories(parse_f(v)?),
                "carb" => pl.nutrition.set_carbohydrates(parse_f(v)?),
                "lip" => pl.nutrition.set_lipids(parse_f(v)?),
                "prot" => pl.nutrition.set_proteins(parse_f(v)?),
                "trait" => {
                    for t in v.split('+') {
                        pl.ch.traits.set(ResourceLocation::of(t)?, true);
                    }
                }
                "moving" => pl.ch.player_moving = v == "1",
                "running" => pl.ch.running = v == "1",
                "sprint" => pl.ch.sprinting = v == "1",
                "asleep" => pl.ch.asleep = v == "1",
                "sit" => pl.ch.sitting = v == "1",
                "bed" => pl.ch.bed_type = v.clone(),
                "delay" => pl.ch.delay_to_actually_sleep = parse_f(v)?,
                "fitness" => pl.ch.perk_fitness = v.parse().map_err(|e| format!("fitness: {e}"))?,
                "sleep" => pl.ch.sleep_blocked = v != "1",
                "lastsq" => pl.ch.last_square_same = v == "1",
                "sqfield" => pl.ch.square_field_set = v == "1",
                "strength" => {
                    pl.ch.perk_strength = v.parse().map_err(|e| format!("strength: {e}"))?
                }
                "zombies" => {
                    pl.stats.num_visible_zombies = v.parse().map_err(|e| format!("zombies: {e}"))?
                }
                "sneak" => pl.ch.sneaking = v == "1",
                // fields set directly, as a loaded save would: no Rand draw of a setter is made
                _ if k.starts_with("bp.") => {
                    let mut it = k.splitn(3, '.');
                    let (_, idx, name) = (it.next(), it.next(), it.next());
                    let (Some(idx), Some(name)) = (idx, name) else {
                        return Err(format!("option {k}"));
                    };
                    let idx: usize = idx.parse().map_err(|e| format!("{k}: {e}"))?;
                    let part = pl
                        .body
                        .body_parts
                        .get_mut(idx)
                        .ok_or_else(|| format!("{k}: no part"))?;
                    part_field(part, name)?.assign(v)?;
                }
                _ if k.starts_with("bd.") => body_field(&mut pl.body, &k[3..])?.assign(v)?,
                _ if k.starts_with("ch.") => char_field(&mut pl.ch, &k[3..])?.assign(v)?,
                _ if k.starts_with("th.") => {
                    let t = pl
                        .body
                        .thermoregulator
                        .as_mut()
                        .ok_or("no thermoregulator")?;
                    thermo_field(t, &k[3..])?.assign(v)?;
                }
                _ if k.starts_with("node.") => {
                    let mut it = k.splitn(3, '.');
                    let (_, idx, name) = (it.next(), it.next(), it.next());
                    let (Some(idx), Some(name)) = (idx, name) else {
                        return Err(format!("option {k}"));
                    };
                    let idx: usize = idx.parse().map_err(|e| format!("{k}: {e}"))?;
                    let t = pl
                        .body
                        .thermoregulator
                        .as_mut()
                        .ok_or("no thermoregulator")?;
                    let n = t
                        .nodes
                        .get_mut(&idx)
                        .ok_or_else(|| format!("{k}: no node"))?;
                    node_field(n, name)?.assign(v)?;
                }
                "building" => pl.ch.in_building = v == "1",
                // in the order worn
                "wear" => {
                    for (id, t) in (0i32..).zip(v.split('+')) {
                        let script = scripts.as_ref().and_then(|s| s.item(t));
                        let script = script.ok_or_else(|| format!("item {t}"))?;
                        if let Some(ScriptValue::F32(d)) = script.get("discomfortModifier") {
                            pl.ch.worn.discomfort += d;
                        }
                        pl.ch.worn.clothes.push(WornCloth {
                            id,
                            last_wetness_update: pl.world.game_time.get_world_age_hours() as f32
                                - 0.5,
                            ..WornCloth::of_script(script, true)
                        });
                    }
                    names = v.split('+').collect();
                }
                _ if k.starts_with("wet.") || k.starts_with("cond.") || k.starts_with("hole.") => {
                    let mut it = k.split('.').skip(1).map(str::parse::<usize>);
                    let (at, part) = (it.next(), it.next());
                    let w = at.and_then(Result::ok);
                    let w = w.and_then(|i| pl.ch.worn.clothes.get_mut(i));
                    let w = w.ok_or_else(|| format!("{k}: nothing worn"))?;
                    match part {
                        Some(Ok(part)) => w.holes[part] = true,
                        _ if k.starts_with("wet.") => w.wetness = parse_f(v)?,
                        _ => w.condition = v.parse().map_err(|e| format!("{k}: {e}"))?,
                    }
                }
                "umbrella" => pl.ch.worn.umbrella = v == "1",
                // the square the probe found for `room`: its facts, as FACTS prints them
                "inroom" => {
                    if let Some(sq) = pl.ch.current_square.as_mut() {
                        sq.in_room = v == "1";
                    }
                }
                // HumanVisual.setBlood keeps a byte
                "blood" => {
                    pl.ch.total_blood = f32::from((parse_f(v)? * 255.0) as u8) / 255.0;
                }
                // the room of a loaded chunk has no squares in its list
                "room" if v == "1" => pl.ch.room_size = 0,
                "room" => {}
                "roomsize" => {
                    pl.ch.room_size = v.parse().map_err(|e| format!("roomsize: {e}"))?;
                }
                "roof" => {
                    if let Some(sq) = pl.ch.current_square.as_mut() {
                        sq.have_roof = v == "1";
                    }
                }
                "floor" => {
                    if let Some(sq) = pl.ch.current_square.as_mut() {
                        sq.z = v.parse().map_err(|e| format!("floor: {e}"))?;
                    }
                }
                k if k.starts_with("sb.")
                    || matches!(
                        k,
                        "mult"
                            | "sp"
                            | "clock"
                            | "mpd"
                            | "temp"
                            | "wind"
                            | "daylight"
                            | "night"
                            | "rain"
                            | "humidity"
                            | "tod"
                            | "nights"
                    ) => {}
                _ => return Err(format!("option {k}")),
            }
        }
        let gt = &pl.world.game_time;
        let _ = writeln!(
            sb,
            "ENV tod={} nights={} mult={} delta={} gwsslu={} mpd={} dmpd={}",
            hx(gt.time_of_day),
            gt.nights_survived,
            hx(gt.get_multiplier()),
            hx(gt.get_time_delta()),
            hx(gt.get_game_world_seconds_since_last_update()),
            hx(gt.minutes_per_day),
            hx(gt.get_delta_minutes_per_day())
        );
        let _ = write!(sb, "SANDBOX");
        for name in [
            "Nutrition",
            "InjurySeverity",
            "StatsDecrease",
            "ZombieLore.Mortality",
            "ZombieLore.Transmission",
            "MuscleStrainFactor",
            "WoundInfectionFactor",
            "DecayingCorpseHealthImpact",
            "EndRegen",
            "BoneFracture",
            "ClothingDegradation",
        ] {
            let i = pl
                .world
                .sandbox
                .get_option_by_name(name)
                .ok_or_else(|| format!("sandbox option {name}"))?;
            let _ = write!(sb, " {name}={}", pl.world.sandbox.value_as_string(i));
        }
        sb.push('\n');
        let sq = pl.ch.current_square;
        let _ = writeln!(
            sb,
            "FACTS inroom={} z={} hydro={} capw={} maxw={} lastsq={} vehicle={} building={} toxic={} sleepblock={} allasleep={} instance={} heatsources=0 airtemp={} airwind={} windchill={} fitnessperk={} strperk={} hours={:x} corpses={} cdm={} mwbase={} mwdelta={} roof={} health={} allowsprint={} movespeed={} rain={} humidity={} rsize={}",
            u8::from(sq.is_some_and(|s| s.in_room)),
            sq.map_or(0, |s| s.z),
            u8::from(pl.world.hydro_power_on),
            hx(pl.ch.capacity_weight),
            pl.ch.max_weight,
            if pl.ch.last_square_same { "same" } else { "null" },
            u8::from(pl.ch.vehicle_inside_temperature.is_some()),
            u8::from(pl.ch.in_building),
            u8::from(pl.ch.in_toxic_building),
            u8::from(pl.ch.sleep_blocked),
            u8::from(pl.ch.all_players_asleep),
            u8::from(pl.ch.is_local_instance),
            hx(pl.ch.air_temperature_for_character(&pl.world, false)),
            hx(pl.ch.air_temperature_for_character(&pl.world, true)),
            hx(pl.ch.wind_chill_amount(&pl.world)),
            pl.ch.perk_fitness,
            pl.ch.perk_strength,
            pl.ch.hours_survived.to_bits(),
            pl.ch.corpse_count,
            hx(pl.ch.worn.discomfort),
            pl.ch.max_weight_base,
            hx(pl.ch.max_weight_delta),
            u8::from(sq.is_some_and(|s| s.have_roof)),
            hx(pl.ch.health),
            u8::from(pl.ch.allow_sprint),
            hx(pl.ch.move_speed),
            hx(pl.world.climate.get_rain_intensity()),
            hx(pl.world.climate.get_humidity()),
            pl.ch.room_size
        );
        let clock = opt("clock", "0") == "1";
        // IsoGameCharacter.forceWakeUpTime
        let mut wake_at = -1.0f32;
        for n in 1..=ticks {
            if clock {
                let gt = &mut pl.world.game_time;
                let hours = gt.get_game_world_seconds_since_last_update() / 3600.0;
                gt.last_time_of_day = gt.time_of_day;
                gt.time_of_day += hours;
                if gt.time_of_day >= 24.0 {
                    gt.time_of_day -= 24.0;
                    gt.nights_survived += 1;
                }
                pl.ch.hours_survived += f64::from(hours);
            }
            for r in &run {
                match *r {
                    // updateInternal does nothing for the dead whose square does not list them: `room` moves the probe's
                    // player off the square that the constructor put it in
                    "update"
                        if (pl.ch.health <= 0.0 || pl.body.overall_body_health <= 0.0)
                            && !opt("room", "").is_empty() => {}
                    "update" => {
                        pl.update_until_drinking()?;
                        pl.finish_update();
                        // BloodClothingType.addDirt on bare skin: one draw for each patch that goes through every layer
                        for (count, all_layers) in std::mem::take(&mut pl.ch.dirt) {
                            for _ in 0..if all_layers { count } else { 0 } {
                                pl.world.rand.next_bool(95);
                            }
                        }
                        // IsoPlayer.processWakingUp (the Lua session does it in the game: `lua/sleep.rs`)
                        let gt = &pl.world.game_time;
                        let (now, last) = (gt.time_of_day, gt.last_time_of_day);
                        let forced = pl.ch.force_wake_up;
                        if pl.ch.asleep && is_waking_up(&mut wake_at, now, last, 0.0, forced) {
                            pl.ch.force_wake_up = false;
                            pl.ch.asleep = false;
                            pl.ch.all_players_asleep = false;
                            // GameTime.getMultiplier: no longer the one of the sleep
                            pl.world.game_time.multiplier = parse_f(&opt("mult", "1.0"))?;
                            wake_at = -1.0;
                            wake_up(
                                &mut SleepingEventData::default(),
                                &pl.ch.bed_type,
                                &mut pl.stats,
                                &mut pl.body.body_parts[NECK],
                                &mut pl.world.rand,
                            );
                        }
                    }
                    "nutrition" => pl.update_nutrition(),
                    "calc" => pl.calculate_stats()?,
                    "moodles" => pl.update_moodles()?,
                    "body" => pl.update_body()?,
                    _ => return Err(format!("run {r}")),
                }
            }
            if n <= 3 || n % every == 0 || n == ticks {
                let _ = write!(sb, "TICK {n}");
                for sec in &show {
                    match *sec {
                        "stats" => {
                            sb.push_str(" stats");
                            for st in ALL_STATS {
                                let _ = write!(sb, " {}", hx(pl.stats.get(st)));
                            }
                        }
                        "nut" => {
                            let nu = &pl.nutrition;
                            let _ = write!(
                                sb,
                                " nut {} {} {} {} {:x} {}{}{} {} {} {}",
                                hx(nu.calories),
                                hx(nu.proteins),
                                hx(nu.lipids),
                                hx(nu.carbohydrates),
                                nu.weight.to_bits(),
                                u8::from(nu.inc_weight),
                                u8::from(nu.inc_weight_lot),
                                u8::from(nu.dec_weight),
                                nu.updated_weight,
                                hx(nu.calories_max),
                                hx(nu.calories_min)
                            );
                        }
                        "moodles" => {
                            sb.push_str(" moodles");
                            for t in ALL_MOODLE_TYPES {
                                let m = &pl.moodles.moodles[t as usize];
                                let _ = write!(sb, " {}", m.level);
                                if matches!(
                                    t,
                                    zomboid_engine::zombie::scripting::objects::moodle_type::MoodleType::Hyperthermia
                                        | zomboid_engine::zombie::scripting::objects::moodle_type::MoodleType::Hypothermia
                                ) {
                                    let _ = write!(
                                        sb,
                                        "/{}{}{}",
                                        m.chevron_count,
                                        u8::from(m.chevron_is_up),
                                        m.chevron_color as u8
                                    );
                                }
                            }
                        }
                        "traits" => {
                            sb.push_str(" traits");
                            for t in &pl.ch.traits.known_traits {
                                let _ = write!(sb, " {t}");
                            }
                        }
                        "draws" => {
                            let _ = write!(sb, " draws={}", pl.world.rand.id());
                        }
                        "thermo" => {
                            let t = pl
                                .body
                                .thermoregulator
                                .as_mut()
                                .ok_or("no thermoregulator")?;
                            sb.push_str(" thermo");
                            for name in THERMO_FIELDS {
                                let _ = write!(sb, " {}", thermo_field(t, name)?.show());
                            }
                            for n in t.nodes.values_mut() {
                                sb.push_str(" |");
                                for name in NODE_FIELDS {
                                    let _ = write!(sb, " {}", node_field(n, name)?.show());
                                }
                            }
                        }
                        "parts" => {
                            sb.push_str(" parts");
                            let sev = pl.world.sandbox_int("InjurySeverity");
                            for part in &mut pl.body.body_parts {
                                let _ = write!(sb, " | {}", hx(part.get_pain(sev)));
                                for name in PART_FIELDS {
                                    let _ = write!(sb, " {}", part_field(part, name)?.show());
                                }
                            }
                        }
                        "worn" => {
                            sb.push_str(" worn");
                            for (name, w) in names.iter().zip(&pl.ch.worn.clothes) {
                                let (wet, last) = (hx(w.wetness), hx(w.last_wetness_update));
                                let _ = write!(sb, " | {name} {wet} {last} {}", w.condition);
                            }
                        }
                        "bodyst" => {
                            sb.push_str(" bodyst");
                            for name in BODY_FIELDS {
                                let _ = write!(sb, " {}", body_field(&mut pl.body, name)?.show());
                            }
                            sb.push_str(" |");
                            for name in CHAR_FIELDS {
                                let _ = write!(sb, " {}", char_field(&mut pl.ch, name)?.show());
                            }
                        }
                        "effects" => {
                            sb.push_str(" effects");
                            for name in EFFECT_FIELDS {
                                let _ = write!(sb, " {}", char_field(&mut pl.ch, name)?.show());
                            }
                        }
                        _ => return Err(format!("show {sec}")),
                    }
                }
                sb.push('\n');
            }
        }
    }
    Ok(sb)
}

/// The chunks 1034..=1035 x 1458..=1459 of the real map as ZombieProbe loads them, with their squares' properties.
pub fn zombie_chunks(root: &Path) -> Result<Vec<IsoChunk>, String> {
    zombie_chunks_alias(root).map(|(chunks, _, _)| chunks)
}

/// `zombie_chunks` with the world's tile property aliases (the squares' floor and slope tests need them).
pub fn zombie_chunks_alias(root: &Path) -> Result<ZombieMap, String> {
    zombie_chunks_blocks(root, &[(1034, 1458)])
}

pub type ZombieMap = (
    Vec<IsoChunk>,
    zomboid_engine::zombie::core::tile_property_alias_map::TilePropertyAliasMap,
    zomboid_engine::zombie::iso::sprite::iso_sprite_manager::IsoSpriteManager,
);

/// The chunks of the 2x2 blocks at those origins (each chunk once), loaded as ZombieProbe loads them.
pub fn zombie_chunks_blocks(root: &Path, blocks: &[(i32, i32)]) -> Result<ZombieMap, String> {
    let mut rand = RandAbstract::new(java::Random::new(12345));
    let alarm = AlarmSettings {
        last_stand: false,
        power_grid_exists: true,
        alarm: 1,
        alarm_decay: 1,
    };
    let mut world = IsoWorld::init(root, "Muldraugh, KY", &|_| false, &alarm, None, &mut rand)?;
    let mut chunks = Vec::new();
    {
        let IsoWorld {
            sprites,
            alias,
            tile_definitions,
            meta_grid,
            ..
        } = &mut world;
        let mut ctx = LoadContext {
            sprites,
            alias,
            glass_removed_window_sprite_map: &tile_definitions.glass_removed_window_sprite_map,
            smashed_window_sprite_map: &tile_definitions.smashed_window_sprite_map,
            meta_grid,
            rand: &mut rand,
            locked_houses: 6,
            missing_tiles: Vec::new(),
            lotpack_cache: None,
        };
        let mut wanted: Vec<(i32, i32)> = Vec::new();
        for &(bx, by) in blocks {
            for c in [(bx, by), (bx, by + 1), (bx + 1, by), (bx + 1, by + 1)] {
                if !wanted.contains(&c) {
                    wanted.push(c);
                }
            }
        }
        {
            for (wx, wy) in wanted {
                *ctx.rand = RandAbstract::new(java::Random::new(12345));
                let mut ch = IsoChunk::new(wx, wy);
                cell_loader::load_cell_binary_chunk(&mut ctx, wx, wy, &mut ch, &mut Vec::new());
                // ActionContextProbe.loadChunks: `ch.loadInWorldStreamerThread()` (the chunk is registered in the
                // ServerMap only afterwards, so no square sees a neighbouring chunk's squares)
                let rand = &mut *ctx.rand;
                ch.load_in_world_streamer_thread(
                    &*ctx.sprites,
                    &mut *ctx.meta_grid,
                    ctx.alias,
                    &mut |n| rand.next(n),
                );
                chunks.push(ch);
            }
        }
    }
    let IsoWorld { sprites, alias, .. } = world;
    Ok((chunks, alias, sprites))
}

pub struct ZombieGrid<'a>(std::collections::HashMap<(i32, i32, i32), &'a IsoGridSquare>);
impl<'a> ZombieGrid<'a> {
    pub fn new(chunks: &'a [IsoChunk]) -> Self {
        let mut m = std::collections::HashMap::new();
        for ch in chunks {
            for z in ch.get_min_level()..=ch.get_max_level() {
                for y in 0..8 {
                    for x in 0..8 {
                        if let Some(sq) = ch.get_grid_square(x, y, z) {
                            m.insert((sq.x, sq.y, sq.z), sq);
                        }
                    }
                }
            }
        }
        ZombieGrid(m)
    }
}
impl GetSquare for ZombieGrid<'_> {
    fn get_grid_square(&self, x: i32, y: i32, z: i32) -> Option<&IsoGridSquare> {
        self.0.get(&(x, y, z)).copied()
    }
}

/// ZombieProbe.tickPhase for the port: the zombie stands at (8280.5, 11670.5, 0), alone, and is updated `ticks` times.
pub fn zombie_ticks(
    sb: &mut String,
    z: &mut zomboid_engine::zombie::characters::iso_zombie::IsoZombie,
    world: &mut zomboid_engine::zombie::characters::iso_zombie::ZombieWorld,
    squares: &ZombieGrid,
    ticks: i32,
) -> Result<(), String> {
    use zomboid_engine::java::float_to_string as fl;
    z.place(8280.5, 11670.5, 0.0);
    let _ = writeln!(
        sb,
        "ENV raining={} multiplier={} thirty={}",
        world.raining,
        fl(world.multiplier),
        fl(world.thirty_fps_multiplier())
    );
    let _ = writeln!(
        sb,
        "PLACED x={} y={} z={} sqMoving=1",
        fl(z.character.moving.x),
        fl(z.character.moving.y),
        fl(z.character.moving.z)
    );
    let mut prev = world.rand.id();
    for n in 1..=ticks {
        z.tick(world, squares)?;
        let draws = world.rand.id();
        if draws - prev != 1 || n < 4 || n % 250 == 0 {
            let m = &z.character.moving;
            let _ = writeln!(
                sb,
                "TICK {n} x={} y={} z={} state={} timer={} repath={} tsf={} tsrts={} corpse={} idleTicks={} goal={} tgt={},{},{} draws={draws}",
                fl(m.x),
                fl(m.y),
                fl(m.z),
                z.current_state.map_or("null", |s| s.name()),
                fl(m.state_event_delay_timer),
                fl(z.allow_repath_delay),
                fl(z.time_since_seen_flesh),
                fl(z.time_since_respond_to_sound),
                fl(z.check_for_corpse_timer),
                z.idle_tick_count,
                z.path.goal.name(),
                fl(z.path.target_x),
                fl(z.path.target_y),
                fl(z.path.target_z)
            );
        }
        prev = draws;
    }
    let _ = writeln!(sb, "END ticks={ticks} draws={}", world.rand.id());
    Ok(())
}

pub fn hex(b: &[u8]) -> String {
    let mut s = String::with_capacity(b.len() * 2);
    for x in b {
        let _ = write!(s, "{x:02x}");
    }
    s
}

/// The clips of the human skeleton as one shared table.
pub fn animation_clips(
    fs: &zomboid_engine::zombie::zomboid_file_system::ZomboidFileSystem,
) -> Result<
    std::rc::Rc<
        zomboid_engine::zombie::core::skinnedmodel::animation::animation_clips::AnimationClips,
    >,
    String,
> {
    use zomboid_engine::zombie::core::skinnedmodel::animation::animation_clips::AnimationClips;
    let (clips, _dups) = AnimationClips::load(fs, "Human")?;
    Ok(std::rc::Rc::new(clips))
}

/// The OPTS line of ActionContextProbe: the debug options the animator reads, as the port assumes them (a build with
/// `Core.debug` false: every one at its default).
pub fn anim_options_line(sb: &mut String) {
    let _ = writeln!(
        sb,
        "OPTS debug=false earlyOut=1 noBlends=0 physicsHit=1 logStates=0 override=0"
    );
}

/// What luaload_after does after luagame's boot events: MenuDrawProbe's one frame, or MenuInputProbe's script.
#[derive(Clone, Copy)]
pub enum MenuFrame {
    Draw {
        ready: bool,
    },
    /// MenuInputProbe (`script` = MENUINPUT_SCRIPT, `last_dump` true) or MenuScreensProbe (a script file, frames with
    /// their own dump flag): x, y, left button, key, dump this frame.
    Input {
        script: &'static [(i32, i32, bool, usize, bool)],
        last_dump: bool,
    },
    /// UiScriptProbe: the text of its script file
    Script(&'static str),
    /// ClockDrawProbe: zombie.ui.Clock.render for the probe's scenarios
    Clock,
    /// A case's own output over the loaded menu (OverheadTextProbe, MoodlesUiProbe)
    Dump(
        fn(
            &std::rc::Rc<zomboid_engine::zombie::lua::exposer::JavaStatics>,
        ) -> Result<String, String>,
    ),
}

/// ClockDrawProbe's scenarios: size, 24 h, date format, celsius, time of day, day, month, digital, alarm set,
/// ringing, a clock player, the air temperature.
#[allow(clippy::type_complexity)]
const CLOCK_SCENARIOS: [(
    i32,
    bool,
    i32,
    bool,
    f32,
    i32,
    i32,
    bool,
    bool,
    bool,
    bool,
    f32,
); 9] = [
    (
        2, false, 1, true, 9.5, 12, 6, false, false, false, false, 0.0,
    ),
    (
        2, false, 2, true, 15.75, 0, 0, true, true, false, false, 0.0,
    ),
    (
        1, true, 1, true, 0.25, 30, 11, true, false, true, false, 0.0,
    ),
    (
        1, false, 1, true, 12.0, 4, 1, false, false, false, false, 0.0,
    ),
    (
        2, false, 1, true, 13.99, 5, 2, true, false, false, true, -3.5,
    ),
    (2, true, 2, false, 23.5, 8, 9, true, true, false, true, 21.3),
    (
        1, false, 1, false, 6.2, 17, 3, true, false, false, true, 35.0,
    ),
    (
        1, false, 1, true, 18.0, 27, 7, true, false, false, true, 104.2,
    ),
    (
        2, false, 1, true, 10.0, 1, 1, true, false, false, false, 0.0,
    ),
];

/// ClockDrawProbe: the Rust zombie::ui::clock::Clock for each scenario, the TextureDraws it queued.
fn clock_scenarios(
    lm: &zomboid_engine::zombie::lua::lua_manager::LuaManager,
) -> Result<String, String> {
    use zomboid_engine::zombie::ui::clock::{Clock, ClockEnv, ClockState, ClockTextures};
    let client = lm.statics.state.client.borrow();
    let c = client.as_ref().ok_or("no client startup")?;
    let mut textures = c.textures.borrow_mut();
    // the textures the clock asks for, loaded before the frame (ClockDrawProbe does the same by hand)
    for f in [
        "ClockLargeBackground",
        "ClockSmallBackground",
        "ClockDivideLarge",
        "ClockDivideMedium",
        "DateDivideMedium",
        "DateDivideSmall",
        "ClockDigitsMediumMinus",
        "ClockDigitsSmallMinus",
        "ClockDigitsMediumDot",
        "ClockDigitsSmallDot",
        "ClockDigitsMediumC",
        "ClockDigitsSmallC",
        "ClockDigitsMediumF",
        "ClockDigitsSmallF",
        "ClockDigitsMediumE",
        "ClockDigitsSmallE",
        "ClockAmLarge",
        "ClockAmMedium",
        "ClockPmLarge",
        "ClockPmMedium",
        "ClockAlarmLargeSet",
        "ClockAlarmMediumSet",
        "ClockAlarmLargeSound",
        "ClockAlarmMediumSound",
    ] {
        let _ = textures.get_shared_texture(&c.fs, Some(&format!("media/ui/ClockAssets/{f}.png")));
    }
    for sz in ["Large", "Medium", "Small"] {
        for d in 0..10 {
            let _ = textures.get_shared_texture(
                &c.fs,
                Some(&format!("media/ui/ClockAssets/ClockDigits{sz}{d}.png")),
            );
        }
    }
    textures.finish_loading();
    let mut sb = String::new();
    for (n, &(size, h24, fmt, celsius, time, day, month, digital, set, ringing, player, air)) in
        CLOCK_SCENARIOS.iter().enumerate()
    {
        let env = ClockEnv {
            option_clock_size: size,
            option_clock_24_hour: h24,
            option_clock_format: fmt,
            option_temperature_celsius: celsius,
            time_of_day: time,
            day,
            month,
            air_temperature: air,
        };
        let mut clock = Clock::for_screen(1280, size);
        clock.state = ClockState {
            visible: true,
            digital,
            is_alarm_set: set,
            is_alarm_ringing: ringing,
            has_clock_player: player,
        };
        let (from_ui, from_main) = {
            let sr = lm.statics.state.sprite_renderer.borrow();
            (
                sr.populating.state_ui.num_sprites,
                sr.populating.main.num_sprites,
            )
        };
        {
            let mut sr = lm.statics.state.sprite_renderer.borrow_mut();
            let mut tx = ClockTextures {
                textures: &mut textures,
                fs: &c.fs,
            };
            clock.render(&env, &mut tx, &mut sr);
        }
        let _ = writeln!(sb, "SCENARIO {n}");
        let sr = lm.statics.state.sprite_renderer.borrow();
        menudraw_dump_from(&mut sb, "ui", &sr.populating.state_ui, false, from_ui);
        menudraw_dump_from(&mut sb, "main", &sr.populating.main, false, from_main);
    }
    Ok(sb)
}

/// MenuDrawProbe.dump: one line per queued TextureDraw.
pub fn menudraw_dump(
    sb: &mut String,
    list: &str,
    s: &zomboid_engine::zombie::core::sprite_renderer::GenericSpriteRenderState,
    ready: bool,
) {
    menudraw_dump_from(sb, list, s, ready, 0);
}

/// `menudraw_dump` from the sprite `from` on (ClockDrawProbe prints what each scenario added).
pub fn menudraw_dump_from(
    sb: &mut String,
    list: &str,
    s: &zomboid_engine::zombie::core::sprite_renderer::GenericSpriteRenderState,
    ready: bool,
    from: usize,
) {
    for i in from..s.num_sprites {
        let d = &s.sprite[i];
        let name = d
            .tex
            .as_ref()
            .map_or("-".to_string(), |t| t.borrow().name.clone());
        let _ = write!(sb, "DRAW {list} {i} {} {name}", d.r#type.name());
        for f in [
            d.x0, d.x1, d.x2, d.x3, d.y0, d.y1, d.y2, d.y3, d.u0, d.u1, d.u2, d.u3, d.v0, d.v1,
            d.v2, d.v3,
        ] {
            let _ = write!(sb, " {:x}", f.to_bits());
        }
        for c in [d.col0, d.col1, d.col2, d.col3, d.a, d.b, d.c, d.d] {
            let _ = write!(sb, " {c:x}");
        }
        let _ = write!(sb, " {}", s.style[i].name());
        if ready {
            let path = d
                .tex
                .as_ref()
                .map_or("-".to_string(), |t| t.borrow().data_path.clone());
            let _ = write!(sb, " {path}");
        }
        sb.push('\n');
    }
}

/// luagame's clock, LuaGameProbe.CLOCK: the probe input that pins the wall clock the menu reads through
/// `Calendar.getInstance()` (LuaGameProbe.clock; the port's default zone is UTC already).
pub const LUAGAME_CLOCK: i64 = 1_764_163_925_123;

pub struct LuaGameFixedCalendar;

impl zomboid_engine::se::krka::kahlua::vm::object::JavaFunction for LuaGameFixedCalendar {
    fn call(
        &self,
        _thread: &mut zomboid_engine::se::krka::kahlua::vm::kahlua_thread::KahluaThread,
        frame: &zomboid_engine::se::krka::kahlua::vm::coroutine::FrameRef,
        _n: i32,
    ) -> Result<i32, zomboid_engine::se::krka::kahlua::vm::object::Throwable> {
        frame.push(zomboid_engine::zombie::lua::exposed_calendar::pz_calendar_at(LUAGAME_CLOCK))?;
        Ok(1)
    }
    fn java_to_string(&self) -> String {
        "LuaGameProbe$FixedCalendar".into()
    }
    /// LuaGameProbe.FixedCalendar's class
    fn class(&self) -> &'static zomboid_engine::se::krka::kahlua::vm::object::JavaClass {
        &LUAGAME_FIXED_CALENDAR_CLASS
    }
}

pub static LUAGAME_FIXED_CALENDAR_CLASS: zomboid_engine::se::krka::kahlua::vm::object::JavaClass =
    zomboid_engine::se::krka::kahlua::vm::object::JavaClass {
        name: "LuaGameProbe$FixedCalendar",
        superclass: Some(&zomboid_engine::se::krka::kahlua::vm::object::classes::OBJECT),
        interfaces: &[],
    };

/// LuaGameProbe.clock: `getInstance` in the global class table `PZCalendar` becomes LuaGameFixedCalendar.
fn luagame_clock(
    lm: &zomboid_engine::zombie::lua::lua_manager::LuaManager,
) -> Result<(), zomboid_engine::se::krka::kahlua::vm::object::Throwable> {
    use zomboid_engine::se::krka::kahlua::j2se::kahlua_table_impl::KahluaTableImpl;
    use zomboid_engine::se::krka::kahlua::vm::object::{Object, Throwable};
    let Object::Table(t) = KahluaTableImpl::rawget(&lm.env, &Object::str("PZCalendar"))? else {
        return Err(Throwable::runtime("no PZCalendar class table"));
    };
    KahluaTableImpl::rawset(
        &t,
        Object::str("getInstance"),
        Object::Function(std::rc::Rc::new(LuaGameFixedCalendar)),
    );
    Ok(())
}

/// LuaGameProbe.visual's line.
pub fn luagame_visual(lm: &zomboid_engine::zombie::lua::lua_manager::LuaManager) -> String {
    use zomboid_engine::se::krka::kahlua::j2se::kahlua_table_impl::KahluaTableImpl;
    use zomboid_engine::se::krka::kahlua::vm::object::Object;
    use zomboid_engine::zombie::core::immutable_color::ImmutableColor;
    let get = |t: &Object, k: &str| match t {
        Object::Table(t) => KahluaTableImpl::rawget(t, &Object::str(k)).unwrap_or(Object::Nil),
        _ => Object::Nil,
    };
    let ms = KahluaTableImpl::rawget(&lm.env, &Object::str("MainScreen")).unwrap_or(Object::Nil);
    let d = get(&get(&ms, "instance"), "desc");
    let desc = match &d {
        Object::Userdata(u) => {
            u.as_any()
                .downcast_ref::<zomboid_engine::zombie::lua::exposed_boot::SurvivorDescObject>()
        }
        _ => None,
    };
    let Some(desc) = desc else {
        return "VISUAL none".into();
    };
    let col = |c: Option<ImmutableColor>| match c {
        Some(c) => format!(
            "{:x},{:x},{:x},{:x}",
            c.r.to_bits(),
            c.g.to_bits(),
            c.b.to_bits(),
            c.a.to_bits()
        ),
        None => "null".into(),
    };
    let s = |o: &Option<String>| o.clone().unwrap_or_else(|| "null".into());
    let desc = desc.0.borrow();
    let v = &desc.human_visual;
    format!(
        "VISUAL {} {} {} {} {} {} {} {} {}",
        s(&v.hair_model),
        s(&v.beard_model),
        col(v.hair_color),
        col(v.beard_color),
        col(v.natural_hair_color),
        col(v.natural_beard_color),
        v.skin_texture,
        s(&v.skin_texture_name),
        lm.statics.state.outfit_rng.borrow().get_seed()
    )
}

pub fn luaload_after(
    root: &Path,
    cache_dir: &str,
    dirs: &[String],
    boot: bool,
    startup: Option<std::rc::Rc<zomboid_engine::zombie::game_window::ClientStartup>>,
    frame: Option<MenuFrame>,
) -> Result<String, String> {
    use std::collections::{HashMap, HashSet};
    use std::rc::Rc;
    use zomboid_engine::se::krka::kahlua::j2se::kahlua_table_impl::KahluaTableImpl;
    use zomboid_engine::se::krka::kahlua::vm::object::{Object, TableRef};
    use zomboid_engine::zombie::lua::exposer::JavaEnum;
    use zomboid_engine::zombie::lua::lua_manager::LuaManager;
    fn esc(sb: &mut String, s: &[u16]) {
        sb.push('"');
        for &c in s {
            if (0x20..0x7f).contains(&c) && c != u16::from(b'"') && c != u16::from(b'\\') {
                sb.push(char::from(c as u8));
            } else {
                let _ = write!(sb, "\\u{c:04x}");
            }
        }
        sb.push('"');
    }
    fn key(k: &Object) -> String {
        if let Object::String(s) = k {
            let mut b = String::new();
            esc(&mut b, s);
            return b;
        }
        value(k)
    }
    fn value(o: &Object) -> String {
        match o {
            Object::Nil => "nil".into(),
            Object::Boolean(b) => b.to_string(),
            Object::Number(d) => format!("d{:x}", d.to_bits()),
            Object::String(s) => {
                let mut b = String::from("s");
                esc(&mut b, s);
                b
            }
            Object::Closure(c) => {
                let f = c.prototype.filename.as_deref().unwrap_or("null");
                let f = f.find("/media/lua/").map_or(f, |i| &f[i + 1..]);
                format!(
                    "closure {f}:{}",
                    c.prototype.lines.first().copied().unwrap_or(-1)
                )
            }
            Object::Function(f) => format!("jfunction {}", f.class().name),
            Object::Coroutine(_) => "coroutine".into(),
            Object::Table(_) => "table".into(),
            Object::Userdata(u) => match u.as_any().downcast_ref::<JavaEnum>() {
                Some(e) => format!("userdata {}.{}", e.class.name, e.name),
                None => format!("userdata {}", u.class().name),
            },
        }
    }
    struct Dumper {
        sb: String,
        seen: HashMap<usize, String>,
        init_tables: HashMap<usize, String>,
        /// The closures printed so far, in the order first printed, with where (LuaLoadEnvProbe.closures).
        closures: Vec<(
            Rc<zomboid_engine::se::krka::kahlua::vm::lua_closure::LuaClosure>,
            String,
        )>,
        closure_index: HashSet<usize>,
    }
    fn addr(t: &TableRef) -> usize {
        Rc::as_ptr(t) as usize
    }
    impl Dumper {
        fn dump(&mut self, path: &str, v: &Object) {
            if let Object::Table(t) = v {
                if let Some(init) = self.init_tables.get(&addr(t)) {
                    let _ = writeln!(self.sb, "{path} = init {init}");
                    return;
                }
                if let Some(before) = self.seen.get(&addr(t)) {
                    let _ = writeln!(self.sb, "{path} = ref {before}");
                    return;
                }
                self.seen.insert(addr(t), path.to_string());
                let _ = writeln!(self.sb, "{path} = table");
                for (k, v) in KahluaTableImpl::iterate_snapshot(t) {
                    self.dump(&format!("{path}[{}]", key(&k)), &v);
                }
            } else {
                let _ = writeln!(self.sb, "{path} = {}", value(v));
                if let Object::Closure(c) = v {
                    self.closure(c, path);
                }
            }
        }
        fn closure(
            &mut self,
            c: &Rc<zomboid_engine::se::krka::kahlua::vm::lua_closure::LuaClosure>,
            path: &str,
        ) {
            if self.closure_index.insert(Rc::as_ptr(c) as usize) {
                self.closures.push((c.clone(), path.to_string()));
            }
        }
        /// LuaGameProbe.element: `<prefix> x y width height (raw bits) visible anchors(T L R B) alwaysOnTop capture
        /// scrollChildren scrollWithParent yScroll scrollHeight consumeMouseEvents wantKeyEvents wantExtraMouseEvents
        /// forceCursorVisible table`, then the element's table (`UITABLE <path>`, a ref when printed before).
        fn ui_element(
            &mut self,
            prefix: &str,
            path: &str,
            u: &Rc<dyn zomboid_engine::se::krka::kahlua::vm::object::Userdata>,
        ) {
            use zomboid_engine::zombie::ui::ui_element::ui_element;
            let Some(obj) = ui_element(u) else {
                let _ = writeln!(self.sb, "{prefix} {}", u.class().name);
                return;
            };
            let table = {
                let e = obj.0.borrow();
                let flag = |b: bool| if b { "1" } else { "0" };
                let _ = write!(
                    self.sb,
                    "{prefix} {:x} {:x} {:x} {:x} {} {}{}{}{} {} {} {} {} {:x} {} {}{}{}{} ",
                    e.x.to_bits(),
                    e.y.to_bits(),
                    e.width.to_bits(),
                    e.height.to_bits(),
                    flag(e.visible),
                    flag(e.anchor_top),
                    flag(e.anchor_left),
                    flag(e.anchor_right),
                    flag(e.anchor_bottom),
                    flag(e.always_on_top),
                    flag(e.capture),
                    flag(e.scroll_children),
                    flag(e.scroll_with_parent),
                    e.y_scroll.to_bits(),
                    e.scroll_height,
                    flag(e.consume_mouse_events),
                    flag(e.want_key_events),
                    flag(e.want_extra_mouse_events),
                    flag(e.force_cursor_visible),
                );
                e.table.clone()
            };
            let table = table.map_or(Object::Nil, Object::Table);
            let _ = writeln!(self.sb, "{}", value(&table));
            self.dump(&format!("UITABLE {path}"), &table);
        }
        /// LuaGameProbe.tree: the controls of `u`, depth first, as `UICHILD <depth> <path>`.
        fn ui_tree(
            &mut self,
            path: &str,
            u: &Rc<dyn zomboid_engine::se::krka::kahlua::vm::object::Userdata>,
            depth: usize,
        ) {
            use zomboid_engine::zombie::ui::ui_element::ui_element;
            let Some(obj) = ui_element(u) else {
                return;
            };
            let controls = obj.0.borrow().controls.clone();
            for (i, c) in controls.iter().enumerate() {
                let p = format!("{path}.{i}");
                self.ui_element(&format!("UICHILD {depth} {p}"), &p, c);
                self.ui_tree(&p, c, depth + 1);
            }
        }
        /// LuaGameProbe.ui: each element of one of UIManager's lists, then its controls.
        fn ui_list(
            &mut self,
            list: &str,
            items: &[Rc<dyn zomboid_engine::se::krka::kahlua::vm::object::Userdata>],
        ) {
            for (i, u) in items.iter().enumerate() {
                let p = format!("{list}[{i}]");
                self.ui_element(&format!("UI {list} {i}"), &p, u);
                self.ui_tree(&p, u, 1);
            }
        }
    }
    let game = startup.is_some();
    let mut lm = LuaManager::init_after(root, startup).map_err(|e| format!("init: {e:?}"))?;
    // the probe's ZomboidFileSystem.instance.setCacheDir(<scratch>)
    *lm.statics.cache_dir.borrow_mut() = Some(cache_dir.to_string());
    let env = lm.env.clone();
    let mut init_globals: Vec<(Object, Object)> = Vec::new();
    let mut init_keys: HashMap<usize, HashSet<String>> = HashMap::new();
    let mut d = Dumper {
        sb: String::new(),
        seen: HashMap::new(),
        init_tables: HashMap::new(),
        closures: Vec::new(),
        closure_index: HashSet::new(),
    };
    for (k, v) in KahluaTableImpl::iterate_snapshot(&env) {
        if let (Object::Table(t), Object::String(name)) = (&v, &k) {
            if !Rc::ptr_eq(t, &env) {
                let keys = KahluaTableImpl::iterate_snapshot(t)
                    .iter()
                    .map(|(k, _)| key(k))
                    .collect();
                init_keys.insert(addr(t), keys);
                d.init_tables
                    .insert(addr(t), String::from_utf16_lossy(name));
            }
        }
        init_globals.push((k, v));
    }
    d.init_tables.insert(addr(&env), "_G".into());
    let init_collections: HashMap<String, String> = luaload_static_collections(&env)
        .into_values()
        .map(|(name, v)| (name, static_collection_text(&v, &value).unwrap_or_default()))
        .collect();
    // GameWindow.initShared, after LuaManager.init (a no-op without a client's startup)
    zomboid_engine::zombie::lua::exposed_game::init_shared(&lm.statics)
        .map_err(|e| format!("initShared: {e}"))?;
    for dir in dirs {
        lm.load_dir_base(dir)
            .map_err(|e| format!("LoadDirBase {dir}: {e:?}"))?;
    }
    if game {
        luagame_clock(&lm).map_err(|e| format!("clock: {e:?}"))?;
    }
    let boot_state = if boot {
        Some(luaboot_events(&mut lm, &value).map_err(|e| format!("boot: {e:?}"))?)
    } else {
        None
    };
    if let Some(MenuFrame::Input { script, last_dump }) = frame {
        let env = lm.env.clone();
        let mut sb = String::new();
        // any wall clock far from 0 (the Java probe's is the machine's); only the 1100 ms steps matter
        let mut now: i64 = 1_800_000_000_000;
        for (i, &(x, y, left, key, dump)) in script.iter().enumerate() {
            lm.platform.current_time_millis.set(now);
            let mut down = [false; 8];
            down[0] = left;
            lm.statics.state.mouse.borrow_mut().set(x, y, down, now);
            let keys: &[usize] = if key != 0 { &[key] } else { &[] };
            lm.statics.state.keyboard.borrow_mut().set_state(keys);
            zomboid_engine::zombie::lua::ui_input::game_keyboard_update(
                &lm.statics,
                &env,
                &mut lm.thread,
            )
            .map_err(|e| format!("GameKeyboard.update: {e:?}"))?;
            zomboid_engine::zombie::lua::ui_input::ui_manager_update(
                &lm.statics,
                &env,
                &mut lm.thread,
                true,
            )
            .map_err(|e| format!("UIManager.update: {e:?}"))?;
            lm.statics
                .state
                .sprite_renderer
                .borrow_mut()
                .pre_populating();
            zomboid_engine::zombie::lua::exposed_ui::ui_manager_render(
                &lm.statics,
                &env,
                &mut lm.thread,
            )
            .map_err(|e| format!("UIManager.render: {e:?}"))?;
            let sr = lm.statics.state.sprite_renderer.borrow();
            let _ = writeln!(
                sb,
                "FRAME {i} {} {}",
                sr.populating.state_ui.num_sprites, sr.populating.main.num_sprites
            );
            if dump && std::env::var_os("PZ_MENU_SCREENS_DEBUG").is_some() {
                let src: Vec<u16> = MENU_SCREENS_DEBUG.encode_utf16().collect();
                let files = lm.platform.compile_files.borrow().clone();
                if let Ok(c) =
                    zomboid_engine::se::krka::kahlua::luaj::compiler::lua_compiler::loadstring(
                        &src,
                        Some("screens"),
                        env.clone(),
                        &files,
                    )
                {
                    let r = lm.thread.pcall_args(
                        &zomboid_engine::se::krka::kahlua::vm::object::Object::Closure(c),
                        &[],
                    );
                    if let Ok(r) = r {
                        let msg: Vec<String> =
                            r.iter().skip(1).map(|o| o.java_to_string()).collect();
                        eprintln!("SCREENS {i} {}", msg.join(" "));
                    }
                }
            }
            if dump {
                let _ = writeln!(sb, "DUMP {i}");
                menudraw_dump(&mut sb, "ui", &sr.populating.state_ui, false);
                menudraw_dump(&mut sb, "main", &sr.populating.main, false);
            }
            now += 1100;
        }
        if last_dump {
            let sr = lm.statics.state.sprite_renderer.borrow();
            menudraw_dump(&mut sb, "ui", &sr.populating.state_ui, false);
            menudraw_dump(&mut sb, "main", &sr.populating.main, false);
        }
        return Ok(sb);
    }
    if let Some(MenuFrame::Script(script)) = frame {
        return crate::cases::uiscript::play(&mut lm, script);
    }
    if let Some(MenuFrame::Clock) = frame {
        return clock_scenarios(&lm);
    }
    if let Some(MenuFrame::Dump(dump)) = frame {
        return dump(&lm.statics);
    }
    if let Some(MenuFrame::Draw { ready }) = frame {
        if ready {
            if let Some(c) = lm.statics.state.client.borrow().as_ref() {
                c.textures.borrow_mut().finish_loading();
            }
            let tm = zomboid_engine::zombie::lua::exposed_methods::singleton(
                &lm.statics,
                zomboid_engine::zombie::lua::exposer::class_named("zombie.ui.TextManager"),
            );
            if let zomboid_engine::se::krka::kahlua::vm::object::Object::Userdata(u) = tm {
                if let Some(t) = u
                    .as_any()
                    .downcast_ref::<zomboid_engine::zombie::lua::exposed_client::TextManagerObject>(
                ) {
                    t.0.borrow().init_char_images(root);
                }
            }
        }
        // UIManager.update's first lines (the rest reads the mouse, the keyboard and the wall clock)
        {
            let mut m = lm.statics.state.ui_manager.borrow_mut();
            let to_remove = std::mem::take(&mut m.to_remove);
            m.ui.retain(|u| !to_remove.iter().any(|r| Rc::ptr_eq(r, u)));
            let to_add = std::mem::take(&mut m.to_add);
            m.ui.extend(to_add);
        }
        let env = lm.env.clone();
        zomboid_engine::zombie::lua::exposed_ui::ui_manager_render(
            &lm.statics,
            &env,
            &mut lm.thread,
        )
        .map_err(|e| format!("UIManager.render: {e:?}"))?;
        let sr = lm.statics.state.sprite_renderer.borrow();
        let mut sb = String::new();
        menudraw_dump(&mut sb, "ui", &sr.populating.state_ui, ready);
        menudraw_dump(&mut sb, "main", &sr.populating.main, ready);
        return Ok(sb);
    }
    for line in &lm.loader.borrow().log {
        eprintln!("LOG {line}");
    }
    for f in &lm.loader.borrow().loaded {
        let i = f.find("/media/lua/").map_or(0, |i| i + 1);
        let _ = writeln!(d.sb, "LOADED {}", &f[i..]);
    }
    let mut globals: Vec<(String, Object)> = KahluaTableImpl::iterate_snapshot(&env)
        .into_iter()
        .map(|(k, _)| (key(&k), k))
        .collect();
    globals.sort_by(|a, b| a.0.encode_utf16().cmp(b.0.encode_utf16()));
    let init_value = |k: &Object| -> Option<Object> {
        init_globals
            .iter()
            .find(|(ik, _)| ik.same(k) || key(ik) == key(k))
            .map(|(_, v)| v.clone())
    };
    for (gk, k) in &globals {
        let Some(Object::Table(t)) = init_value(k) else {
            continue;
        };
        let now = KahluaTableImpl::rawget(&env, k).map_err(|e| format!("{e:?}"))?;
        let Object::Table(now) = now else {
            continue;
        };
        if !Rc::ptr_eq(&now, &t) || !init_keys.contains_key(&addr(&t)) {
            continue;
        }
        let had = &init_keys[&addr(&t)];
        let added: Vec<(Object, Object)> = KahluaTableImpl::iterate_snapshot(&t)
            .into_iter()
            .filter(|(k, _)| !had.contains(&key(k)))
            .collect();
        let name = d.init_tables.remove(&addr(&t)).unwrap_or_default();
        for (k2, v2) in added {
            d.dump(&format!("ADDED G[{gk}][{}]", key(&k2)), &v2);
        }
        d.init_tables.insert(addr(&t), name);
    }
    for (gk, k) in &globals {
        let v = KahluaTableImpl::rawget(&env, k).map_err(|e| format!("{e:?}"))?;
        if let Some(iv) = init_value(k) {
            if iv.same(&v) {
                continue;
            }
        }
        d.dump(&format!("G[{gk}]"), &v);
    }
    for e in lm.events.event_list.borrow().iter() {
        let callbacks = e.callbacks.borrow();
        if callbacks.is_empty() {
            continue;
        }
        let _ = writeln!(d.sb, "EVENT {} {}", e.name, callbacks.len());
        for (i, c) in callbacks.iter().enumerate() {
            let _ = writeln!(d.sb, "  {}", value(&Object::Closure(c.clone())));
            d.closure(c, &format!("EVENT {} {i}", e.name));
        }
    }
    luaload_java_state(&lm, &init_collections, &mut d.sb, &value);
    if let Some((boot_sb, tos)) = boot_state {
        d.sb.push_str(&boot_sb);
        luaboot_java_state(&lm, &tos, &mut d.sb, &value);
        // LuaBootProbe's upvalue section: each closure printed with upvalues, in the order first printed
        let mut n = 0;
        while n < d.closures.len() {
            let (c, path) = d.closures[n].clone();
            if !c.upvalues.is_empty() {
                let _ = writeln!(d.sb, "CLOSURE U{n} {path} {}", c.upvalues.len());
                for (j, u) in c.upvalues.iter().enumerate() {
                    let v = u.borrow().get_value();
                    d.dump(&format!("U{n}[{j}]"), &v);
                }
            }
            n += 1;
        }
        // LuaGameProbe's UI section: UIManager's pending lists, then the UI list
        if lm.statics.state.client.borrow().is_some() {
            let (to_add, to_remove, ui) = {
                let m = lm.statics.state.ui_manager.borrow();
                (m.to_add.clone(), m.to_remove.clone(), m.ui.clone())
            };
            // LuaGameProbe.keyNames: Keyboard's tables after Keyboard.create
            if let Some(c) = lm.statics.state.client.borrow().as_ref() {
                let kb = c.keyboard.borrow();
                for (i, n) in kb.names() {
                    let _ = writeln!(d.sb, "KEYNAME {i} {n}");
                }
                for (n, code) in kb.map_sorted() {
                    let _ = writeln!(d.sb, "KEYMAP {n} {code}");
                }
            }
            d.ui_list("toAdd", &to_add);
            d.ui_list("toRemove", &to_remove);
            d.ui_list("UI", &ui);
            // LuaGameProbe.visual: MainScreen.instance.desc's HumanVisual fields and OutfitRNG's seed
            let _ = writeln!(d.sb, "{}", luagame_visual(&lm));
        }
    }
    Ok(d.sb)
}

/// LuaBootProbe's steps after LoadDirBase on the port: ZomboidGlobals.Load, then the events the original fires on
/// its way to the main menu, each through Event.trigger; returns the BOOT lines and the TermsOfServiceState given
/// to OnGameStateEnter.
pub fn luaboot_events(
    lm: &mut zomboid_engine::zombie::lua::lua_manager::LuaManager,
    value: &dyn Fn(&zomboid_engine::se::krka::kahlua::vm::object::Object) -> String,
) -> Result<
    (
        String,
        std::rc::Rc<zomboid_engine::zombie::lua::exposed_boot::TermsOfServiceStateObject>,
    ),
    zomboid_engine::se::krka::kahlua::vm::object::Throwable,
> {
    use std::rc::Rc;
    use zomboid_engine::se::krka::kahlua::vm::object::Object;
    use zomboid_engine::zombie::lua::exposed_boot::TermsOfServiceStateObject;
    let mut sb = String::new();
    let mut fire = |lm: &mut zomboid_engine::zombie::lua::lua_manager::LuaManager,
                    name: &str,
                    params: &[Object]|
     -> Result<(), zomboid_engine::se::krka::kahlua::vm::object::Throwable> {
        let e = lm.events.add_event(name, &lm.env)?;
        let n = e.callbacks.borrow().len();
        let _ = writeln!(sb, "BOOT {name} {n}");
        for (c, r) in e.trigger(&mut lm.thread, params)? {
            let ok = matches!(r.first(), Some(Object::Boolean(true)));
            let _ = write!(sb, "  {} {ok}", value(&Object::Closure(c)));
            if !ok {
                let _ = write!(sb, " {}", value(r.get(1).unwrap_or(&Object::Nil)));
                // a debugging aid: the Lua stack trace of the failure, on stderr
                eprintln!(
                    "BOOT {name} failed:\n{}",
                    r.get(2).map(Object::java_to_string).unwrap_or_default()
                );
            }
            sb.push('\n');
        }
        Ok(())
    };
    // LuaBootProbe's debugging aid: LUABOOT_STOP=<event> stops after that event, =load before ZomboidGlobals.Load
    let stop = std::env::var("LUABOOT_STOP").unwrap_or_default();
    let tos = Rc::new(TermsOfServiceStateObject::default());
    if stop == "load" {
        return Ok((sb, tos));
    }
    lm.statics
        .state
        .zomboid_globals
        .borrow_mut()
        .load(&lm.env)?;
    fire(lm, "OnLoadSoundBanks", &[])?;
    if stop == "OnLoadSoundBanks" {
        return Ok((sb, tos));
    }
    // GameWindow.enter's steps before OnGameBoot, in a client whose startup ran (LuaGameProbe.enter)
    zomboid_engine::zombie::lua::exposed_game::enter(&lm.statics)
        .map_err(zomboid_engine::se::krka::kahlua::vm::object::Throwable::runtime)?;
    fire(lm, "OnGameBoot", &[])?;
    if stop == "OnGameBoot" {
        return Ok((sb, tos));
    }
    fire(lm, "OnGameStateEnter", &[Object::Userdata(tos.clone())])?;
    // the rest of TermsOfServiceState.enter
    zomboid_engine::zombie::game_states::terms_of_service_state::TermsOfServiceState::enter(
        &tos.0,
        || Ok(()),
    )
    .map_err(zomboid_engine::se::krka::kahlua::vm::object::Throwable::runtime)?;
    if stop == "OnGameStateEnter" {
        return Ok((sb, tos));
    }
    fire(lm, "OnMainMenuEnter", &[])?;
    Ok((sb, tos))
}

/// The rest of LuaBootProbe's report: ZomboidGlobals, ObservationFactory, SurvivorDesc's colours and the
/// TermsOfServiceState.
pub fn luaboot_java_state(
    lm: &zomboid_engine::zombie::lua::lua_manager::LuaManager,
    tos: &zomboid_engine::zombie::lua::exposed_boot::TermsOfServiceStateObject,
    sb: &mut String,
    value: &dyn Fn(&zomboid_engine::se::krka::kahlua::vm::object::Object) -> String,
) {
    let state = &lm.statics.state;
    for (name, bits) in state.zomboid_globals.borrow().fields() {
        let _ = writeln!(sb, "ZOMBOIDGLOBALS {name} {bits}");
    }
    use zomboid_engine::se::krka::kahlua::vm::object::Object;
    use zomboid_engine::zombie::lua::exposed_boot::{
        ColorObject, ImmutableColorObject, ObservationMapObject,
    };
    use zomboid_engine::zombie::lua::exposed_methods::ArrayListObject;
    let s = |t: &Option<String>| {
        t.as_deref()
            .map_or("nil".to_string(), |x| value(&Object::str(x)))
    };
    if let Object::Userdata(u) = lm.statics.field(
        "zombie.characters.traits.ObservationFactory",
        "observationMap",
    ) {
        if let Some(m) = u.as_any().downcast_ref::<ObservationMapObject>() {
            let m = m.0.borrow();
            // TreeMap<String, ...>: UTF-16 order (a null key would throw there; none is added)
            let mut keys: Vec<&Option<String>> = m.observation_map.keys().collect();
            keys.sort_by(|a, b| {
                let a: Vec<u16> = a.as_deref().unwrap_or("").encode_utf16().collect();
                let b: Vec<u16> = b.as_deref().unwrap_or("").encode_utf16().collect();
                a.cmp(&b)
            });
            for k in keys {
                let o = &m.observation_map[k];
                let me: Vec<String> = o.mutually_exclusive.iter().map(s).collect();
                let _ = writeln!(
                    sb,
                    "OBSERVATION {} {} {} {} [{}]",
                    s(k),
                    s(&o.trait_id),
                    s(&o.name),
                    s(&o.description),
                    me.join(",")
                );
            }
        }
    }
    let list = |field: &str| -> Vec<Object> {
        match lm.statics.field("zombie.characters.SurvivorDesc", field) {
            Object::Userdata(u) => u
                .as_any()
                .downcast_ref::<ArrayListObject>()
                .map(|l| l.0.borrow().clone())
                .unwrap_or_default(),
            _ => Vec::new(),
        }
    };
    for o in list("TrouserCommonColors") {
        if let Object::Userdata(u) = o {
            if let Some(c) = u.as_any().downcast_ref::<ColorObject>() {
                let c = *c.0.borrow();
                let _ = writeln!(
                    sb,
                    "TROUSERCOLOR {:x} {:x} {:x} {:x}",
                    c.r.to_bits(),
                    c.g.to_bits(),
                    c.b.to_bits(),
                    c.a.to_bits()
                );
            }
        }
    }
    for o in list("HairCommonColors") {
        if let Object::Userdata(u) = o {
            if let Some(c) = u.as_any().downcast_ref::<ImmutableColorObject>() {
                let c = c.0;
                let _ = writeln!(
                    sb,
                    "HAIRCOLOR {:x} {:x} {:x} {:x}",
                    c.r.to_bits(),
                    c.g.to_bits(),
                    c.b.to_bits(),
                    c.a.to_bits()
                );
            }
        }
    }
    if let Object::Userdata(u) = zomboid_engine::zombie::lua::exposed_methods::singleton(
        &lm.statics,
        zomboid_engine::zombie::lua::exposer::class_named("zombie.scripting.ScriptManager"),
    ) {
        if let Some(m) = u
            .as_any()
            .downcast_ref::<zomboid_engine::zombie::lua::exposed_methods::ScriptManagerObject>()
        {
            // TreeMap<String, Integer> of String.valueOf(tag)
            let mut tags: Vec<(Vec<u16>, String, usize)> = m
                .tag_to_item_map
                .borrow()
                .iter()
                .map(|(k, v)| {
                    let name = if k.is_nil() {
                        "null".to_string()
                    } else {
                        k.java_to_string()
                    };
                    let n = match v {
                        Object::Userdata(l) => l
                            .as_any()
                            .downcast_ref::<ArrayListObject>()
                            .map_or(0, |l| l.0.borrow().len()),
                        _ => 0,
                    };
                    (name.encode_utf16().collect(), name, n)
                })
                .collect();
            tags.sort_by(|a, b| a.0.cmp(&b.0));
            for (_, name, n) in tags {
                let _ = writeln!(sb, "ITEMSTAG {} {n}", value(&Object::str(&name)));
            }
        }
    }
    let t = *tos.0.borrow();
    let _ = writeln!(sb, "TOSSTATE {} {}", t.created, t.exit);
}

/// LuaLoadEnvProbe's text of a static collection: a list's elements, a map's size (the port's other maps are
/// opaque and never change, so they are left out on both sides of the comparison).
pub fn static_collection_text(
    v: &zomboid_engine::se::krka::kahlua::vm::object::Object,
    value: &dyn Fn(&zomboid_engine::se::krka::kahlua::vm::object::Object) -> String,
) -> Option<String> {
    use zomboid_engine::se::krka::kahlua::vm::object::Object;
    use zomboid_engine::zombie::lua::exposed_boot::ObservationMapObject;
    use zomboid_engine::zombie::lua::exposed_methods::ArrayListObject;
    let Object::Userdata(u) = v else { return None };
    if let Some(l) = u.as_any().downcast_ref::<ArrayListObject>() {
        return Some(format!(
            "[{}]",
            l.0.borrow().iter().map(value).collect::<Vec<_>>().join(",")
        ));
    }
    if let Some(m) = u
        .as_any()
        .downcast_ref::<zomboid_engine::zombie::lua::exposed_game::StartupMapObject>()
    {
        return Some(format!("size {}", m.size()));
    }
    u.as_any()
        .downcast_ref::<ObservationMapObject>()
        .map(|m| format!("size {}", m.0.borrow().observation_map.len()))
}

/// The ArrayLists (and the maps the port keeps) public static fields hold, by "<class>.<field>", from the statics
/// tables globals hold (LuaLoadEnvProbe.staticCollections).
pub fn luaload_static_collections(
    env: &zomboid_engine::se::krka::kahlua::vm::object::TableRef,
) -> std::collections::BTreeMap<
    Vec<u16>,
    (String, zomboid_engine::se::krka::kahlua::vm::object::Object),
> {
    use zomboid_engine::se::krka::kahlua::j2se::kahlua_table_impl::KahluaTableImpl;
    use zomboid_engine::se::krka::kahlua::vm::object::{ClassObject, Object};
    use zomboid_engine::zombie::lua::exposed_methods::ArrayListObject;
    let mut r = std::collections::BTreeMap::new();
    for (_, v) in KahluaTableImpl::iterate_snapshot(env) {
        let Object::Table(t) = v else { continue };
        let Ok(Object::Userdata(c)) = KahluaTableImpl::rawget(&t, &Object::str("class")) else {
            continue;
        };
        let Some(c) = c.as_any().downcast_ref::<ClassObject>() else {
            continue;
        };
        for (k, v) in KahluaTableImpl::iterate_snapshot(&t) {
            if let Object::Userdata(u) = &v {
                if u.as_any().is::<ArrayListObject>()
                    || u.as_any()
                        .is::<zomboid_engine::zombie::lua::exposed_boot::ObservationMapObject>()
                    || u.as_any()
                        .is::<zomboid_engine::zombie::lua::exposed_game::StartupMapObject>()
                {
                    let name = format!("{}.{}", c.0.name, k.java_to_string());
                    r.insert(name.encode_utf16().collect(), (name, v.clone()));
                }
            }
        }
    }
    r
}

/// LuaLoadEnvProbe.javaState on the port: the Java state the scripts filled while loading.
pub fn luaload_java_state(
    lm: &zomboid_engine::zombie::lua::lua_manager::LuaManager,
    init_collections: &std::collections::HashMap<String, String>,
    sb: &mut String,
    value: &dyn Fn(&zomboid_engine::se::krka::kahlua::vm::object::Object) -> String,
) {
    use std::collections::BTreeMap;
    use std::rc::Rc;
    use zomboid_engine::se::krka::kahlua::vm::object::Object;
    use zomboid_engine::zombie::lua::exposed_methods::{singleton, ArrayListObject};
    use zomboid_engine::zombie::lua::exposed_table::RANDOMIZED_WORLD_BASE_LISTS;
    use zomboid_engine::zombie::lua::exposed_world::{
        BentFencesObject, BrokenFencesObject, ContainerOverlaysObject, TileOverlaysObject,
        WorldGenUtilsObject,
    };
    use zomboid_engine::zombie::lua::exposer::class_named;
    let s = |t: &str| value(&Object::str(t));
    let opt = |t: &Option<String>| t.as_deref().map_or("nil".to_string(), s);
    let list = |l: &[String]| format!("[{}]", l.iter().map(|x| s(x)).collect::<Vec<_>>().join(","));
    let opt_list = |l: &Option<Vec<String>>| l.as_deref().map_or("nil".to_string(), list);
    let objects = |l: &ArrayListObject| {
        format!(
            "[{}]",
            l.0.borrow().iter().map(value).collect::<Vec<_>>().join(",")
        )
    };
    // TreeMap<String, V>: String.compareTo is UTF-16 order
    fn sorted<'a, V>(
        m: impl IntoIterator<Item = (&'a String, V)>,
    ) -> BTreeMap<Vec<u16>, (&'a String, V)> {
        m.into_iter()
            .map(|(k, v)| (k.encode_utf16().collect(), (k, v)))
            .collect()
    }
    let events = lm.events.event_list.borrow();
    let _ = write!(sb, "EVENTS {}", events.len());
    for e in events.iter() {
        let _ = write!(sb, " {}", e.name);
    }
    sb.push('\n');
    for (_, (name, v)) in luaload_static_collections(&lm.env) {
        if name.ends_with("Texture.nullTextures") {
            continue;
        }
        let Some(is) = static_collection_text(&v, value) else {
            continue;
        };
        if init_collections.get(&name) != Some(&is) {
            let _ = writeln!(sb, "STATIC {name} {is}");
        }
    }
    let state = &lm.statics.state;
    let map_objects = state.map_objects.borrow();
    for (which, m) in [
        ("onNew", &map_objects.on_new),
        ("onLoad", &map_objects.on_load),
    ] {
        for (_, (sprite, cb)) in sorted(m) {
            let _ = write!(sb, "MAPOBJECTS {which} {}", s(sprite));
            for (p, f) in cb.priority.iter().zip(&cb.functions) {
                let _ = write!(sb, " {p}={}", value(f));
            }
            sb.push('\n');
        }
    }
    let the = |class: &str| singleton(&lm.statics, class_named(class));
    let o = the("zombie.iso.TileOverlays");
    if let Object::Userdata(u) = &o {
        if let Some(to) = u.as_any().downcast_ref::<TileOverlaysObject>() {
            let to = to.0.borrow();
            for (_, (k, o)) in sorted(&to.overlay_map) {
                let _ = writeln!(sb, "TILEOVERLAY {} {}", s(k), s(&o.tile));
                for e in &o.entries {
                    let u = &e.usage;
                    let _ = writeln!(
                        sb,
                        "  {} {} {} {} {} {:x} {} {}",
                        opt(&e.room),
                        e.chance,
                        opt(&u.usage),
                        u.z_only,
                        u.z_greater_than,
                        u.alpha.to_bits(),
                        u.table_top,
                        list(&e.tiles)
                    );
                }
            }
            for (_, (k, v)) in sorted(&to.overlay_name_to_underlying_name) {
                let _ = writeln!(sb, "TILEUNDER {} {}", s(k), list(v));
            }
        }
    }
    let o = the("zombie.iso.ContainerOverlays");
    if let Object::Userdata(u) = &o {
        if let Some(co) = u.as_any().downcast_ref::<ContainerOverlaysObject>() {
            let co = co.0.borrow();
            for (_, (k, o)) in sorted(&co.overlay_map) {
                let _ = writeln!(sb, "CONTAINEROVERLAY {} {}", s(k), s(&o.name));
                for e in &o.entries {
                    let _ = writeln!(
                        sb,
                        "  {} {} {}",
                        opt(&e.room),
                        opt(&e.many_items),
                        opt(&e.few_items)
                    );
                }
            }
            for (_, (k, v)) in sorted(&co.overlay_name_to_underlying_name) {
                let _ = writeln!(sb, "CONTAINERUNDER {} {}", s(k), list(v));
            }
        }
    }
    let o = the("zombie.iso.BentFences");
    if let Object::Userdata(u) = &o {
        if let Some(bf) = u.as_any().downcast_ref::<BentFencesObject>() {
            let bf = bf.0.borrow();
            for (i, e) in bf.entries.iter().enumerate() {
                let _ = writeln!(
                    sb,
                    "BENTFENCE {i} {} {} {} {} {} {} {}",
                    e.dir.name(),
                    e.health,
                    e.length,
                    e.collapsed_offset,
                    e.collapsed_size_x,
                    e.collapsed_size_y,
                    e.do_smash
                );
                let stages: BTreeMap<i32, &Vec<String>> =
                    e.stages.iter().map(|(k, v)| (*k, v)).collect();
                for (k, v) in stages {
                    let _ = writeln!(sb, "  stage {k} {}", list(v));
                }
                let _ = writeln!(sb, "  collapsed {}", list(&e.collapsed));
                let _ = writeln!(sb, "  debris {}", list(&e.debris));
            }
            let set = |h: &std::collections::HashSet<String>| {
                let v: Vec<String> = sorted(h.iter().map(|x| (x, ())))
                    .into_values()
                    .map(|(x, _)| x.clone())
                    .collect();
                list(&v)
            };
            let _ = writeln!(sb, "BENTCOLLAPSED {}", set(&bf.collapsed_tiles));
            let _ = writeln!(sb, "BENTDEBRIS {}", set(&bf.debris_tiles));
            for (_, (k, v)) in sorted(&bf.fence_map) {
                let _ = write!(sb, "BENTMAP {}", s(k));
                for e in v {
                    let n = bf
                        .entries
                        .iter()
                        .rposition(|x| Rc::ptr_eq(x, e))
                        .map_or(-1, |i| i as i64);
                    let _ = write!(sb, " {n}");
                }
                sb.push('\n');
            }
        }
    }
    let o = the("zombie.iso.BrokenFences");
    if let Object::Userdata(u) = &o {
        if let Some(brf) = u.as_any().downcast_ref::<BrokenFencesObject>() {
            let brf = brf.0.borrow();
            let unbroken = sorted(&brf.unbroken_map);
            for (k, t) in unbroken.values() {
                let t = t.borrow();
                let _ = write!(sb, "BROKENTILE {}", s(k));
                for l in [
                    &t.self_,
                    &t.left,
                    &t.right,
                    &t.debris_n,
                    &t.debris_s,
                    &t.debris_w,
                    &t.debris_e,
                ] {
                    let _ = write!(sb, " {}", opt_list(l));
                }
                sb.push('\n');
            }
            for (which, m) in [
                ("brokenLeftMap", &brf.broken_left_map),
                ("brokenRightMap", &brf.broken_right_map),
                ("allMap", &brf.all_map),
            ] {
                for (_, (k, t)) in sorted(m) {
                    let label = unbroken
                        .values()
                        .find(|(_, u)| Rc::ptr_eq(u, t))
                        .map_or("orphan".to_string(), |(uk, _)| s(uk));
                    let _ = writeln!(sb, "BROKENMAP {which} {} {label}", s(k));
                }
            }
        }
    }
    let mut lists: Vec<&str> = RANDOMIZED_WORLD_BASE_LISTS.to_vec();
    lists.sort_by(|a, b| a.encode_utf16().cmp(b.encode_utf16()));
    let clutter = state.clutter.borrow();
    for f in lists {
        let l = match clutter.get(f) {
            Some(Object::Userdata(u)) => u
                .as_any()
                .downcast_ref::<ArrayListObject>()
                .map_or("[]".to_string(), &objects),
            _ => "[]".to_string(),
        };
        let _ = writeln!(sb, "CLUTTER {f} {l}");
    }
    let o = the("zombie.iso.worldgen.WorldGenUtils");
    let files = match &o {
        Object::Userdata(u) => u
            .as_any()
            .downcast_ref::<WorldGenUtilsObject>()
            .map_or_else(Vec::new, |w| w.0.borrow().files.clone()),
        _ => Vec::new(),
    };
    let _ = writeln!(sb, "WORLDGENFILES {}", list(&files));
    let _ = writeln!(sb, "SGLOBALSYSTEMS 0");
    luaload_client_state(lm, sb, &s);
}

/// The client part of LuaLoadEnvProbe.javaState: the music configs, the controller bindings, the loaded binding
/// sets.
pub fn luaload_client_state(
    lm: &zomboid_engine::zombie::lua::lua_manager::LuaManager,
    sb: &mut String,
    s: &dyn Fn(&str) -> String,
) {
    use std::rc::Rc;
    use zomboid_engine::se::krka::kahlua::vm::object::Object;
    use zomboid_engine::zombie::characters::character_joypad_axis2d_binding as axis2d;
    use zomboid_engine::zombie::characters::character_joypad_button_binding::{
        IsDownBinding, CONSTANTS,
    };
    use zomboid_engine::zombie::lua::exposed_client::{
        MusicIntensityConfigObject, MusicThreatConfigObject,
    };
    // TreeMap<String, V>: String.compareTo is UTF-16 order
    fn sorted<'a, V>(
        m: impl IntoIterator<Item = (&'a String, V)>,
    ) -> std::collections::BTreeMap<Vec<u16>, (&'a String, V)> {
        m.into_iter()
            .map(|(k, v)| (k.encode_utf16().collect(), (k, v)))
            .collect()
    }
    let made = |class: &str| match lm.statics.singleton_if_made(class) {
        Some(Object::Userdata(u)) => Some(u),
        _ => None,
    };
    match made("zombie.audio.MusicIntensityConfig") {
        None => sb.push_str("MUSICINTENSITY nil\n"),
        Some(u) => {
            if let Some(o) = u.as_any().downcast_ref::<MusicIntensityConfigObject>() {
                let c = o.0.borrow();
                let _ = writeln!(sb, "MUSICINTENSITY {}", c.events.len());
                for e in &c.events {
                    let _ = writeln!(
                        sb,
                        "  {} {:x} {} {}",
                        s(&e.id),
                        e.intensity.to_bits(),
                        e.duration,
                        e.multiple
                    );
                }
                for (_, (k, e)) in sorted(&c.event_by_id) {
                    let i = c
                        .events
                        .iter()
                        .position(|x| Rc::ptr_eq(x, e))
                        .map_or(-1, |i| i as i64);
                    let _ = writeln!(sb, "MUSICINTENSITYID {} {i}", s(k));
                }
            }
        }
    }
    match made("zombie.audio.MusicThreatConfig") {
        None => sb.push_str("MUSICTHREAT nil\n"),
        Some(u) => {
            if let Some(o) = u.as_any().downcast_ref::<MusicThreatConfigObject>() {
                let c = o.0.borrow();
                let _ = writeln!(sb, "MUSICTHREAT {}", c.status_list.len());
                for st in &c.status_list {
                    let _ = writeln!(
                        sb,
                        "  {} {:x} {:x}",
                        s(&st.id),
                        st.intensity.to_bits(),
                        st.intensity_override.get().to_bits()
                    );
                }
                for (_, (k, st)) in sorted(&c.status_by_id) {
                    let i = c
                        .status_list
                        .iter()
                        .position(|x| Rc::ptr_eq(x, st))
                        .map_or(-1, |i| i as i64);
                    let _ = writeln!(sb, "MUSICTHREATID {} {i}", s(k));
                }
            }
        }
    }
    let b = lm.statics.state.input_bindings.borrow();
    let name = |n: Option<&str>| n.unwrap_or("nil").to_string();
    for (i, (n, _)) in CONSTANTS.iter().enumerate() {
        let d = match b.button_bindings.binding[i] {
            None => "nil".to_string(),
            Some(IsDownBinding::JoypadButton(x)) => format!("button {}", name(x)),
            Some(IsDownBinding::Axis1dMinMax { axis1d, min, max }) => {
                format!(
                    "axis1d {} {:x} {:x}",
                    name(axis1d),
                    min.to_bits(),
                    max.to_bits()
                )
            }
            Some(IsDownBinding::Axis2dMinMax { axis2d, min, max }) => {
                format!(
                    "axis2d {} {:x} {:x}",
                    name(axis2d),
                    min.to_bits(),
                    max.to_bits()
                )
            }
        };
        let _ = writeln!(sb, "JOYPADBUTTONBINDING {n} {d}");
    }
    for (i, (n, _)) in axis2d::CONSTANTS.iter().enumerate() {
        let _ = writeln!(
            sb,
            "JOYPADAXISBINDING {n} {}",
            name(b.axis2d_bindings.binding[i])
        );
    }
    match &b.loaded_binding_sets {
        None => sb.push_str("INPUTBINDINGSETS nil\n"),
        Some(sets) => {
            let names: Vec<String> = sets.iter().map(|x| s(&x.name)).collect();
            let _ = writeln!(sb, "INPUTBINDINGSETS [{}]", names.join(","));
        }
    }
}

/// TranslatorProbe's output for the port: `zombie.core.Translator` over the game folder, driven by the same command
/// file (see the probe's header). The scratch dir is unused: `json` texts go straight to the part of
/// `tryFillMapFromFile` after its `File.exists` (the probe writes them as files first).
pub fn translator(root: &Path, commands: &Path) -> Result<String, String> {
    use std::collections::HashMap;
    use zomboid_engine::java_formatter::FormatArg;
    use zomboid_engine::zombie::core::translator::{self, Translator, BY_NAME};

    fn esc(s: &str) -> String {
        let mut b = String::from("\"");
        for c in s.encode_utf16() {
            if (0x20..0x7f).contains(&c) && c != 0x22 && c != 0x5c {
                b.push(c as u8 as char);
            } else {
                let _ = write!(b, "\\u{c:04x}");
            }
        }
        b.push('"');
        b
    }
    fn esc_opt(s: Option<&str>) -> String {
        s.map_or_else(|| "null".to_string(), esc)
    }
    // the command file's escapes, as bytes (\xHH a raw byte, the rest UTF-8; \u a UTF-16 unit in 3-byte form)
    fn unescape(s: &str) -> Vec<u8> {
        let mut out = Vec::new();
        let mut it = s.chars();
        while let Some(c) = it.next() {
            if c != '\\' {
                let mut buf = [0u8; 4];
                out.extend_from_slice(c.encode_utf8(&mut buf).as_bytes());
                continue;
            }
            match it.next() {
                Some('n') => out.push(b'\n'),
                Some('t') => out.push(b'\t'),
                Some('r') => out.push(b'\r'),
                Some('\\') => out.push(b'\\'),
                Some('x') => {
                    let h: String = it.by_ref().take(2).collect();
                    out.push(u8::from_str_radix(&h, 16).unwrap_or(0));
                }
                Some('u') => {
                    let h: String = it.by_ref().take(4).collect();
                    let u = u32::from_str_radix(&h, 16).unwrap_or(0);
                    if u < 0x80 {
                        out.push(u as u8);
                    } else if u < 0x800 {
                        out.extend_from_slice(&[0xc0 | (u >> 6) as u8, 0x80 | (u & 0x3f) as u8]);
                    } else {
                        out.extend_from_slice(&[
                            0xe0 | (u >> 12) as u8,
                            0x80 | ((u >> 6) & 0x3f) as u8,
                            0x80 | (u & 0x3f) as u8,
                        ]);
                    }
                }
                Some(e) => {
                    out.push(b'\\');
                    let mut buf = [0u8; 4];
                    out.extend_from_slice(e.encode_utf8(&mut buf).as_bytes());
                }
                None => out.push(b'\\'),
            }
        }
        out
    }
    fn text(field: &str) -> String {
        String::from_utf8_lossy(&unescape(field)).into_owned()
    }
    fn arg(a: &str) -> Result<FormatArg, String> {
        if a == "n" {
            return Ok(FormatArg::Null);
        }
        let v = text(a.get(2..).unwrap_or(""));
        match a.as_bytes().first() {
            Some(b's') => Ok(FormatArg::Str(v)),
            Some(b'd') => java::parse_double(&v)
                .map(FormatArg::Double)
                .ok_or_else(|| format!("bad double {v}")),
            Some(b'b') => Ok(FormatArg::Bool(java::equals_ignore_case(&v, "true"))),
            _ => Err(format!("bad argument {a}")),
        }
    }
    fn arg_text(o: &FormatArg) -> String {
        match o {
            FormatArg::Null => "n".into(),
            FormatArg::Double(d) => format!("d:{:x}", d.to_bits()),
            FormatArg::Bool(b) => format!("b:{b}"),
            FormatArg::Str(s) => format!("s:{}", esc(s)),
            FormatArg::Object { .. } => "?".into(),
        }
    }
    fn fnv(mut h: u64, line: &str) -> u64 {
        for &x in line.as_bytes() {
            h ^= u64::from(x);
            h = h.wrapping_mul(0x100000001b3);
        }
        h
    }
    fn sorted(map: &HashMap<String, String>) -> Vec<(&String, &String)> {
        let mut v: Vec<_> = map.iter().collect();
        v.sort_by(|a, b| java::string_compare_to(a.0, b.0));
        v
    }
    fn dump_map(sb: &mut String, name: &str, map: &HashMap<String, String>, full: bool) {
        let entries = sorted(map);
        if full {
            let _ = writeln!(sb, "MAP {name} {}", entries.len());
            for (k, v) in &entries {
                let _ = writeln!(sb, "{} = {}", esc(k), esc(v));
            }
        } else {
            let mut h: u64 = 0xcbf29ce484222325;
            for (k, v) in &entries {
                h = fnv(h, &format!("{} = {}\n", esc(k), esc(v)));
            }
            let _ = writeln!(sb, "MAP {name} {} {h:016x}", entries.len());
        }
    }
    fn call(t: &mut Translator, method: &str, a: &[String]) -> Result<String, String> {
        let s0 = a.first().map(|f| text(f)).unwrap_or_default();
        let r: Result<Option<String>, String> = match method {
            "getText" | "getTextOrNull" => {
                let args = a[1..]
                    .iter()
                    .map(|x| arg(x))
                    .collect::<Result<Vec<_>, _>>()?;
                let r = if method == "getText" {
                    t.get_text(&s0, &args).map(Some)
                } else {
                    t.get_text_or_null(&s0, &args)
                };
                // a formatting the port does not print stops the dump (it would differ anyway)
                return r.map(|v| esc_opt(v.as_deref()));
            }
            "getDisplayItemName" => Ok(Some(t.get_display_item_name(&s0))),
            "getItemNameFromFullType" => t.get_item_name_from_full_type(&s0, None).map(Some),
            "getItemEvolvedRecipeName" => t.get_item_evolved_recipe_name(&s0, None).map(Some),
            "setDefaultItemEvolvedRecipeName" => t
                .set_default_item_evolved_recipe_name(&s0, &text(&a[1]))
                .map(|()| Some("(void)".to_string())),
            "getMoveableDisplayName" => Ok(Some(t.get_moveable_display_name(&s0))),
            "getMoveableDisplayNameOrNull" => Ok(t.get_moveable_display_name_or_null(&s0)),
            "getRecipeName" => Ok(Some(t.get_recipe_name(&s0))),
            "getRecipeGroupName" => Ok(Some(t.get_recipe_group_name(&s0))),
            "getTextMediaEN" => Ok(Some(t.get_text_media_en(&s0))),
            "getAttributeText" => Ok(t.get_attribute_text(&s0, false)),
            "getAttributeTextOrNull" => Ok(t.get_attribute_text(&s0, true)),
            "getFluidText" => Ok(Some(t.get_fluid_text(&s0))),
            "getEntityText" => Ok(Some(t.get_entity_text(&s0))),
            "getMapLabelText" => Ok(Some(t.get_map_label_text(&s0))),
            _ => return Err(format!("unknown method {method}")),
        };
        Ok(match r {
            Ok(v) => esc_opt(v.as_deref()),
            Err(e) => format!("ERROR {e}"),
        })
    }
    fn call_text(method: &str, a: &[String]) -> Result<String, String> {
        let mut b = format!("CALL {method}(");
        for (i, f) in a.iter().enumerate() {
            if i > 0 {
                b.push_str(", ");
            }
            if i == 0 || !method.starts_with("getText") {
                b.push_str(&esc(&text(f)));
            } else {
                b.push_str(&arg_text(&arg(f)?));
            }
        }
        b.push(')');
        Ok(b)
    }

    let mut t = Translator::new(root);
    t.languages.init(root);
    let mut sb = String::new();
    let mut langs = t.languages.languages.clone();
    langs.sort_by(|a, b| java::string_compare_to(&a.name, &b.name));
    let _ = writeln!(sb, "LANGUAGES {}", langs.len());
    for l in &langs {
        let _ = writeln!(
            sb,
            "LANG {} {} {} {}",
            l.name,
            esc_opt(l.text.as_deref()),
            esc_opt(l.base.as_deref()),
            l.azerty
        );
    }
    let _ = writeln!(sb, "DEFAULT {}", t.languages.get_default_language().name);

    let file =
        std::fs::read_to_string(commands).map_err(|e| format!("{}: {e}", commands.display()))?;
    let mut calls: Vec<Vec<String>> = Vec::new();
    for line in file.lines() {
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let mut f: Vec<String> = line.split('\t').map(str::to_string).collect();
        let cmd = f.remove(0);
        match cmd.as_str() {
            "userlang" => {
                t.user_language = text(&f[0]);
                let _ = writeln!(sb, "USERLANG {}", esc(&text(&f[0])));
            }
            "call" => calls.push(f),
            "load" => {
                let option = if f[0] == "_" {
                    String::new()
                } else {
                    text(&f[0])
                };
                let full = f[1] == "full";
                t.option_language_name = option.clone();
                let _ = writeln!(sb, "LOAD {}", esc(&option));
                if let Err(e) = t.load_files() {
                    let _ = writeln!(sb, "ERROR {}", e.cause.java_text());
                    continue;
                }
                let _ = writeln!(sb, "LANGUAGE {}", t.get_language().name);
                let mut stack = String::from("STACK");
                for l in t.for_language_stack() {
                    let _ = write!(stack, " {}", l.name);
                }
                let _ = writeln!(sb, "{stack}");
                for name in BY_NAME {
                    dump_map(&mut sb, name, t.map(name).ok_or("no map")?, full);
                }
                dump_map(&mut sb, "Recorded_Media_EN", &t.recorded_media_en, full);
                for c in &calls {
                    let args = &c[1..];
                    let _ = writeln!(
                        sb,
                        "{} = {}",
                        call_text(&c[0], args)?,
                        call(&mut t, &c[0], args)?
                    );
                }
                let mut missing: Vec<&String> = t.missing.iter().collect();
                missing.sort_by(|a, b| java::string_compare_to(a, b));
                let _ = writeln!(sb, "MISSING {}", missing.len());
                for m in missing {
                    let _ = writeln!(sb, "  {}", esc(m));
                }
                let br = sorted(&t.br_replacements);
                let _ = writeln!(sb, "BR {}", br.len());
                for (k, v) in br {
                    let _ = writeln!(sb, "  {} = {}", esc(k), esc(v));
                }
            }
            "fmt" => {
                let template = text(&f[0]);
                let mut args = f.clone();
                t.get_ui().insert("UI_Probe".into(), template.clone());
                args[0] = "UI_Probe".into();
                let _ = writeln!(sb, "FMT {}", esc(&template));
                for m in ["getText", "getTextOrNull"] {
                    let _ = writeln!(
                        sb,
                        "  {} = {}",
                        call_text(m, &args)?,
                        call(&mut t, m, &args)?
                    );
                }
                args[0] = f[0].clone();
                let _ = writeln!(
                    sb,
                    "  {} = {}",
                    call_text("getText", &args)?,
                    call(&mut t, "getText", &args)?
                );
                t.get_ui().remove("UI_Probe");
            }
            "json" => {
                let id = &f[0];
                let mut map = HashMap::new();
                let mut result = None;
                for field in &f[1..] {
                    if let Err(e) = translator::fill_map_from_bytes(&unescape(field), &mut map) {
                        result = Some(format!("ERROR {}", e.java_text()));
                        break;
                    }
                }
                match result {
                    Some(r) => {
                        let _ = writeln!(sb, "JSON {id} {r}");
                    }
                    None => {
                        let _ = writeln!(sb, "JSON {id} ok {}", map.len());
                        for (k, v) in sorted(&map) {
                            let _ = writeln!(sb, "  {} = {}", esc(k), esc(v));
                        }
                    }
                }
            }
            _ => return Err(format!("unknown command {cmd}")),
        }
    }
    Ok(sb)
}

/// The map's lot headers loaded as `lotheaders` loads them (IsoMetaGrid.MetaGridLoaderThread.loadCell, x then y), for
/// the headers' tile names and for the bytes the reader consumes.
pub fn load_all_headers(
    root: &Path,
    dir: &str,
    mut each: impl FnMut(&IsoMetaGrid, i32, i32, usize, usize),
) -> Result<(), String> {
    let media = root.join("media");
    let mut g = IsoMetaGrid::default();
    g.create_step1(&media, &[dir.to_string()], NO_WORLD_GEN)?;
    let (x1, y1, x2, y2) = (
        g.map_files[0].min_x,
        g.map_files[0].min_y,
        g.map_files[0].max_x,
        g.map_files[0].max_y,
    );
    for x in x1..=x2 {
        for y in y1..=y2 {
            if !g.map_files[0].has_cell(x, y) {
                continue;
            }
            let path = g.map_files[0]
                .get_lot_header(x, y)
                .ok_or("header missing")?
                .absolute_file_path
                .clone();
            let data = std::fs::read(&path).map_err(|e| e.to_string())?;
            let consumed = g
                .load_cell(0, &data, x, y, &mut |_| 1, &[])
                .map_err(|e| format!("{}: {e}", path.display()))?;
            each(&g, x, y, consumed, data.len());
        }
    }
    Ok(())
}

/// Diagnostic only (PZ_MENU_SCREENS_DEBUG): the visible MainScreen children and top-level UI elements.
const MENU_SCREENS_DEBUG: &str = "local out = {}
local m = MainScreen.instance
if m then for k, v in pairs(m) do
  if type(v) == 'table' and v.javaObject and v.isReallyVisible and v:isReallyVisible() then out[#out + 1] = k .. '@' .. v:getAbsoluteX() .. ',' .. v:getAbsoluteY() .. '+' .. v:getWidth() .. 'x' .. v:getHeight() end
end end
local ui = UIManager.getUI()
for j = 0, ui:size() - 1 do
  local t = ui:get(j):getTable()
  out[#out + 1] = 'UI:' .. tostring(t and t.Type or ui:get(j))
end
error(table.concat(out, ','))";
