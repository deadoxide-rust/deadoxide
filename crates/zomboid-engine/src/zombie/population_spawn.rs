//! Java-side zombie population admission (VirtualZombieManager and
//! ZombiePopulationManager). The outdoor population simulation, migration
//! and zpop cell-file format belong to native PZPopMan, NOT this module.
use super::{
    core::{math::pz_math, random::rand_abstract::RandAbstract},
    iso::{iso_directions::IsoDirections, room_def::RoomDef},
};
use crate::{java::JavaRandom, java_nio::ByteBuffer};

#[derive(Clone, Copy, Debug)]
pub struct RoomSpawnFacts {
    pub zombies_disabled: bool,
    pub client: bool,
    pub last_stand: bool,
    pub tutorial: bool,
    /// SandboxOptions.zombies, not PopulationMultiplier.
    pub zombies: i32,
    /// IsoBuilding.getRoomsNumber() (runtime rooms).
    pub building_rooms: Option<i32>,
    /// IsoMetaChunk.getUnadjustedZombieIntensity for room.def.x/8,y/8.
    pub meta_intensity: Option<u8>,
}

/// IsoMetaChunk.getLootZombieIntensity. Its rare 120 intensity draw is
/// part of the room algorithm; do not substitute unadjusted map density.
pub fn loot_zombie_intensity<R: JavaRandom>(raw: u8, rand: &mut RandAbstract<R>) -> f32 {
    let delta = raw as f32 / 255.0;
    let mut intensity = 0.06 + 11.94 * delta;
    if rand.next(300) as f32 <= delta * 10.0 {
        intensity = 120.0;
    }
    intensity
}

/// VirtualZombieManager.getZombieCountForRoom. Cache this on RoomDef only
/// when spawnCount == -1, as in roomSpotted and addIndoorZombiesToChunk.
pub fn room_spawn_count<R: JavaRandom>(
    room: &RoomDef,
    f: RoomSpawnFacts,
    rand: &mut RandAbstract<R>,
) -> Result<i32, String> {
    if f.zombies_disabled || f.client || f.last_stand || room.is_empty_outside() {
        return Ok(0);
    }
    let mut ra = match f.zombies {
        1 => 3,
        2 => 4,
        3 => 6,
        5 => 15,
        _ => 7,
    };
    let density = f
        .meta_intensity
        .map_or(0.0, |raw| loot_zombie_intensity(raw, rand));
    if density > 4.0 {
        ra = (ra as f32 - (density / 2.0 - 2.0)) as i32;
    }
    if room.area > 100 {
        ra -= 2;
    }
    ra = ra.max(2);
    if let Some(rooms) = f.building_rooms {
        if rooms > 100 && room.area >= 20 {
            let mut number = (rooms - 95).min(20);
            number += match f.zombies {
                1 => 10,
                2 => 7,
                3 => 5,
                5 => -10,
                _ => 0,
            };
            if room.area < 30 {
                number -= 6;
            }
            if room.area < 50 {
                number -= 10;
            }
            if room.area < 70 {
                number -= 13;
            }
            // Java does NOT clamp this branch: a negative count is possible.
            return Ok(rand.next_range(number, number + 10));
        }
    }
    if rand.next(ra) != 0 {
        return Ok(0);
    }
    let mut base = (1.0 + (density / 2.0 - 2.0)) as i32;
    if room.area < 30 {
        base -= 4;
    }
    if room.area > 85 {
        base += 2;
    }
    let rooms = f
        .building_rooms
        .ok_or("VirtualZombieManager.getZombieCountForRoom requires runtime building")?;
    if rooms < 7 {
        base -= 2;
    }
    base += match f.zombies {
        1 => 3,
        2 => 2,
        3 => 1,
        5 => -2,
        _ => 0,
    };
    base = base.clamp(0, 7);
    Ok(rand.next_range(base, base + 2))
}

pub fn cached_room_count<R: JavaRandom>(
    room: &mut RoomDef,
    f: RoomSpawnFacts,
    rand: &mut RandAbstract<R>,
) -> Result<i32, String> {
    if room.spawn_count == -1 {
        room.spawn_count = room_spawn_count(room, f, rand)?;
    }
    Ok(room.spawn_count)
}

/// The actual Java pathMatrix/neighbour facts read by canSpawnAt. Missing
/// adjacent squares are different from blocked existing squares.
#[derive(Clone, Copy, Debug)]
pub struct SpawnSquare {
    pub free: bool,
    pub seen: bool,
    pub water: bool,
    /// N,S,W,E. None = no adjacent square; Some(true) = blocked pathMatrix bit.
    pub adjacent: [Option<bool>; 4],
}

fn blocked_bits(square: Option<SpawnSquare>) -> u8 {
    let mut bits = 0;
    if let Some(s) = square {
        for (i, b) in s.adjacent.into_iter().enumerate() {
            match b {
                None => bits |= 16 << i,
                Some(true) => bits |= 1 << i,
                Some(false) => {}
            }
        }
    }
    bits
}

fn path_only(
    mut p: [i32; 3],
    dir: usize,
    square: &impl Fn([i32; 3]) -> Option<SpawnSquare>,
) -> bool {
    let sides = if dir < 2 { 12 } else { 3 };
    loop {
        let bits = blocked_bits(square(p));
        if bits & sides != sides || bits & (16 << dir) != 0 {
            return false;
        }
        if bits & (1 << dir) != 0 {
            return true;
        }
        match dir {
            0 => p[1] -= 1,
            1 => p[1] += 1,
            2 => p[0] -= 1,
            _ => p[0] += 1,
        }
    }
}

/// VirtualZombieManager.canSpawnAt (including narrow sealed corridors).
pub fn can_spawn_at(p: [i32; 3], square: &impl Fn([i32; 3]) -> Option<SpawnSquare>) -> bool {
    let Some(s) = square(p) else {
        return false;
    };
    if !s.free {
        return false;
    }
    let bits = blocked_bits(Some(s));
    bits != 15
        && !(bits & 3 == 3 && path_only(p, 2, square) && path_only(p, 3, square))
        && !(bits & 12 == 12 && path_only(p, 0, square) && path_only(p, 1, square))
}

/// RoomDef.getAreaOverlapping(chunk), preserving per-rect overlap arithmetic.
pub fn chunk_area_fraction(room: &RoomDef, chunk: [i32; 2]) -> f32 {
    let [x, y] = chunk.map(|v| v * 8);
    let mut area = 0;
    let mut overlap = 0;
    for r in &room.rects {
        area += r.w * r.h;
        let (x1, y1) = (x.max(r.x), y.max(r.y));
        let (x2, y2) = ((x + 8).min(r.get_x2()), (y + 8).min(r.get_y2()));
        if x2 >= x1 && y2 >= y1 {
            overlap += (x2 - x1) * (y2 - y1);
        }
    }
    if overlap <= 0 {
        0.0
    } else {
        overlap as f32 / area as f32
    }
}

/// IsoChunk's load-time admission for already spotted rooms; caller marks
/// spawned_rooms BEFORE allocating. No speculative spawning in unseen rooms.
pub fn should_spawn_chunk_room(
    room: &RoomDef,
    chunk: [i32; 2],
    spawned_rooms: &[i64],
    player_levels: &[i32],
    client: bool,
) -> bool {
    !client
        && room.done_spawn
        && !spawned_rooms.contains(&room.id)
        && player_levels.iter().any(|z| (room.level - *z).abs() <= 1)
        && chunk_area_fraction(room, chunk) > 0.0
}

#[derive(Debug)]
pub struct RoomSpawned<T> {
    pub actor: T,
    pub square: [i32; 3],
    pub position: [f32; 3],
    pub direction: IsoDirections,
}

/// VirtualZombieManager.addZombiesToMap(...,false) when the full building is
/// streamed, or addIndoorZombiesToChunk when `chunk` is Some. Host callback
/// MUST implement createRealZombieAlways after the direction/choice draws
/// (including constructor, original toughness, initial specX/specY and key
/// draws) using this same Rand. Returning None preserves failed choice.
/// No actors are constructed here from density alone.
/// The caller owns roomSpotted/doneSpawn, chunk spawned-room flags and alarm
/// cancellation; the returned positions are the final Java 0.2..0.7 offsets.
pub fn spawn_room<R: JavaRandom, T>(
    room: &RoomDef,
    count: i32,
    chunk: Option<[i32; 2]>,
    f: RoomSpawnFacts,
    rand: &mut RandAbstract<R>,
    square: impl Fn([i32; 3]) -> Option<SpawnSquare>,
    create: impl FnMut(&mut RandAbstract<R>, [i32; 3], IsoDirections) -> Result<Option<T>, String>,
) -> Result<Vec<RoomSpawned<T>>, String> {
    let mut result = Vec::new();
    spawn_room_into(room, count, chunk, f, rand, square, create, &mut result)?;
    Ok(result)
}

/// VirtualZombieManager.addZombiesToMap/addIndoorZombiesToChunk: append each
/// successfully constructed actor before advancing to the next choice. The
/// live host retains these actors even if a later constructor reports an
/// unsupported operation; no additional RNG draws are made after that error.
#[allow(clippy::too_many_arguments)] // the Java signature plus the state passed explicitly instead of singletons
pub fn spawn_room_into<R: JavaRandom, T>(
    room: &RoomDef,
    count: i32,
    chunk: Option<[i32; 2]>,
    f: RoomSpawnFacts,
    rand: &mut RandAbstract<R>,
    square: impl Fn([i32; 3]) -> Option<SpawnSquare>,
    mut create: impl FnMut(&mut RandAbstract<R>, [i32; 3], IsoDirections) -> Result<Option<T>, String>,
    result: &mut Vec<RoomSpawned<T>>,
) -> Result<(), String> {
    if f.zombies_disabled || f.client || count <= 0 || chunk.is_none() && f.tutorial {
        return Ok(());
    }
    let mut count = chunk.map_or(count, |c| {
        (count as f32 * chunk_area_fraction(room, c)).ceil() as i32
    });
    if count <= 0 {
        return Ok(());
    }
    let mut choices = Vec::new();
    let mut best = Vec::new();
    for r in &room.rects {
        let (mut x1, mut y1, mut x2, mut y2) = (r.x, r.y, r.get_x2(), r.get_y2());
        if let Some([cx, cy]) = chunk {
            x1 = x1.max(cx * 8);
            y1 = y1.max(cy * 8);
            x2 = x2.min((cx + 1) * 8);
            y2 = y2.min((cy + 1) * 8);
        }
        for x in x1..x2 {
            for y in y1..y2 {
                let p = [x, y, room.level];
                if can_spawn_at(p, &square) {
                    choices.push(p);
                    if chunk.is_none() && square(p).is_some_and(|s| !s.seen) {
                        best.push(p);
                    }
                }
            }
        }
    }
    count = count.min(choices.len() as i32);
    // The full-building branch adds each unseen square twice, after count cap.
    choices.extend_from_slice(&best);
    choices.extend_from_slice(&best);
    for _ in 0..count {
        if choices.is_empty() {
            break;
        }
        let direction = IsoDirections::get_random(rand);
        let p = choices[rand.next(choices.len() as i32) as usize];
        if square(p).is_none_or(|s| s.water) {
            continue;
        }
        let Some(actor) = create(rand, p, direction)? else {
            continue;
        };
        let position = [
            p[0] as f32 + rand.next_range(2, 8) as f32 / 10.0,
            p[1] as f32 + rand.next_range(2, 8) as f32 / 10.0,
            p[2] as f32,
        ];
        // Java removes one choice in the chunk branch, up to three otherwise.
        for _ in 0..if chunk.is_some() { 1 } else { 3 } {
            if let Some(i) = choices.iter().position(|q| *q == p) {
                choices.remove(i);
            }
        }
        result.push(RoomSpawned {
            actor,
            square: p,
            position,
            direction,
        });
    }
    Ok(())
}

/// Exact Java JNI add-zombie record, NOT the native on-disk zpop format.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct NativeSpawnRecord {
    pub position: [f32; 3],
    pub direction: IsoDirections,
    pub descriptor_id: i32,
    pub state_flags: i32,
    pub path_target: Option<[i32; 2]>,
    pub persistent_id: i32,
}
impl NativeSpawnRecord {
    pub const SIZE: usize = 33;
    pub fn read_batch(bytes: &[u8]) -> Result<Vec<Self>, String> {
        if !bytes.len().is_multiple_of(Self::SIZE) {
            return Err("truncated native add-zombie record".into());
        }
        let mut b = ByteBuffer::wrap(bytes);
        let mut out = Vec::with_capacity(bytes.len() / Self::SIZE);
        while b.remaining() > 0 {
            let position = [b.get_float()?, b.get_float()?, b.get_float()?];
            if !position.iter().all(|v| v.is_finite()) {
                return Err("nonfinite native zombie position".into());
            }
            let direction = IsoDirections::from_index(i32::from(b.get()?));
            let descriptor_id = b.get_int()?;
            let state_flags = b.get_int()?;
            let x = b.get_int()?;
            let y = b.get_int()?;
            let persistent_id = b.get_int()?;
            out.push(Self {
                position,
                direction,
                descriptor_id,
                state_flags,
                path_target: (x != i32::MIN).then_some([x, y]),
                persistent_id,
            });
        }
        Ok(out)
    }
    pub fn square(&self) -> [i32; 3] {
        self.position.map(pz_math::fastfloor)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NativeAdmission {
    Drop,
    ReturnVirtual,
    Standing,
    Moving,
}
/// Java updateMain/addZombieStanding/addZombieMoving gates, before actual
/// VirtualZombieManager construction, sitting/crawling/fake-dead handling.
#[allow(clippy::too_many_arguments)] // the Java signature plus the state passed explicitly instead of singletons
pub fn admit_native_record(
    record: &mut NativeSpawnRecord,
    new_chunk: bool,
    room: bool,
    edge: bool,
    stale: bool,
    solid_floor: bool,
    allow_player_spawn: bool,
    last_stand: bool,
) -> NativeAdmission {
    if new_chunk && room {
        return NativeAdmission::Drop;
    }
    if edge {
        record.path_target = None;
    }
    if stale {
        return NativeAdmission::Drop;
    }
    if !solid_floor {
        return NativeAdmission::ReturnVirtual;
    }
    if !last_stand && !allow_player_spawn {
        return NativeAdmission::Drop;
    }
    if record.path_target.is_some() {
        NativeAdmission::Moving
    } else {
        NativeAdmission::Standing
    }
}

/// Java PlayerSpawns.PlayerSpawn.allowZombie for a spawn inside a real
/// building. `bounds` are the BuildingDef x,y,x2,y2 (exclusive high side).
/// The owner keeps this protection for the original ten seconds after the
/// first update, and calls this for every active player spawn.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PlayerSpawnProtection {
    pub building: Option<u32>,
    pub room: Option<u32>,
    pub bounds: [i32; 4],
}
impl PlayerSpawnProtection {
    pub fn allows(
        &self,
        removal: i32,
        square: [i32; 3],
        building: Option<u32>,
        room: Option<u32>,
    ) -> bool {
        match removal {
            1 | 2 => {
                let Some(id) = self.building else {
                    return true;
                };
                if building == Some(id) {
                    return false;
                }
                if removal == 1 {
                    let [x, y, x2, y2] = self.bounds;
                    if square[0] >= x - 15
                        && square[0] < x2 + 15
                        && square[1] >= y - 15
                        && square[1] < y2 + 15
                    {
                        return false;
                    }
                }
                true
            }
            3 => self.room.is_none() || self.room != room,
            _ => true,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::iso::room_def::RoomRect;
    use super::*;
    use std::collections::VecDeque;
    struct Scripted(VecDeque<(i32, i32)>);
    impl JavaRandom for Scripted {
        fn next_int_bound(&mut self, bound: i32) -> i32 {
            let (expected, value) = self.0.pop_front().expect("unexpected spawn draw");
            assert_eq!(bound, expected);
            value
        }
        fn next_float(&mut self) -> f32 {
            panic!("room selection uses integer draws")
        }
    }
    fn rng(draws: &[(i32, i32)]) -> RandAbstract<Scripted> {
        RandAbstract::new(Scripted(draws.iter().copied().collect()))
    }
    fn room(w: i32, h: i32) -> RoomDef {
        let mut r = RoomDef::new(42, "bedroom".into());
        r.rects.push(RoomRect { x: 0, y: 0, w, h });
        r.calculate_bounds();
        r
    }
    fn facts() -> RoomSpawnFacts {
        RoomSpawnFacts {
            zombies_disabled: false,
            client: false,
            last_stand: false,
            tutorial: false,
            zombies: 4,
            building_rooms: Some(10),
            meta_intensity: None,
        }
    }
    #[test]
    fn indoor_count_uses_original_loot_intensity_and_cached_count() {
        let mut r = room(12, 10);
        let f = RoomSpawnFacts {
            meta_intensity: Some(255),
            ..facts()
        };
        let mut rand = rng(&[(300, 299), (2, 0), (2, 1)]);
        assert_eq!(cached_room_count(&mut r, f, &mut rand).unwrap(), 8);
        assert_eq!(cached_room_count(&mut r, f, &mut rand).unwrap(), 8);
        assert!(rand.rand.0.is_empty());
        let mut rand = rng(&[]);
        assert_eq!(
            room_spawn_count(
                &r,
                RoomSpawnFacts {
                    zombies_disabled: true,
                    ..f
                },
                &mut rand
            )
            .unwrap(),
            0
        );
    }
    #[test]
    fn large_building_branch_preserves_negative_original_count() {
        let r = room(5, 8);
        let f = RoomSpawnFacts {
            building_rooms: Some(105),
            ..facts()
        };
        let mut rand = rng(&[(10, 4)]);
        assert_eq!(room_spawn_count(&r, f, &mut rand).unwrap(), -9);
        assert!(rand.rand.0.is_empty());
    }
    #[test]
    fn spawn_admission_distinguishes_unloaded_and_closed_corridor() {
        let facts = |adjacent| SpawnSquare {
            free: true,
            seen: false,
            water: false,
            adjacent,
        };
        assert!(can_spawn_at([0; 3], &|_| Some(facts([None; 4]))));
        assert!(!can_spawn_at([0; 3], &|_| Some(facts([Some(true); 4]))));
        let corridor = |[x, y, _]: [i32; 3]| {
            if y != 0 || !(-1..=1).contains(&x) {
                return None;
            }
            Some(facts([Some(true), Some(true), Some(x == -1), Some(x == 1)]))
        };
        assert!(!can_spawn_at([0; 3], &corridor));
        let open = |p: [i32; 3]| {
            corridor(p).map(|mut s| {
                if p[0] == 1 {
                    s.adjacent[0] = Some(false);
                }
                s
            })
        };
        assert!(can_spawn_at([0; 3], &open));
    }
    #[test]
    fn full_room_unseen_weighting_and_constructor_draws_are_interleaved() {
        let r = room(2, 1);
        let mut rand = rng(&[
            (8, 2),
            (4, 3),
            (1000, 9),
            (6, 0),
            (6, 5),
            (8, 6),
            (1, 0),
            (1000, 8),
            (6, 1),
            (6, 2),
        ]);
        let result = spawn_room(
            &r,
            2,
            None,
            facts(),
            &mut rand,
            |[x, y, _]| {
                (y == 0 && (0..2).contains(&x)).then_some(SpawnSquare {
                    free: true,
                    seen: x == 0,
                    water: false,
                    adjacent: [None; 4],
                })
            },
            |rand, _, _| Ok(Some(rand.next(1000))),
        )
        .unwrap();
        assert_eq!(result[0].square, [1, 0, 0]);
        assert_eq!(result[0].position, [1.2, 0.7, 0.0]);
        assert_eq!(result[0].actor, 9);
        assert_eq!(result[1].square, [0, 0, 0]);
        assert_eq!(result[1].position, [0.3, 0.4, 0.0]);
        assert!(rand.rand.0.is_empty());
    }
    #[test]
    fn live_room_keeps_first_actor_if_second_constructor_fails() {
        let r = room(2, 1);
        let mut rand = rng(&[(8, 0), (2, 0), (6, 0), (6, 0), (8, 1), (1, 0)]);
        let mut out = Vec::new();
        let result = spawn_room_into(
            &r,
            2,
            None,
            facts(),
            &mut rand,
            |[x, y, _]| {
                (y == 0 && (0..2).contains(&x)).then_some(SpawnSquare {
                    free: true,
                    seen: true,
                    water: false,
                    adjacent: [None; 4],
                })
            },
            |_, p, _| {
                if p[0] == 0 {
                    Ok(Some(17))
                } else {
                    Err("constructor not implemented".into())
                }
            },
            &mut out,
        );
        assert_eq!(result.unwrap_err(), "constructor not implemented");
        assert_eq!(out.len(), 1);
        assert_eq!(out[0].actor, 17);
        assert_eq!(out[0].square, [0, 0, 0]);
        assert!(rand.rand.0.is_empty());
    }
    #[test]
    fn loaded_chunk_fraction_and_spawned_room_gate() {
        let mut r = room(10, 4);
        r.done_spawn = true;
        assert_eq!(chunk_area_fraction(&r, [0, 0]), 0.8);
        assert_eq!(chunk_area_fraction(&r, [1, 0]), 0.2);
        assert!(should_spawn_chunk_room(&r, [1, 0], &[], &[1], false));
        assert!(!should_spawn_chunk_room(&r, [1, 0], &[42], &[1], false));
        assert!(!should_spawn_chunk_room(&r, [1, 0], &[], &[2], false));
        let mut rand = rng(&[(8, 0), (8, 7), (6, 0), (6, 0)]);
        let result = spawn_room(
            &r,
            2,
            Some([1, 0]),
            facts(),
            &mut rand,
            |_| {
                Some(SpawnSquare {
                    free: true,
                    seen: false,
                    water: false,
                    adjacent: [None; 4],
                })
            },
            |_, _, _| Ok(Some(())),
        )
        .unwrap();
        assert_eq!(result.len(), 1);
        assert_eq!(result[0].square, [9, 3, 0]);
        assert!(rand.rand.0.is_empty());
    }
    #[test]
    fn native_java_batch_preserves_id_flags_and_edge_admission() {
        let mut bytes = Vec::new();
        for v in [1.25f32, 2.5, 0.0] {
            bytes.extend(v.to_be_bytes());
        }
        bytes.push(6);
        for v in [12i32, 21, 30, 40, 99] {
            bytes.extend(v.to_be_bytes());
        }
        let mut record = NativeSpawnRecord::read_batch(&bytes).unwrap()[0];
        assert_eq!(record.direction, IsoDirections::E);
        assert_eq!(record.state_flags, 21);
        assert_eq!(record.persistent_id, 99);
        assert_eq!(
            admit_native_record(&mut record, false, false, false, false, true, true, false),
            NativeAdmission::Moving
        );
        assert_eq!(
            admit_native_record(&mut record, false, false, true, false, true, true, false),
            NativeAdmission::Standing
        );
        assert_eq!(record.path_target, None);
        assert_eq!(
            admit_native_record(&mut record, false, false, false, false, false, true, false),
            NativeAdmission::ReturnVirtual
        );
        assert_eq!(
            admit_native_record(&mut record, true, true, false, false, true, true, false),
            NativeAdmission::Drop
        );
        assert!(NativeSpawnRecord::read_batch(&bytes[..32]).is_err());
    }
    #[test]
    fn original_player_spawn_building_and_room_protection() {
        let s = PlayerSpawnProtection {
            building: Some(5),
            room: Some(8),
            bounds: [20, 20, 30, 30],
        };
        assert!(!s.allows(1, [44, 44, 0], None, None));
        assert!(s.allows(1, [45, 44, 0], None, None));
        assert!(!s.allows(2, [100, 100, 0], Some(5), None));
        assert!(s.allows(2, [22, 22, 0], None, None));
        assert!(!s.allows(3, [22, 22, 0], Some(5), Some(8)));
        assert!(s.allows(4, [22, 22, 0], Some(5), Some(8)));
    }
}
