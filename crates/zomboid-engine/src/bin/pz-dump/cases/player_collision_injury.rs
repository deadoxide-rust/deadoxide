//! Differential partner of PlayerCollisionInjuryProbe.java.
use std::fmt::Write;
use zomboid_engine::{java::Random,zombie::{
    characters::{body_damage::body_damage::BodyDamage,player_runtime::{BareHandsIdentity,LocalPlayer,LocalPlayerSpawn},player_collision::{damage_while_in_trees,fallen_on_knees},survivor_desc::SurvivorDesc},
    core::{random::rand_abstract::RandAbstract,skinnedmodel::visual::human_visual::HumanVisual},
    scripting::objects::resource_location::ResourceLocation,
}};
pub fn playercollisioninjury()->Result<String,String>{
    let mut out=String::new();
    let mut init=RandAbstract::new(Random::new(42));
    let mut p=LocalPlayer::new(&mut init,LocalPlayerSpawn{x:8280,y:11670,z:0,descriptor:Some(SurvivorDesc::default()),last_stand:false},&mut 0,|r|BareHandsIdentity::create_plain(r,7,None),|_,_|Ok(HumanVisual::default()),|_,_|Ok(()))?;
    let mut n=0;
    for mode in 0..4{
        p.running=mode==1;
        p.xp.perk_list.retain(|(id,_)|id!="Nimble");
        p.xp.perk_list.push(("Nimble".to_owned(),if mode==3{5}else{0}));
        for trait_id in 0..5{
            for (name,id) in [("FastHealer",1),("SlowHealer",2),("ThinSkinned",3),("ThickSkinned",4),("Outdoorsman",4)]{
                p.traits.set(ResourceLocation::of(name)?,trait_id==id);
            }
            for severity in 1..=3{
                for i in 0..128{
                    let seed=i*2654435761_i64;
                    p.body_damage=BodyDamage::new(true);
                    if mode==3 {for part in &mut p.body_damage.body_parts {part.scratched=true;part.set_scratch_time(10.0);}}
                    p.base.human_visual=HumanVisual::default();
                    let mut rand=RandAbstract::new(Random::new(seed));
                    if mode<2 {damage_while_in_trees(&mut p,&mut rand,severity)?;}else{fallen_on_knees(&mut p,&mut rand,severity)?;}
                    write!(out,"COLLISION {n} {mode} {trait_id} {severity} {seed}").unwrap();
                    for (i,part) in p.body_damage.body_parts.iter().enumerate(){
                        let v=&p.base.human_visual;
                        let f=|b:i8| ((b as u8 as f32)/255.0).to_bits();
                        write!(out," {:x} {:x} {:x} {} {} {:x} {:x} {:x}",part.scratch_time.to_bits(),part.deep_wound_time.to_bits(),part.bleeding_time.to_bits(),u8::from(part.scratched),u8::from(part.deep_wounded),f(v.holes[i]),f(v.blood[i]),f(v.dirt[i])).unwrap();
                    }
                    let draws=rand.id();let next=rand.next(1000000);
                    writeln!(out," {draws} {next}").unwrap();
                    n+=1;
                }
            }
        }
    }
    Ok(out)
}

pub fn route(a: &[String]) -> Option<Result<String, String>> {
    Some(match a.get(1).map(String::as_str) {
        Some("playercollisioninjury") if a.len() == 3 => playercollisioninjury(),
        _ => return None,
    })
}
