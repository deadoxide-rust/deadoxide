//! Differential partner of PlayerWindowLockProbe.java.
use std::fmt::Write;
use zomboid_engine::{
    java::Random,
    zombie::{
        characters::{player_window::{open_window_attempt,open_window_exertion,WindowAttempt},stats::{Stats,CharacterStat}},
        core::random::rand_abstract::RandAbstract,
    },
};

pub fn playerwindowlock() -> Result<String,String> {
    let mut out=String::new();
    let mut n=0;
    for mode in 0..5 {
        let locked=mode!=0;
        let permanent=mode==3||mode==4;
        let exterior=mode!=1&&mode!=4;
        for strength in 0..=10 {
            for burglar in [false,true] {
                for seed in [0i64,1,2,3,4,5,6,7,8,9,42,12345,987654321] {
                    let fitness=(seed%11) as i32;
                    let jogger=seed&1!=0;
                    let before=if seed==0 {0.001f32} else {0.75f32};
                    let mut stats=Stats::default();
                    stats.set(CharacterStat::Endurance,before);
                    let exertion=open_window_exertion(fitness);
                    stats.remove(CharacterStat::Endurance,if jogger {exertion*0.9} else {exertion});
                    let mut rand=RandAbstract::new(Random::new(seed));
                    let attempt=open_window_attempt(strength,burglar,locked,permanent,exterior,|max|rand.next(max));
                    let (outcome,stop,broken)=match attempt {
                        WindowAttempt::Struggle=>("struggle","-",false),
                        WindowAttempt::Success=>("success","-",false),
                        WindowAttempt::Fail=>("fail","fail",false),
                        WindowAttempt::BreakLock=>{
                            // DummyCharacterSoundEmitter.playSound, as in the headless original probe.
                            rand.next(i32::MAX);
                            ("fail","fail",true)
                        }
                    };
                    let draws=rand.id();
                    let next=rand.next(1000000);
                    writeln!(out,"LOCK {n} {mode} {strength} {fitness} {} {} {seed} {:x} {outcome} {stop} {} {} {:x} {draws} {next}",
                        u8::from(burglar),u8::from(jogger),before.to_bits(),u8::from(permanent||broken),u8::from(!broken),stats.get(CharacterStat::Endurance).to_bits()).unwrap();
                    n+=1;
                }
            }
        }
    }
    Ok(out)
}

pub fn route(a: &[String]) -> Option<Result<String, String>> {
    Some(match a.get(1).map(String::as_str) {
        Some("playerwindowlock") if a.len() == 3 => playerwindowlock(),
        _ => return None,
    })
}
