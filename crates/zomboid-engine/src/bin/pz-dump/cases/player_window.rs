//! Differential partner of PlayerWindowProbe.java. Ordinary intact,
//! unlocked and unbarricaded windows only. Geometry supplies can_climb.
use std::fmt::Write;
use zomboid_engine::zombie::{
    characters::player_context::ordinary_window_context,
    iso::iso_directions::IsoDirections,
};

pub fn playerwindow() -> Result<String,String> {
    use IsoDirections::*;
    let mut out=String::new();
    let mut n=0;
    for dir in [N,W,S,E] {
        for open in [false,true] {
            for standable in [false,true] {
                for seconds in [0.0f32,0.125,f32::from_bits(0.5f32.to_bits()-1),0.5,f32::from_bits(0.5f32.to_bits()+1),1.0] {
                    let can_climb=open&&standable;
                    let action=ordinary_window_context(open,seconds,can_climb);
                    writeln!(out,"WINDOW {n} {} {:x} {} {} {} {}",dir.name(),seconds.to_bits(),
                        u8::from(open),u8::from(can_climb),u8::from(action.is_some()),
                        action.map_or("-",|a|a.name())).unwrap();
                    n+=1;
                }
            }
        }
    }
    Ok(out)
}

pub fn route(a: &[String]) -> Option<Result<String, String>> {
    Some(match a.get(1).map(String::as_str) {
        Some("playerwindow") if a.len() == 3 => playerwindow(),
        _ => return None,
    })
}
