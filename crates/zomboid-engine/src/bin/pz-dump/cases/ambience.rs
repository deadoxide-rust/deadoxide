//! `pz-dump ambience <root> <save> <window of chunkload> <x0> <y0> <x1> <y1> <zones>`: what tests/original_probe/AmbienceProbe.java
//! prints for the original ambience parameters on every square of a box, and for the music's intensity and threat.
use std::fmt::Write as _;
use std::path::Path;
use std::rc::Rc;

use zomboid_engine::java::Random;
use zomboid_engine::zombie::audio::ambient_stream_manager::{AmbientFacts, AmbientStreamManager};
use zomboid_engine::zombie::audio::ambient_walls::AmbientWorld;
use zomboid_engine::zombie::audio::music_intensity_config::Event;
use zomboid_engine::zombie::audio::music_status::{MusicStatus, ThreatFacts};
use zomboid_engine::zombie::audio::music_threat_config::Status;
use zomboid_engine::zombie::iso::iso_chunk::IsoChunk;
use zomboid_engine::zombie::iso::iso_grid_square::{GetSquare, IsoGridSquare};

struct Window(Vec<IsoChunk>);

impl GetSquare for Window {
    fn get_grid_square(&self, x: i32, y: i32, z: i32) -> Option<&IsoGridSquare> {
        let (wx, wy) = (x.div_euclid(8), y.div_euclid(8));
        let c = self.0.iter().find(|c| c.wx == wx && c.wy == wy)?;
        c.get_grid_square(x.rem_euclid(8), y.rem_euclid(8), z)
    }
}

pub fn route(args: &[String]) -> Option<Result<String, String>> {
    let [_, name, root, save, rest @ ..] = args else {
        return None;
    };
    (name == "ambience").then(|| ambience(Path::new(root), Path::new(save), rest))
}

fn ambience(root: &Path, save: &Path, args: &[String]) -> Result<String, String> {
    let bounds: Vec<i32> = args[7..11]
        .iter()
        .map(|s| s.parse::<i32>().map_err(|e| format!("{s}: {e}")))
        .collect::<Result<_, _>>()?;
    let mut built = super::chunkload::build(root, save, &args[..7])?;
    for z in &args[11..] {
        let mut log = Vec::new();
        let zone = super::chunkloot::parse_zone(z)?;
        if built.meta.register_zone(zone, &mut log).is_none() {
            return Err(format!("zone {z}: {log:?}"));
        }
    }
    let squares = Window(built.placed);
    let world = AmbientWorld {
        squares: &squares,
        sprites: &built.sprites,
        meta: &built.meta,
    };
    let mut out = String::new();
    let b = u8::from;
    for z in 0..=1 {
        for y in bounds[1]..bounds[3] {
            for x in bounds[0]..bounds[2] {
                let Some(sq) = world.square(x, y, z) else {
                    continue;
                };
                let facts = AmbientFacts {
                    x: x as f32 + 0.25,
                    y: y as f32 + 0.75,
                    z: z as f32,
                    square: Some((x, y, z)),
                    ..AmbientFacts::default()
                };
                let values = AmbientStreamManager::default().values(&world, &facts);
                let _ = write!(out, "P\t{x}\t{y}\t{z}");
                for name in [
                    "Inside",
                    "ClosestWallDistance",
                    "ClosestExteriorWallDistance",
                    "RoomSize",
                    "RoomTypeEx",
                    "ZoneWaterSide",
                    "ZoneDeepForest",
                    "ZoneFarm",
                    "ZoneForest",
                    "ZoneNav",
                    "ZoneVegetation",
                    "ZoneTown",
                    "ZoneTrailerPark",
                ] {
                    let v = values.iter().find(|v| v.0 == name).ok_or(name)?;
                    let _ = write!(out, "\t{:?}", v.1);
                }
                let _ = write!(out, "\t{}", b(world.is_outside(Some(sq))));
                for rattles in [false, true] {
                    for north in [true, false] {
                        let _ = write!(out, "{}", b(world.passes_sound(Some(sq), north, rattles)));
                    }
                }
                out.push('\n');
            }
        }
    }
    music(&mut out);
    Ok(out)
}

/// The probe's script of random events and counters
fn music(out: &mut String) {
    let mut r = Random::new(7);
    let ids = ["A", "B", "C", "D", "E"];
    let events = [
        (-10.0, 30000, false),
        (10.0, 30000, true),
        (30.0, 60000, true),
        (-40.0, -1, false),
        (20.0, 5000, true),
    ];
    let statuses = [
        ("MoodlePanic", 20.0),
        ("PlayerHealth", 20.0),
        ("ZombiesVisible", 10.0),
        ("ZombiesTargeting.DistantNotMoving", 10.0),
        ("ZombiesTargeting.NearbyNotMoving", 50.0),
        ("ZombiesTargeting.DistantMoving", 500.0),
        ("ZombiesTargeting.NearbyMoving", 1000.0),
    ];
    let mut m = MusicStatus::default();
    m.intensity_config = ids
        .iter()
        .zip(events)
        .map(|(id, (intensity, duration, multiple))| {
            Rc::new(Event {
                id: (*id).into(),
                intensity,
                duration,
                multiple,
            })
        })
        .collect();
    m.threat_config = statuses
        .iter()
        .map(|&(id, intensity)| {
            Rc::new(Status {
                id: id.into(),
                intensity,
                intensity_override: std::cell::Cell::new(f32::NAN),
            })
        })
        .collect();
    let mut now = -1;
    for _ in 0..400 {
        out.push_str("M\t");
        for _ in 0..r.next_int_bound(3) {
            let id = ids[r.next_int_bound(5) as usize];
            m.trigger(id);
            out.push_str(id);
        }
        let dt = i64::from(r.next_int_bound(8000));
        now += dt;
        m.update(now, ThreatFacts::default());
        let _ = writeln!(out, "\t{dt}\t{:?}\t{}", m.intensity, m.event_count());
    }
    for _ in 0..200 {
        let mut n = [0; 5];
        for v in &mut n {
            if r.next_int_bound(3) == 0 {
                *v = r.next_int_bound(130);
            }
        }
        let health = r.next_int_bound(101) as f32 / 100.0;
        let facts = ThreatFacts {
            panic_level: 0,
            health,
            zombies_visible: n[0],
            targeting_distant_not_moving: n[1],
            targeting_nearby_not_moving: n[2],
            targeting_distant_moving: n[3],
            targeting_nearby_moving: n[4],
        };
        m.update(now, facts);
        let _ = write!(out, "T");
        for v in n {
            let _ = write!(out, "\t{v}");
        }
        let _ = writeln!(out, "\t{health:?}\t{:?}", m.threat);
    }
}
