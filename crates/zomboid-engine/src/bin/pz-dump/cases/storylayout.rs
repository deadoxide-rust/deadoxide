//! `pz-dump storylayout <root>`: what tests/original_probe/StoryLayoutProbe.java prints for the original vehicle stories,
//! from `zomboid_engine::zombie::randomized_world::vehicle_story_bodies`.
use std::fmt::Write as _;

use zomboid_engine::java::Random;
use zomboid_engine::zombie::core::random::rand_abstract::RandAbstract;
use zomboid_engine::zombie::iso::world_init::randomized_story_classes;
use zomboid_engine::zombie::randomized_world::registry::StoryList;
use zomboid_engine::zombie::randomized_world::vehicle_story_bodies::{
    init_spawner, VehicleStorySpawner,
};

fn storylayout() -> Result<String, String> {
    let mut o = String::new();
    let lists = randomized_story_classes();
    let stories = lists.iter().find(|(l, _)| *l == StoryList::Vehicle);
    let (_, stories) = stories.ok_or("no vehicle stories")?;
    for class in *stories {
        for seed in 0..40i32 {
            let mut rand = RandAbstract::new(Random::new(i64::from(seed)));
            // RVSHerdOnRoad has no layout: RandomizedVehicleStoryBase's own answers false
            let made = init_spawner(class, 6 + seed % 9, &mut rand);
            let ok = made.is_some();
            let mut s = made.unwrap_or_default();
            let _ = write!(
                o,
                "{class} {seed} {ok} {} {} {} {} {} script={} breed={}",
                s.smashed,
                s.east,
                s.burnt,
                s.remove_right_wheel,
                s.damage_right_wheel,
                s.script,
                s.breed
            );
            if *class == "RVSUtilityVehicle" {
                let u = &s.utility;
                let text = |t: Option<&str>| t.unwrap_or("null").to_string();
                let female = u.female_chance.map_or("null".into(), |c| c.to_string());
                let _ = write!(
                    o,
                    " zoneName={} scriptName={} outfits={} femaleChance={female} vehicleDistrib={} nbrOfItem={} addTrailer={} items={}",
                    text(u.zone_name),
                    text(u.script_name),
                    u.outfits,
                    text(u.vehicle_distrib),
                    u.nbr_of_item,
                    u.add_trailer,
                    u.items.is_some()
                );
            }
            let _ = writeln!(o, " next={}", rand.next(1_000_000));
            let f = seed as f32;
            for e in &mut s.elements {
                VehicleStorySpawner::place(e, [10000.5 + f, 11000.25 - f, 0.0], f * 0.37 - 5.0);
                let bits = [
                    e.position.x,
                    e.position.y,
                    e.direction,
                    e.width,
                    e.height,
                    e.z,
                ]
                .map(|v| format!("{:x}", v.to_bits()));
                let _ = writeln!(o, "  {} {}", e.id, bits.join(" "));
            }
        }
    }
    Ok(o)
}

pub fn route(a: &[String]) -> Option<Result<String, String>> {
    (a.get(1)? == "storylayout").then(storylayout)
}
