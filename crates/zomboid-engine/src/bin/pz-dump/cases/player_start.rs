use std::{path::Path, rc::Rc};
use zomboid_engine::{
    java::Random,
    zombie::{
        characters::{player_inventory::PlayerInventory, survivor_factory::SurvivorFactory},
        core::translator::Translator,
        game_time::GameTime,
        inventory::runtime::{
            item::Kind,
            spawn_items::{on_new_game, SpawnCharacter, SpawnHost},
            ContainerId, Scripts, World,
        },
        sandbox_options::SandboxOptions,
        scripting::script_manager::ScriptManager,
        zomboid_globals::ZomboidGlobals,
    },
    zombie::{
        characters::{
            player_runtime::{BareHandsIdentity, LocalPlayer, LocalPlayerSpawn},
            skills::perk_factory,
            survivor_desc::SurvivorDesc,
        },
        core::{
            random::rand_abstract::RandAbstract, skinnedmodel::visual::human_visual::HumanVisual,
        },
        game_window::ClientStartup,
        lua::{exposed_game, lua_manager::LuaManager},
        scripting::objects::resource_location::ResourceLocation,
    },
};

/// The scenarios of PlayerStartProbe: (name, profession, traits).
const SCENARIOS: [(&str, &str, &[&str]); 3] = [
    ("unemployed", "Unemployed", &[]),
    ("carpenter", "Carpenter", &["Handy", "Weak", "Cook"]),
    ("doctor", "Doctor", &["Fit", "Strong"]),
];

fn start(root: &Path) -> Result<String, String> {
    let client = Rc::new(ClientStartup::init(root)?);
    let lm = LuaManager::init_after(root, Some(client.clone())).map_err(|e| format!("{e:?}"))?;
    exposed_game::init_shared(&lm.statics)?;
    let shared = client.shared.get().ok_or("missing shared")?;
    let mut out = String::new();
    for (name, profession, traits) in SCENARIOS {
        // SurvivorDesc.setProfessionSkills: the boost map is the profession's
        let profession = ResourceLocation::of(profession)?;
        let prof = shared
            .professions
            .definitions
            .iter()
            .find(|d| d.character_profession_type == profession)
            .ok_or("missing profession")?;
        let desc = SurvivorDesc {
            xp_boosts: prof
                .xp_boosts
                .iter()
                .map(|&(k, v)| (k.to_owned(), v))
                .collect(),
            ..Default::default()
        };
        let mut xp_traits = Vec::new();
        for id in traits {
            let i = shared
                .traits
                .get(&ResourceLocation::of(id)?)
                .ok_or("missing trait")?;
            xp_traits.extend(
                shared.traits.definitions[i]
                    .xp_boosts
                    .iter()
                    .map(|&(k, v)| (k.to_owned(), v)),
            );
        }
        let mut p = LocalPlayer::new(
            &mut RandAbstract::new(Random::new(42)),
            LocalPlayerSpawn {
                x: 8280,
                y: 11670,
                z: 0,
                descriptor: Some(desc),
                last_stand: false,
            },
            &mut 42,
            |r| BareHandsIdentity::create_plain(r, 7, None),
            |_, _| Ok(HumanVisual::default()),
            |_, _| Ok(()),
        )?;
        p.initialize_starting_perks(&xp_traits)?;
        let boosts = &p.base.descriptor.as_ref().ok_or("descriptor")?.xp_boosts;
        out += &format!("scenario {name}\n");
        for perk in perk_factory::INIT.iter() {
            let level = p.perk_level(perk.perk);
            let boost = boosts.iter().find(|(k, _)| k == perk.perk).map(|b| b.1);
            if level > 0 || boost.is_some() {
                let xp = p.xp.xp_map.get(perk.perk).copied().unwrap_or(0.0) as i32;
                let boost = boost.map_or("-".to_owned(), |b| b.to_string());
                out += &format!("{} {level} {xp} {boost}\n", perk.perk);
            }
        }
    }
    out += &starts(root)?;
    Ok(out)
}
/// PlayerStartProbe.start: (name, profession, traits, building key of the building at the square, seed). The key is the
/// `room=` value the probe pins for that square's building (`BuildingDef.setKeyId`: the keys the meta grid draws
/// differ from run to run); the line the case prints from it is compared with the original's.
fn start_table() -> Vec<(String, &'static str, &'static [&'static str], i32, i64)> {
    let mut t = Vec::new();
    for seed in 1..=400 {
        t.push((
            format!("doctor-{seed}"),
            "doctor",
            &["speeddemon", "cook"][..],
            -1,
            seed,
        ));
        t.push((
            format!("ranger-{seed}"),
            "parkranger",
            &["hiker", "hunter"][..],
            4242,
            seed + 100,
        ));
    }
    t
}

fn items(out: &mut String, w: &World, c: ContainerId, indent: &str) {
    for &it in &w.containers[c].items {
        let item = &w.items[it];
        let mut extra = String::new();
        if let Kind::Literature(l) = &item.kind {
            extra += &format!(" lockedBy={}", l.locked_by.as_deref().unwrap_or("null"));
        }
        if item.get_key_id() != -1 {
            extra += &format!(" keyId={}", item.get_key_id());
        }
        out.push_str(&format!(
            "{indent}{} | {} | id={}{extra}\n",
            item.full_type, item.name, item.id
        ));
        if let Kind::KeyRing {
            container: Some(inner),
            ..
        } = item.kind
        {
            items(out, w, inner, &format!("{indent}  "));
        }
    }
}

/// SpawnItems.OnNewGame for each STARTS entry, over a fresh player inventory and the two seeded Rand streams.
fn starts(root: &Path) -> Result<String, String> {
    let manager = ScriptManager::load(root)?;
    let scripts = Scripts::new(&manager);
    let globals = ZomboidGlobals::load_from_game(root)?;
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
    let mut out = String::new();
    for (name, profession, traits, key, seed) in start_table() {
        out += &format!("start {name} room={key}\n");
        let mut rand = RandAbstract::new(Random::new(seed));
        let mut lua_rand = RandAbstract::new(Random::new(seed + 1));
        let traits: Vec<String> = traits.iter().map(|t| (*t).to_owned()).collect();
        let who = SpawnCharacter {
            forename: "Ana",
            surname: "Silva",
            profession: Some(profession),
            traits: &traits,
            building_key: (key != -1).then_some(key),
        };
        let mut inventory = PlayerInventory::new(0);
        let main = inventory.root;
        let mut host = SpawnHost {
            survivors: &survivors,
            translator: &mut translator,
        };
        let text = inventory.with_world_rng(
            &scripts,
            &SandboxOptions::default(),
            &GameTime::default(),
            globals.field("equippedOrWornEncumbranceMultiplier"),
            &mut rand,
            |w| {
                on_new_game(w, main, &who, &mut host, &mut lua_rand)?;
                let mut text = String::new();
                items(&mut text, w, main, "");
                text += &format!(
                    "next {} {}\n",
                    w.rand.next(1_000_000),
                    lua_rand.next(1_000_000)
                );
                Ok(text)
            },
        )?;
        out += &text;
    }
    Ok(out)
}

pub fn route(a: &[String]) -> Option<Result<String, String>> {
    match a.get(1).map(String::as_str) {
        Some("playerstart") if a.len() == 3 => Some(start(Path::new(&a[2]))),
        _ => None,
    }
}
