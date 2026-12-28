//! zombie.iso.worldgen.zones.ZoneGenerator.genAnimalsPath: the paths animals follow in a cell whose map has none: loops
//! of points in the wild, each with short branches to eat and to sleep. (`genForaging` is not ported.)
use super::animals_path_config::AnimalsPathConfig;
use crate::java;
use crate::zombie::characters::animals::animal_zone::AnimalZone;
use crate::zombie::iso::worldgen::world_gen_params::WorldGenParams;

/// What genAnimalsPath reads of the map
pub trait PathGround {
    /// zombie.iso.IsoMetaChunk.doesHaveZone of the chunk
    fn does_have_zone(&self, chunk_x: i32, chunk_y: i32, zone: &str) -> bool;
    /// zombie.iso.IsoMetaChunk.doesHaveForaging
    fn does_have_foraging(&self, chunk_x: i32, chunk_y: i32) -> bool;
    /// zombie.iso.worldgen.zones.ZoneGenerator.getTrees: the squares of the chunk's ground level that hold a tree in
    /// the lots; 0 for a cell without lots
    fn get_trees(&self, chunk_x: i32, chunk_y: i32) -> i32;
}

/// `config.points()[0]` and `config.points().length > 1 ? config.points()[1] : config.points()[0]`
fn range(v: &[i32]) -> Result<(i32, i32), String> {
    let first = v.first();
    let first = *first.ok_or("java.lang.ArrayIndexOutOfBoundsException: Index 0 out of bounds")?;
    Ok((first, v.get(1).copied().unwrap_or(first)))
}

/// `rnd.nextInt(max - min + 1) + min`
fn between(rnd: &mut java::Random, (min, max): (i32, i32)) -> i32 {
    rnd.next_int_bound(max - min + 1) + min
}

/// zombie.iso.worldgen.zones.ZoneGenerator.genAnimalsPath for a cell that has no animal zones yet: the zones it
/// registers, in order. `chance` is the option AnimalPathChance; with 1 the original does nothing at all.
pub fn gen_animals_path(
    (cell_x, cell_y): (i32, i32),
    configs: &[AnimalsPathConfig],
    params: &WorldGenParams,
    chance: i32,
    ground: &dyn PathGround,
) -> Result<Vec<AnimalZone>, String> {
    let mut zones = Vec::new();
    if chance == 1 {
        return Ok(zones);
    }
    let chance = match chance {
        2 => 0.01f32,
        3 => 0.05,
        4 => 0.1,
        5 => 0.2,
        _ => 0.65,
    };
    let (square_x, square_y) = (cell_x * 256, cell_y * 256);
    // java.awt.Rectangle: x, y, width, height
    let mut aabbs: Vec<[i32; 4]> = Vec::new();
    for (config_index, config) in configs.iter().enumerate() {
        let offset = config.get_name_hash().wrapping_add(config_index as i32);
        let mut rnd = params.get_random_with_offset(cell_x, cell_y, i64::from(offset));
        let points = range(&config.points)?;
        let radius = range(&config.radius)?;
        let extension = range(&config.extension)?;
        if [points, radius, extension]
            .iter()
            .any(|r| r.0 < 0 || *r == (0, 0))
        {
            continue;
        }
        for _ in 0..config.count {
            if rnd.next_float() > chance {
                continue;
            }
            let path = one_path(
                (square_x, square_y),
                config,
                &mut rnd,
                [points, radius, extension],
                ground,
            );
            let refused = path.points.chunks(2).any(|p| {
                let (x, y) = (p[0], p[1]);
                let chunk = (
                    cell_x * 32 + (x - square_x) / 8,
                    cell_y * 32 + (y - square_y) / 8,
                );
                let zone = |name| ground.does_have_zone(chunk.0, chunk.1, name);
                aabbs.iter().any(|b| rectangle_contains(b, x, y))
                    || zone("TrailerPark")
                    || zone("TownZone")
                    || zone("Vegitation")
                    || zone("Water")
                    || !ground.does_have_foraging(chunk.0, chunk.1)
            });
            if refused {
                continue;
            }
            let [min_x, min_y, max_x, max_y] = path.bounds;
            aabbs.push([min_x, min_y, max_x - min_x, max_y - min_y]);
            let n = path.points.len();
            if n == 0 {
                // getLoopingZone reads points.get(-2)
                return Err("java.lang.ArrayIndexOutOfBoundsException: -2".into());
            }
            let ends = vec![
                path.points[n - 2],
                path.points[n - 1],
                path.points[0],
                path.points[1],
            ];
            let animal_type = Some(config.animal_type.as_str());
            let size = [max_x - min_x + 1, max_y - min_y + 1];
            zones.push(AnimalZone::new_polyline(
                [min_x, min_y, 0],
                size,
                path.points,
                0,
                "Follow",
                animal_type,
                true,
            ));
            zones.push(two_points(ends, "Follow", animal_type));
            zones.extend(path.extensions);
        }
    }
    Ok(zones)
}

/// java.awt.Rectangle.contains(int, int): nothing is inside an empty one
fn rectangle_contains([bx, by, w, h]: &[i32; 4], x: i32, y: i32) -> bool {
    x >= *bx && y >= *by && x - bx < *w && y - by < *h
}

/// The path between two points of zombie.iso.worldgen.zones.ZoneGenerator.getLoopingZone and getExtensionZone: its size
/// is negative or zero when the second point is before the first, and then it is in no cell
fn two_points(points: Vec<i32>, action: &str, animal_type: Option<&str>) -> AnimalZone {
    let at = [points[0], points[1], 0];
    let size = [points[2] - points[0] + 1, points[3] - points[1] + 1];
    AnimalZone::new_polyline(at, size, points, 0, action, animal_type, false)
}

struct Path {
    points: Vec<i32>,
    /// min x, min y, max x, max y
    bounds: [i32; 4],
    extensions: Vec<AnimalZone>,
}

/// The points of one loop around a random centre and the branches that leave them
fn one_path(
    (square_x, square_y): (i32, i32),
    config: &AnimalsPathConfig,
    rnd: &mut java::Random,
    [points_range, radius_range, extension_range]: [(i32, i32); 3],
    ground: &dyn PathGround,
) -> Path {
    let mut bounds = [i32::MAX, i32::MAX, i32::MIN, i32::MIN];
    let free = 256i32.wrapping_sub(radius_range.1.wrapping_mul(2)).max(1);
    let center_x = radius_range.1 + rnd.next_int_bound(free);
    let center_y = radius_range.1 + rnd.next_int_bound(free);
    let points_count = between(rnd, points_range);
    let rotation = rnd.next_int_bound(360);
    let mut points = Vec::new();
    let mut extensions: Vec<AnimalZone> = Vec::new();
    let clamped = |v: f64, start: i32| {
        // Math.min(Math.max(v, start + 1), start + 256 - 2) through int
        v.max(f64::from(start + 1)).min(f64::from(start + 256 - 2)) as i32
    };
    for i in 0..points_count {
        let radius = between(rnd, radius_range);
        // Math.toRadians: degrees * (PI / 180)
        let degrees = 360.0 / f64::from(points_count) * f64::from(i) + f64::from(rotation);
        let angle = degrees * 0.017453292519943295;
        let radius = f64::from(radius);
        let x = radius * crate::java_fdlibm::cos(angle) + f64::from(center_x) + f64::from(square_x);
        let y = radius * crate::java_fdlibm::sin(angle) + f64::from(center_y) + f64::from(square_y);
        let (x, y) = (clamped(x, square_x), clamped(y, square_y));
        points.extend([x, y]);
        bounds[0] = bounds[0].min(x);
        bounds[2] = bounds[2].max(x);
        bounds[1] = bounds[1].min(y);
        bounds[3] = bounds[3].max(y);
        let count = extensions.len();
        if rnd.next_float() < config.extension_chance
            || i == points_count - 2 && count == 0
            || i == points_count - 1 && count == 1
        {
            let action = if count.is_multiple_of(2) {
                "Eat"
            } else {
                "Sleep"
            };
            let end = extension_end((x, y), extension_range, rnd, ground);
            extensions.push(two_points(vec![x, y, end.0, end.1], action, None));
        }
    }
    Path {
        points,
        bounds,
        extensions,
    }
}

/// zombie.iso.worldgen.zones.ZoneGenerator.applyRandomLookup: the end of a branch, in a chunk around with at most three
/// trees; without one, at a random angle (an int of degrees given to `Math.cos` as radians, as in the original)
fn extension_end(
    (x, y): (i32, i32),
    (extension_min, extension_max): (i32, i32),
    rnd: &mut java::Random,
    ground: &dyn PathGround,
) -> (i32, i32) {
    let (chunk_x, chunk_y) = (x / 8, y / 8);
    let r = f64::from(extension_max as f32 / 8.0).ceil() as i32;
    let mut valid = Vec::new();
    for xx in chunk_x - r..=chunk_x + r {
        for yy in chunk_y - r..=chunk_y + r {
            let (dx, dy) = (xx - chunk_x, yy - chunk_y);
            if dx * dx + dy * dy - r * r <= 0 && ground.get_trees(xx, yy) <= 3 {
                valid.push((xx, yy));
            }
        }
    }
    if valid.is_empty() {
        let rot = f64::from(rnd.next_int_bound(360));
        let radius = f64::from(between(rnd, (extension_min, extension_max)));
        return (
            (radius * crate::java_fdlibm::cos(rot)) as i32 + x,
            (radius * crate::java_fdlibm::sin(rot)) as i32 + y,
        );
    }
    let (cx, cy) = valid[rnd.next_int_bound(valid.len() as i32) as usize];
    (cx * 8 + 4, cy * 8 + 4)
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Wild {
        foraging: bool,
    }
    impl PathGround for Wild {
        fn does_have_zone(&self, _: i32, _: i32, _: &str) -> bool {
            false
        }
        fn does_have_foraging(&self, _: i32, _: i32) -> bool {
            self.foraging
        }
        fn get_trees(&self, _: i32, _: i32) -> i32 {
            0
        }
    }

    /// A path is a loop and its closing segment, both to follow, then at least one branch to eat and one to sleep;
    /// all stay in the cell, and a cell without foraging has none.
    #[test]
    fn a_path_loops_and_branches() -> Result<(), String> {
        let config = AnimalsPathConfig::new(
            "deer".into(),
            40,
            1.0,
            vec![4, 6],
            vec![30, 60],
            vec![10, 20],
            0.1,
        );
        let mut params = WorldGenParams::default();
        params.set_seed_string("test");
        let gen = |foraging, chance| {
            let configs = std::slice::from_ref(&config);
            gen_animals_path((3, 5), configs, &params, chance, &Wild { foraging })
        };
        assert!(gen(false, 6)?.is_empty());
        assert!(gen(true, 1)?.is_empty());
        let zones = gen(true, 6)?;
        let actions: Vec<_> = zones.iter().take(4).map(|z| z.action.as_deref()).collect();
        let expected = ["Follow", "Follow", "Eat", "Sleep"].map(Some);
        assert_eq!(actions, expected);
        assert!(zones[0].spawn_animal && !zones[1].spawn_animal);
        for z in zones.iter().filter(|z| z.spawn_animal) {
            for p in z.zone.points.chunks(2) {
                assert!((768..1024).contains(&p[0]) && (1280..1536).contains(&p[1]));
            }
        }
        Ok(())
    }
}
