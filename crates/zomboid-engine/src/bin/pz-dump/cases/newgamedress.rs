//! The Rust side of NewGameDressProbe.java: a new character's inventory as `IsoPlayer.save` writes it. The menu's worn
//! items (the probe writes their visuals to `<scratch>/worn-<seed>.txt`) are dressed on (`IsoGameCharacter.Dressup`),
//! the starting items come from `SpawnItems.OnNewGame`, and the container bytes, worn indexes and hand indexes print as
//! the original's do.
use std::{fmt::Write, path::Path};
use zomboid_engine::{
    java::Random,
    java_nio::ByteBuffer,
    zombie::{
        characters::{player_inventory::PlayerInventory, survivor_factory::SurvivorFactory},
        core::{
            random::rand_abstract::RandAbstract, skinnedmodel::visual::item_visual::ItemVisual,
            translator::Translator,
        },
        game_time::GameTime,
        inventory::runtime::{
            dress_up::player_inventory_blob,
            spawn_items::{on_new_game, SpawnCharacter, SpawnHost},
            Scripts,
        },
        lua::character_spawn::SelectedWorn,
        sandbox_options::SandboxOptions,
        scripting::script_manager::ScriptManager,
        zomboid_globals::ZomboidGlobals,
    },
};

fn hex(bytes: &[u8]) -> String {
    let mut s = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        let _ = write!(s, "{b:02x}");
    }
    s
}

fn unhex(text: &str) -> Result<Vec<u8>, String> {
    (0..text.len() / 2)
        .map(|i| u8::from_str_radix(&text[i * 2..i * 2 + 2], 16).map_err(|e| e.to_string()))
        .collect()
}

/// The descriptor's worn items as NewGameDressProbe wrote them: `location|fullType|ItemVisual.save`.
fn read_worn(scratch: &Path, seed: i64) -> Result<Vec<SelectedWorn>, String> {
    let path = scratch.join(format!("worn-{seed}.txt"));
    let text = std::fs::read_to_string(&path).map_err(|e| format!("{}: {e}", path.display()))?;
    text.lines()
        .map(|line| {
            let mut parts = line.splitn(3, '|');
            let (Some(location), Some(full_type), Some(bytes)) =
                (parts.next(), parts.next(), parts.next())
            else {
                return Err(format!("bad worn line {line}"));
            };
            let bytes = unhex(bytes)?;
            Ok(SelectedWorn {
                full_type: full_type.to_owned(),
                body_location: location.to_owned(),
                visual: ItemVisual::load(&mut ByteBuffer::wrap(&bytes))?,
            })
        })
        .collect()
}

fn dress(root: &Path, scratch: &Path) -> Result<String, String> {
    let manager = ScriptManager::load(root)?;
    let scripts = Scripts::new_with_clothing(&manager, root)?;
    let globals = ZomboidGlobals::load_from_game(root)?;
    let multiplier = globals.field("equippedOrWornEncumbranceMultiplier");
    let mut translator = Translator::new(root);
    translator.languages.init(root);
    translator
        .load_files()
        .map_err(|e| format!("Translator.loadFiles: {e:?}"))?;
    let lua_path = root.join("media/lua/shared/NPCs/MainCreationMethods.lua");
    let lua =
        std::fs::read_to_string(&lua_path).map_err(|e| format!("{}: {e}", lua_path.display()))?;
    let survivors =
        SurvivorFactory::from_main_creation_methods(&lua, &mut |k| translator.get_text(k, &[]))?;
    let sandbox = SandboxOptions::default();
    let time = GameTime::default();
    let mut out = String::new();
    for seed in 1..=40_i64 {
        let female = seed % 2 == 0;
        let (profession, traits): (&str, &[&str]) = if seed % 3 == 0 {
            ("doctor", &["speeddemon", "cook"])
        } else {
            ("unemployed", &["slowreader"])
        };
        let worn = read_worn(scratch, seed)?;
        let mut rand = RandAbstract::new(Random::new(seed));
        let mut lua_rand = RandAbstract::new(Random::new(seed + 1));
        // IsoGameCharacter.Dressup, then SpawnItems.OnNewGame, on the one generator
        let mut outfit = PlayerInventory::new(0);
        let outfit_root = outfit.root;
        let slots = outfit.with_world_rng(&scripts, &sandbox, &time, multiplier, &mut rand, |w| {
            w.dress_up(outfit_root, &worn)
        })?;
        let traits: Vec<String> = traits.iter().map(|t| (*t).to_owned()).collect();
        let who = SpawnCharacter {
            forename: "Ana",
            surname: "Silva",
            profession: Some(profession),
            traits: &traits,
            building_key: None,
        };
        let mut live = PlayerInventory::new(0);
        let live_root = live.root;
        let mut host = SpawnHost {
            survivors: &survivors,
            translator: &mut translator,
        };
        live.with_world_rng(&scripts, &sandbox, &time, multiplier, &mut rand, |w| {
            on_new_game(w, live_root, &who, &mut host, &mut lua_rand)
        })?;
        let items = outfit.containers()[outfit_root].items.len()
            + live.containers()[live_root].items.len();
        let blob = player_inventory_blob(
            &scripts,
            &sandbox,
            &time,
            multiplier,
            Some((&mut outfit, &slots)),
            &mut live,
        )?;
        let mut text = String::new();
        let saved_count = blob_saved_count(&blob)?;
        let _ = writeln!(
            text,
            "dress {seed} female={female} worn={} items={items} saved={saved_count}",
            blob.worn.len()
        );
        let _ = writeln!(text, "container {} {}", blob.container.len(), hex(&blob.container));
        let _ = write!(text, "worn");
        for (location, index) in &blob.worn {
            let _ = write!(text, " {location}={index}");
        }
        text.push('\n');
        let _ = writeln!(
            text,
            "hands {} {} {} {}",
            blob.primary, blob.secondary, blob.left_hand, blob.right_hand
        );
        let _ = writeln!(
            text,
            "next {} {}",
            rand.next(1_000_000),
            lua_rand.next(1_000_000)
        );
        out += &text;
    }
    Ok(out)
}

/// The number of items `ItemContainer.save` listed: the groups' identical counts summed (each group is a count and
/// one saved item; the others of the group follow as ids).
fn blob_saved_count(blob: &zomboid_engine::zombie::inventory::runtime::dress_up::PlayerInventoryBlob) -> Result<usize, String> {
    let mut b = ByteBuffer::wrap(&blob.container);
    zomboid_engine::java_nio::read_string(&mut b)?;
    b.get()?;
    let groups = b.get_short()?;
    let mut saved = 0;
    for _ in 0..groups {
        let identical = b.get_int()?;
        let length = b.get_int()?;
        let at = b.position();
        b.set_position(at + length as usize)?;
        for _ in 1..identical {
            b.get_int()?;
        }
        saved += identical as usize;
    }
    Ok(saved)
}

pub fn route(a: &[String]) -> Option<Result<String, String>> {
    match a.get(1).map(String::as_str) {
        Some("newgamedress") if a.len() == 4 => Some(dress(Path::new(&a[2]), Path::new(&a[3]))),
        _ => None,
    }
}
