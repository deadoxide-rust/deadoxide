use std::collections::{BTreeMap, BTreeSet};

use super::super::animal_data::AnimalEnv;
use super::super::iso_animal::tests::{definitions, rand};
use super::super::iso_animal::{AnimalDefs, IsoAnimal};
use super::ground::*;
use super::interaction::Shears;
use super::*;
use crate::zombie::characters::animals::animal_gene::Rand;
use crate::zombie::characters::animals::animal_zone::AnimalZone;
use crate::zombie::iso::iso_meta_grid::AnimalZoneRef;

/// A flat field of 100 x 100 squares, with walls, one trough and one player
#[derive(Default)]
struct Field {
    /// Pairs of squares nothing walks between
    walls: BTreeSet<(Square, Square)>,
    /// The west side of the square is a low fence
    fences: BTreeSet<Square>,
    trough: Option<(Square, f32)>,
    player: Option<Person>,
    items: BTreeMap<ItemKey, ItemFacts>,
    dropped: Vec<String>,
}

impl AnimalGround for Field {
    fn loaded(&self, (x, y, z): Square) -> bool {
        (0..100).contains(&x) && (0..100).contains(&y) && z == 0
    }
    fn chunk_loaded(&self, x: i32, y: i32) -> bool {
        self.loaded((x, y, 0))
    }
    fn is_free(&self, sq: Square, _count_characters: bool) -> bool {
        self.loaded(sq)
    }
    fn have_roof(&self, _sq: Square) -> bool {
        false
    }
    fn has_smoke(&self, _sq: Square) -> bool {
        false
    }
    fn has_water(&self, _sq: Square) -> bool {
        false
    }
    fn has_puddle(&self, _sq: Square) -> bool {
        false
    }
    fn has_grass(&self, _sq: Square) -> bool {
        false
    }
    fn remove_grass(&mut self, _sq: Square) {}
    fn is_blocked_to(&self, sq: Square, to: Square) -> bool {
        self.walls.contains(&(sq, to)) || self.walls.contains(&(to, sq))
    }
    fn is_wall_to(&self, sq: Square, to: Square) -> bool {
        self.is_blocked_to(sq, to)
    }
    fn is_window_to(&self, _sq: Square, _to: Square) -> bool {
        false
    }
    fn is_hoppable_to(&self, sq: Square, to: Square) -> bool {
        sq.1 == to.1 && self.fences.contains(if sq.0 > to.0 { &sq } else { &to })
    }
    fn solid_floor(&self, sq: Square) -> bool {
        self.loaded(sq)
    }
    fn stairs(&self, _sq: Square, _to: Square) -> Option<bool> {
        None
    }
    fn apparent_z(&self, sq: Square) -> f32 {
        sq.2 as f32
    }
    fn hoppable(&self, sq: Square, west: bool) -> bool {
        west && self.fences.contains(&sq)
    }
    fn door_or_window_stops(&mut self, _from: Square, _to: Square) -> bool {
        false
    }
    fn in_building(&self, _sq: Square) -> bool {
        false
    }
    fn movement_mod(
        &mut self,
        _sq: Option<Square>,
        _feeler: Option<Square>,
        _z: f32,
        _rand: &mut Rand,
    ) -> f32 {
        1.0
    }
    fn settle(
        &self,
        _last: Option<Square>,
        _current: Option<Square>,
        at: (f32, f32, f32),
    ) -> (f32, f32, f32) {
        at
    }
    fn animal_zone(&self, _id: (i64, i64)) -> Option<&AnimalZone> {
        None
    }
    fn zone_by_ref(&self, _zone: AnimalZoneRef) -> Option<&AnimalZone> {
        None
    }
    fn collides(&self, sq: Square, dx: i32, dy: i32, dz: i32) -> bool {
        let to = (sq.0 + dx, sq.1 + dy, sq.2 + dz);
        !self.loaded(to) || self.is_blocked_to(sq, to) || self.is_hoppable_to(sq, to)
    }
    fn line_collides(&self, _from: (f32, f32), _to: (f32, f32), _z: i32, _flags: i32) -> bool {
        false
    }
    fn slide_along_vehicles(&self, _at: (f32, f32, f32), next: (f32, f32)) -> (f32, f32) {
        next
    }
    fn can_attach_animal(&self, _sq: Square) -> bool {
        false
    }
    fn thumpable_between(&self, _from: Square, _to: Square) -> Option<ThumpTarget> {
        None
    }
    fn thump(&mut self, _target: ThumpTarget, _damage: f32) -> Thumped {
        Thumped::Standing
    }
    fn person(&self, who: Who) -> Option<Person> {
        self.player.filter(|_| who == Who::Player(0))
    }
    fn people(&self) -> Vec<Who> {
        self.player.iter().map(|_| Who::Player(0)).collect()
    }
    fn can_see(&self, _from: (f32, f32, f32), _who: Who) -> bool {
        true
    }
    fn item(&self, item: ItemKey, _milk_type: Option<&str>) -> Option<ItemFacts> {
        self.items.get(&item).cloned()
    }
    fn items_in(&self, _store: Store) -> Option<Vec<ItemKey>> {
        Some(Vec::new())
    }
    fn trough_of(&self, _item: ItemKey) -> Option<Square> {
        None
    }
    fn remove_fluid(&mut self, _item: ItemKey, _amount: f32) {}
    fn set_food(&mut self, _item: ItemKey, _hung_change: f32, _thirst_change: f32) {}
    fn use_drainable(&mut self, _item: ItemKey) -> Result<(), String> {
        Ok(())
    }
    fn eat_up(&mut self, item: ItemKey, _on_ground: bool, _by: Replacement) -> Result<(), String> {
        self.items.remove(&item);
        Ok(())
    }
    fn trough_eaten(&mut self, _trough: Square) {}
    fn trough_water(&self, trough: Square) -> f32 {
        self.trough.filter(|t| t.0 == trough).map_or(0.0, |t| t.1)
    }
    fn trough_drink(&mut self, _trough: Square, amount: f32) {
        if let Some(t) = &mut self.trough {
            t.1 -= amount;
        }
    }
    fn trough_north(&self, _trough: Square) -> bool {
        false
    }
    fn drop_item(
        &mut self,
        kind: &str,
        _weight: Option<f32>,
        _sq: Square,
        _at: (f32, f32),
    ) -> Result<(), String> {
        self.dropped.push(kind.to_string());
        Ok(())
    }
    fn create_egg(&mut self, _kind: &str) -> Result<Option<ItemKey>, String> {
        Ok(None)
    }
    fn fertilize_egg(&mut self, _egg: ItemKey, _hatch: &FertileEgg) -> Result<(), String> {
        Ok(())
    }
    fn egg_in_container(&mut self, _egg: ItemKey, _animal_id: i32) -> Result<(), String> {
        Ok(())
    }
    fn drop_egg(&mut self, _egg: ItemKey, _sq: Square, _at: (f32, f32)) -> Result<(), String> {
        Ok(())
    }
    fn egg_in_vehicle(&mut self, _egg: ItemKey, _vehicle: i32) -> Result<bool, String> {
        Ok(false)
    }
    fn update_egg(&mut self, _egg: ItemKey) -> Result<Option<EggHatch>, String> {
        Ok(None)
    }
    fn vehicle_speed(&self, _vehicle: i32) -> f32 {
        0.0
    }
    fn vehicle_square(&self, _vehicle: i32) -> Option<Square> {
        None
    }
    fn zone_square(&self, _sq: Square) -> Option<ZoneSquare> {
        Some(ZoneSquare::default())
    }
    fn sound_heard(&self, _at: (f32, f32, f32), _wild: bool) -> Option<HeardSound> {
        None
    }
}

fn tick() -> Tick {
    Tick {
        env: AnimalEnv {
            multiplier: 1.0,
            ..AnimalEnv::default()
        },
        thirty_fps_multiplier: 1.0,
        world_age_hours: 0.0,
        rain_intensity: 0.0,
        puddles_size: 0.0,
        lock_fps: 60,
        wall_millis: 1_000_000,
    }
}

/// One cow in the middle of a field, and what the closure does to it
fn with_cow(
    mut field: Field,
    test: impl FnOnce(&mut LiveAnimals, Key, &mut Cx) -> Result<(), String>,
) -> Result<Field, String> {
    let (defs, genome) = definitions();
    let defs = AnimalDefs {
        defs: &defs,
        genome: &genome,
    };
    let (tick, mut rand) = (tick(), rand());
    let breed = defs.get_def("cow").and_then(|d| d.breeds.first().cloned());
    let cow = IsoAnimal::new((50, 50, 0), "cow", breed, false, defs, &tick.env, &mut rand)?;
    let mut live = LiveAnimals::new(1);
    let id = live.insert(cow);
    live.add_to_world(id);
    let a = live.m(id);
    (a.animal.x, a.animal.y) = (50.5, 50.5);
    (a.next, a.last_pos) = ((50.5, 50.5), (50.5, 50.5));
    a.current = Some((50, 50, 0));
    let mut cx = Cx {
        defs,
        rand: &mut rand,
        tick: &tick,
        ground: &mut field,
    };
    test(&mut live, id, &mut cx)?;
    Ok(field)
}

fn keeper() -> Option<Person> {
    Some(Person {
        x: 51.5,
        y: 50.5,
        square: Some((51, 50, 0)),
        exists: true,
        width: 0.3,
        ..Person::default()
    })
}

#[test]
fn every_action_state_of_a_live_animal_has_its_state() {
    assert_eq!(
        AnimalState::of_action_state("FollowWall"),
        Some(AnimalState::FollowWall)
    );
    assert_eq!(AnimalState::of_action_state("onhook"), None);
}

#[test]
fn a_step_moves_the_animal_and_its_square() -> Result<(), String> {
    with_cow(Field::default(), |live, id, cx| {
        for _ in 0..3 {
            let at = live.a(id).at();
            live.m(id).last_pos = at;
            live.m(id).next = (at.0 + 0.25, at.1);
            live.postupdate(id, cx)?;
        }
        assert_eq!(live.a(id).at(), (51.25, 50.5));
        assert_eq!(live.a(id).current, Some((51, 50, 0)));
        assert!(!live.a(id).collided_this_frame);
        Ok(())
    })
    .map(|_| ())
}

#[test]
fn a_wall_stops_the_animal() -> Result<(), String> {
    let mut field = Field::default();
    field.walls.insert(((50, 50, 0), (51, 50, 0)));
    with_cow(field, |live, id, cx| {
        for _ in 0..8 {
            let at = live.a(id).at();
            live.m(id).last_pos = at;
            live.m(id).next = (at.0 + 0.25, at.1);
            live.postupdate(id, cx)?;
        }
        assert_eq!(live.a(id).current, Some((50, 50, 0)));
        assert!(live.a(id).collided_this_frame);
        Ok(())
    })
    .map(|_| ())
}

#[test]
fn leaving_the_walk_state_stops_the_animal() -> Result<(), String> {
    with_cow(Field::default(), |live, id, cx| {
        live.change_state(id, AnimalState::Walk, cx);
        assert!(live.a(id).moving && live.is_state_moving(id));
        live.change_state(id, AnimalState::Idle, cx);
        assert!(!live.a(id).moving);
        Ok(())
    })
    .map(|_| ())
}

#[test]
fn petting_calms_once_until_its_timer_ends() -> Result<(), String> {
    let field = Field {
        player: keeper(),
        ..Field::default()
    };
    with_cow(field, |live, id, cx| {
        live.m(id).animal.stress_level = 50.0;
        live.pet_animal(id, 0, cx)?;
        let calmer = live.a(id).animal.stress_level;
        // Rand.Next(-11, -7) with no husbandry
        assert!((39.0..43.0).contains(&calmer), "{calmer}");
        assert!((15000.0..25000.0).contains(&live.a(id).animal.pet_timer));
        live.pet_animal(id, 0, cx)?;
        assert_eq!(live.a(id).animal.stress_level, calmer);
        Ok(())
    })
    .map(|_| ())
}

#[test]
fn milking_moves_a_tenth_of_a_litre_to_the_bucket() -> Result<(), String> {
    let field = Field {
        player: keeper(),
        ..Field::default()
    };
    with_cow(field, |live, id, cx| {
        live.m(id).animal.data.milk_qty = 2.0;
        let mut bucket = 0.0;
        let mut fill = |_: &str, amount: f32| {
            bucket += amount;
            Ok(amount)
        };
        assert!(live.milk_animal(id, 0, (10.0, false), &mut fill, cx)?);
        assert!(!live.milk_animal(id, 0, (10.0, true), &mut fill, cx)?);
        assert_eq!(bucket, 0.1);
        assert_eq!(live.a(id).animal.milk_removed, 1);
        Ok(())
    })
    .map(|_| ())
}

#[test]
fn broken_shears_cut_no_wool() -> Result<(), String> {
    let field = Field {
        player: keeper(),
        ..Field::default()
    };
    let field = with_cow(field, |live, id, cx| {
        live.m(id).animal.data.wool_qty = 5.0;
        let shears = Shears {
            broken: true,
            uses: None,
            condition_lower: 10,
        };
        assert_eq!(live.shear_animal(id, 0, shears, cx)?, None);
        assert_eq!(live.a(id).animal.data.wool_qty, 5.0);
        Ok(())
    })?;
    assert!(field.dropped.is_empty());
    Ok(())
}

#[test]
fn a_dead_animal_is_reported_once() -> Result<(), String> {
    with_cow(Field::default(), |live, id, _| {
        live.die(id);
        live.die(id);
        let died = |e: &&Effect| matches!(e, Effect::Died { .. });
        assert_eq!(live.effects.iter().filter(died).count(), 1);
        Ok(())
    })
    .map(|_| ())
}
