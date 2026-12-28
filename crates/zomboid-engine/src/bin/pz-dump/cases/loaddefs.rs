//! pz-dump loaddefs: the animal definitions, the reusable zombie, the entity manager and the animation recorder's switches of
//! a loading world (pairs with LoadDefsProbe.java).

use std::fmt::Write as _;
use std::path::Path;

use zomboid_engine::java::float_to_string;
use zomboid_engine::org::uncommons::maths::random::cellular_automaton_rng::CellularAutomatonRng;
use zomboid_engine::se::krka::kahlua::vm::object::Object;
use zomboid_engine::zombie::characters::animals::animal_definitions::{
    AnimalBreed, AnimalDefinitions,
};
use zomboid_engine::zombie::core::random::rand_abstract::RandAbstract;
use zomboid_engine::zombie::game_states::game_loading_state::GameLoadingHost;
use zomboid_engine::zombie::lua::client_boot::MenuSession;
use zomboid_engine::zombie::lua::exposed_animals;

use super::luaitems::{run_script, session};
use crate::common::zombie_dump;

/// A field as Java prints it.
trait Show {
    fn show(&self) -> String;
}
impl Show for f32 {
    fn show(&self) -> String {
        float_to_string(*self)
    }
}
impl Show for i32 {
    fn show(&self) -> String {
        self.to_string()
    }
}
impl Show for bool {
    fn show(&self) -> String {
        self.to_string()
    }
}
impl Show for String {
    fn show(&self) -> String {
        self.clone()
    }
}
impl Show for Vec<String> {
    fn show(&self) -> String {
        format!("[{}]", self.join(", "))
    }
}
impl<T: Show> Show for Option<T> {
    fn show(&self) -> String {
        self.as_ref().map_or("null".into(), Show::show)
    }
}

fn definition(out: &mut String, d: &AnimalDefinitions) {
    let mut put = |name: &str, v: &dyn Show| {
        let _ = writeln!(out, " {name}={}", v.show());
    };
    put("animalTypeStr", &d.animal_type_str);
    put("bodyModelStr", &d.body_model_str);
    put("bodyModelSkelNoHeadStr", &d.body_model_skel_no_head_str);
    put("bodyModelFleeceStr", &d.body_model_fleece_str);
    put("bodyModelSkelStr", &d.body_model_skel_str);
    put("bodyModelHeadlessStr", &d.body_model_headless_str);
    put("textureSkeleton", &d.texture_skeleton);
    put("textureSkeletonBloody", &d.texture_skeleton_bloody);
    put("textureRotten", &d.texture_rotten);
    put("textureSkinned", &d.texture_skinned);
    put("animset", &d.animset);
    put("mate", &d.mate);
    put("shadoww", &d.shadoww);
    put("shadowfm", &d.shadowfm);
    put("shadowbm", &d.shadowbm);
    put("turnDelta", &d.turn_delta);
    put("animalSize", &d.animal_size);
    put("minSize", &d.min_size);
    put("maxSize", &d.max_size);
    put("minAge", &d.min_age);
    put("minEnclosureSize", &d.min_enclosure_size);
    put("babyType", &d.baby_type);
    put("minAgeForBaby", &d.min_age_for_baby);
    put("maxAgeGeriatric", &d.max_age_geriatric);
    put("udder", &d.udder);
    put("female", &d.female);
    put("male", &d.male);
    put("alwaysFleeHumans", &d.always_flee_humans);
    put("fleeZombies", &d.flee_zombies);
    put("canBeAttached", &d.can_be_attached);
    put("canBeTransported", &d.can_be_transported);
    put("hungerMultiplier", &d.hunger_multiplier);
    put("thirstMultiplier", &d.thirst_multiplier);
    put("healthLossMultiplier", &d.health_loss_multiplier);
    put("wanderMul", &d.wander_mul);
    put("idleTypeNbr", &d.idle_type_nbr);
    put("eatingTypeNbr", &d.eating_type_nbr);
    put("sittingTypeNbr", &d.sitting_type_nbr);
    put("eatFromMother", &d.eat_from_mother);
    put("periodicRun", &d.periodic_run);
    put("pregnantPeriod", &d.pregnant_period);
    put("eatGrass", &d.eat_grass);
    put("sitRandomly", &d.sit_randomly);
    put("eatTypeTrough", &d.eat_type_trough);
    put("canBeMilked", &d.can_be_milked);
    put("minBaby", &d.min_baby);
    put("maxBaby", &d.max_baby);
    put("idleEmoteChance", &d.idle_emote_chance);
    put("eggsPerDay", &d.eggs_per_day);
    put("eggType", &d.egg_type);
    put("fertilizedTimeMax", &d.fertilized_time_max);
    put("timeToHatch", &d.time_to_hatch);
    put("canBePicked", &d.can_be_picked);
    put("hutches", &d.hutches);
    put("enterHutchTime", &d.enter_hutch_time);
    put("exitHutchTime", &d.exit_hutch_time);
    put("genes", &d.genes);
    put("minMilk", &d.min_milk);
    put("maxMilk", &d.max_milk);
    put("maxWool", &d.max_wool);
    put("minWeight", &d.min_weight);
    put("maxWeight", &d.max_weight);
    put("carcassItem", &d.carcass_item);
    put("attackDist", &d.attack_dist);
    put("attackTimer", &d.attack_timer);
    put("dontAttackOtherMale", &d.dont_attack_other_male);
    put("canBeFeedByHand", &d.can_be_feed_by_hand);
    put("baseDmg", &d.base_dmg);
    put("milkAnimPreset", &d.milk_anim_preset);
    put("feedByHandType", &d.feed_by_hand_type);
    put("trailerBaseSize", &d.trailer_base_size);
    put("canBePet", &d.can_be_pet);
    put("attackBack", &d.attack_back);
    put("collisionSize", &d.collision_size);
    put("baseEncumbrance", &d.base_encumbrance);
    put("matingPeriodStart", &d.mating_period_start);
    put("matingPeriodEnd", &d.mating_period_end);
    put("timeBeforeNextPregnancy", &d.time_before_next_pregnancy);
    put("thirstHungerTrigger", &d.thirst_hunger_trigger);
    put("collidable", &d.collidable);
    put("canThump", &d.can_thump);
    put("wild", &d.wild);
    put("spottingDist", &d.spotting_dist);
    put("group", &d.group);
    put("canBeAlerted", &d.can_be_alerted);
    put("dung", &d.dung);
    put("attackIfStressed", &d.attack_if_stressed);
    put("happyAnim", &d.happy_anim);
    put("ropeBone", &d.rope_bone);
    put("minClutchSize", &d.min_clutch_size);
    put("maxClutchSize", &d.max_clutch_size);
    put("layEggPeriodStart", &d.lay_egg_period_start);
    put("stressAboveGround", &d.stress_above_ground);
    put("canClimbStairs", &d.can_climb_stairs);
    put("stressUnderRain", &d.stress_under_rain);
    put("canClimbFences", &d.can_climb_fences);
    put("needMom", &d.need_mom);
    put("canBeDomesticated", &d.can_be_domesticated);
    put("dungChancePerDay", &d.dung_chance_per_day);
    put("hungerBoost", &d.hunger_boost);
    put("thirstBoost", &d.thirst_boost);
    put("distToEat", &d.dist_to_eat);
    put("knockdownAttack", &d.knockdown_attack);
    put("minBodyPart", &d.min_body_part);
    put("canDoLaceration", &d.can_do_laceration);
    put("maxBlood", &d.max_blood);
    put("minBlood", &d.min_blood);
    put("litterEatTogether", &d.litter_eat_together);
    put("addTrackingXp", &d.add_tracking_xp);
    put("corpseSize", &d.corpse_size);
    put("corpseLength", &d.corpse_length);
    put("idleSoundRadius", &d.idle_sound_radius);
    put("idleSoundVolume", &d.idle_sound_volume);
    put(
        "wildFleeTimeUntilDeadTimer",
        &d.wild_flee_time_until_dead_timer,
    );
    put("canBeKilledWithoutWeapon", &d.can_be_killed_without_weapon);
    put("feedByHandAnim", &d.feed_by_hand_anim);
}

fn breed(out: &mut String, b: &AnimalBreed) {
    let mut put = |name: &str, v: &dyn Show| {
        let _ = writeln!(out, " {name}={}", v.show());
    };
    put("name", &b.name);
    put("texture", &b.texture);
    put("textureMale", &b.texture_male);
    put("textureBaby", &b.texture_baby);
    put("minWeightBonus", &b.min_weight_bonus);
    put("maxWeightBonus", &b.max_weight_bonus);
    put("milkType", &b.milk_type);
    put("woolType", &b.wool_type);
    put("invIconMale", &b.inv_icon_male);
    put("invIconFemale", &b.inv_icon_female);
    put("invIconBaby", &b.inv_icon_baby);
    put("invIconMaleDead", &b.inv_icon_male_dead);
    put("invIconFemaleDead", &b.inv_icon_female_dead);
    put("invIconBabyDead", &b.inv_icon_baby_dead);
    put("invIconMaleSkel", &b.inv_icon_male_skel);
    put("invIconFemaleSkel", &b.inv_icon_female_skel);
    put("invIconBabySkel", &b.inv_icon_baby_skel);
    put("leather", &b.leather);
    put("headItem", &b.head_item);
    put("featherItem", &b.feather_item);
    put("maxFeather", &b.max_feather);
    put("rottenTexture", &b.rotten_texture);
}

fn loaddefs(
    root: &Path,
    scratch: &str,
    save: &Path,
    script: &Path,
    fixtures: &Path,
) -> Result<String, String> {
    let mut s = session(root, scratch, save)?;
    let statics = s.lm.statics.clone();
    let client = statics.state.client.borrow().clone();
    let client = client.ok_or("no client startup")?;
    let mut out = String::from("== defs\n");
    exposed_animals::reset(&statics);
    exposed_animals::ensure_loaded(&statics)?;
    {
        let state = statics.state.animals.borrow();
        for d in state.animal_defs.iter().flat_map(|m| m.values()) {
            out.push_str("DEFINITION\n");
            definition(&mut out, d);
            for s in &d.stages {
                let _ = writeln!(
                    out,
                    "STAGE {} {} {} {}",
                    s.stage,
                    s.age_to_grow,
                    s.next_stage.show(),
                    s.next_stage_male.show()
                );
            }
            for b in &d.breeds {
                out.push_str("BREED\n");
                breed(&mut out, b);
                for g in b.forced_genes.iter().flat_map(|m| m.values()) {
                    let (min, max) = (g.min_value.show(), g.max_value.show());
                    let _ = writeln!(out, "GENE {} {min} {max}", g.name);
                }
                for s in b.sounds.values() {
                    let _ = writeln!(
                        out,
                        "SOUND\n id={}\n soundName={}\n intervalMin={}\n intervalMax={}\n slot={}\n priority={}\n valid={}",
                        s.id,
                        s.sound_name.show(),
                        s.interval_min,
                        s.interval_max,
                        s.slot.show(),
                        s.priority,
                        s.is_interval_valid()
                    );
                }
            }
        }
        let genome = state.genome.as_ref().ok_or("no genome")?;
        for g in genome.full_genome_def.values() {
            let _ = writeln!(
                out,
                "GENOME\n name={}\n currentValue={}\n minValue={}\n maxValue={}\n forcedValues={}",
                g.name,
                g.current_value.show(),
                g.min_value.show(),
                g.max_value.show(),
                g.forced_values
            );
            for (name, ratio) in g.ratios.iter().flat_map(|m| m.iter()) {
                let _ = writeln!(out, "RATIO {name} {}", ratio.show());
            }
        }
        let _ = writeln!(out, "DISORDERS {}", genome.genetic_disorder.show());
    }
    let rand = |seed| RandAbstract::new(CellularAutomatonRng::new([0, 0, 0, seed]));
    *client.rand_standard.borrow_mut() = rand(3);
    out.push_str(&run_script(&mut s, script)?);

    let settings = [[4, 4, 4, 1], [1, 1, 1, 2], [2, 2, 2, 3], [3, 3, 6, 1]];
    for (i, values) in (0u8..).zip(settings) {
        let _ = writeln!(out, "ZOMBIES {i}");
        {
            let options = statics.state.sandbox_options.borrow().clone();
            let options = options.ok_or("no sandbox options")?;
            let mut options = options.0.borrow_mut();
            for (name, v) in ["Speed", "Strength", "Memory", "ActiveOnly"]
                .iter()
                .zip(values)
            {
                options.set_by_name(&format!("ZombieLore.{name}"), &Object::Number(v.into()));
            }
        }
        *client.rand_standard.borrow_mut() = rand((20 + i) as _);
        (statics.state.outfit_rng.borrow_mut()).set_seed(30 + i64::from(i));
        statics.state.survivor_desc_id_count.set(100);
        statics.state.virtual_zombies.borrow_mut().reset();
        s.world_init_call("VirtualZombieManager.init")?;
        for z in statics.state.virtual_zombies.borrow().reusable_zombies() {
            zombie_dump(&mut out, z)?;
        }
        let next = client.rand_standard.borrow_mut().next(1_000_000);
        let _ = writeln!(out, "next {next}");
    }
    entities(&mut s, fixtures, &mut out)?;
    recorder(&mut s, &mut out)?;
    Ok(out)
}

/// GameEntityManager.Init over each `version file-as-hex` line, then what Save writes.
fn entities(s: &mut MenuSession, fixtures: &Path, out: &mut String) -> Result<(), String> {
    let file = GameLoadingHost::file_in_current_save(s, "entity_data.bin");
    let text = std::fs::read_to_string(fixtures).map_err(|e| e.to_string())?;
    for line in text.lines() {
        let (version, hex) = line.split_once(' ').ok_or("bad fixture")?;
        if file.exists() {
            std::fs::remove_file(&file).map_err(|e| e.to_string())?;
        }
        if hex != "none" {
            let hex = if hex == "empty" { "" } else { hex };
            let bytes: Result<Vec<u8>, _> = (0..hex.len() / 2)
                .map(|i| u8::from_str_radix(&hex[2 * i..2 * i + 2], 16))
                .collect();
            let bytes = bytes.map_err(|e| e.to_string())?;
            std::fs::write(&file, bytes).map_err(|e| e.to_string())?;
        }
        s.world_init_call(&format!("entity.GameEntityManager.Init({version})"))?;
        let m = &s.world_load.systems.entities;
        for (label, list) in [
            ("SYSTEMS", &m.systems),
            ("UPDATERS", &m.updater_systems),
            ("SIMULATION", &m.simulation_updater_systems),
            ("RENDERERS", &m.renderer_systems),
        ] {
            let names: Vec<&str> = list.iter().map(|s| s.name).collect();
            let _ = writeln!(out, "{label} {}", names.join(" "));
        }
        out.push_str("SAVED ");
        for b in m.save() {
            let _ = write!(out, "{b:02x}");
        }
        out.push('\n');
    }
    Ok(())
}

/// AnimationPlayerRecorder.initMessaging, then its watcher told about each version of the trigger file.
fn recorder(s: &mut MenuSession, out: &mut String) -> Result<(), String> {
    for _ in 0..2 {
        s.world_init_call(
            "core.skinnedmodel.animation.debug.AnimationPlayerRecorder.initMessaging",
        )?;
    }
    let dir = Path::new(&GameLoadingHost::cache_dir(s)).join("messaging");
    let file = dir.join("Trigger_AnimationRecorder.xml");
    let tag =
        |t: &str| format!("<triggerSetAnimationRecorderFile>{t}</triggerSetAnimationRecorderFile>");
    for text in [
        tag("<isRecording>true</isRecording><selectedTabId>tab 1</selectedTabId>"),
        tag("<isRecording>false</isRecording><discard> 1 </discard>"),
        tag("<isRecording>maybe</isRecording><selectedTabId/>"),
        "<other><isRecording>true</isRecording></other>".into(),
        "<broken".into(),
        tag(""),
    ] {
        std::fs::write(&file, text).map_err(|e| e.to_string())?;
        let r = &mut s.world_load.systems.animation_recorder;
        if let Err(e) = r.on_trigger(&file) {
            eprintln!("{e}");
        }
        let (all, discard) = (r.active_all, r.discard);
        let _ = writeln!(
            out,
            "RECORDER [{all}] [{discard}] [{}]",
            r.selected_tab_id.show()
        );
    }
    Ok(())
}

pub fn route(a: &[String]) -> Option<Result<String, String>> {
    match a {
        [_, case, root, scratch, save, script, fixtures] if case == "loaddefs" => Some(loaddefs(
            Path::new(root),
            scratch,
            Path::new(save),
            Path::new(script),
            Path::new(fixtures),
        )),
        _ => None,
    }
}
