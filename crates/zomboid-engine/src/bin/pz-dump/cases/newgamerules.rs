//! pz-dump newgamerules: the rules of a new game in a client session (pairs with NewGameRulesProbe.java): SandboxVars into
//! the options and GameTime, ItemConfigurator's ids, a new character of every profession and trait, then a Lua script.

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::path::Path;
use zomboid_engine::java::{double_to_string, float_to_string};
use zomboid_engine::org::uncommons::maths::random::cellular_automaton_rng::CellularAutomatonRng;
use zomboid_engine::se::krka::kahlua::j2se::kahlua_table_impl::KahluaTableImpl;
use zomboid_engine::se::krka::kahlua::vm::object::Object;
use zomboid_engine::zombie::characters::skills::perk_factory::Perk;
use zomboid_engine::zombie::core::random::rand_abstract::RandAbstract;
use zomboid_engine::zombie::game_time::GameTime;
use zomboid_engine::zombie::game_window::ClientStartup;
use zomboid_engine::zombie::inventory::item_configurator::ItemConfigurator;
use zomboid_engine::zombie::iso::iso_meta_grid::{AlarmSettings, IsoMetaGrid};
use zomboid_engine::zombie::lua::client_boot::MenuSession;
use zomboid_engine::zombie::lua::exposed_methods::sandbox_options_instance;
use zomboid_engine::zombie::lua::new_game_player as rules;
use zomboid_engine::zombie::scripting::objects::resource_location::ResourceLocation;

use super::luaitems::{run_script, session};

type Rand = RandAbstract<CellularAutomatonRng>;

fn rand(last: u8) -> Rand {
    RandAbstract::new(CellularAutomatonRng::new([0, 0, 0, last]))
}

/// ArrayList.toString
fn list(mut v: Vec<String>) -> String {
    v.sort();
    format!("[{}]", v.join(", "))
}

struct Dump {
    s: MenuSession,
    client: std::rc::Rc<ClientStartup>,
    out: String,
}

impl Dump {
    /// The options' `updateFromLua` after a chunk, the start settings and `GameTime.init` on a fixed seed.
    fn sandbox(&mut self, chunk: &str, time: &mut GameTime) -> Result<(), String> {
        self.s.run_lua(chunk)?;
        let options = sandbox_options_instance(&self.s.lm.statics, &mut self.s.lm.thread)
            .map_err(|e| format!("{e:?}"))?;
        let mut options = options.0.borrow_mut();
        let vars = KahluaTableImpl::rawget(&self.s.lm.env, &Object::str("SandboxVars"));
        let Ok(Object::Table(vars)) = vars else {
            return Err("no SandboxVars".into());
        };
        options
            .update_from_lua(&vars, time)
            .map_err(|e| format!("{e:?}"))?;
        let g = time;
        let f = float_to_string;
        let _ = write!(
            self.out,
            "TIME {} {} {} {} {} {}",
            g.start_year,
            g.start_month,
            g.start_day,
            f(g.start_time_of_day),
            f(g.minutes_per_day),
            f(g.multiplier_bias)
        );
        let mut r = rand(3);
        let helicopter = options.get_int("Helicopter").ok_or("no Helicopter")?;
        g.init(helicopter, &mut |a, b| r.next_range(a, b));
        let _ = writeln!(
            self.out,
            " {} {} {} {} {} {} {} {}",
            g.day,
            g.month,
            g.year,
            f(g.time_of_day),
            g.helicopter_day1,
            g.helicopter_time1_start,
            g.helicopter_time1_end,
            g.minutes_stamp
        );
        Ok(())
    }

    fn options(&mut self) -> Result<(), String> {
        let o = sandbox_options_instance(&self.s.lm.statics, &mut self.s.lm.thread)
            .map_err(|e| format!("{e:?}"))?;
        let o = o.0.borrow();
        for i in 0..o.get_num_options() {
            let _ = writeln!(
                self.out,
                "OPTION {} {}",
                o.defs()[i].name,
                o.value_as_string(i)
            );
        }
        Ok(())
    }

    fn ids(&mut self, grid: &IsoMetaGrid) -> Result<(), String> {
        let shared = self.client.shared.get().ok_or("no scripts")?;
        let tables = self.s.world_load.chunk_tables.borrow();
        let Some(Ok(t)) = tables.as_ref() else {
            return Err("no tile definitions".into());
        };
        let mut c = ItemConfigurator::default();
        c.preprocess(grid, &shared.scripts, &t.sprites, &t.alias);
        for (tag, ids) in [("STRING", c.strings()), ("TILE", c.tiles())] {
            for (name, id) in ids {
                let _ = writeln!(self.out, "{tag} {id} {name}");
            }
        }
        Ok(())
    }

    fn character(
        &mut self,
        profession: &ResourceLocation,
        traits: &[ResourceLocation],
        hours: f64,
    ) -> Result<(), String> {
        let client = self.client.clone();
        let shared = client.shared.get().ok_or("no scripts")?;
        let statics = self.s.lm.statics.clone();
        let p = self.s.world_load.player0.clone().ok_or("no player")?;
        let definition = shared
            .professions
            .definitions
            .iter()
            .find(|d| d.character_profession_type == *profession)
            .ok_or("no profession")?;
        {
            let mut player = p.player.borrow_mut();
            player.character.xp.perk_list.clear();
            player.character.xp.xp_map.clear();
            player.character.traits = Default::default();
            player.character.known_recipes.clear();
            player.fitness.regularity_map.clear();
            player.nutrition.weight = 80.0;
            player.hours_survived = hours;
            let desc = player
                .character
                .descriptor
                .as_mut()
                .ok_or("no descriptor")?;
            desc.profession = profession.to_string();
            desc.xp_boosts = definition
                .xp_boosts
                .iter()
                .map(|(perk, level)| (perk.to_string(), *level))
                .collect();
        }
        p.exercises.borrow_mut().clear();
        *statics.state.halo_text.borrow_mut() = Default::default();
        let _ = write!(self.out, "== {profession}");
        for t in traits {
            let _ = write!(self.out, " {t}");
        }
        let _ = writeln!(self.out, " {}", double_to_string(hours));

        let fail = |e| format!("{e:?}");
        rules::apply_traits(&statics, &mut self.s.lm.thread, &p, traits).map_err(fail)?;
        rules::add_profession_recipes(&statics, &p).map_err(fail)?;
        rules::add_trait_recipes(&statics, &p, traits).map_err(fail)?;
        let granted = p.player.borrow().character.known_recipes.clone();
        *client.rand_standard.borrow_mut() = rand(4);
        rules::fitness_init(&statics, &p).map_err(fail)?;
        let next = client.rand_standard.borrow_mut().next(1_000_000);
        let _ = writeln!(self.out, "rand {next}");
        rules::check_auto_learn(shared, &p);
        rules::check_meta_recipes(shared, &p);

        let player = p.player.borrow();
        let c = &player.character;
        let boosts = &c.descriptor.as_ref().ok_or("no descriptor")?.xp_boosts;
        let of = |v: &[(String, i32)], k: &Perk| v.iter().find(|(id, _)| id == k.id).map(|x| x.1);
        for perk in &shared.perks.perk_list {
            let level = of(&c.xp.perk_list, perk).unwrap_or(0);
            let xp = c.xp.xp_map.get(perk.id);
            let boost = of(boosts, perk);
            if level != 0 || xp.is_some() || boost.is_some() {
                let xp = xp.map_or("null".into(), |x| float_to_string(*x));
                let boost = boost.map_or("null".into(), |b| b.to_string());
                let _ = writeln!(self.out, "{} {level} {xp} {boost}", perk.id);
            }
        }
        let known = c.traits.known_traits.iter().map(|t| t.to_string());
        let _ = writeln!(self.out, "traits {}", list(known.collect()));
        let _ = writeln!(self.out, "granted {}", list(granted));
        let _ = writeln!(self.out, "recipes {}", list(c.known_recipes.clone()));
        let _ = writeln!(
            self.out,
            "weight {}",
            double_to_string(player.nutrition.weight)
        );
        let regularity: BTreeMap<_, _> = player.fitness.regularity_map.iter().collect();
        let regularity = regularity
            .iter()
            .map(|(k, v)| format!("{k}={}", float_to_string(**v)));
        let regularity: Vec<_> = regularity.collect();
        let _ = writeln!(self.out, "regularity {{{}}}", regularity.join(", "));
        self.halo();
        Ok(())
    }

    fn halo(&mut self) {
        let queued = self.s.lm.statics.state.halo_text.borrow().queued_lines[0].clone();
        let queued = queued.unwrap_or_else(|| "null".into());
        let lines = queued.split("[br/]").map(str::to_string).collect();
        let _ = writeln!(self.out, "halo {}", list(lines));
    }
}

fn newgamerules(root: &Path, scratch: &str, save: &Path, script: &Path) -> Result<String, String> {
    let s = session(root, scratch, save)?;
    let client = s.lm.statics.state.client.borrow().clone();
    let client = client.ok_or("no client startup")?;
    // NewGameRulesProbe's meta grid: CreateStep1 and CreateStep2 only
    let media = root.join("media");
    let dirs = IsoMetaGrid::lot_directories(&media, "Muldraugh, KY");
    let mut grid = IsoMetaGrid::default();
    grid.create_step1(&media, &dirs, (-250, -250, 250, 250))?;
    for e in grid.load_all_cells(&mut |_| 1, &mut |_, _| Vec::new()) {
        eprintln!("{e}");
    }
    let alarm = AlarmSettings {
        last_stand: false,
        power_grid_exists: true,
        alarm: 1,
        alarm_decay: 1,
    };
    grid.create_step2(&alarm, &mut |_| 1, &mut |a, _| a);

    let mut d = Dump {
        s,
        client: client.clone(),
        out: "== rules\n".into(),
    };
    d.ids(&grid)?;
    for i in 0..16 {
        let mut r = rand(i);
        let mut next = |a, b| r.next_range(a, b);
        let berry = rules::init_poisonous(&mut next, false);
        let mushroom = rules::init_poisonous(&mut next, true);
        let _ = writeln!(d.out, "POISON {berry} {mushroom}");
    }

    let mut time = GameTime::default();
    d.sandbox("", &mut time)?;
    d.options()?;
    for i in 1..=9 {
        d.sandbox(&format!("SandboxVars.StartTime = {i}"), &mut time)?;
    }
    for i in 1..=30 {
        d.sandbox(&format!("SandboxVars.DayLength = {i}"), &mut time)?;
    }
    for i in 1..=12 {
        let day = i * 2;
        let chunk = format!(
            "SandboxVars.StartMonth = {i} SandboxVars.StartDay = {day} SandboxVars.StartYear = {i}"
        );
        d.sandbox(&chunk, &mut time)?;
    }
    for i in 1..=4 {
        d.sandbox(&format!("SandboxVars.Helicopter = {i}"), &mut time)?;
    }
    d.sandbox(
        "SandboxVars.Zombies = 2 SandboxVars.ZombieLore.Speed = 3 SandboxVars.FoodLootNew = 0.05 SandboxVars.StarterKit = true \
         SandboxVars.Map.AllowMiniMap = true SandboxVars.ZombieConfig.PopulationMultiplier = 2.5 SandboxVars.LockedHouses = 99",
        &mut time,
    )?;
    d.options()?;

    let shared = client.shared.get().ok_or("no scripts")?;
    let of = |id: &str| ResourceLocation::of(id);
    for p in &shared.professions.definitions {
        d.character(&p.character_profession_type, &[], 0.0)?;
    }
    let unemployed = of("unemployed")?;
    for t in &shared.traits.definitions {
        d.character(
            &unemployed,
            std::slice::from_ref(&t.character_trait_type),
            0.0,
        )?;
    }
    let traits = [of("strong")?, of("athletic")?, of("inventive")?];
    d.character(&of("lumberjack")?, &traits, 5.0)?;
    let traits = [of("herbalist")?, of("obese")?, of("emaciated")?];
    d.character(&of("fireofficer")?, &traits, 5.0)?;

    let building = grid.buildings.get(100).ok_or("no building")?;
    let room = grid.room(grid.building(*building).rooms[0]);
    let (x, y, z) = (
        room.rects[0].x as f32 + 0.5,
        room.rects[0].y as f32 + 0.5,
        room.level as f32,
    );
    let f = float_to_string;
    let _ = writeln!(d.out, "AT {} {} {} {}", f(x), f(y), f(z), room.name);
    if let Some(p) = &d.s.world_load.player0 {
        let m = &mut p.player.borrow_mut().character.moving;
        (m.x, m.y, m.z) = (x, y, z);
    }
    d.s.lm.statics.state.map_zones.borrow_mut().grid = Some(grid);
    *client.rand_standard.borrow_mut() = rand(5);
    let script = run_script(&mut d.s, script)?;
    d.out.push_str(&script);
    d.halo();
    Ok(d.out)
}

pub fn route(a: &[String]) -> Option<Result<String, String>> {
    match a {
        [_, case, root, scratch, save, script] if case == "newgamerules" => Some(newgamerules(
            Path::new(root),
            scratch,
            Path::new(save),
            Path::new(script),
        )),
        _ => None,
    }
}
