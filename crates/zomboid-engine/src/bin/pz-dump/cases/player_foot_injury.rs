//! Differential partner of PlayerFootInjuryProbe.java.
use std::fmt::Write;
use zomboid_engine::java::Random;
use zomboid_engine::zombie::{
    characters::{
        body_damage::{body_damage::BodyDamage, body_part::BodyPart},
        player_runtime::{BareHandsIdentity, FootInjuryInputs, LocalPlayer, LocalPlayerSpawn},
        survivor_desc::SurvivorDesc,
    },
    core::{random::rand_abstract::RandAbstract,skinnedmodel::visual::human_visual::HumanVisual},
    scripting::objects::resource_location::ResourceLocation,
};

fn part(out:&mut String,p:&BodyPart,severity:i32)->Result<(),String>{
    for f in [p.health,p.scratch_time,p.cut_time,p.deep_wound_time,p.bleeding_time,p.get_pain(severity)] {
        write!(out," {:x}",f.to_bits()).map_err(|e|e.to_string())?;
    }
    for b in [p.scratched,p.cut,p.deep_wounded,p.have_glass,p.bleeding,p.is_infected] {
        write!(out," {}",u8::from(b)).map_err(|e|e.to_string())?;
    }
    Ok(())
}

pub fn playerfootinjury()->Result<String,String>{
    let mut out=String::new();
    let mut init_rand=RandAbstract::new(Random::new(42));
    let mut player=LocalPlayer::new(&mut init_rand,
        LocalPlayerSpawn{x:8280,y:11670,z:0,descriptor:Some(SurvivorDesc::default()),last_stand:false},
        &mut 0,|r|BareHandsIdentity::create_plain(r,7,None),
        |_,_|Ok(HumanVisual::default()),|_,_|Ok(()))?;
    player.set_resolved_position(8280.5,11670.5,0.0,Some((8280,11670,0)));
    let mut n=0;
    for mode in 0..10 {
        let facts=FootInjuryInputs {
            barefoot:mode!=3,
            broken_glass:matches!(mode,0|1|3|4|5),
            terrain_modifier:if mode>=5 {if mode==7 {2}else{1}}else{0},
            lock_fps:30,
        };
        player.walking=matches!(mode,1|6|9);
        player.running=mode==5;
        player.sprinting=mode==7;
        for severity in 1..=3 {
            for trait_id in 0..3 {
                player.traits.set(ResourceLocation::of("FastHealer")?,trait_id==1);
                player.traits.set(ResourceLocation::of("SlowHealer")?,trait_id==2);
                for seed in [0i64,1,42,12345,2654435761,987654321] {
                    player.body_damage=BodyDamage::new(true);
                    if matches!(mode,6|7) {
                        for p in &mut player.body_damage.body_parts[15..17] {
                            p.scratched=true;
                            p.set_scratch_time(if mode==6 {25.0}else{35.0});
                        }
                    }
                    player.foot_injury_timer=if (5..=7).contains(&mode){8499.0}else if mode==8{0.25}else{0.0};
                    let mut rand=RandAbstract::new(Random::new(seed));
                    for step in 0..5 {
                        player.update_foot_injuries(facts,1.0,severity,&mut rand)?;
                        write!(out,"FOOT {n} {mode} {severity} {trait_id} {seed} {step} {:x}",player.foot_injury_timer.to_bits()).map_err(|e|e.to_string())?;
                        part(&mut out,&player.body_damage.body_parts[15],severity)?;
                        part(&mut out,&player.body_damage.body_parts[16],severity)?;
                        let draws=rand.id();
                        let next=rand.next(1000000);
                        writeln!(out," {draws} {next}").map_err(|e|e.to_string())?;
                        n+=1;
                    }
                }
            }
        }
    }
    Ok(out)
}

pub fn route(a: &[String]) -> Option<Result<String, String>> {
    Some(match a.get(1).map(String::as_str) {
        Some("playerfootinjury") if a.len() == 3 => playerfootinjury(),
        _ => return None,
    })
}
