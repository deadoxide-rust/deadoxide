//! zombie.iso.NewMapBinaryFile, the part a new chunk of the map uses: the basement layouts (`media/binmap/*.pzby`) and
//! the stairs down to them (`media/basement_access/ba_*.pzby`) that `Basements` placed are built into the chunk.
//! The header is read by `basements::load_header`. NOT PORTED: `SpawnBasement` (debug), `setChunkInWorld*` (the crafted
//! buildings of the vehicle and building editors), `mergeBuildingsIntoMetaGrid`.
use std::path::Path;

use super::cell_loader::{self, LoadContext};
use super::iso_chunk::IsoChunk;
use super::iso_grid_square::IsoGridSquare;
use super::iso_lot::{self, RandomAccess};
use super::sprite_details::iso_flag_type::IsoFlagType as F;
use crate::java::JavaRandom;
use crate::zombie::basements::{self, BasementPlacement, Header};

/// NewMapBinaryFile.chunkDim of `new NewMapBinaryFile(true)`
const CHUNK_DIM: i32 = 8;

/// zombie.iso.NewMapBinaryFile.ChunkData: `data` and `attributes` by level, then x, then y (the file's order)
struct ChunkData {
    data: Vec<Vec<i32>>,
    attributes: Vec<i32>,
}

impl ChunkData {
    fn index(x: i32, y: i32, z: i32) -> usize {
        (z * CHUNK_DIM * CHUNK_DIM + x * CHUNK_DIM + y) as usize
    }
}

/// zombie.iso.NewMapBinaryFile.loadChunkInner
fn load_chunk(file: &[u8], header: &Header, cx: i32, cy: i32) -> Result<ChunkData, String> {
    let mut input = RandomAccess::new(file);
    let index = cy * header.width + cx;
    input.seek(header.chunk_table_position + index as usize * 8);
    let pos = iso_lot::read_int(&mut input)?;
    input.seek(usize::try_from(pos).map_err(|_| "java.io.IOException: Negative seek offset")?);
    let squares = (header.levels * CHUNK_DIM * CHUNK_DIM) as usize;

    let mut skip = 0;
    let mut attributes = vec![0; squares];
    for attribute in &mut attributes {
        if skip > 0 {
            skip -= 1;
            continue;
        }
        let count = iso_lot::read_int(&mut input)?;
        if count == -1 {
            skip = iso_lot::read_int(&mut input)?;
            if skip > 0 {
                skip -= 1;
                continue;
            }
        }
        if count > 1 {
            *attribute = iso_lot::read_int(&mut input)?;
        }
    }

    skip = 0;
    let mut data = vec![Vec::new(); squares];
    for tiles in &mut data {
        if skip > 0 {
            skip -= 1;
            continue;
        }
        let count = iso_lot::read_int(&mut input)?;
        if count == -1 {
            skip = iso_lot::read_int(&mut input)?;
            if skip > 0 {
                skip -= 1;
                continue;
            }
        }
        for _ in 1..count {
            tiles.push(iso_lot::read_int(&mut input)?);
        }
    }
    Ok(ChunkData { data, attributes })
}

/// zombie.iso.NewMapBinaryFile.SpawnBasementInChunk: the part of the layout `name`, whose corner is (`x`, `y`) and whose
/// lowest level is `bottom_z`, that falls in `chunk`.
pub fn spawn_basement_in_chunk<R: JavaRandom>(
    ctx: &mut LoadContext<R>,
    media: &Path,
    chunk: &mut IsoChunk,
    name: &str,
    x: i32,
    y: i32,
    bottom_z: i32,
) -> Result<(), String> {
    let folder = if name.starts_with("ba_") {
        "basement_access"
    } else {
        "binmap"
    };
    let file = crate::vfs::read(&media.join(folder).join(format!("{name}.pzby")))
        .map_err(|e| format!("java.io.IOException: {e}"))?;
    let header = basements::load_header(&file)?;
    // loadHeaderInternal: `roomDef.lightsActive = Rand.Next(2) == 0`, of rooms nothing else looks at
    for _ in &header.room_def_list {
        ctx.rand.next(2);
    }
    // the constructor of BuildingDef: its keyId
    for _ in &header.building_def_list {
        ctx.rand.next(100_000_000);
    }
    let cx = chunk.wx * 8;
    let cy = chunk.wy * 8;
    let bx1 = cx.max(x) - x;
    let by1 = cy.max(y) - y;
    let bx2 = (cx + 8).min(x + header.width * CHUNK_DIM) - 1 - x;
    let by2 = (cy + 8).min(y + header.height * CHUNK_DIM) - 1 - y;
    for ly in by1 / CHUNK_DIM..=by2 / CHUNK_DIM {
        for lx in bx1 / CHUNK_DIM..=bx2 / CHUNK_DIM {
            let data = load_chunk(&file, &header, lx, ly)?;
            let at = (x + lx * CHUNK_DIM, y + ly * CHUNK_DIM, bottom_z);
            add_to_iso_chunk(ctx, chunk, &header, &data, at)?;
        }
    }
    Ok(())
}

/// zombie.iso.NewMapBinaryFile.addToIsoChunk
fn add_to_iso_chunk<R: JavaRandom>(
    ctx: &mut LoadContext<R>,
    chunk: &mut IsoChunk,
    header: &Header,
    data: &ChunkData,
    (tx, ty, tz): (i32, i32, i32),
) -> Result<(), String> {
    let (cx, cy) = (chunk.wx * 8, chunk.wy * 8);
    for x in cx.max(tx)..(cx + 8).min(tx + CHUNK_DIM) {
        for y in cy.max(ty)..(cy + 8).min(ty + CHUNK_DIM) {
            for z in tz..tz + header.levels {
                let i = ChunkData::index(x - tx, y - ty, z - tz);
                let tiles = &data.data[i];
                if tiles.is_empty() {
                    continue;
                }
                if chunk.get_grid_square(x - cx, y - cy, z).is_none() {
                    chunk.set_square(x - cx, y - cy, z, Some(IsoGridSquare::new(x, y, z)));
                }
                let room_id = ctx
                    .meta_grid
                    .get_room_at(x, y, z)
                    .map_or(-1, |r| ctx.meta_grid.room(r).id);
                // zombie.iso.IsoGridSquare.setRoomID: instantiates the runtime room (and building) on first contact.
                let room = if room_id != -1 {
                    let rand = &mut *ctx.rand;
                    ctx.meta_grid.get_room_by_id(room_id, &mut |n| rand.next(n))
                } else {
                    None
                };
                let square = chunk
                    .get_grid_square_mut(x - cx, y - cy, z)
                    .ok_or("java.lang.NullPointerException: square")?;
                square.room_id = room_id;
                square.room = room;
                let attributes = data.attributes[i];
                let keep_floors = attributes & 1 != 0;
                let keep_walls = attributes & 2 != 0;
                let keep_other = attributes & 4 != 0;
                let sprites = &*ctx.sprites;
                square.objects.retain(|o| {
                    let sprite = o.sprite.map(|s| sprites.sprite(s));
                    let is_floor = sprite.is_some_and(|s| s.solidfloor);
                    let is_wall = sprite.is_some_and(|s| {
                        [F::WallW, F::WallN, F::WallNW]
                            .iter()
                            .any(|f| s.properties.has(*f))
                    }) || o.is_wall_se(sprites);
                    let is_other = !is_floor && !is_wall;
                    keep_floors && is_floor || keep_walls && is_wall || keep_other && is_other
                });
                for tile in tiles {
                    let tile = usize::try_from(*tile)
                        .ok()
                        .and_then(|i| header.used_tile_names.get(i))
                        .ok_or("java.lang.IndexOutOfBoundsException: usedTileNames")?;
                    let Some(spr) = ctx.sprites.named_map.get(&**tile).copied() else {
                        ctx.missing_tiles.push(tile.clone());
                        continue;
                    };
                    let ty = ctx.sprites.sprite(spr).tile_type;
                    cell_loader::do_tile_object_creation(ctx, spr, ty, square, tile)?;
                }
                square.fix_stackable_objects(ctx.sprites, ctx.alias);
            }
            remove_floors_above_stairs(ctx, chunk, (x - cx, y - cy, tz + header.levels));
        }
    }
    Ok(())
}

/// zombie.iso.NewMapBinaryFile.removeFloorsAboveStairs, on the chunk's square at (`x`, `y`, `z`)
fn remove_floors_above_stairs<R: JavaRandom>(
    ctx: &LoadContext<R>,
    chunk: &mut IsoChunk,
    (x, y, z): (i32, i32, i32),
) {
    if chunk.get_grid_square(x, y, z).is_none() {
        return;
    }
    let Some(below) = chunk.get_grid_square_mut(x, y, z - 1) else {
        return;
    };
    below.recalc_properties(ctx.sprites);
    if !below.has_stairs() && below.get_sloped_surface_direction(ctx.alias).is_none() {
        return;
    }
    if let Some(square) = chunk.get_grid_square_mut(x, y, z) {
        let floor = square
            .objects
            .iter()
            .position(|o| o.has_property(ctx.sprites, F::solidfloor));
        if let Some(i) = floor {
            square.objects.remove(i);
        }
    }
}

/// zombie.basements.Basements.onNewChunkLoaded: each placement whose rectangle (`w + 1` by `h + 1`) overlaps the chunk
/// is built into it. The answer: the exceptions the original logs.
pub fn on_new_chunk_loaded<R: JavaRandom>(
    ctx: &mut LoadContext<R>,
    media: &Path,
    placements: &[BasementPlacement],
    chunk: &mut IsoChunk,
) -> Vec<String> {
    let mut errors = Vec::new();
    for p in placements {
        if chunk_overlaps(chunk, p.x, p.y, p.w + 1, p.h + 1) {
            let r = spawn_basement_in_chunk(ctx, media, chunk, &p.name, p.x, p.y, p.z);
            errors.extend(r.err().map(|e| format!("{}: {e}", p.name)));
        }
    }
    errors
}

/// zombie.basements.Basements.chunkOverlaps
fn chunk_overlaps(chunk: &IsoChunk, x: i32, y: i32, w: i32, h: i32) -> bool {
    let cx = chunk.wx * 8;
    let cy = chunk.wy * 8;
    x + w > cx && x < cx + 8 && y + h > cy && y < cy + 8
}
