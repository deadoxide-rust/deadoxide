//! Paired with PlayerEnduranceProbe.java, reporting raw Java float bits.
use std::path::Path;
use std::fmt::Write;
use zomboid_engine::zombie::{
    characters::{
        body_damage::nutrition::Nutrition, moodles::moodles::Moodles,
        player_endurance::{update_endurance, pacing_mod, recovery_mod, hyperthermia_mod, EnduranceInputs},
        stats::{CharacterStat, Stats}, traits::character_traits::CharacterTraits,
    },
    game_time::GameTime,
    scripting::objects::{moodle_type::MoodleType, resource_location::ResourceLocation},
    zomboid_globals::ZomboidGlobals,
};

fn f(v: f32) -> String { format!("{:x}", v.to_bits()) }

pub fn playerendurance(root: &Path) -> Result<String, String> {
    let globals = ZomboidGlobals::load_from_game(root)?;
    let run = globals.field("runningEnduranceReduce");
    let sprint = globals.field("sprintingEnduranceReduce");
    let idle = globals.field("imobileEnduranceReduce");
    let mut out = String::new();
    let _ = writeln!(out, "GLOBALS {:x} {:x} {:x}", run.to_bits(), sprint.to_bits(), idle.to_bits());
    for n in 0..97 {
        let (mut fitness, mut mask, mut heavy, mut end, mut hyper, mut regen) = (5,0,0,0,0,3);
        let (mut moving, mut running, mut sprinting, mut sneaking) = (false,false,false,false);
        let (mut fatigue, mut lipids, mut proteins, mut multiplier, mut before) = (0.25f32,0.0f32,0.0f32,1.0f32,0.5f32);
        match n {
            0..=10 => fitness = n,
            11..=21 => { fitness = n-11; moving = true; running = true; }
            22..=26 => heavy = n-22,
            27..=31 => { heavy = n-27; moving = true; }
            32..=36 => { heavy = n-32; moving = true; running = true; }
            37..=41 => { heavy = n-37; moving = true; sprinting = true; }
            42..=46 => { end = n-42; moving = true; }
            47..=51 => { hyper = n-47; moving = true; running = true; }
            52..=56 => regen = n-51,
            57..=63 => mask = [1,2,4,8,16,32,57][(n-57) as usize],
            64..=70 => { mask = [1,2,4,8,16,32,3][(n-64) as usize]; moving = true; running = true; }
            71..=75 => { fatigue = [0.,0.5,0.75,1.,0.99][(n-71) as usize]; moving = n==75; }
            76..=81 => {
                lipids = [-1000.,-1001.,-1500.,-1501.,0.,-1501.][(n-76) as usize];
                proteins = [0.,0.,0.,0.,-1001.,-1501.][(n-76) as usize];
            }
            82 => { moving = true; running = true; sneaking = true; }
            83 => { moving = true; sneaking = true; end=2; multiplier=3.; }
            84 => { moving = true; sneaking = true; heavy=4; end=2; }
            85 => { moving = true; running = true; before=0.00001; }
            86 => before=0.99999,
            87 => { moving = true; running = true; multiplier=3.; }
            88 => { moving = true; running = true; end=3; }
            89 => running = true,
            90 => moving = true,
            91 => { moving = true; sprinting = true; sneaking = true; heavy=4; hyper=4; mask=5; }
            // sitting on the ground
            92 => {}
            93 => fatigue=0.9,
            94 => { heavy=4; multiplier=3.; }
            95 => { mask=5; regen=1; }
            96 => before=0.99999,
            _ => unreachable!(),
        }
        let speed = if moving && n!=90 { 0.05 } else { 0.0 };
        let mut stats=Stats::default();
        stats.set(CharacterStat::Fatigue, fatigue);
        stats.set(CharacterStat::Endurance, before);
        let mut moodles=Moodles::new();
        for (t,l) in [(MoodleType::HeavyLoad,heavy),(MoodleType::Endurance,end),(MoodleType::Hyperthermia,hyper)] {
            moodles.moodles[t as usize].level=l;
        }
        let mut traits=CharacterTraits::default();
        for (i,t) in ["Overweight","Athletic","Asthmatic","Obese","Very Underweight","Emaciated"].iter().enumerate() {
            if mask & (1<<i)!=0 { traits.add(ResourceLocation::of(t)?); }
        }
        let mut nutrition=Nutrition::new();
        nutrition.lipids=lipids; nutrition.proteins=proteins;
        let multiplier=GameTime { multiplier,..GameTime::default() }.get_multiplier();
        running &= end<3;
        sprinting &= end<2;
        let facts=EnduranceInputs {
            current_speed:speed, running, sprinting, player_moving:moving, sneaking,
            dragging_corpse:false, sitting:n>=92, resting:false, in_vehicle:false,
            is_animal:false,game_client:false,game_server:false,fitness_level:fitness,multiplier,
            running_endurance_reduce:run,sprinting_endurance_reduce:sprint,imobile_endurance_reduce:idle,sitting_endurance_multiplier:globals.sitting_endurance_multiplier,end_regen:regen,
        };
        let input=format!("END {n} {fitness} {mask} {heavy} {end} {hyper} {regen} {} {} {} {} {} {} {} {} {} {} {} {} {}",
            moving as u8,running as u8,sprinting as u8,sneaking as u8,f(speed),
            f(stats.get(CharacterStat::Fatigue)),f(nutrition.lipids),f(nutrition.proteins),f(multiplier),
            f(stats.get(CharacterStat::Endurance)),f(pacing_mod(fitness)),f(hyperthermia_mod(hyper)),f(recovery_mod(fitness,&traits,&nutrition)));
        update_endurance(&mut stats,&moodles,&traits,&nutrition,facts)?;
        let _ = writeln!(out, "{input} {}",f(stats.get(CharacterStat::Endurance)));
    }
    Ok(out)
}

pub fn route(a: &[String]) -> Option<Result<String, String>> {
    Some(match a.get(1).map(String::as_str) {
        Some("playerendurance") if a.len() == 3 => playerendurance(Path::new(&a[2])),
        _ => return None,
    })
}
