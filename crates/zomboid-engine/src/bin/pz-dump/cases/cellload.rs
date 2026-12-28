//! `pz-dump cellload <root> <save> <worldXa> <worldYa> <chunkGridWidth> <minX> <minY> <maxX> <maxY>`: the port's
//! CellLoader.LoadCellBinaryChunk(IsoSpriteManager, int, int), the World Streamer's jobs and IsoWorld.init's
//! setChunkDirect pass, printed as tests/original_probe/CellLoadProbe.java prints the original's.
use std::fmt::Write as _;
use std::path::Path;

use crate::save_area::{chunk, SaveArea};

pub fn cellload(save: &Path, args: &[String]) -> Result<String, String> {
    let mut area = SaveArea::load(save, args)?;
    let width = area.width;
    let mut out = std::mem::take(&mut area.host.out);
    let _ = writeln!(
        out,
        "cell {} {} current=true instance=true assumedPlayer={}",
        area.cell.width, area.cell.height, area.st.assumed_player
    );
    for m in &area.cell.chunk_map {
        let _ = writeln!(
            out,
            "chunkMap {} ignore={} world={},{} tiles={},{},{},{} swap={}",
            m.player_id,
            m.ignore,
            m.world_x,
            m.world_y,
            m.x_min_tiles,
            m.x_max_tiles,
            m.y_min_tiles,
            m.y_max_tiles,
            m.chunks_swap_a.len()
        );
    }
    let loops = area.drain_streamer()?;
    out.push_str(&std::mem::take(&mut area.host.out));
    let _ = writeln!(out, "streamer loops {loops}");
    let (st, h, cell) = (&mut area.st, &mut area.host, &mut area.cell);
    let loaded: Vec<usize> = st.load_grid_square.iter().copied().collect();
    let _ = writeln!(out, "loadGridSquare {}", loaded.len());
    for c in loaded {
        let set = cell.chunk_map[0].set_chunk_direct(st, h, c);
        out.push_str(&std::mem::take(&mut h.out));
        let ch = &st.chunks[c];
        let _ = writeln!(
            out,
            "setChunkDirect {} {set} loaded={} refs={}",
            chunk(ch),
            ch.loaded,
            ch.refs.len()
        );
    }
    let swap = &cell.chunk_map[0].chunks_swap_a;
    let mut filled = 0;
    for (i, c) in swap.iter().enumerate() {
        if let Some(c) = c {
            filled += 1;
            let i = i as i32;
            let _ = writeln!(
                out,
                "slot {} {} {}",
                i % width,
                i / width,
                chunk(&st.chunks[*c])
            );
        }
    }
    let _ = writeln!(out, "slots {filled}/{}", swap.len());
    let mut shared: Vec<_> = st.shared_chunks.iter().collect();
    shared.sort();
    for (k, c) in shared {
        let _ = writeln!(out, "shared {k} {}", chunk(&st.chunks[*c]));
    }
    let _ = writeln!(out, "nextLoadID {}", st.next_load_id);
    Ok(out)
}

pub fn route(a: &[String]) -> Option<Result<String, String>> {
    Some(match a.get(1).map(String::as_str) {
        Some("cellload" | "cellload-edge") if a.len() == 11 => {
            cellload(Path::new(&a[3]), &a[4..])
        }
        _ => return None,
    })
}
