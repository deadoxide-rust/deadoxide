//! Differential partner of PlayerCombatProbe.java.
use std::fmt::Write;
use zomboid_engine::zombie::characters::player_combat::*;

pub fn playercombat()->Result<String,String>{
    let mut out=String::new();
    let w=ShoveWeapon::BARE_HANDS;
    writeln!(out,"WEAPON {:x} {:x} {:x} {:x} {:x}",w.max_range.to_bits(),w.min_angle.to_bits(),w.max_angle.to_bits(),w.push_back_mod.to_bits(),w.hit_angle_mod.to_bits()).unwrap();
    let owner=ShoveOwner{position:[0.0;3],forward:[1.0,0.0]};
    for n in 0..128usize{
        let strength=(n%11) as i32;
        let end=(n%5) as i32;
        let heavy=((n/3)%5) as i32;
        let panic=((n/7)%5) as i32;
        let strong=n%4==1;
        let weak=n%4==2;
        let endurance=[1.0,0.5,0.49,0.25,0.1][n%5];
        let split=[0.1,0.4,0.8,4.0][(n/5)%4];
        let range_delta=[0.3,1.0,1.5,2.0][(n/11)%4];
        let x=[0.0,0.25,0.8,1.1,-0.5][n%5];
        let y=[0.0,0.25,-0.5][(n/3)%3];
        let t=ShoveTarget{id:0,position:[x,y,0.0],head:None,pelvis:None,prone_end:None,standing:true,shootable:true,dead:false,fake_dead:false,grapple_only:false,lunging_at_owner:false,resident:true,blocked:false};
        let result=resolve_shove(owner,w,&t,ShoveForceInput{damage_split:split,range_delta,strength,endurance,strong,weak,critical:false,always_knocked_down:false});
        writeln!(out,"HIT {n} {:x} {} {:x} {:x} {:x} {:x}",strength_modifier(strength).to_bits(),shove_critical_chance(strength,end,heavy,panic,false,false) as i32,
            result.hit_direction[0].to_bits(),result.hit_direction[1].to_bits(),result.hit_force.to_bits(),shove_stagger_time(result.hit_force,strength).to_bits()).unwrap();
    }
    Ok(out)
}

pub fn route(a: &[String]) -> Option<Result<String, String>> {
    Some(match a.get(1).map(String::as_str) {
        Some("playercombat") if a.len() == 3 => playercombat(),
        _ => return None,
    })
}
