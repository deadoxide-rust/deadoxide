//! `pz-dump zextents <root> <cases>` and `pz-dump vehload <root> <save> <scratch db>`: the port's
//! IsoChunkMap.calculateZExtentsForChunkMap (with IsoCell.setCacheChunk) and
//! VehiclesDB2.loadChunk, printed as tests/original_probe/ZExtentsProbe.java and VehicleLoadProbe.java print the
//! original's.
use std::fmt::Write as _;
use std::path::Path;

use zomboid_engine::zombie::iso::iso_cell::IsoCell;
use zomboid_engine::zombie::iso::iso_chunk::IsoChunk;
use zomboid_engine::zombie::iso::iso_chunk_map::{ChunkStatics, IsoChunkMap};
use zomboid_engine::zombie::vehicles::vehicles_db2::{SqlStore, VehiclesDb2};

fn num(s: &str) -> Result<i32, String> {
    s.parse().map_err(|e| format!("{s}: {e}"))
}

pub fn zextents(cases: &Path) -> Result<String, String> {
    let text = std::fs::read_to_string(cases).map_err(|e| format!("{}: {e}", cases.display()))?;
    let mut out = String::new();
    let mut st = ChunkStatics::default();
    let mut last = None;
    let mut n = 0;
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let t: Vec<&str> = line.split_whitespace().collect();
        let array_width = num(t[0])?;
        st.chunk_grid_width = num(t[1])?;
        // a map whose arrays are array_width² long, as the probe allocates them
        let saved = st.chunk_grid_width;
        st.chunk_grid_width = array_width;
        let mut map = IsoChunkMap::new(&st);
        st.chunk_grid_width = saved;
        map.read_buffer_a = t[2] == "1";
        map.max_height = num(t[3])?;
        map.min_height = num(t[4])?;
        for c in &t[5..] {
            let c: Vec<&str> = c.split(':').collect();
            let mut chunk = IsoChunk::new(0, 0);
            chunk.set_min_max_level(num(c[2])?, num(c[3])?);
            st.chunks.push(chunk);
            let h = st.chunks.len() - 1;
            let i = num(c[1])? as usize;
            if c[0] == "a" {
                map.chunks_swap_a[i] = Some(h);
            } else {
                map.chunks_swap_b[i] = Some(h);
            }
            last = Some(h);
        }
        let _ = write!(out, "case {n}");
        n += 1;
        if let Err(e) = map.calculate_z_extents_for_chunk_map(&st) {
            let _ = write!(out, " exception {e}");
        }
        let _ = writeln!(out, " max={} min={}", map.max_height, map.min_height);
    }
    let last = last.ok_or("no chunk in the cases")?;
    let mut cell = IsoCell::new(256, 256, &st);
    st.chunks[last].set_cache(&mut cell);
    let _ = writeln!(
        out,
        "setCacheChunk levels {} {}",
        st.chunks[last].get_min_level(),
        st.chunks[last].get_max_level()
    );
    Ok(out)
}

/// Arrays.hashCode(byte[])
fn java_bytes_hash(b: &[u8]) -> i32 {
    b.iter().fold(1i32, |h, &x| {
        h.wrapping_mul(31).wrapping_add(i32::from(x as i8))
    })
}

fn load(out: &mut String, db: &VehiclesDb2, chunk: Option<&IsoChunk>) {
    match chunk {
        Some(c) => {
            let _ = writeln!(out, "chunk {} {}", c.wx, c.wy);
        }
        None => out.push_str("chunk null\n"),
    }
    let r = db.load_chunk(chunk);
    for v in &r.loaded {
        let b = &v.buffer;
        let _ = writeln!(
            out,
            "row {} {} {} {:x} {:x} {} {} {} {}",
            b.id,
            b.wx,
            b.wy,
            b.x.to_bits(),
            b.y.to_bits(),
            b.world_version,
            b.in_meta,
            b.bb.len(),
            java_bytes_hash(&b.bb)
        );
        let _ = writeln!(out, "square {} {} 0", v.square_x, v.square_y);
    }
    if let Some(e) = &r.exception {
        // the probe logs the exception's class
        let class = e.split(':').next().unwrap_or(e);
        let _ = writeln!(out, "exception {class}");
    }
}

pub fn vehload(save: &Path, synth: &Path) -> Result<String, String> {
    let mut out = String::from("db save\n");
    let store = SqlStore::open(&save.join("vehicles.db"))?;
    let mut chunks = store.chunks()?;
    chunks.push((0, 0));
    let db = VehiclesDb2 {
        store: Some(store),
        ..Default::default()
    };
    for (wx, wy) in chunks {
        load(&mut out, &db, Some(&IsoChunk::new(wx, wy)));
    }
    out.push_str("db synthetic\n");
    let db = VehiclesDb2 {
        store: Some(SqlStore::open(synth)?),
        ..Default::default()
    };
    for wx in 5000..=5003 {
        load(&mut out, &db, Some(&IsoChunk::new(wx, 5000)));
    }
    load(&mut out, &db, None);
    out.push_str("db none\n");
    let db = VehiclesDb2::default();
    load(&mut out, &db, Some(&IsoChunk::new(5000, 5000)));
    Ok(out)
}

pub fn route(a: &[String]) -> Option<Result<String, String>> {
    Some(match a.get(1).map(String::as_str) {
        Some("zextents") if a.len() == 4 => zextents(Path::new(&a[3])),
        Some("vehload") if a.len() == 5 => vehload(Path::new(&a[3]), Path::new(&a[4])),
        _ => return None,
    })
}
