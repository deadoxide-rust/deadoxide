//! Checks the port against the ORIGINAL game's output without needing Java: `tools/oracle.sh` stores the sha256 of
//! each Java probe's output once it is byte-identical to `pz-dump`; here the Rust side is recomputed over the
//! player's install and must still hash to the same value. Needs the game in the workspace's parent folder.
//! The hashes are per platform (`tests/golden/engine/<case>.<os>.sha256`: the outputs differ between Windows and
//! Linux, e.g. path separators); a case with no hash for this platform yet is skipped.
use std::path::{Path, PathBuf};
use std::process::Command;

use sha2::{Digest, Sha256};

fn game_root() -> Option<PathBuf> {
    let env_root = std::env::var_os("PZ_ROOT").or_else(|| std::env::var_os("PZ_GAME_ROOT"));
    let root = env_root
        .as_ref()
        .map(PathBuf::from)
        .unwrap_or_else(|| Path::new(env!("CARGO_MANIFEST_DIR")).join("../../.."));
    if env_root.is_some() {
        assert!(
            root.join("media/tile_definitions/newtiledefinitions.tiles")
                .is_file(),
            "invalid PZ_ROOT/PZ_GAME_ROOT: {}",
            root.display()
        );
    }
    root.join("media/tile_definitions/newtiledefinitions.tiles")
        .exists()
        .then_some(root)
}

/// tools/oracle.sh's scratch cache dir of a game case, `<repo>/target/oracle/pz-oracle-<case>`, spelled as the
/// script hands it to pz-dump (forward slashes; on Windows the drive form Git Bash gives, `C:/...`). The repository
/// is taken lexically (two folders up), not canonicalized: the repo can be a junction inside the game folder, and the
/// script spells the path the way it reached the repo, not the junction's target.
fn oracle_scratch(case: &str) -> String {
    let repo = Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .and_then(Path::parent)
        .expect("the repository folder");
    let repo = repo.to_string_lossy().replace('\\', "/");
    let repo = repo.strip_prefix("//?/").unwrap_or(&repo).to_string();
    format!("{repo}/target/oracle/pz-oracle-{case}")
}

fn check(case: &str, args: &[&str]) {
    check_as(case, case, args)
}

fn check_as(golden: &str, case: &str, args: &[&str]) {
    let Some(root) = game_root() else {
        eprintln!("SKIPPED {case}: no game install next to the workspace");
        return;
    };
    let os = if cfg!(windows) { "windows" } else { "linux" };
    let Ok(want) = std::fs::read_to_string(
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join(format!("../../tests/golden/engine/{golden}.{os}.sha256")),
    ) else {
        eprintln!(
            "SKIPPED {case}: no {os} golden hash yet (run sh tools/oracle.sh {golden} on {os})"
        );
        return;
    };
    let out = Command::new(env!("CARGO_BIN_EXE_pz-dump"))
        .arg(case)
        .arg(&root)
        .args(args)
        .output()
        .expect("run pz-dump");
    assert!(
        out.status.success(),
        "pz-dump {case} failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let got: String = Sha256::digest(&out.stdout)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    assert_eq!(got, want.trim(), "{case}: Rust output no longer matches the original's (run sh tools/oracle.sh {case} for a diff)");
}

#[test]
fn tiledefs_match_original() {
    check("tiledefs", &[]);
}

#[test]
fn playermove_matches_original() {
    check("playermove", &[]);
}

#[test]
fn playeraim_matches_original() {
    check("playeraim", &[]);
}

#[test]
fn playercontext_matches_original() {
    check("playercontext", &[]);
}

#[test]
fn playerwindow_matches_original() {
    check("playerwindow", &[]);
}

#[test]
fn playerwindowlock_matches_original() {
    check("playerwindowlock", &[]);
}

#[test]
fn playerwindowinjury_matches_original() {
    check("playerwindowinjury", &[]);
}

#[test]
fn playercollisioninjury_matches_original() {
    check("playercollisioninjury", &[]);
}

#[test]
fn playerlanding_matches_original() {
    check("playerlanding", &[]);
}

#[test]
fn playerclimb_matches_original() {
    check("playerclimb", &[]);
}

#[test]
fn playercombat_matches_original() {
    check("playercombat", &[]);
}

#[test]
fn playerfootinjury_matches_original() {
    check("playerfootinjury", &[]);
}

#[test]
fn playersneak_matches_original() {
    check("playersneak", &[]);
}

#[test]
fn playerendurance_matches_original() {
    check("playerendurance", &[]);
}

#[test]
fn playerdrink_matches_original() {
    check("playerdrink", &[]);
}

#[test]
fn playerconsumption_matches_original() {
    check("playerconsumption", &[]);
}

#[test]
fn playerneeds_matches_original() {
    check("playerneeds", &[]);
}

/// The colour half of the lighting library (tools/oracle.d/1720-lightingcolor.sh: the same save, window and files).
#[test]
fn lightingcolor_matches_original() {
    let Some(save) = profile_save() else {
        eprintln!("SKIPPED lightingcolor: the isolated profile's save is not present");
        return;
    };
    let tests = format!("{}/../../tests", env!("CARGO_MANIFEST_DIR"));
    check(
        "lightingcolor",
        &[
            &save,
            "8036",
            "11561",
            "19",
            "0",
            "0",
            "77",
            "62",
            &format!("{tests}/cutaway_walk.txt"),
            &format!("{tests}/lighting_color_scenarios.txt"),
        ],
    );
}

/// The torches of the lighting library (tools/oracle.d/7520-lightingtorch.sh: the same save and window as lightingcolor).
#[test]
fn lightingtorch_matches_original() {
    let Some(save) = profile_save() else {
        eprintln!("SKIPPED lightingtorch: the isolated profile's save is not present");
        return;
    };
    let tests = format!("{}/../../tests", env!("CARGO_MANIFEST_DIR"));
    check(
        "lightingtorch",
        &[
            &save,
            "8036",
            "11561",
            "19",
            "0",
            "0",
            "77",
            "62",
            &format!("{tests}/cutaway_walk.txt"),
            &format!("{tests}/lighting_torch_scenarios.txt"),
        ],
    );
}

/// The explored-area memory of the lighting library over a walk that turns away (tools/oracle.sh lightingmemory).
#[test]
fn lightingmemory_matches_original() {
    let Some(save) = profile_save() else {
        eprintln!("SKIPPED lightingmemory: the isolated profile's save is not present");
        return;
    };
    let tests = format!("{}/../../tests", env!("CARGO_MANIFEST_DIR"));
    check(
        "lightingmemory",
        &[
            &save,
            "8036",
            "11561",
            "19",
            "0",
            "0",
            "77",
            "62",
            &format!("{tests}/vision_memory_walk.txt"),
            &format!("{tests}/vision_memory_scenarios.txt"),
        ],
    );
}

#[test]
fn footstep_matches_original() {
    check("footstep", &[]);
}

/// The sound emitters, SoundManager and GameSounds with sound on, over the recording stand-in of FMOD.
#[test]
fn soundemitter_matches_original() {
    check("soundemitter", &["-", "6000"]);
}

/// The sounds from beyond the player: random ambients, gunfire, thunder, alarms, the power cut.
#[test]
fn metasounds_matches_original() {
    let Some(save) = profile_save() else {
        eprintln!("SKIPPED metasounds: the isolated profile's save is not present");
        return;
    };
    let mut args = vec![save.as_str()];
    args.extend("8036 11561 19 0 0 77 62 - 8000 8016 11540 8066 11580".split(' '));
    args.extend([
        "TownZone,Town,8034,11554,8,12",
        "TrailerPark,,8040,11540,10,8",
    ]);
    args.extend([
        "Region,General,8016,11540,12,40",
        "Region,Muldraugh,8030,11540,30,20",
    ]);
    args.push("NoPower,,8050,11560,10,10");
    check("metasounds", &args);
}

/// The ambience's parameters around the save's player, and the music's intensity and threat.
#[test]
fn ambience_matches_original() {
    let Some(save) = profile_save() else {
        eprintln!("SKIPPED ambience: the isolated profile's save is not present");
        return;
    };
    check(
        "ambience",
        &[
            &save,
            "8036",
            "11561",
            "19",
            "0",
            "0",
            "77",
            "62",
            "8016",
            "11540",
            "8066",
            "11580",
            "DeepForest,,7940,11500,60,60",
            "FarmLand,,8060,11530,30,20",
            "BirchForest,,8030,11590,20,10",
            "Nav,,8000,11545,70,6",
            "Vegitation,,8040,11555,10,10",
            "TownZone,Town,8034,11554,8,12",
            "TrailerPark,,7990,11560,20,20",
        ],
    );
}

/// The zombie.randomizedWorld stories (tools/oracle.d/1810-randomizedworld.sh).
#[test]
fn randomizedworld_matches_original() {
    let tests = format!("{}/../../tests", env!("CARGO_MANIFEST_DIR"));
    check(
        "randomizedworld",
        &[&format!("{tests}/randomized_world_scenarios.txt")],
    );
}

/// The zombie.randomizedWorld story selection (tools/oracle.d/1820-storyselect.sh).
#[test]
fn storyselect_matches_original() {
    let tests = format!("{}/../../tests", env!("CARGO_MANIFEST_DIR"));
    check(
        "storyselect",
        &[&format!("{tests}/story_select_scenarios.txt")],
    );
}

/// Where the vehicle stories put their things (tools/oracle.d/7690-storylayout.sh).
#[test]
fn storylayout_matches_original() {
    check("storylayout", &[]);
}

#[test]
fn newgamedress_matches_original() {
    // the port reads the worn visuals the original probe wrote into its scratch folder
    let scratch =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/oracle/pz-oracle-newgamedress");
    if !scratch.join("worn-1.txt").is_file() {
        eprintln!("SKIPPED newgamedress: run sh tools/oracle.sh newgamedress first (the probe's scratch folder)");
        return;
    }
    check("newgamedress", &[&scratch.to_string_lossy()]);
}

#[test]
fn playerstart_matches_original() {
    check("playerstart", &[]);
}

#[test]
fn playerinventory_matches_original() {
    check("playerinventory", &[]);
}

#[test]
fn playerinit_matches_original() {
    check("playerinit", &[]);
}

#[test]
fn adjustedpose_matches_original() {
    check("adjustedpose", &[]);
}

#[test]
fn exercisepose_matches_original() {
    check("exercisepose", &[]);
}

#[test]
fn maskedpose_matches_original() {
    check("maskedpose", &[]);
}

#[test]
fn bonepose_matches_original() {
    check("bonepose", &[]);
}

#[test]
fn humanpose_matches_original() {
    check("humanpose", &[]);
}

#[test]
fn skinning_matches_original() {
    check("skinning", &[]);
}

#[test]
fn fonts_matches_original() {
    // the second argument is the probe's scratch cache dir, unused by pz-dump
    check("fonts", &["-"]);
}

#[test]
fn mapsymbols_matches_original() {
    check("mapsymbols", &["-"]);
}

#[test]
fn lotheaders_match_original() {
    check("lotheaders", &["Muldraugh, KY"]);
}

#[test]
fn tilenames_match_original() {
    check("tilenames", &["Muldraugh, KY"]);
}

#[test]
fn texturepacks_match_original() {
    // the second argument is the probe's scratch cache dir, unused by pz-dump
    check(
        "texturepacks",
        &[
            "-",
            "UI,UI2,IconsMoveables,RadioIcons,ApComUI,Mechanics,WeatherFx",
            "media/ui",
        ],
    );
}

#[test]
fn animatedtexture_match_original() {
    // the second argument is the probe's scratch cache dir, unused by pz-dump
    check("animatedtexture", &["-"]);
}

/// Not an oracle case: the port's LotHeader reader consumes every byte of every Muldraugh lot header (the original's
/// decoded values for the same files are the `lotheaders` case).
#[test]
fn lotheaders_read_to_the_last_byte() {
    let Some(root) = game_root() else {
        eprintln!("SKIPPED lotbytes: no game install next to the workspace");
        return;
    };
    let out = Command::new(env!("CARGO_BIN_EXE_pz-dump"))
        .arg("lotbytes")
        .arg(&root)
        .arg("Muldraugh, KY")
        .output()
        .expect("run pz-dump");
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let text = String::from_utf8_lossy(&out.stdout);
    assert!(!text.contains("short "), "{text}");
    assert!(text.contains("files read to the end"), "{text}");
}

#[test]
fn lotpack_matches_original() {
    check("lotpack", &["Muldraugh, KY", "30", "43", "34", "47"]);
}

#[test]
fn metagrid_matches_original() {
    check("metagrid", &["Muldraugh, KY", "30", "43", "34", "47"]);
}

#[test]
fn chunkcontainers_match_original() {
    check("chunkcontainers", &["1024", "1456", "1039", "1471"]);
}

#[test]
fn chunkloot_match_original() {
    check(
        "chunkloot",
        &[
            "1024",
            "1456",
            "1039",
            "1471",
            "777",
            "Region,Louisville,8192,11648,64,64",
            "Region,MarchRidge,8256,11648,64,64",
            "Region,Muldraugh,8192,11712,64,32",
            "Rich,Rich,8192,11648,48,128",
            "TrailerPark,TrailerPark,8256,11648,64,60",
            "Poor,Poor,8256,11712,64,64",
        ],
    );
}

/// IsoGridSquare.AddWorldInventoryItem (tools/oracle.d/1850-worlditem.sh).
#[test]
fn worlditem_matches_original() {
    let tests = concat!(env!("CARGO_MANIFEST_DIR"), "/../../tests");
    check("worlditem", &[&format!("{tests}/world_item_cases.txt")]);
}

/// Basements.onNewChunkLoaded (tools/oracle.d/7680-basementchunk.sh).
#[test]
fn basementchunk_matches_original() {
    check("basementchunk", &[]);
}

#[test]
fn chunkobjects_match_original() {
    check("chunkobjects", &["1036", "1460", "1039", "1463"]);
}

#[test]
fn collide_matches_original() {
    check("collide", &["1036", "1460", "1039", "1463"]);
}

#[test]
fn entitysprites_match_original() {
    check("entitysprites", &[]);
}

#[test]
fn specialcollide_matches_original() {
    check("specialcollide", &["129", "182"]);
}

#[test]
fn basements_match_original() {
    check("basements", &["30", "43", "34", "47"]);
}

#[test]
fn doortoggle_matches_original() {
    check_as("doortoggle", "specialcollide", &["129", "182", "toggle"]);
}

#[test]
fn los_matches_original() {
    check("los", &["129", "182"]);
}

#[test]
fn los_with_doors_flipped_matches_original() {
    check_as("losdoors", "los", &["129", "182", "toggle"]);
}

#[test]
fn stairs_match_original() {
    check("stairs", &["126", "181"]);
}

#[test]
fn sandbox_matches_original() {
    let Some(save) = profile_save() else {
        eprintln!("SKIPPED sandbox: the isolated profile's save is not present");
        return;
    };
    let sand = format!("{save}/map_sand.bin");
    if !Path::new(&sand).exists() {
        eprintln!("SKIPPED sandbox: {sand} is not present");
        return;
    }
    check("sandbox", &[&sand]);
}

/// The isolated profile's save the save-loading oracles read (not committed; skipped when absent): `PZ_SAVE` or
/// `PZ_PROFILE_SAVE`, as tools/oracle.sh takes it, else the save of the isolated profile this platform's golden hashes were made with
/// (Linux: 2026-11-07_22-34-13; Windows: 2026-11-28_18-31-51). A hash holds only for the save it was made with.
fn profile_save() -> Option<String> {
    let save = std::env::var("PZ_SAVE")
        .or_else(|_| std::env::var("PZ_PROFILE_SAVE"))
        .unwrap_or_else(|_| {
            let name = if cfg!(windows) {
                "2026-11-28_18-31-51"
            } else {
                "2026-11-07_22-34-13"
            };
            format!(
                "{}/../../profile/Saves/Sandbox/{name}",
                env!("CARGO_MANIFEST_DIR")
            )
        });
    std::path::Path::new(&save)
        .join("map")
        .exists()
        .then_some(save)
}

#[test]
fn wgbiomemap_matches_original() {
    check("wgbiomemap", &[]);
}

#[test]
fn wgmapchunk_matches_original() {
    check("wgmapchunk", &[]);
}

#[test]
fn wgblending_matches_original() {
    check("wgblending", &[]);
}

#[test]
fn wgattachments_matches_original() {
    check("wgattachments", &[]);
}

#[test]
fn wgprefabs_matches_original() {
    check("wgprefabs", &[]);
}

#[test]
fn world_dictionary_matches_original() {
    let Some(save) = profile_save() else {
        eprintln!("SKIPPED worlddictionary: the isolated profile's save is not present");
        return;
    };
    check("worlddictionary", &[&format!("{save}/WorldDictionary.bin")]);
}

#[test]
fn chunk_save_matches_original() {
    let Some(save) = profile_save() else {
        eprintln!("SKIPPED chunksave: the isolated profile's save is not present");
        return;
    };
    check("chunksave", &[&save]);
}

/// IsoMannequin.save, new and dressed, and a jukebox (tools/oracle.d/2220-mannequin.sh).
#[test]
fn mannequin_save_matches_original() {
    let Some(save) = profile_save() else {
        eprintln!("SKIPPED mannequin: the isolated profile's save is not present");
        return;
    };
    check("mannequin", &[&save]);
}

/// zombie.iso.CellLoader.LoadCellBinaryChunk(IsoSpriteManager, int, int), the World Streamer's job order and
/// IsoWorld.init's setChunkDirect pass, at the save's player and at the map's corner (tools/oracle.sh cellload).
#[test]
fn cell_load_matches_original() {
    let Some(save) = profile_save() else {
        eprintln!("SKIPPED cellload: the isolated profile's save is not present");
        return;
    };
    check(
        "cellload",
        &[&save, "8036", "11561", "19", "0", "0", "77", "62"],
    );
    check(
        "cellload-edge",
        &[&save, "20", "15990", "13", "0", "0", "77", "62"],
    );
}

/// zombie.iso.IsoChunkMap.calculateZExtentsForChunkMap over tests/zextents_cases.txt, then IsoCell.setCacheChunk and
/// IsoChunk.updateBuildings (tools/oracle.sh zextents). `vehload` has no test here: its scratch db is written by the
/// Java probe.
#[test]
fn zextents_matches_original() {
    let cases = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/zextents_cases.txt");
    check("zextents", &[cases.to_str().expect("utf-8 path")]);
}

#[test]
fn map_meta_matches_original() {
    let Some(save) = profile_save() else {
        eprintln!("SKIPPED mapmeta: the isolated profile's save is not present");
        return;
    };
    check("mapmeta", &[&save]);
}

#[test]
fn map_meta_save_matches_original() {
    let Some(save) = profile_save() else {
        eprintln!("SKIPPED mapmetasave: the isolated profile's save is not present");
        return;
    };
    let cases = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../tests/mapmetasave_cases.txt"
    );
    check("mapmetasave", &[&save, cases]);
}

#[test]
fn map_zone_matches_original() {
    let Some(save) = profile_save() else {
        eprintln!("SKIPPED mapzone: the isolated profile's save is not present");
        return;
    };
    check("mapzone", &[&save]);
}

#[test]
fn zone_outlines_match_original() {
    let Some(save) = profile_save() else {
        eprintln!("SKIPPED zoneoutlines: the isolated profile's save is not present");
        return;
    };
    check("zoneoutlines", &[&save, "outlines"]);
}

#[test]
fn zone_triangles_match_original() {
    let Some(save) = profile_save() else {
        eprintln!("SKIPPED zonetriangles: the isolated profile's save is not present");
        return;
    };
    check("zonetriangles", &[&save, "triangles"]);
}

#[test]
fn animal_zones_match_original() {
    let Some(save) = profile_save() else {
        eprintln!("SKIPPED animalzones: the isolated profile's save is not present");
        return;
    };
    check("animalzones", &[&save]);
}

#[test]
fn game_time_matches_original() {
    let Some(save) = profile_save() else {
        eprintln!("SKIPPED gametime: the isolated profile's save is not present");
        return;
    };
    check("gametime", &[&save]);
}

#[test]
fn climate_matches_original() {
    // ClimateProbe's scenarios (the probe's first argument, its scratch dir, is not passed to pz-dump); keep in step
    // with the `climate` line of tools/oracle.sh
    check(
        "climate",
        &[
            "1984:1993:6:8:9.0:6",
            "12:1995:2:10:6.0:4",
            "8:1995:0:10:6.0:4",
            "8:1995:5:5:6.0:5",
            "5:1995:1:3:6.0:2:climate=6,fog=1",
            "5:1995:4:3:6.0:2:climate=3,fog=3,rain=5",
            "5:1995:4:3:6.0:2:climate=2,fog=2,rain=1",
            "5:1995:5:3:6.0:2:climate=5",
            "5:1995:10:3:6.0:5:mode=Winter is Coming",
            "5:1995:5:3:6.0:3:mode=The Descending Fog",
            "5:1995:7:3:6.0:2:mode=A Storm is Coming",
            "5:1995:5:3:6.0:1:daynight=2",
            "5:1995:5:3:6.0:1:daynight=3",
        ],
    );
}

#[test]
fn erosion_matches_original() {
    // ErosionProbe's scenarios; keep in step with the `erosion` line of tools/oracle.sh
    check(
        "erosion",
        &[
            "1033,1457,1038,1462:1993:6:8:0:0:speed=1",
            "1033,1457,1038,1462:1993:9:20:200:40/80/120/160/200:speed=1",
            "1017,1418,1020,1421:1993:3:10:100:20/50/100:speed=1",
            "1327,1285,1332,1290:1993:3:10:100:20/50/100:speed=1",
            "1034,1458,1036,1460:1993:6:8:400:100/200/300/400",
            "1034,1458,1036,1460:1993:6:8:40:0/40:speed=2",
            "1034,1458,1036,1460:1993:6:8:40:0/40:speed=4",
            "1034,1458,1036,1460:1993:6:8:40:0/40:speed=5",
            "1034,1458,1036,1460:1993:6:8:40:0/40:edays=30",
            "1034,1458,1036,1460:1993:6:8:40:0/40:edays=-1",
            "1034,1458,1036,1460:1993:6:8:40:0/40:apo=7",
            "1034,1458,1036,1460:1993:6:8:20:0/20:apo=13,speed=5",
            "1034,1458,1036,1460:1993:6:8:40:0/40:temp=1",
            "1034,1458,1036,1460:1993:6:8:40:0/40:temp=2",
            "1034,1458,1036,1460:1993:6:8:40:0/40:temp=4",
            "1034,1458,1036,1460:1993:6:8:40:0/40:temp=5",
            "1034,1458,1036,1460:1993:6:8:3:0/3:speed=1",
            "1034,1458,1036,1460:1993:6:11:4:0/4:speed=5,keep=1",
            "1034,1458,1036,1460:1994:0:1:2:2:speed=3,apo=5,temp=1,keep=1",
        ],
    );
}

#[test]
fn zombie_matches_original() {
    // ZombieProbe's scenarios; keep in step with the `zombie` line of tools/oracle.sh
    check(
        "zombie",
        &[
            "12345:40:0",
            "1:40:0:Speed=4,SprinterPercentage=50",
            "2:30:0:Speed=1",
            "3:30:0:Speed=3",
            "4:30:0:Speed=4,SprinterPercentage=0,Strength=4,Cognition=4,DoorOpeningPercentage=50",
            "5:30:0:Memory=5,Sight=4,Hearing=4,CrawlUnderVehicle=2",
            "6:30:0:Memory=6,Sight=5,Hearing=5,CrawlUnderVehicle=7,Strength=1,Cognition=1",
            "7:30:0:Strength=3,Memory=1,CrawlUnderVehicle=1,Speed=4,SprinterPercentage=100",
            "8:30:0:Memory=3,CrawlUnderVehicle=3,Sight=1,Hearing=3",
            "9:30:0:Memory=4,CrawlUnderVehicle=4,Sight=3,Hearing=1",
            "10:30:0:CrawlUnderVehicle=6,Speed=2,Cognition=2",
            "12345:1:9000",
            "1:1:12000",
            "2:1:9000:Speed=1",
            "3:1:9000:Speed=3",
            "4:1:6000:Speed=4",
            "5:1:15000",
            "6:1:9000",
            "7:1:9000",
            "8:1:9000",
        ],
    );
}

#[test]
fn actioncontext_matches_original() {
    // ActionContextProbe's scenarios; keep in step with the `actioncontext` line of tools/oracle.sh
    check(
        "actioncontext",
        &[
            "ctx:zombie:11:4000",
            "ctx:zombie:12:4000",
            "ctx:zombie-crawler:13:3000",
            "ctx:player:14:6000",
            "ctx:player:15:6000",
            "ctx:player-vehicle:16:3000",
            "ctx:rabbit:17:2000",
            "clips",
            "zanim:12345:1200",
            "zanim:7:600",
            "anim:zombie:51:1500",
            "anim:zombie:52:1500:idle,lunge,staggerback,staggerback-knockeddown,getup,getup-fromonback,getup-fromonfront,getup-fromsitting,walktoward,attack,hitreaction",
            "anim:zombie-crawler:61:1200",
            "anim:player:41:1500:idle,aim,aim-strafe,run,sprint,strafe,movement,melee,ext",
            "anim:player:43:1500",
            "anim:player:45:1500:idle,movement,run,sprint,strafe,melee,actions,aim,aim-strafe,ext,sneak",
            "anim:player-vehicle:62:1200",
        ],
    );
}

#[test]
fn ragdoll_matches_original() {
    // keep in step with tools/oracle.d/7630-ragdoll.sh; the game's own physics library runs behind tools/bullet_bridge
    check(
        "ragdoll",
        &[
            "zai:12345:150:1.5:0:force:ragdoll=1:shot=20,1,Base.Pistol",
            "zai:1:150:1.5:0:force:ragdoll=1:shot=20,2,Base.Pistol,0",
            "zai:2:200:0.8:0:hit20,40,60,80@Base.BaseballBat:ragdoll=1",
            "zai:12:500:1.0:0:hit20@Base.BareHands@1.0@c:ragdoll=1",
            "zai:100:400:1.0:0:hit20@Base.BaseballBat@100.0:ragdoll=1",
            "zai:113:400:0.8:0.8:hit20@Base.Axe@100.0@c:ragdoll=1",
            "zai:3:400:3.0:0:force:ragdoll=1:shot=20,1,Base.Pistol,0",
            "zai:4:400:-2.0:1.0:force:ragdoll=1:shot=30,5,Base.Pistol,0",
            "zai:6:400:2.0:0:force:ragdoll=1:boom=20,1,Base.PipeBomb,-1,0",
            "zai:7:400:2.0:0:force:ragdoll=1:boom=20,4,Base.PipeBomb,0,1,1",
        ],
    );
}

#[test]
fn carhit_matches_original() {
    // keep in step with tools/oracle.d/7650-carhit.sh; the game's own physics library runs behind tools/bullet_bridge
    check(
        "carhit",
        &[
            "zai:21:300:1.5:0:force:ragdoll=1:car=20,0.4,-6,0,10",
            "zai:22:300:1.5:0:force:ragdoll=1:car=20,0.4,-6,0,3",
            "zai:23:400:-6.0:0.5:force:ragdoll=1:car=20,-6,0.4,14,0",
            "zai:24:300:1.5:0:force:ragdoll=1:car=20,0.4,-6,0,16,d",
            "zai:25:300:1.5:0:hit10@Base.BaseballBat@0.1:ragdoll=1:car=60,0.8,-6,0,6,d",
            "zai:26:300:1.5:0:force:car=20,0.4,-6,0,7,d",
        ],
    );
}

#[test]
fn bullet_matches_original() {
    // keep in step with tools/oracle.d/7660-bullet.sh; the game's own physics library runs behind tools/bullet_bridge
    check(
        "bullet",
        &[
            "zai:31:120:1.5:0:force:rhit=20,11,Base.Pistol,0,0.1;50,11,Base.Pistol,0,0.1;80,11,Base.Pistol,100,0.1",
            "zai:32:120:-3.0:0.5:force:rhit=5,11,Base.Pistol,0,0.1;40,11,Base.Pistol,50,0.1",
            "zai:33:120:3.0:1.5:none:rhit=5,0,Base.Pistol,0,0.1;30,1,Base.Pistol,0,0.1;60,2,Base.Pistol,0,0.1;90,3,Base.Pistol,0,0.1",
            "zai:34:120:0.5:-2.5:none:rhit=5,7,Base.Pistol2,0,0.1;30,10,Base.Pistol2,0,0.1;60,6,Base.Pistol2,100,0.1;90,11,Base.Pistol2,0,0.1",
            "zai:35:200:1.5:0:force:ragdoll=1:rhit=20,2,Base.Pistol,0,0.1;60,11,Base.Pistol,0,0.1;100,1,Base.Pistol3,0,3.0",
            "zai:36:200:-2.0:1.0:force:ragdoll=1:rhit=20,11,Base.Pistol,0,3.0",
        ],
    );
}

#[test]
fn zombiefall_matches_original() {
    // keep in step with tools/oracle.d/7670-zombiefall.sh; the game's own physics library runs behind tools/bullet_bridge
    check(
        "zombiefall",
        &[
            "zai:41:200:6.0:0:none:drop=20,1.0",
            "zai:42:300:3.0:0:force:drop=20,2.0",
            "zai:43:300:3.0:0:force:drop=20,3.0",
            "zai:44:300:3.0:0:force:drop=20,5.0",
            "zai:45:300:3.0:0:force:ragdoll=1:drop=20,2.0",
            "zai:46:300:3.0:0:force:ragdoll=1:drop=20,4.0",
            "zai:47:300:6.0:0:none:fake=20",
            "zai:48:300:1.0:0:force:fake=20",
            "zai:49:300:1.0:0:force:ragdoll=1:fake=20",
        ],
    );
}

#[test]
fn zombieai_matches_original() {
    // ZombieAiProbe's scenarios; keep in step with the `zombieai` line of tools/oracle.sh
    check(
        "zombieai",
        &[
            "zai:12345:200:0.6:0:force",
            "zai:1:60:0.6:0:force",
            "zai:2:60:0.6:0:force",
            "zai:3:60:0.6:0:force",
            "zai:4:60:0.6:0:force",
            "zai:1:9:0:0.6:force",
            "zai:2:9:-0.6:0:force",
            "zai:3:9:0:-0.6:force",
            "zai:4:9:0.6:0.6:force",
            "zai:5:9:2.0:0:force",
            "zai:6:9:0:2.0:force",
            "zai:7:9:-2.0:0:force",
            "zai:8:9:0:-2.0:force",
            "zai:9:9:3.0:0:force",
            "zai:5:60:-1.0:-1.0:force",
            "zai:6:60:-2.0:2.0:force",
            "zai:12345:60:5.0:5.0:force",
            "zai:12345:2000:3.0:0:none",
            "zai:7:2000:3.0:0:none",
            "zai:2:2000:3.0:0:none",
            "zai:12:2200:3.0:0:none",
            "zai:3:1389:3.0:0:none",
            "zai:1:2269:3.0:0:none",
            "zai:9:1774:3.0:0:none",
            "zsq",
            "zai:12345:200:2.0:0:force",
            "zai:1:200:0:2.0:force",
            "zai:2:200:-2.0:0:force",
            "zai:3:200:0:-2.0:force",
            "zai:4:300:3.0:3.0:force",
            "zai:5:300:-3.0:1.0:force",
            "zai:12345:400:5.0:5.0:force",
            "zai:3:3000:3.0:0:none",
            "zai:1:3000:3.0:0:none",
            "zai:9:3000:3.0:0:none",
            "zai:6:300:-0.7:0:force",
            "zai:7:300:0.45:0.2:force",
            "zai:10:400:1.0:1.0:force",
            "zai:13:400:4.0:-3.0:force",
            "zai:10:300:0.3:0.3:force",
            "zai:2:3000:3.0:0:none",
        ],
    );
}

#[test]
fn pathfind_matches_original() {
    // PathProbe's scenarios; keep in step with the `pathfind` line of tools/oracle.sh
    check(
        "pathfind",
        &[
            "lcc:1033:1457:1038:1462:4000:7",
            "lcc:1008:1448:1015:1455:4000:11",
        ],
    );
}

#[test]
fn pathgraph_matches_original() {
    // keep in step with the `pathgraph` line of tools/oracle.sh
    check(
        "pathgraph",
        &["pgraph:1033:1457:1038:1462", "pgraph:1008:1448:1015:1455"],
    );
}

#[test]
fn pathfindnative_matches_original() {
    // keep in step with the `pathfindnative` line of tools/oracle.sh
    check(
        "pathfindnative",
        &[
            "nbits:1033:1457:1038:1462",
            "psearch:1033:1457:1038:1462:100:8:player:native",
            "psearch:1033:1457:1038:1462:150:21:zombie:sq:native",
            "psearch:1033:1457:1038:1462:150:22:player:sq:native",
            "psearch:1033:1457:1038:1462:100:23:crawler:sq:native",
        ],
    );
}

#[test]
fn pathsearch_matches_original() {
    // keep in step with the `pathsearch` line of tools/oracle.sh
    check(
        "pathsearch",
        &[
            "psearch:1033:1457:1038:1462:100:7:zombie",
            "psearch:1033:1457:1038:1462:100:8:player",
            "psearch:1033:1457:1038:1462:150:21:zombie:sq",
            "psearch:1033:1457:1038:1462:150:22:player:sq",
            "psearch:1033:1457:1038:1462:100:23:crawler:sq",
            "psearch:1008:1448:1015:1455:150:24:player:sq",
            "psearch:1008:1448:1015:1455:150:25:zombie:sq",
        ],
    );
}

#[test]
fn zombiestep_matches_original() {
    // ZombieAiProbe's stepped-on scenarios; keep in step with the `zombiestep` line of tools/oracle.sh
    check(
        "zombiestep",
        &[
            "zai:47:500:-0.5:0:hit20@Base.Axe@1.0@c",
            "zai:46:500:0:0.5:hit20@Base.BaseballBat@1.0@c",
            "zai:71:500:0.5:0:hit20@Base.BaseballBat@1.0@c",
            "zai:72:500:0.2:0.2:hit20@Base.LeadPipe@1.0@c",
            "zai:73:500:-1.0:0.3:hit20@Base.Axe@1.0@c",
            "zai:74:500:0.9:0:hit20@Base.HuntingKnife@1.0@c",
            "zai:75:300:0.4:0:hit20@Base.BaseballBat@100.0",
        ],
    );
}

#[test]
fn zombiecrawl_matches_original() {
    // ZombieAiProbe's crawler scenarios; keep in step with the `zombiecrawl` line of tools/oracle.sh
    check(
        "zombiecrawl",
        &[
            "zai:300:3400:3.0:0:hit20@Base.BaseballBat@1.0@ck",
            "zai:300:600:3.0:0:hit20,300,330,360,390,420,450,480@Base.BaseballBat@1.0@ck",
            "zai:301:400:3.0:0:hit20,150@Base.BaseballBat@1.0@ck",
            "zai:302:400:3.0:0:hit20,108@Base.BaseballBat@1.0@ck",
            "zai:303:300:0.5:0:hit20@Base.BaseballBat@1.0@ck",
            "zai:351:700:3.0:0:hit20,400@Base.BaseballBat@1.0@c",
        ],
    );
}

#[test]
fn zombiecrawlmove_matches_original() {
    // ZombieAiProbe's moving crawler scenarios; keep in step with the `zombiecrawlmove` line of tools/oracle.sh
    check(
        "zombiecrawlmove",
        &[
            "zai:301:2600:3.0:0:hit20@Base.BaseballBat@1.0@ck",
            "zai:301:2540:3.0:0:hit20,2480@Base.BaseballBat@1.0@ck",
            "zai:301:2590:0:-3.0:hit20@Base.BaseballBat@1.0@ck",
            "zai:301:2800:-3.0:0:hit20@Base.BaseballBat@1.0@ck",
            "zai:301:2000:-2.0:-3.0:hit20@Base.BaseballBat@1.0@ck",
        ],
    );
}

#[test]
fn zombiethump_matches_original() {
    // ZombieAiProbe's thump scenarios; keep in step with the `zombiethump` line of tools/oracle.sh
    check(
        "zombiethump",
        &[
            "zai:300:2760:-6.0:3.0:none:at=8285.5,11669.4:thump=5,8285,11669",
            "zai:300:600:-6.0:3.0:none:at=8285.5,11668.5:thump=5,8285,11669",
            "zai:301:3200:-6.0:3.0:none:at=8284.6,11667.5:thump=5,8284,11667",
            "zai:302:600:-6.0:3.0:none:at=8287.5,11669.5:thump=40,8287,11669",
            "zai:303:600:2.0:-4.0:force:at=8285.5,11669.4:thump=5,8285,11669",
            "zai:304:1500:5.0:3.0:none:at=8285.5,11668.5:thump=100000,8285,11669:walk=5,8285,11671",
            "zai:305:700:5.0:3.0:none:at=8287.5,11664.4:thump=100000,8287,11665:walk=5,8287,11667",
            "zai:300:2400:-6.0:3.0:none:at=8287.5,11665.4:thump=5,8287,11665:strength=1:crowd=20,8287.5,11665.8",
            "zai:306:1100:-6.0:3.0:none:at=8285.5,11669.4:thump=5,8285,11669:barricade=2,0,6",
            "zai:307:3300:-6.0:3.0:none:at=8285.5,11669.4:thump=5,8285,11669:barricade=1,1,6",
            "zai:308:700:5.0:3.0:none:at=8285.5,11668.5:thump=100000,8285,11669:walk=5,8285,11671:barricade=4,1",
            "zai:309:900:-6.0:3.0:none:at=8287.5,11665.4:thump=5,8287,11665:barricade=1,0,6",
            "zai:310:700:-6.0:3.0:none:at=8284.4,11667.5:thump=5,8284,11667:barricade=3,0,3",
        ],
    );
}

#[test]
fn zombieclimb_matches_original() {
    // ZombieAiProbe's climb and bump scenarios; keep in step with the `zombieclimb` line of tools/oracle.sh
    check(
        "zombieclimb",
        &[
            "zai:320:700:0.0:14.9:force:chunks=1034,1460:at=8280.5,11687.6:move=12,8280.5,11683.6,125,8280.5,11680.5",
            "zai:321:600:0.0:14.9:force:chunks=1034,1460:at=8280.5,11687.6:move=12,8280.5,11683.6,100,8280.5,11677.5",
            "zai:325:700:0.0:14.0:force:chunks=1034,1460:at=8280.5,11681.0:move=12,8280.5,11686.5,125,8280.5,11690.0",
            "zai:350:700:-22.0:0.0:force:chunks=1032,1458:at=8256.5,11670.5:move=12,8261.5,11670.5,125,8265.5,11670.5",
            "zai:351:700:-21.0:0.0:force:chunks=1032,1458:at=8261.5,11670.5:move=12,8256.5,11670.5,125,8252.5,11670.5",
            "zai:330:500:5.0:-1.0:force:at=8285.5,11670.5:open=1:thump=100000,8285,11669:move=12,8285.5,11667.5",
            "zai:333:600:5.0:-2.0:force:at=8285.5,11667.5:open=1:thump=100000,8285,11669:move=12,8285.5,11671.5,100,8285.5,11673.5",
            "zai:300:3300:-6.0:3.0:force:at=8285.5,11669.4:thump=5,8285,11669:move=2645,8285.5,11672.0,2660,8285.5,11666.5,2900,8285.5,11664.5",
            "zai:340:400:2.0:-0.5:force:at=8285.5,11669.4:bump=20,left,120,right",
        ],
    );
}

#[test]
fn idlefidget_matches_original() {
    check("idlefidget", &[]);
}

#[test]
fn zombieclimbhit_matches_original() {
    // keep in step with tools/oracle.d/2260-zombieclimbhit.sh
    check(
        "zombieclimbhit",
        &[
            "zai:320:700:0.0:14.9:hit150@Base.BaseballBat@1.0:chunks=1034,1460:at=8280.5,11687.6:move=12,8280.5,11683.6,125,8280.5,11680.5",
            "zai:320:500:0.0:14.9:hit121@Base.LeadPipe@1.0:chunks=1034,1460:at=8280.5,11687.6:move=12,8280.5,11683.6,125,8280.5,11680.5",
            "zai:321:600:0.0:14.9:hit170,260@Base.BareHands@1.0:chunks=1034,1460:at=8280.5,11687.6:move=12,8280.5,11683.6,100,8280.5,11677.5",
            "zai:325:500:0.0:14.0:hit190@Base.LeadPipe@1.0@c:chunks=1034,1460:at=8280.5,11681.0:move=12,8280.5,11686.5,125,8280.5,11690.0",
            "zai:350:500:-22.0:0.0:hit130@Base.BaseballBat@1.0:chunks=1032,1458:at=8256.5,11670.5:move=12,8261.5,11670.5,125,8265.5,11670.5",
            "zai:351:500:-21.0:0.0:hit190@Base.BaseballBat@1.0:chunks=1032,1458:at=8261.5,11670.5:move=12,8256.5,11670.5,125,8252.5,11670.5",
            "zai:330:400:5.0:-1.0:hit100@Base.BaseballBat@1.0:at=8285.5,11670.5:open=1:thump=100000,8285,11669:move=12,8285.5,11667.5",
            "zai:333:500:5.0:-2.0:hit110,300@Base.LeadPipe@1.0:at=8285.5,11667.5:open=1:thump=100000,8285,11669:move=12,8285.5,11671.5,100,8285.5,11673.5",
        ],
    );
}

#[test]
fn zombieattack_matches_original() {
    // ZombieAiProbe's attack and eating scenarios; keep in step with the `zombieattack` line of tools/oracle.sh
    check(
        "zombieattack",
        &[
            "zai:360:600:0.6:0:force:see=1",
            "zai:361:900:-0.6:0:force:see=1",
            "zai:362:900:0:0.6:force:see=1",
            "zai:360:600:0.6:0:force:see=1:hurt=40",
            "zai:301:3600:3.0:0:hit20@Base.BaseballBat@1.0@ck:see=1",
            "zai:301:25:3.0:0:hit20@Base.Axe@1.0:see=1",
            "zai:301:25:3.0:0:hit20@Base.HuntingKnife@1.0:see=1",
            "zai:301:25:3.0:0:hit20@Base.LeadPipe@1.0:see=1",
            "zai:365:600:3.0:0:none:see=1:corpse=8280.5,11671.1",
            "zai:367:600:3.0:0:none:see=1:corpse=8280.5,11671.1,2",
            "zai:365:600:3.0:0:none:see=1:corpse=8280.5,11671.1,3",
            "zai:368:900:3.0:0:none:see=1:corpse=8277.5,11670.5",
            "zai:369:900:-3.0:0:none:see=1:corpse=8282.8,11670.5",
            "zai:370:900:3.0:0:none:see=1:corpse=8280.5,11668.5",
            "zai:365:540:3.0:0:hit300@Base.BaseballBat@1.0@e:see=1:corpse=8280.5,11671.1",
            "zai:366:540:3.0:0:hit300@Base.BaseballBat@1.0@e:see=1:corpse=8280.5,11671.1",
            "zai:367:470:3.0:0:hit200@Base.Axe@1.0@e:see=1:corpse=8280.5,11671.1",
            "zai:368:520:3.0:0:hit250@Base.HuntingKnife@1.0@ce:see=1:corpse=8280.5,11671.1,2",
            "zai:369:480:3.0:0:hit200,205@Base.LeadPipe@1.0@e:see=1:corpse=8280.5,11671.1",
            "zai:370:400:3.0:0:hit120@Base.BaseballBat@1.0@e:see=1:corpse=8277.5,11670.5",
            "zai:360:600:0.6:0:force:see=1:speed=1",
            "zai:361:900:-0.6:0:force:see=1:speed=1",
            "zai:362:900:0:0.6:force:see=1:speed=1",
            "zai:360:600:0.6:0:force:see=1:hurt=40:speed=1",
            "zai:365:540:3.0:0:hit300@Base.BaseballBat@1.0@e:see=1:corpse=8280.5,11671.1:speed=1",
            "zai:374:600:0.6:0:force:see=1:attackers=2,8281.6,11670.5",
            "zai:375:600:0.6:0:force:see=1:strength=1:attackers=1,8281.6,11670.5",
            "zai:376:540:3.0:0:hit300@Base.BaseballBat@100.0@e:corpse=8280.5,11671.1",
        ],
    );
}

#[test]
fn zombieattackx_matches_original() {
    // ZombieAiProbe's turning attack scenarios on the x86_64 JRE; keep in step with the `zombieattackx` line of tools/oracle.sh
    check(
        "zombieattackx",
        &[
            "zai:363:900:0:-0.6:force:see=1",
            "zai:371:700:0.5:0.5:force:see=1",
            "zai:372:700:-0.5:-0.5:force:see=1",
            "zai:373:700:0:0.7:force:see=1:hurt=40",
        ],
    );
}

#[test]
fn zombiekill_matches_original() {
    // ZombieAiProbe's kill scenarios; keep in step with the `zombiekill` line of tools/oracle.sh
    check(
        "zombiekill",
        &[
            "zai:100:300:2.0:0:hit20@Base.BaseballBat@100.0",
            "zai:101:170:0.5:0:hit20@Base.BaseballBat@100.0@c",
            "zai:102:200:0:-2.0:hit20@Base.BaseballBat@100.0",
            "zai:103:200:1.5:1.5:hit20@Base.BaseballBat@100.0@c",
            "zai:110:300:2.0:0:hit20@Base.Axe@100.0",
            "zai:111:170:0.5:0:hit20@Base.Axe@100.0@c",
            "zai:112:200:0:-2.0:hit20@Base.Axe@100.0",
            "zai:113:200:1.5:1.5:hit20@Base.Axe@100.0@c",
            "zai:120:300:2.0:0:hit20@Base.HuntingKnife@100.0",
            "zai:121:170:0.5:0:hit20@Base.HuntingKnife@100.0@c",
            "zai:122:200:0:-2.0:hit20@Base.HuntingKnife@100.0",
            "zai:123:200:1.5:1.5:hit20@Base.HuntingKnife@100.0@c",
            "zai:130:300:2.0:0:hit20@Base.LeadPipe@100.0",
            "zai:131:170:0.5:0:hit20@Base.LeadPipe@100.0@c",
            "zai:132:200:0:-2.0:hit20@Base.LeadPipe@100.0",
            "zai:133:200:1.5:1.5:hit20@Base.LeadPipe@100.0@c",
            "zai:140:300:2.0:0:hit20@Base.BareHands@100.0",
            "zai:141:170:0.5:0:hit20@Base.BareHands@100.0@c",
            "zai:142:200:0:-2.0:hit20@Base.BareHands@100.0",
            "zai:143:200:1.5:1.5:hit20@Base.BareHands@100.0@c",
            "zai:200:300:3.0:0:hit20,60,100,140,180,220@Base.BaseballBat@3.0",
            "zai:201:250:2.0:0:hit20,22@Base.Axe@100.0",
            "zai:202:400:3.0:0:hit5@Base.LeadPipe@100.0@c",
            "zai:203:400:4.0:-3.0:hit30@Base.Axe@100.0",
        ],
    );
}

#[test]
fn zombiehit_matches_original() {
    // ZombieAiProbe's hit scenarios; keep in step with the `zombiehit` line of tools/oracle.sh
    check(
        "zombiehit",
        &[
            "zai:11:150:2.0:0:hit20@Base.BaseballBat@1.0",
            "zai:11:150:2.0:0:hit20@Base.Axe@1.0",
            "zai:11:150:2.0:0:hit20@Base.HuntingKnife@1.0",
            "zai:11:150:2.0:0:hit20@Base.LeadPipe@1.0",
            "zai:11:150:2.0:0:hit20@Base.BareHands@1.0",
            "zai:11:150:0.5:0:hit20@Base.BaseballBat@1.0",
            "zai:11:150:0.5:0:hit20@Base.Axe@1.0",
            "zai:11:150:0.5:0:hit20@Base.HuntingKnife@1.0",
            "zai:11:150:0.5:0:hit20@Base.LeadPipe@1.0",
            "zai:11:150:0.5:0:hit20@Base.BareHands@1.0",
            "zai:12:150:2.0:0:hit20@Base.BaseballBat@1.0",
            "zai:12:150:2.0:0:hit20@Base.Axe@1.0",
            "zai:12:150:2.0:0:hit20@Base.HuntingKnife@1.0",
            "zai:12:150:2.0:0:hit20@Base.LeadPipe@1.0",
            "zai:12:150:2.0:0:hit20@Base.BareHands@1.0",
            "zai:12:150:0.5:0:hit20@Base.BaseballBat@1.0",
            "zai:12:150:0.5:0:hit20@Base.Axe@1.0",
            "zai:12:150:0.5:0:hit20@Base.HuntingKnife@1.0",
            "zai:12:150:0.5:0:hit20@Base.LeadPipe@1.0",
            "zai:12:150:0.5:0:hit20@Base.BareHands@1.0",
            "zai:21:200:2.0:0:hit20@Base.BaseballBat@1.0@c",
            "zai:21:200:2.0:0:hit20@Base.Axe@1.0@c",
            "zai:21:200:2.0:0:hit20@Base.HuntingKnife@1.0@c",
            "zai:21:200:2.0:0:hit20@Base.LeadPipe@1.0@c",
            "zai:21:200:2.0:0:hit20@Base.BareHands@1.0@c",
            "zai:31:400:3.0:0:hit20@Base.BaseballBat@1.0@c",
            "zai:32:400:3.0:0:hit20@Base.Axe@1.0@c",
            "zai:33:400:3.0:0:hit20@Base.HuntingKnife@1.0@c",
            "zai:34:400:3.0:0:hit20@Base.LeadPipe@1.0@c",
            "zai:35:400:3.0:0:hit20@Base.BareHands@1.0@c",
            "zai:36:400:4.0:-3.0:hit30@Base.BaseballBat@1.0@c",
            "zai:41:200:0:2.0:hit20@Base.BaseballBat@1.0",
            "zai:42:200:-2.0:0:hit20@Base.Axe@1.0",
            "zai:43:200:0:-2.0:hit20@Base.LeadPipe@1.0",
            "zai:44:200:1.5:1.5:hit20@Base.HuntingKnife@1.0",
            "zai:45:200:-1.5:-1.5:hit20@Base.BareHands@1.0",
            "zai:46:200:0:0.5:hit20@Base.BaseballBat@1.0@c",
            "zai:47:180:-0.5:0:hit20@Base.Axe@1.0@c",
            "zai:48:200:3.0:3.0:hit25@Base.LeadPipe@1.0@c",
            "zai:51:250:2.0:0:hit20,60@Base.BaseballBat@1.0",
            "zai:52:250:0.5:0:hit20,50,80,110,140@Base.LeadPipe@1.0",
            "zai:53:250:3.0:0:hit20,25,30,35,40@Base.BareHands@1.0",
            "zai:54:250:2.0:0:hit20,60,100@Base.Axe@0.5",
            "zai:55:250:0.5:0:hit20,24@Base.HuntingKnife@0.5",
        ],
    );
}

#[test]
fn zombiesense_matches_original() {
    check("zombiesense", &[]);
}

#[test]
fn mod_data_matches_original() {
    let Some(save) = profile_save() else {
        eprintln!("SKIPPED moddata: the isolated profile's save is not present");
        return;
    };
    check("moddata", &[&save]);
}

#[test]
fn outfits_match_original() {
    let Some(save) = profile_save() else {
        eprintln!("SKIPPED outfits: the isolated profile's save is not present");
        return;
    };
    check("outfits", &[&save]);
}

#[test]
fn clothing_items_match_original() {
    check("clothingitems", &[]);
}

/// LocationRNG, Color.HSBtoRGB, OutfitRNG colours, decal groups and ClothingItemReference.randomize of every outfit.
#[test]
fn outfit_random_matches_original() {
    check("outfitrandom", &[]);
}

#[test]
fn animsets_matches_original() {
    // the second argument is the probe's scratch cache dir, unused by pz-dump
    check("animsets", &["-"]);
}

#[test]
fn items_match_original() {
    // The field list tools/gen_item_params.py hands to both sides: the table's fields minus aimingMod.
    let names: Vec<&str> = zomboid_engine::zombie::scripting::item_params_table::FIELDS
        .iter()
        .map(|f| f.name)
        .filter(|n| *n != "aimingMod")
        .collect();
    let list = Path::new(env!("CARGO_TARGET_TMPDIR")).join("item_fields.txt");
    std::fs::write(&list, names.join("\n") + "\n").expect("write field list");
    check("items", &[list.to_str().expect("utf-8 path")]);
}

/// Every craftRecipe script after CraftRecipe.Load, OnScriptsLoaded and the ported part of OnPostWorldDictionaryInit.
#[test]
fn recipes_matches_original() {
    check("recipes", &[]);
}

/// zombie.scripting.objects.VehicleScript (Load with its templates, Loaded) and VehicleTemplate: every vehicle script
/// and vehicle template of the server's ScriptManager.
#[test]
fn vehicles_matches_original() {
    check("vehicles", &[]);
}

/// The XUI scripts (xuiConfig, xuiSkin, ...) and XuiManager.ParseScripts' skins, Lua styles, var registry and
/// colours, as the server's ScriptManager holds them.
#[test]
fn xui_matches_original() {
    check("xui", &[]);
}

/// Mod loading over the crafted mods of tests/mods_cases.txt (written by pz-dump under its own cache dir in the
/// scratch folder): mod.info fields, availability, the version folders, ActiveMods, the load order and the file map.
#[test]
fn mods_matches_original() {
    let scratch = Path::new(env!("CARGO_TARGET_TMPDIR")).join("pz-oracle-mods");
    let cases = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/mods_cases.txt");
    check(
        "mods",
        &[
            scratch.to_str().expect("utf-8 path"),
            cases.to_str().expect("utf-8 path"),
        ],
    );
    // pz-dump's cache dir there holds only the crafted mods
    let _ = std::fs::remove_dir_all(&scratch);
}

/// ChooseGameInfo over the game's map folders and the crafted maps and mods of tests/choosegameinfo_cases.txt.
#[test]
fn choosegameinfo_matches_original() {
    let scratch = Path::new(env!("CARGO_TARGET_TMPDIR")).join("pz-oracle-choosegameinfo");
    let cases = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/choosegameinfo_cases.txt");
    check(
        "choosegameinfo",
        &[
            scratch.to_str().expect("utf-8 path"),
            cases.to_str().expect("utf-8 path"),
        ],
    );
    let _ = std::fs::remove_dir_all(&scratch);
}

/// getSaveInfo and checkSavePlayerExists, what the menu's Continue reads, over the saves of tests/saveinfo_cases.txt.
#[test]
fn saveinfo_matches_original() {
    let scratch = Path::new(env!("CARGO_TARGET_TMPDIR")).join("pz-oracle-saveinfo");
    let cases = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/saveinfo_cases.txt");
    check(
        "saveinfo",
        &[
            scratch.to_str().expect("utf-8 path"),
            cases.to_str().expect("utf-8 path"),
        ],
    );
    let _ = std::fs::remove_dir_all(&scratch);
}

/// Every sound script and the GameSounds registry as the booted server holds them, then the crafted Load bodies and
/// GameSounds calls of tests/sounds_cases.txt (the `sounds.ini` they write goes to a scratch folder).
#[test]
fn sounds_matches_original() {
    let scratch = Path::new(env!("CARGO_TARGET_TMPDIR")).join("pz-oracle-sounds");
    let cases = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/sounds_cases.txt");
    check(
        "sounds",
        &[
            cases.to_str().expect("utf-8 path"),
            scratch.to_str().expect("utf-8 path"),
        ],
    );
    let _ = std::fs::remove_dir_all(&scratch);
}

/// The player's five `gos_*.bin` plus the files in tests/gos_crafted (the original writer's own output and hand-made
/// broken ones), read into global object systems with the shared lookup.
#[test]
fn global_objects_match_original() {
    let Some(save) = profile_save() else {
        eprintln!("SKIPPED gos: the isolated profile's save is not present");
        return;
    };
    let crafted = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/gos_crafted");
    check("gos", &[&save, crafted.to_str().expect("utf-8 path")]);
}

/// `map_worldgen.bin`, `map_symbols.bin`, `statistics.bin` and `metadata.bin`: the player's real files plus the files in
/// tests/savemeta_crafted (the original writers' own output and hand-made broken ones).
#[test]
fn save_meta_matches_original() {
    let Some(save) = profile_save() else {
        eprintln!("SKIPPED savemeta: the isolated profile's save is not present");
        return;
    };
    let crafted = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/savemeta_crafted");
    check("savemeta", &[&save, crafted.to_str().expect("utf-8 path")]);
}

/// The original `WorldMapVisited` driven by tests/visited_cases.txt: the player's real `map_visited.bin`, the setters,
/// `save`, reading back, and hand-made files of the current and the legacy formats.
#[test]
fn world_map_visited_matches_original() {
    let Some(save) = profile_save() else {
        eprintln!("SKIPPED visited: the isolated profile's save is not present");
        return;
    };
    let cases = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/visited_cases.txt");
    check("visited", &[cases.to_str().expect("utf-8 path"), &save]);
}

/// `IsoRegionWorker.loadSaveMap` over the player's real `isoregiondata` and the scenario folders of
/// tests/isoregion_crafted (the original writer's files and hand-made ones).
#[test]
fn iso_region_matches_original() {
    let Some(save) = profile_save() else {
        eprintln!("SKIPPED isoregion: the isolated profile's save is not present");
        return;
    };
    let crafted = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/isoregion_crafted");
    check("isoregion", &[&save, crafted.to_str().expect("utf-8 path")]);
}

/// `ErosionConfig.readFile`/`writeFile` over the player's real `erosion.ini` and the hand-made files of
/// tests/erosionini_crafted.
#[test]
fn erosion_ini_matches_original() {
    let Some(save) = profile_save() else {
        eprintln!("SKIPPED erosionini: the isolated profile's save is not present");
        return;
    };
    let crafted = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/erosionini_crafted");
    check(
        "erosionini",
        &[&save, crafted.to_str().expect("utf-8 path")],
    );
}

/// `IsoWorld.readWorldVersion` and the `map_ver.bin` read over the player's real files and the hand-made pairs of
/// tests/mapver_crafted.
#[test]
fn map_ver_matches_original() {
    let Some(save) = profile_save() else {
        eprintln!("SKIPPED mapver: the isolated profile's save is not present");
        return;
    };
    let crafted = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/mapver_crafted");
    check("mapver", &[&save, crafted.to_str().expect("utf-8 path")]);
}

/// `GameWindow.save(boolean)`, `WorldDictionary.init` with empty lists, `PlayerDB.SQLPlayerStore.add` and
/// `ObjectIDManager.checkForSaveDataFile(true)`, `IsoMetaGrid.save(ByteBuffer)` over an empty/populated synthetic
/// grid, and `GameTime.save(DataOutputStream)` with an idle climate write the original file encodings.
/// The player blob comes from the isolated save, so this does not cover
/// `IsoPlayer.save`.
#[test]
fn new_game_save_writers_match_original() {
    let Some(save) = profile_save() else {
        eprintln!("SKIPPED newgamesave: the isolated profile's save is not present");
        return;
    };
    let scratch = oracle_scratch("newgamesave");
    check(
        "newgamesave",
        &[
            &scratch,
            &format!("{save}/WorldDictionary.bin"),
            &format!("{save}/players.db"),
        ],
    );
}

/// VehiclesDB2.init over synthetic databases, LosUtil, TutorialManager, Core.initFBOs, IsoWater, IsoPuddles, SkyBox and
/// BaseVehicle.LoadVehicleTextures of every vehicle script (tools/oracle.sh loadingsteps).
#[test]
fn loading_steps_match_original() {
    let sql = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/loading_steps_dbs.sql");
    let scratch = oracle_scratch("loadingsteps") + "-test";
    check("loadingsteps", &[&scratch, &sql.to_string_lossy()]);
}

/// What the OnLoadMapZones handlers register, fired twice, then zones over the map's edges (tools/oracle.sh mapzones).
#[test]
fn map_zones_match_original() {
    let script = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/mapzones_script.lua");
    let scratch = oracle_scratch("mapzones") + "-test";
    check("mapzones", &[&scratch, &script.to_string_lossy()]);
}

/// zombie.world.DictionaryData.parseInfoLoadList over the installed vanilla scripts.
#[test]
fn new_game_script_item_dictionary_matches_original() {
    // a fresh folder, as tools/oracle.sh's game_case: WorldDictionary.init appends to an existing
    // WorldDictionaryLog.lua, so a reused folder grows the log on every run (the output prints no path)
    let scratch = Path::new(env!("CARGO_TARGET_TMPDIR")).join("pz-oracle-dictionaryscripts");
    let _ = std::fs::remove_dir_all(&scratch);
    std::fs::create_dir_all(&scratch).expect("scratch dir");
    check("dictionaryscripts", &[&scratch.to_string_lossy()]);
}

/// zombie.world.WorldDictionary.init over a save's dictionary that the installed scripts do not match.
#[test]
fn saved_dictionary_init_matches_original() {
    let Some(save) = profile_save() else { return };
    let scratch = Path::new(env!("CARGO_TARGET_TMPDIR")).join("pz-oracle-dictionarysaved");
    let _ = std::fs::remove_dir_all(&scratch);
    std::fs::create_dir_all(&scratch).expect("scratch dir");
    let saved = Path::new(&save).join("WorldDictionary.bin");
    check(
        "dictionarysaved",
        &[&scratch.to_string_lossy(), &saved.to_string_lossy()],
    );
}

/// The radio of a world (`ZomboidRadio.Init`/`Load`/`Save`/`update`, the script manager, channels, scripts, broadcasts,
/// `RadioData.xml`, `RadioTranslationData`, `computerize`/`scrambleString`) over the commands of tests/radio_cases.txt,
/// the crafted files of tests/radio_crafted and the player's own RADIO_SAVE.txt.
#[test]
fn radio_matches_original() {
    let Some(save) = profile_save() else {
        eprintln!("SKIPPED radio: the isolated profile's save is not present");
        return;
    };
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let cases = root.join("tests/radio_cases.txt");
    let crafted = root.join("tests/radio_crafted");
    check(
        "radio",
        &[
            cases.to_str().expect("utf-8 path"),
            crafted.to_str().expect("utf-8 path"),
            &save,
        ],
    );
}

/// assimp's X importer (E59) over every `.x` of `media/models_X` and `media/anims_X`, no post-processing step.
#[test]
fn xscene_matches_original() {
    check("xscene", &["none", "x", "media/models_X", "media/anims_X"]);
}

/// The same files with the animation flags of `FileTask_LoadAnimation` (E59).
#[test]
fn animscene_matches_original() {
    check("animscene", &["anim", "x", "media/anims_X"]);
}

/// The same files with the mesh flags of `FileTask_LoadMesh` (E59).
#[test]
fn xmodelscene_matches_original() {
    check("xmodelscene", &["mesh", "x", "media/models_X"]);
}

/// `ProcessedAiScene.process` (E59) on the scenes of every `.x` model: skeleton, skinned and static meshes in the game's
/// modes, by mesh name, all meshes, and skinned to another skeleton.
#[test]
fn xmodels_matches_original() {
    check(
        "xmodels",
        &[
            "Normal,StaticMesh,Normal:last,StaticMesh:all,Normal:skin=media/models_X/Skinned/Cow_Skeleton.x",
            "mesh",
            "x",
            "media/models_X",
        ],
    );
}

/// `ProcessedAiScene.process` (E59) on every `.x` animation: the clips with their keyframes, with the `.fbx`
/// modifiers, and skinned to another skeleton.
#[test]
fn animclips_matches_original() {
    check(
        "animclips",
        &[
            "AnimationOnly,AnimationOnly:fbx,AnimationOnly:skin=media/models_X/Skinned/Cow_Skeleton.x",
            "anim",
            "x",
            "media/anims_X",
        ],
    );
}

/// assimp's FBX importer (E63) over every `.fbx` of `media/models_X` and `media/textures` (2032 files, binary and ASCII), no
/// post-processing step; `+mat` also dumps every material property.
#[test]
fn fbxscene_matches_original() {
    check(
        "fbxscene",
        &["none+mat", "fbx", "media/models_X", "media/textures"],
    );
}

/// The same files with the mesh flags of `FileTask_LoadMesh` (TriangulateProcess, JoinIdenticalVertices, LimitBoneWeights,
/// OptimizeMeshes, RemoveRedundantMaterials, FindInstances, MakeLeftHanded) (E63).
#[test]
fn fbxmodelscene_matches_original() {
    check(
        "fbxmodelscene",
        &["mesh", "fbx", "media/models_X", "media/textures"],
    );
}

/// The same files with the animation flags of `FileTask_LoadAnimation` (E63).
#[test]
fn fbxanimscene_matches_original() {
    check(
        "fbxanimscene",
        &["anim", "fbx", "media/models_X", "media/textures"],
    );
}

/// `ProcessedAiScene.process` (E63) on the scenes of every `.fbx` model, with the `.fbx` scale/rotation modifiers: Normal and
/// StaticMesh mode, by mesh name, all meshes, and skinned to another skeleton.
#[test]
fn fbxmodels_matches_original() {
    check(
        "fbxmodels",
        &[
            "Normal:fbx,StaticMesh:fbx,Normal:last+fbx,StaticMesh:all+fbx,Normal:skin=media/models_X/Skinned/Cow_Skeleton.x+fbx",
            "mesh",
            "fbx",
            "media/models_X",
            "media/textures",
        ],
    );
}

/// `ProcessedAiScene.process` (E63) on every `.fbx` as an animation (`FileTask_LoadAnimation.loadFBX`): the clips with their
/// keyframes, and skinned to another skeleton.
#[test]
fn fbxanims_matches_original() {
    check(
        "fbxanims",
        &[
            "AnimationOnly:fbx,AnimationOnly:skin=media/models_X/Skinned/Cow_Skeleton.x+fbx",
            "anim",
            "fbx",
            "media/models_X",
            "media/textures",
        ],
    );
}

/// assimp's glTF2 importer (E66) over every `.glb` of `media/models_X` (59 files), no post-processing step; `+mat` also dumps
/// every material property.
#[test]
fn glbscene_matches_original() {
    check("glbscene", &["none+mat", "glb", "media/models_X"]);
}

/// The same files with the mesh flags of `FileTask_LoadMesh.loadGLTF` (E66).
#[test]
fn glbmodelscene_matches_original() {
    check("glbmodelscene", &["mesh", "glb", "media/models_X"]);
}

/// The same files with the animation flags of `FileTask_LoadAnimation.loadGLTF` (E66).
#[test]
fn glbanimscene_matches_original() {
    check("glbanimscene", &["anim", "glb", "media/models_X"]);
}

/// `ProcessedAiScene.process` (E66) on every `.glb` model (`FileTask_LoadMesh.loadGLTF`: scale 1.0, no rotation): Normal and
/// StaticMesh mode, by mesh name, all meshes, and skinned to another skeleton.
#[test]
fn glbmodels_matches_original() {
    check(
        "glbmodels",
        &[
            "Normal,StaticMesh,Normal:last,StaticMesh:all,Normal:skin=media/models_X/Skinned/Cow_Skeleton.x",
            "mesh",
            "glb",
            "media/models_X",
        ],
    );
}

/// `ProcessedAiScene.process` (E66) on every `.glb` as an animation (`FileTask_LoadAnimation.loadGLTF`, scale 0.01 and the -90
/// degree rotation about x): the clips with their keyframes, and skinned to another skeleton.
#[test]
fn glbanims_matches_original() {
    check(
        "glbanims",
        &[
            "AnimationOnly:fbx,AnimationOnly:skin=media/models_X/Skinned/Cow_Skeleton.x+fbx",
            "anim",
            "glb",
            "media/models_X",
        ],
    );
}

/// `ModelLoader.loadTxt` (E59) on every `media/models/*.txt` and `media/animsold/*.txt` in several
/// (static, reverse, skinnedTo) combinations: vertices, elements, bones, matrices, clips and keyframes.
#[test]
fn txtmodels_matches_original() {
    check("txtmodels", &[]);
}

/// BodyDamage, Thermoregulator, Nutrition, Stats and Moodles of a headless player over the scenarios of
/// tests/body_cases.txt.
#[test]
fn body_matches_original() {
    // BodyProbe's scenarios: tests/body_cases.txt, shared with the `body` line of tools/oracle.sh
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let cases = root.join("tests/body_cases.txt");
    check("body", &[cases.to_str().expect("utf-8 path")]);
}

/// Several game hours of a single-player character with and without the traits that change its needs: the whole
/// `IsoGameCharacter.updateInternal`, over the scenarios of tests/player_day_cases.txt.
#[test]
fn playerday_matches_original() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let cases = root.join("tests/player_day_cases.txt");
    check("playerday", &[cases.to_str().expect("utf-8 path")]);
}

/// A night asleep on a good, an average and a bad bed, over the scenarios of tests/player_sleep_cases.txt.
#[test]
#[ignore = "no hash yet: run `sh tools/oracle.sh playersleep`"]
fn playersleep_matches_original() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let cases = root.join("tests/player_sleep_cases.txt");
    check("playersleep", &[cases.to_str().expect("utf-8 path")]);
}

/// SleepingEvent.setPlayerFallAsleep and wakeUp: beds, traits, pain, stress and pills.
#[test]
#[ignore = "no hash yet: run `sh tools/oracle.sh sleepingevent`"]
fn sleepingevent_matches_original() {
    check("sleepingevent", &[]);
}

/// ItemModelRenderer.renderMain: the model, tint and transform of every item type on the ground.
#[test]
#[ignore = "no hash yet: run `sh tools/oracle.sh itemmodel`"]
fn itemmodel_matches_original() {
    check("itemmodel", &[]);
}

/// Food.update and updateAge: heat, cooking, burning, ageing, rotting, freezing and thawing.
#[test]
#[ignore = "no hash yet: run `sh tools/oracle.sh luafood`"]
fn luafood_matches_original() {
    check("luafood", &[]);
}

/// IsoWeatherFX.init and update: the clouds, the fog, the snow and the rain.
#[test]
#[ignore = "no hash yet: run `sh tools/oracle.sh weatherfx`"]
fn weatherfx_matches_original() {
    check("weatherfx", &[]);
}

/// The FMOD bank list of `FMODManager.init()` (per-bank event and VCA counts) and the RIFF container of the bank files.
#[test]
fn fmodbanks_matches_original() {
    check("fmodbanks", &["-", "banks"]);
}

/// The FMOD string table: the events (path and GUID) and VCAs of every bank, `FMODManager`'s sorted path list, the
/// parameter names and GetBus/GetVCA over the candidate paths the port writes from its own table.
#[test]
fn fmodstrings_matches_original() {
    let Some(root) = game_root() else {
        eprintln!("SKIPPED fmodstrings: no game install next to the workspace");
        return;
    };
    let cand = Path::new(env!("CARGO_TARGET_TMPDIR")).join("fmod_candidates.txt");
    let out = Command::new(env!("CARGO_BIN_EXE_pz-dump"))
        .arg("fmodcandidates")
        .arg(&root)
        .output()
        .expect("run pz-dump");
    assert!(out.status.success(), "pz-dump fmodcandidates failed");
    std::fs::write(&cand, &out.stdout).expect("write candidates");
    check(
        "fmodstrings",
        &["-", "strings", cand.to_str().expect("utf-8 path")],
    );
    let _ = std::fs::remove_file(&cand);
}

/// The FMOD event and parameter records: sustain flag, length and parameters of every event, the global parameter list
/// and `FMODManager`'s parameter table.
#[test]
fn fmodevents_matches_original() {
    check("fmodevents", &["-", "events"]);
}

/// The FSB5 sample banks: header numbers, stream count, frequency, channels and lengths of every stream, names.
#[test]
fn fmodsamples_matches_original() {
    check("fmodsamples", &["-", "samples"]);
}

/// Inventory items and containers, the item classes and ItemContainer (InventoryProbe in the booted server) over the cases of
/// tests/inventory_cases.txt.
#[test]
fn inventory_matches_original() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let cases = root.join("tests/inventory_cases.txt");
    check("inventory", &[cases.to_str().expect("utf-8 path")]);
}

/// The same inventory code over the item and container bytes of the player's save (`pz-dump invcorpus` finds them).
#[test]
fn invbytes_matches_original() {
    let Some(save) = profile_save() else {
        eprintln!("SKIPPED invbytes: the isolated profile's save is not present");
        return;
    };
    let Some(root) = game_root() else {
        eprintln!("SKIPPED invbytes: no game install next to the workspace");
        return;
    };
    let out = Command::new(env!("CARGO_BIN_EXE_pz-dump"))
        .arg("invcorpus")
        .arg(&root)
        .arg(&save)
        .output()
        .expect("run pz-dump invcorpus");
    assert!(
        out.status.success(),
        "pz-dump invcorpus failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let cases = std::env::temp_dir().join(format!("pz-invbytes-{}.cases", std::process::id()));
    std::fs::write(&cases, &out.stdout).expect("write the corpus");
    check("invbytes", &[cases.to_str().expect("utf-8 path"), &save]);
    let _ = std::fs::remove_file(&cases);
}

/// zombie.scripting.ScriptParser over the crafted cases of tests/script_parser_cases.txt.
#[test]
fn scriptparser_matches_original() {
    let cases = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/script_parser_cases.txt");
    check("scriptparser", &[cases.to_str().expect("utf-8 path")]);
}

#[test]
fn luacompile_matches_original() {
    let cases = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/lua_compile_cases.txt");
    check("luacompile", &[cases.to_str().expect("utf-8 path")]);
}

#[test]
fn luavm_matches_original() {
    let cases = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/lua_vm_cases.txt");
    check("luavm", &[cases.to_str().expect("utf-8 path")]);
}

#[test]
fn luastring_matches_original() {
    let cases = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/lua_string_cases.txt");
    check("luastring", &[cases.to_str().expect("utf-8 path")]);
}

#[test]
fn tislogo_matches_original() {
    check("tislogo", &[]);
}

/// zombie.gameStates.LoadingQueueState over tests/loadingqueue_cases.txt.
#[test]
fn loadingqueue_matches_original() {
    let cases = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/loadingqueue_cases.txt");
    check("loadingqueue", &[cases.to_str().expect("utf-8 path")]);
}

/// zombie.gameStates.GameLoadingState over tests/gameloading_cases.txt.
#[test]
fn gameloading_matches_original() {
    let cases = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/gameloading_cases.txt");
    check("gameloading", &[cases.to_str().expect("utf-8 path")]);
}

/// zombie.gameStates.IngameState over tests/ingame_cases.txt.
#[test]
fn ingame_matches_original() {
    let cases = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/ingame_cases.txt");
    check("ingame", &[cases.to_str().expect("utf-8 path")]);
}

/// zombie.iso.IsoWorld.init over tests/worldinit_cases.txt.
#[test]
fn worldinit_matches_original() {
    let cases = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/worldinit_cases.txt");
    check("worldinit", &[cases.to_str().expect("utf-8 path")]);
}

/// zombie.gameStates.GameStateMachine and TermsOfServiceState over tests/gamestates_cases.txt.
#[test]
fn gamestates_matches_original() {
    let cases = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/gamestates_cases.txt");
    check("gamestates", &[cases.to_str().expect("utf-8 path")]);
}

/// zombie.gameStates.MainScreenState.main: its guard, the two argument passes and the property listing filter over
/// tests/msmain_cases.txt.
#[test]
fn msmain_matches_original() {
    let cases = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/msmain_cases.txt");
    check("msmain", &[cases.to_str().expect("utf-8 path")]);
}

#[test]
fn msstate_matches_original() {
    check("msstate", &[]);
}

#[test]
fn msrender_matches_original() {
    check("msrender", &["-"]);
}

#[test]
fn msstartup_matches_original() {
    // MainScreenState's startup helpers in a fresh scratch cache dir (its path is in the dump) and the fake WMIC outputs
    let scratch = oracle_scratch("msstartup");
    let _ = std::fs::remove_dir_all(&scratch);
    let wmic = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/msstartup_wmic");
    check(
        "msstartup",
        &[scratch.as_str(), wmic.to_str().expect("utf-8 path")],
    );
    let _ = std::fs::remove_dir_all(&scratch);
}

#[test]
fn javachars_match_original() {
    check("javachars", &[]);
}

#[test]
fn fdlibm_matches_original() {
    check("fdlibm", &[]);
}

#[test]
fn wgsimplex_matches_original() {
    check("wgsimplex", &[]);
}

#[test]
fn wgbiomes_matches_original() {
    // the biome registry the game's own Lua defines (shared + server), both biome tables with every field,
    // the six selections, the priorities, and BiomeRegistry's picks over the stage-1 simplex; a fresh
    // scratch cache dir, as loot's
    let scratch = std::env::temp_dir().join("pz-oracle-hashes-wgbiomes");
    let _ = std::fs::remove_dir_all(&scratch);
    check("wgbiomes", &[scratch.to_str().expect("utf-8 path")]);
    let _ = std::fs::remove_dir_all(&scratch);
}

#[test]
fn luaos_matches_original() {
    let cases = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/lua_os_cases.txt");
    check("luaos", &[cases.to_str().expect("utf-8 path")]);
}

#[test]
fn luaload_matches_original() {
    // the second argument is the probe's scratch cache dir, unused by pz-dump
    check("luaload", &["-", "shared"]);
}

#[test]
fn luaserver_matches_original() {
    // media/lua/shared then media/lua/server, as the game's server loads them
    check("luaserver", &["-", "shared", "server"]);
}

#[test]
fn luaclient_matches_original() {
    // media/lua/shared then media/lua/client, as the game's client loads them
    check("luaclient", &["-", "shared", "client"]);
}

#[test]
fn translator_matches_original() {
    // the second argument is the probe's scratch cache dir, unused by pz-dump
    let commands = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/translator_cases.txt");
    check("translator", &["-", commands.to_str().expect("utf-8 path")]);
}

#[test]
fn luaboot_matches_original() {
    // the client load, then ZomboidGlobals.Load and the events the game fires on its way to the main menu
    check("luaboot", &["-", "shared", "client"]);
}

#[test]
fn luagame_matches_original() {
    // the client's startup steps, the client load, then luaboot's events and the UI the scripts built; the port
    // writes the files the scripts make (Lua/, options.ini, Saves/) into a fresh scratch cache dir, as the probe's
    // own; the same folder as tools/oracle.sh's, because the dump holds its path (the server settings label)
    let scratch = oracle_scratch("luagame");
    let _ = std::fs::remove_dir_all(&scratch);
    check("luagame", &[scratch.as_str(), "shared", "client"]);
    let _ = std::fs::remove_dir_all(&scratch);
}

#[test]
fn gametimeupdate_matches_original() {
    // zombie.GameTime.update in a local game: 4000 frames of four days
    let scratch = oracle_scratch("gametimeupdate");
    let _ = std::fs::remove_dir_all(&scratch);
    check("gametimeupdate", &[scratch.as_str(), "4000"]);
    let _ = std::fs::remove_dir_all(&scratch);
}

#[test]
fn overheadtext_matches_original() {
    // TextDrawObject, ChatElement and ActionProgressBar: their clocks, sizes and queued TextureDraws
    let scratch = oracle_scratch("overheadtext");
    let _ = std::fs::remove_dir_all(&scratch);
    check("overheadtext", &[scratch.as_str(), "shared", "client"]);
    let _ = std::fs::remove_dir_all(&scratch);
}

#[test]
fn moodlesui_matches_original() {
    // MoodlesUI's update and render in four sizes: slots, shaking, colours, the text beside the moodle under the cursor
    let scratch = oracle_scratch("moodlesui");
    let _ = std::fs::remove_dir_all(&scratch);
    check("moodlesui", &[scratch.as_str(), "shared", "client"]);
    let _ = std::fs::remove_dir_all(&scratch);
}

#[test]
fn clock_matches_original() {
    // zombie.ui.Clock.render at nine clock states (sizes, 12/24 h, digital, alarm, temperature): the queued TextureDraws
    let scratch = oracle_scratch("clock");
    let _ = std::fs::remove_dir_all(&scratch);
    check("clock", &[scratch.as_str(), "shared", "client"]);
    let _ = std::fs::remove_dir_all(&scratch);
}

#[test]
fn menudraw_matches_original() {
    // luagame's menu, then one UIManager.render: the TextureDraws it queues (a fresh scratch cache dir, as luagame's)
    let scratch = oracle_scratch("menudraw");
    let _ = std::fs::remove_dir_all(&scratch);
    check("menudraw", &[scratch.as_str(), "shared", "client"]);
    let _ = std::fs::remove_dir_all(&scratch);
}

#[test]
fn menuinput_matches_original() {
    // luagame's menu, then MenuInputProbe's script (click ACCEPT, hover SOLO, open CREDITS, Escape) through the input and render
    let scratch = oracle_scratch("menuinput");
    let _ = std::fs::remove_dir_all(&scratch);
    check("menuinput", &[scratch.as_str(), "shared", "client"]);
    let _ = std::fs::remove_dir_all(&scratch);
}

#[test]
fn menuscreens_matches_original() {
    // The Java challenge writes a save during its run. Start the Rust script with a clean cache.
    let scratch = oracle_scratch("menuscreens-regression");
    let script = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/menuscreens_script.txt");
    let _ = std::fs::remove_dir_all(&scratch);
    std::fs::create_dir_all(&scratch).expect("create menu cache");
    check(
        "menuscreens",
        &[
            &scratch,
            script.to_str().expect("utf-8 path"),
            "shared",
            "client",
        ],
    );
    let _ = std::fs::remove_dir_all(&scratch);
}

#[test]
fn loot_matches_original() {
    // the client's startup, shared + server Lua, the distribution merge events, then ItemPickerJava.Parse and its
    // tables (and the loot scenarios rolled over them); a fresh scratch cache dir, as luagame's
    let scratch = std::env::temp_dir().join("pz-oracle-hashes-loot");
    let _ = std::fs::remove_dir_all(&scratch);
    let scenarios = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/loot_scenarios.txt");
    check(
        "loot",
        &[
            scratch.to_str().expect("utf-8 path"),
            "--scenarios",
            scenarios.to_str().expect("utf-8 path"),
        ],
    );
    let _ = std::fs::remove_dir_all(&scratch);
}

/// The videos of the screens, which carry an audio track: a town's, a game mode's and one of the survival guide
#[test]
fn screen_videos_match_original() {
    check("binktown", &["media/videos/Muldraugh.bik", "443"]);
    check("binkmode", &["media/videos/Apocalypse.bik", "693"]);
    check(
        "binkguide",
        &["media/videos/survival_guide/sg_aiming.bik", "98"],
    );
}

#[test]
fn bink_matches_original() {
    // the menu video's 1800 frames, RGBA as BinkVideo::GetCurrentFrame hands VideoTexture (BinkProbe on libbink64.so)
    check(
        "bink",
        &["media/videos/title_screen_background.bik", "1800"],
    );
}

/// New world-generation oracles become regression gates only after their first successful
/// byte-for-byte comparison against the original Java. Missing goldens mean UNKNOWN, not PASS
/// (`check` already skips a case with no hash for this platform).
fn check_worldgen_when_measured(case: &str, args: &[&str]) {
    check(case, args);
}

#[test]
fn world_gen_tile_matches_original_when_measured() {
    check_worldgen_when_measured("wgtiles", &["-"]);
}

#[test]
fn world_gen_chunk_queries_match_original_when_measured() {
    check_worldgen_when_measured("wgchunk", &[]);
}

#[test]
fn world_gen_generated_chunks_match_original_when_measured() {
    // Uses real tile definitions and the same 2x2 fixture as WgGenerateProbe.java.
    // This is activated only after both sides compare byte-for-byte in tools/oracle.sh.
    check_worldgen_when_measured("wggenerate", &[]);
}

#[test]
fn wgsavereload_matches_original_when_measured() {
    check_worldgen_when_measured("wgsavereload", &[]);
}

#[test]
fn wgfullworld_matches_original_when_measured() {
    check_worldgen_when_measured("wgfullworld", &[]);
}

#[test]
fn wgstreamwindow_matches_original_when_measured() {
    check_worldgen_when_measured("wgstreamwindow", &[]);
}

#[test]
fn wgchunkbounds_matches_original() {
    check("wgchunkbounds", &[]);
}

#[test]
fn wgspecialzones_matches_original_when_measured() {
    check_worldgen_when_measured("wgspecialzones", &[]);
}

/// zombie.iso.SearchMode (the foraging overlay's fade) over SearchModeProbe's script.
#[test]
fn searchmode_matches_original() {
    check("searchmode", &[]);
}

#[test]
fn zoom_matches_original() {
    check("zoom", &[]);
}

#[test]
fn player_camera_matches_original() {
    check("playercamera", &[]);
}

#[test]
fn character_input_matches_original() {
    check("characterinput", &[]);
}

#[test]
fn worldshaders_matches_original() {
    check("worldshaders", &["-"]);
}

/// zombie.vehicles.Clipper (the native PZClipper): clip, offset, earcut over ClipperProbe's polygons.
#[test]
fn map_clipper_matches_original() {
    check("mapclipper", &[]);
}

/// UiScriptProbe's cases: windows the game's own Lua opens over the main menu, driven with the mouse and the keyboard
fn uiscript(case: &str) {
    let scratch = oracle_scratch(case);
    let _ = std::fs::remove_dir_all(&scratch);
    let script =
        Path::new(env!("CARGO_MANIFEST_DIR")).join(format!("../../tests/{case}_script.txt"));
    let script = script.to_str().expect("utf-8 path");
    check(case, &[scratch.as_str(), script, "shared", "client"]);
    let _ = std::fs::remove_dir_all(&scratch);
}

#[test]
fn textentry_matches_original() {
    uiscript("textentry");
}

#[test]
fn printmedia_matches_original() {
    uiscript("printmedia");
}

#[test]
fn newgame_matches_original() {
    uiscript("newgame");
}

#[test]
fn charcreate_matches_original() {
    uiscript("charcreate");
}

#[test]
fn fences_matches_original() {
    check("fences", &[]);
}

#[test]
fn zombieobstacles_matches_original() {
    check(
        "zombieobstacles",
        &[
            "zai:401:115:7.0:-6.5:none:at=8287.5,11665.4:thump=5,8287,11665:cognition=1:lock=0",
            "zai:402:260:-6.0:3.0:none:at=8287.5,11665.4:thump=5,8287,11665:cognition=1:lock=0",
            "zai:403:2400:-6.0:3.0:none:at=8287.5,11665.4:thump=5,8287,11665:cognition=1:lock=1:strength=1:crowd=20,8287.5,11665.8",
            "zai:404:900:7.0:-6.3:none:at=8287.5,11665.4:thump=5,8287,11665:lock=1:strength=1:crowd=20,8287.5,11665.8",
            "zai:405:450:-6.0:3.0:none:at=8285.5,11669.4:thump=5,8285,11669:cognition=1:lock=0",
            "zai:406:600:-6.0:3.0:none:at=8285.5,11669.4:thump=5,8285,11669:metal=1,0,2508",
            "zai:407:700:-6.0:3.0:none:at=8285.5,11669.4:thump=5,8285,11669:metal=1,0,6",
            "zai:408:700:-6.0:3.0:none:at=8284.4,11667.5:thump=5,8284,11667:metal=2,0,6",
            "zai:409:450:0.0:14.9:force:chunks=1034,1460:at=8280.5,11687.6:move=12,8280.5,11683.6,125,8280.5,11680.5:speed=1",
            "zai:410:340:5.0:-1.0:force:at=8285.5,11670.5:open=1:glass=1:thump=100000,8285,11669:move=12,8285.5,11667.5",
            "zai:301:950:3.0:13.0:hit20@Base.BaseballBat@1.0@ck:chunks=1034,1460:at=8283.5,11686.2:crowd=8,8283.5,11685.6:walk=450,8283,11683:thumpobj=100000,8283,11685:objdmg=2",
            "zai:412:300:28.0:34.0:force:chunks=1038,1462:at=8308.5,11706.6:thumpobj=5,8308,11706:objdmg=1:fencethumpers=2:fencedmg=10.0:sqzombies=3,8307,11706",
            "zai:413:300:18.0:-1.0:force:chunks=1036,1458:at=8298.5,11671.6:thumpobj=5,8298,11671:objdmg=1:fencethumpers=2:fencedmg=10.0:sqzombies=3,8297,11671",
            "zai:414:400:28.0:34.0:force:chunks=1038,1462:at=8308.5,11706.8:walk=15,8308,11704:thumpobj=100000,8308,11706:objdmg=1:fencethumpers=2:fencedmg=10.0:sqzombies=3,8307,11706",
        ],
    );
}
