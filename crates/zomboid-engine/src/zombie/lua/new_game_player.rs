//! What a new character gets when the world is made, and the Lua its events run: zombie.characters.IsoGameCharacter's
//! applyTraits, LevelPerk, learnRecipe and createKeyRing, ScriptManager's checkAutoLearn and checkMetaRecipes,
//! zombie.characters.BodyDamage.Fitness.init, zombie.characters.HaloTextHelper's queue, and
//! ItemContainer.AddItem(String) into a container of the loaded player or world.
//! NOT PORTED: HaloTextHelper.update (IsoGameCharacter.setHaloNote draws the queued text over the head).
use std::rc::Rc;

use super::exposed_boot::SurvivorDescObject;
use super::exposed_character::{owner, part, trait_arg, CHARACTER_TRAITS};
use super::exposed_inventory_item::write_item;
use super::exposed_methods::{
    bool_arg, int_arg, npe, ret, ret_bool, ret_str, string_arg, type_error, ud, want_args,
    ArrayListObject,
};
use super::exposed_player::{has_trait, object, player_receiver, IsoPlayerObject};
use super::exposer::{Fail, Imp, JavaObject, JavaStatics};
use super::item_place::{item_of, not_ported};
use super::timed_action::character_arg;
use super::world_init_host::ChunkTables;
use crate::java::Random;
use crate::java_formatter::FormatArg;
use crate::java_nio::{ByteBuffer, ByteBufferWriter};
use crate::se::krka::kahlua::j2se::kahlua_table_impl::KahluaTableImpl;
use crate::se::krka::kahlua::vm::coroutine::FrameRef;
use crate::se::krka::kahlua::vm::kahlua_thread::KahluaThread;
use crate::se::krka::kahlua::vm::object::{Object, Throwable, Userdata};
use crate::zombie::characters::stats::CharacterStat;
use crate::zombie::core::math::pz_math::fastfloor;
use crate::zombie::core::random::rand_abstract::RandAbstract;
use crate::zombie::game_window::{ClientStartup, Shared};
use crate::zombie::inventory::inventory_item::{InventoryItem, ItemKind};
use crate::zombie::inventory::inventory_item_factory::InventoryItemFactory;
use crate::zombie::inventory::runtime::world::{ScriptLookups, Scripts, World};
use crate::zombie::iso::chunk_save::WORLD_VERSION;
use crate::zombie::scripting::entity::components::crafting::craft_recipe::{
    CraftRecipe, RequiredSkill,
};
use crate::zombie::scripting::item::Value;
use crate::zombie::scripting::objects::resource_location::ResourceLocation;

const FITNESS: &str = "zombie.characters.BodyDamage.Fitness";
const HALO: &str = "zombie.characters.HaloTextHelper";
const PERK: &str = "zombie.characters.skills.PerkFactory$Perk";
pub(super) const PERKS: &str = "zombie.characters.skills.PerkFactory$Perks";
const PROFESSION: &str = "zombie.scripting.objects.CharacterProfession";

/// zombie.characters.HaloTextHelper's statics.
#[derive(Default)]
pub struct HaloText {
    pub queued_lines: [Option<String>; 4],
    pub current_lines: [Option<String>; 4],
    ignore_overhead_check_once: bool,
}

pub use crate::zombie::characters::body_damage::fitness::FitnessExercise;

fn lua(e: impl Into<String>) -> Fail {
    Fail::Lua(Throwable::runtime(e.into()))
}

pub(super) fn client(s: &Rc<JavaStatics>) -> Result<Rc<ClientStartup>, Fail> {
    let client = s.state.client.borrow().clone();
    client
        .filter(|c| c.shared.get().is_some())
        .ok_or_else(|| not_ported("ScriptManager without a client's startup"))
}

pub(super) fn shared(c: &ClientStartup) -> Result<&Shared, Fail> {
    c.shared.get().ok_or_else(npe)
}

/// `DebugLog.log(String)`: the line in the console.
fn debug_log(line: &str) {
    println!("{line}");
}

pub(super) fn perk_level(p: &IsoPlayerObject, perk: &str) -> i32 {
    let player = p.player.borrow();
    let list = &player.character.xp.perk_list;
    list.iter()
        .find(|(id, _)| id == perk)
        .map_or(0, |(_, l)| *l)
}

/// zombie.characters.IsoGameCharacter.isInventive: `hasTrait(INVENTIVE, INVENTIVE_PROF)`
fn is_inventive(p: &IsoPlayerObject) -> bool {
    has_trait(p, &["inventive", "inventive_prof"])
}

/// zombie.characters.IsoGameCharacter.applyTraits: the traits set, the levels the traits and the profession add to
/// Fitness 5 and Strength 5, the weight, and for each perk the descriptor's boost, one LevelPerk per level and the
/// level's XP. The perks go in the order they were first put in `levels` (the original's HashMap is keyed by
/// identity, an order that changes from run to run).
pub fn apply_traits(
    s: &Rc<JavaStatics>,
    thread: &mut KahluaThread,
    p: &Rc<IsoPlayerObject>,
    lua_traits: &[ResourceLocation],
) -> Result<(), Fail> {
    let client = client(s)?;
    let shared = shared(&client)?;
    let mut levels: Vec<(String, i32)> = vec![("Fitness".into(), 5), ("Strength".into(), 5)];
    let add = |levels: &mut Vec<(String, i32)>, perk: &str, level: i32| match levels
        .iter_mut()
        .find(|(k, _)| k == perk)
    {
        Some((_, v)) => *v = level.wrapping_add(*v),
        None => levels.push((perk.to_string(), level)),
    };
    for t in lua_traits {
        p.player.borrow_mut().character.traits.set(t.clone(), true);
        if let Some(i) = shared.traits.get(t) {
            for (perk, level) in &shared.traits.definitions[i].xp_boosts {
                add(&mut levels, perk, *level);
            }
        }
    }
    apply_weight_from_traits(p);
    let boosts = {
        let player = p.player.borrow();
        let desc = player.character.descriptor.as_ref().ok_or_else(npe)?;
        desc.xp_boosts.clone()
    };
    for (perk, level) in &boosts {
        add(&mut levels, perk, *level);
    }
    for (perk, level) in levels {
        let level = level.clamp(0, 10);
        {
            let mut player = p.player.borrow_mut();
            let desc = player.character.descriptor.as_mut().ok_or_else(npe)?;
            match desc.xp_boosts.iter_mut().find(|(k, _)| *k == perk) {
                Some((_, v)) => *v = level.min(3),
                None => desc.xp_boosts.push((perk.clone(), level.min(3))),
            }
        }
        for _ in 0..level {
            level_perk(s, thread, p, &perk)?;
        }
        set_xp_to_level(s, shared, p, &perk, perk_level(p, &perk));
    }
    Ok(())
}

/// zombie.characters.BodyDamage.Nutrition.applyWeightFromTraits
fn apply_weight_from_traits(p: &IsoPlayerObject) {
    for (id, weight) in [
        ("emaciated", 50.0),
        ("very underweight", 60.0),
        ("underweight", 70.0),
        ("overweight", 95.0),
        ("obese", 105.0),
    ] {
        if has_trait(p, &[id]) {
            // never under 35, so no damage to deal
            let _ = p.player.borrow_mut().nutrition.set_weight(weight);
        }
    }
}

/// zombie.characters.IsoGameCharacter.LevelPerk(PerkFactory.Perk): the level goes up by one (10 at most) and the
/// "LevelPerk" event runs. (GameClient.sendPerks: a multiplayer client only.)
pub fn level_perk(
    s: &Rc<JavaStatics>,
    thread: &mut KahluaThread,
    p: &Rc<IsoPlayerObject>,
    perk: &str,
) -> Result<(), Fail> {
    if perk == "MAX" {
        return Err(Fail::Java(Throwable::Java {
            class: "java.lang.IllegalArgumentException",
            message: Some("perk == Perks.MAX".into()),
        }));
    }
    let had = {
        let mut player = p.player.borrow_mut();
        let list = &mut player.character.xp.perk_list;
        match list.iter_mut().find(|(id, _)| id == perk) {
            Some((_, level)) => {
                *level += 1;
                true
            }
            None => {
                list.push((perk.to_string(), 1));
                false
            }
        }
    };
    level_halo(s, p, perk)?;
    {
        let mut player = p.player.borrow_mut();
        let list = &mut player.character.xp.perk_list;
        if let Some((_, l)) = list.iter_mut().find(|(id, _)| id == perk) {
            *l = (*l).min(10);
        }
    }
    let level = perk_level(p, perk);
    if had && s.debug && perk == "Fitness" {
        let mut player = p.player.borrow_mut();
        let v = level as f32 / 5.0 - 1.0;
        player.character.stats.set(CharacterStat::Fitness, v);
    }
    level_event(s, thread, p, perk, level, true)
}

/// The text over the head of IsoGameCharacter.LevelPerk
pub(super) fn level_halo(
    s: &Rc<JavaStatics>,
    p: &Rc<IsoPlayerObject>,
    perk: &str,
) -> Result<(), Fail> {
    // `!Core.getInstance().isTutorial() && this.getHoursSurvived() > 1/60`
    let survived = p.player.borrow().hours_survived;
    let tutorial = s.state.game.borrow().game_mode == "Tutorial";
    if !tutorial && survived > 0.016666666666666666 {
        let name = {
            let client = client(s)?;
            let perks = &shared(&client)?.perks.perk_list;
            let found = perks.iter().find(|k| k.id == perk);
            found.map_or_else(|| perk.to_string(), |k| k.name.clone())
        };
        let color = highlight(s, true);
        add_text_with_arrow(s, p, &format!("+1 {name}"), "[br/]", true, color, color);
    }
    Ok(())
}

/// The event "LevelPerk" of IsoGameCharacter.LevelPerk (`up`) and LoseLevel
pub(super) fn level_event(
    s: &Rc<JavaStatics>,
    thread: &mut KahluaThread,
    p: &Rc<IsoPlayerObject>,
    perk: &str,
    level: i32,
    up: bool,
) -> Result<(), Fail> {
    let env = s.env.upgrade().ok_or_else(npe)?;
    let args = [
        object(p),
        s.field(PERKS, perk_field(perk)),
        Object::Number(f64::from(level)),
        Object::Boolean(up),
    ];
    s.events
        .trigger_event("LevelPerk", &env, thread, &args)
        .map(drop)
        .map_err(Fail::Lua)
}

/// The PerkFactory.Perks constant of a perk id (they have the same names).
pub(super) fn perk_field(id: &str) -> &'static str {
    crate::zombie::characters::skills::perk_factory::PerkFactory::from_string(id)
}

/// zombie.characters.IsoGameCharacter.XP.setXPToLevel: nothing for a perk PerkFactory.PerkList does not have.
fn set_xp_to_level(s: &JavaStatics, shared: &Shared, p: &IsoPlayerObject, perk: &str, level: i32) {
    let Some(k) = shared.perks.perk_list.iter().find(|k| k.id == perk) else {
        return;
    };
    let xp = super::exposed_character::total_xp_for_level(Some(k), level);
    let mut player = p.player.borrow_mut();
    let c = &mut player.character;
    c.xp.xp_map.insert(perk.to_string(), xp);
    if s.debug && perk == "Fitness" {
        c.stats
            .set(CharacterStat::Fitness, level as f32 / 5.0 - 1.0);
    }
}

/// zombie.characters.IsoGameCharacter.isRecipeKnown(String, true). ScriptManager.getRecipe finds nothing: the game
/// has no `recipe` script.
fn is_name_actually_known(p: &IsoPlayerObject, name: &str) -> bool {
    let player = p.player.borrow();
    let c = &player.character;
    c.cheats.is_set("KnowAllRecipes") || c.known_recipes.iter().any(|r| r == name)
}

/// zombie.characters.IsoGameCharacter.isRecipeKnown(CraftRecipe, true)
pub(super) fn is_recipe_actually_known(p: &IsoPlayerObject, r: &CraftRecipe) -> bool {
    let player = p.player.borrow();
    let c = &player.character;
    let known = |name: &Option<String>| {
        name.as_ref()
            .is_some_and(|name| c.known_recipes.contains(name))
    };
    c.cheats.is_set("KnowAllRecipes")
        || !r.need_to_be_learn
        || known(&r.name)
        || known(&r.meta_recipe)
        || known(&r.translation_name)
}

/// `SandboxOptions.instance.seeNotLearntRecipe.getValue()`
pub(super) fn see_not_learnt_recipe(s: &JavaStatics) -> bool {
    use crate::zombie::sandbox_options::Value as Option_;
    let options = s.state.sandbox_options.borrow().clone();
    options.is_none_or(|o| {
        !matches!(
            o.0.borrow().get("SeeNotLearntRecipe"),
            Some(Option_::Boolean(false))
        )
    })
}

/// IsoGameCharacter.learnRecipe(String)
pub(super) fn learn_recipe_named(
    s: &Rc<JavaStatics>,
    p: &IsoPlayerObject,
    name: &str,
) -> Result<bool, Fail> {
    let client = client(s)?;
    let shared = client.shared.get().ok_or_else(npe)?;
    Ok(learn_recipe(shared, p, name, true))
}

/// zombie.characters.IsoGameCharacter.learnRecipe(String, boolean)
fn learn_recipe(shared: &Shared, p: &IsoPlayerObject, name: &str, check_meta_recipe: bool) -> bool {
    if is_name_actually_known(p, name) {
        return false;
    }
    let mut player = p.player.borrow_mut();
    player.character.known_recipes.push(name.to_string());
    drop(player);
    if check_meta_recipe {
        check_meta_recipe_of(shared, p, name);
    }
    true
}

/// The level a recipe's skill asks of this character: one less for an inventive one, never under 1.
fn asked_level(p: &IsoPlayerObject, skill: &RequiredSkill) -> i32 {
    (skill.level - i32::from(is_inventive(p))).max(1)
}

/// zombie.scripting.ScriptManager.checkAutoLearn: CraftRecipe.checkAutoLearnAnySkills and checkAutoLearnAllSkills of
/// each recipe the character does not know.
pub fn check_auto_learn(shared: &Shared, p: &IsoPlayerObject) {
    for r in &shared.scripts.craft_recipes {
        let has = |skill: &RequiredSkill| perk_level(p, skill.perk) >= asked_level(p, skill);
        let name = r.name.as_deref().unwrap_or_default();
        let any = r.auto_learn_any.as_deref().unwrap_or_default();
        if !any.is_empty() && !is_recipe_actually_known(p, r) && any.iter().any(has) {
            learn_recipe(shared, p, name, false);
            debug_log(&format!("Recipe AutoLearned AnySkills - {name}"));
        }
        let all = r.auto_learn_all.as_deref().unwrap_or_default();
        if !all.is_empty() && !is_recipe_actually_known(p, r) && all.iter().all(has) {
            learn_recipe(shared, p, name, false);
            debug_log(&format!("Recipe AutoLearned AllSkills - {name}"));
        }
    }
}

/// CraftRecipe.checkMetaRecipe: the recipe is learned with its meta recipe.
fn learn_from_meta(shared: &Shared, p: &IsoPlayerObject, r: &CraftRecipe, from: &str) {
    let Some(meta) = r.meta_recipe.as_deref() else {
        return;
    };
    if !is_recipe_actually_known(p, r) && is_name_actually_known(p, meta) {
        let name = r.name.as_deref().unwrap_or_default();
        learn_recipe(shared, p, name, false);
        debug_log(&format!("Recipe MetaRecipe-Learned - {name} from {from}"));
    }
}

/// zombie.scripting.ScriptManager.checkMetaRecipes
pub fn check_meta_recipes(shared: &Shared, p: &IsoPlayerObject) {
    for r in &shared.scripts.craft_recipes {
        learn_from_meta(shared, p, r, r.meta_recipe.as_deref().unwrap_or_default());
    }
}

/// zombie.scripting.ScriptManager.checkMetaRecipe(IsoGameCharacter, String)
fn check_meta_recipe_of(shared: &Shared, p: &IsoPlayerObject, name: &str) {
    for r in &shared.scripts.craft_recipes {
        if r.meta_recipe.as_deref() == Some(name) {
            learn_from_meta(shared, p, r, name);
        }
    }
}

/// IsoWorld.init: `getKnownRecipes().addAll(getGrantedRecipes())` of the descriptor's profession (with no check for one
/// already known).
pub fn add_profession_recipes(s: &Rc<JavaStatics>, p: &IsoPlayerObject) -> Result<(), Fail> {
    let client = client(s)?;
    let mut player = p.player.borrow_mut();
    let c = &mut player.character;
    let id = c.descriptor.as_ref().map(|d| d.profession.clone());
    let recipes = granted_recipes(shared(&client)?, &id.unwrap_or_default());
    c.known_recipes.extend(recipes.iter().cloned());
    Ok(())
}

/// CharacterProfessionDefinition.getCharacterProfessionDefinition(profession).getGrantedRecipes(): empty for an unknown
/// profession (the original throws). A descriptor without a profession is unemployed.
fn granted_recipes<'a>(shared: &'a Shared, profession: &str) -> &'a [String] {
    let id = if profession.is_empty() {
        "unemployed"
    } else {
        profession
    };
    let id = ResourceLocation::of(id).ok();
    let definitions = &shared.professions.definitions;
    definitions
        .iter()
        .find(|d| Some(&d.character_profession_type) == id.as_ref())
        .map_or(&[], |d| &d.granted_recipes)
}

/// CharacterProfessionDefinition.hasGrantedRecipes of the player's profession.
pub(super) fn profession_has_recipes(s: &Rc<JavaStatics>, p: &IsoPlayerObject) -> bool {
    let player = p.player.borrow();
    let desc = player.character.descriptor.as_ref();
    let id = desc.map(|d| d.profession.clone()).unwrap_or_default();
    client(s).is_ok_and(|c| shared(&c).is_ok_and(|sh| !granted_recipes(sh, &id).is_empty()))
}

/// IsoWorld.init: the granted recipes of each trait the Lua chose, added to the known ones.
pub fn add_trait_recipes(
    s: &Rc<JavaStatics>,
    p: &IsoPlayerObject,
    lua_traits: &[ResourceLocation],
) -> Result<(), Fail> {
    let client = client(s)?;
    let traits = &shared(&client)?.traits;
    let mut player = p.player.borrow_mut();
    for i in lua_traits.iter().filter_map(|t| traits.get(t)) {
        let recipes = &traits.definitions[i].granted_recipes;
        player
            .character
            .known_recipes
            .extend(recipes.iter().cloned());
    }
    Ok(())
}

/// zombie.characters.BodyDamage.Fitness.init: the exercises of the Lua table `FitnessExercises.exercisesType`, once,
/// then initRegularityMapProfession.
pub fn fitness_init(s: &Rc<JavaStatics>, p: &IsoPlayerObject) -> Result<(), Fail> {
    if !p.exercises.borrow().is_empty() {
        return Ok(());
    }
    let env = s.env.upgrade().ok_or_else(npe)?;
    let list = match KahluaTableImpl::rawget_table(&env, "FitnessExercises")? {
        Some(t) => KahluaTableImpl::rawget_table(&t, "exercisesType")?,
        None => None,
    };
    let Some(list) = list else {
        return Ok(());
    };
    for (key, value) in KahluaTableImpl::iterate_snapshot(&list) {
        let (Object::String(key), Object::Table(t)) = (key, value) else {
            return Err(lua("java.lang.ClassCastException: FitnessExercises"));
        };
        let xp_mod = KahluaTableImpl::rawget_float(&t, "xpMod")?;
        let stiffness = KahluaTableImpl::rawget_str(&t, "stiffness")?.ok_or_else(npe)?;
        let exercise = FitnessExercise {
            r#type: KahluaTableImpl::rawget_str(&t, "type")?,
            heavy: matches!(
                KahluaTableImpl::rawget(&t, &Object::str("metabolics")).map_err(Fail::Lua)?,
                Object::Userdata(u) if u.as_any().downcast_ref::<super::exposer::JavaEnum>()
                    .is_some_and(|e| e.name == "FitnessHeavy")
            ),
            stiffness_inc: crate::java::split_char(&stiffness, ',')
                .into_iter()
                .map(str::to_string)
                .collect(),
            xp_modifier: if xp_mod > 0.0 { xp_mod } else { 1.0 },
        };
        let key = String::from_utf16_lossy(&key);
        p.exercises.borrow_mut().push((key, exercise));
    }
    init_regularity_map_profession(s, p)
}

/// zombie.characters.BodyDamage.Fitness.initRegularityMapProfession: a trained profession starts with some regularity
/// in every exercise (`exercises.keySet()`, a HashMap's order).
fn init_regularity_map_profession(s: &Rc<JavaStatics>, p: &IsoPlayerObject) -> Result<(), Fail> {
    let mut player = p.player.borrow_mut();
    let desc = player.character.descriptor.as_ref().ok_or_else(npe)?;
    let is = |id: &str| {
        let own = ResourceLocation::of(&desc.profession).ok();
        !desc.profession.is_empty() && own.is_some() && own == ResourceLocation::of(id).ok()
    };
    let (instructor, fireman, guard) = (
        is("fitnessinstructor"),
        is("fireofficer"),
        is("securityguard"),
    );
    if !player.fitness.regularity_map.is_empty() || !(fireman || instructor || guard) {
        return Ok(());
    }
    let client = client(s)?;
    let mut rand = client.rand_standard.borrow_mut();
    let exercises = p.exercises.borrow();
    let keys: Vec<&str> = exercises.iter().map(|(k, _)| k.as_str()).collect();
    for i in crate::java::hash_map_order(&keys) {
        let mut reg = rand.next_range(7, 12);
        if fireman {
            reg = rand.next_range(10, 20);
        } else if instructor {
            reg = rand.next_range(40, 60);
        }
        let map = &mut player.fitness.regularity_map;
        map.insert(keys[i].to_string(), reg as f32);
    }
    Ok(())
}

/// zombie.core.Core.initPoisonousBerry and initPoisonousMushroom: `Rand.Next(0, size - 1)`, so never the last one.
pub fn init_poisonous(rand: &mut dyn FnMut(i32, i32) -> i32, mushroom: bool) -> String {
    let list: &[&str] = if mushroom {
        &[
            "Base.MushroomGeneric1",
            "Base.MushroomGeneric2",
            "Base.MushroomGeneric3",
            "Base.MushroomGeneric4",
            "Base.MushroomGeneric5",
            "Base.MushroomGeneric6",
            "Base.MushroomGeneric7",
        ]
    } else {
        &[
            "Base.BerryGeneric1",
            "Base.BerryGeneric2",
            "Base.BerryGeneric3",
            "Base.BerryGeneric4",
            "Base.BerryGeneric5",
            "Base.BerryPoisonIvy",
        ]
    };
    list[rand(0, list.len() as i32 - 1) as usize].to_string()
}

/// zombie.inventory.InventoryItemFactory.CreateItem(String), made by the runtime items (`inventory::runtime`), written
/// as a save writes it and read back as the session's saved item, so that it is what the save would give.
/// None: no such script, or an obsolete one. The draws are `Rand`'s.
pub(super) fn create_item(
    s: &Rc<JavaStatics>,
    thread: &mut KahluaThread,
    item_type: &str,
) -> Result<Option<InventoryItem>, Fail> {
    let client = client(s)?;
    let rand = client.rand_standard.borrow().clone();
    let id = rand.id();
    let rand = RandAbstract::with_id(Random::over(rand.rand), id);
    let (item, rand) = make_item(s, thread, item_type, rand)?;
    let id = rand.id();
    if let Some(source) = rand.rand.into_source() {
        *client.rand_standard.borrow_mut() = RandAbstract::with_id(source, id);
    }
    let Some(item) = item else {
        return Ok(None);
    };
    let mut item = super::item_on_create::initialise_item(s, thread, item)?;
    // createItemInternal: the id is drawn after OnCreate
    let id = client.rand_standard.borrow_mut().next(2_146_250_223);
    item.id = id.wrapping_add(1_233_423);
    Ok(Some(item))
}

/// `create_item` with the seed of the item's own draws, without its OnCreate and its id.
pub(super) fn create_item_seeded(
    s: &Rc<JavaStatics>,
    thread: &mut KahluaThread,
    item_type: &str,
    seed: i32,
) -> Result<Option<InventoryItem>, Fail> {
    let rand = RandAbstract::new(Random::new(i64::from(seed)));
    Ok(make_item(s, thread, item_type, rand)?.0)
}

/// Item.InstanceItem and what createItemInternal sets after it, up to `initialiseItem`; the generator comes back.
fn make_item(
    s: &Rc<JavaStatics>,
    thread: &mut KahluaThread,
    item_type: &str,
    rand: RandAbstract<Random>,
) -> Result<(Option<InventoryItem>, RandAbstract<Random>), Fail> {
    let client = client(s)?;
    let shared = shared(&client)?;
    let unported = |e: String| {
        lua(format!(
            "not ported: ItemContainer.AddItem({item_type}): {e}"
        ))
    };
    super::exposed_boot::load_clothing_assets(s)?;
    let sandbox = super::exposed_methods::sandbox_options_instance(s, thread)?;
    let sandbox = sandbox.0.borrow().clone();
    let radio = s.state.radio.borrow();
    let loaded = s.state.world_tables.borrow().clone();
    let made = s.state.new_world_tables.borrow().clone();
    let mut loaded = loaded.as_ref().map(|t| t.borrow_mut());
    let mut made = made.as_ref().map(|t| t.borrow_mut());
    let tables = match (
        loaded.as_mut().and_then(|t| t.as_mut()),
        made.as_mut().and_then(|t| t.as_mut()),
    ) {
        (Some(Ok(t)), _) | (_, Some(t)) => t,
        _ => return Err(unported("no world is loaded".into())),
    };
    let ChunkTables {
        sprites,
        alias,
        dictionary,
        recorded_media,
        recorded_media_lua,
        item_factory,
        item_scripts,
        ..
    } = &mut **tables;
    let lookups = item_scripts
        .take()
        .unwrap_or_else(|| ScriptLookups::new(&shared.scripts));
    let mut scripts = Scripts::from_lookups(&shared.scripts, lookups, dictionary);
    scripts.radio_channels = Some(&radio.radio.names);
    // lent to the factory, given back below
    if let Some((clothing, decals)) = s.state.menu_clothing_assets.take() {
        scripts.clothing = clothing;
        scripts.decals = decals;
    }
    let mut world = World::new(&scripts, sandbox, 1.0, 0);
    world.rand = rand;
    world.session = true;
    super::exposed_game_time::with_game_time(s, |g| world.game_time = g.clone());
    let root = world.new_container("none", 50);
    let id = if world.scripts.find_item(item_type).is_some() {
        world.add_item_type(root, item_type)
    } else {
        // InventoryItemFactory.CreateItem alone knows a type that ends in `Empty`
        world.create_item(item_type)
    };
    let mut out = ByteBufferWriter::new();
    let saved = id.clone().and_then(|id| match id {
        Some(id) => world.save_item_with_size(id, &mut out).map(|_| true),
        None => Ok(false),
    });
    // the way through the save keeps the script's colour as a custom one, the new item has the colour of its visual
    let color = id.as_ref().ok().copied().flatten();
    let color = color.map(|id| (world.items[id].col, world.items[id].custom_color));
    let rand = world.rand;
    let clothing = (std::mem::take(&mut scripts.clothing), scripts.decals.take());
    *s.state.menu_clothing_assets.borrow_mut() = Some(clothing);
    *item_scripts = Some(scripts.into_lookups());
    if !saved.map_err(unported)? {
        return Ok((None, rand));
    }
    let factory = match item_factory.take() {
        Some(made) => InventoryItemFactory::from_tables(dictionary, made),
        None => {
            let mut f = InventoryItemFactory::new(
                dictionary,
                &shared.scripts,
                recorded_media.clone(),
                recorded_media_lua,
            );
            f.set_flatpack_sprites(sprites, alias);
            f
        }
    };
    let mut b = ByteBuffer::wrap(out.bytes());
    let item = InventoryItem::load_item(&mut b, WORLD_VERSION, &factory);
    *item_factory = Some(factory.into_tables());
    let mut item = item.map_err(unported)?;
    if let (Some(item), Some((col, custom))) = (&mut item, color) {
        item.col = col;
        item.custom_color = custom;
    }
    Ok((item, rand))
}

/// zombie.inventory.ItemContainer.AddItem(String): the new item last in the container, or null.
pub(super) fn add_item_type(
    s: &Rc<JavaStatics>,
    thread: &mut KahluaThread,
    container: &Rc<dyn Userdata>,
    item_type: &str,
) -> Result<Object, Fail> {
    let client = client(s)?;
    let found = {
        let shared = shared(&client)?;
        let scripts = &shared.scripts;
        scripts.find_item(&shared.item_index, item_type).is_some()
    };
    if !found {
        debug_log(&format!(
            "ERROR: ItemContainer.AddItem: can't find {item_type}"
        ));
        return Ok(Object::Nil);
    }
    match create_item(s, thread, item_type)? {
        None => Ok(Object::Nil),
        Some(item) => {
            let item = super::item_place::loose_item(item)?;
            let item = super::item_place::add_item(s, thread, container, &item)?;
            if let Object::Userdata(u) = &item {
                super::appliances::warm_new_food(s, container, u)?;
            }
            Ok(item)
        }
    }
}

/// zombie.characters.IsoGameCharacter.createKeyRing(ItemKey): the key ring with the character's name on it, four times
/// in ten with a key of the building the character stands in.
fn create_key_ring(
    s: &Rc<JavaStatics>,
    thread: &mut KahluaThread,
    p: &Rc<IsoPlayerObject>,
    key_ring: &str,
) -> Result<Object, Fail> {
    let inventory: Rc<dyn Userdata> = p.inventory.clone();
    let ring = add_item_type(s, thread, &inventory, key_ring)?;
    let Object::Userdata(u) = &ring else {
        return Err(npe());
    };
    let client = client(s)?;
    let (forename, surname, at) = {
        let player = p.player.borrow();
        let c = &player.character;
        let d = c.descriptor.as_ref().ok_or_else(npe)?;
        let at = (
            fastfloor(c.moving.x),
            fastfloor(c.moving.y),
            fastfloor(c.moving.z),
        );
        (d.forename.clone(), d.surname.clone(), at)
    };
    let args = [FormatArg::Str(forename), FormatArg::Str(surname)];
    let mut translator = client.translator.borrow_mut();
    let name = translator
        .get_text("IGUI_KeyRingName", &args)
        .map_err(lua)?;
    drop(translator);
    set_name(u, &name)?;
    if client.rand_standard.borrow_mut().next(100) < 40 {
        let key_id = {
            let zones = s.state.map_zones.borrow();
            let grid = zones.grid.as_ref().ok_or_else(|| {
                not_ported("IsoGameCharacter.createKeyRing: the meta grid outside OnNewGame")
            })?;
            let room = grid.get_room_at(at.0, at.1, at.2);
            let building = room.and_then(|r| grid.room(r).building);
            building.map(|b| grid.building(b).key_id)
        };
        if let Some(key_id) = key_id {
            let inner = item_of(u)?.bag_container(u) as Rc<dyn Userdata>;
            let key = add_item_type(s, thread, &inner, "Base.Key1")?;
            let Object::Userdata(key) = key else {
                return Err(npe());
            };
            write_item(&item_of(&key)?.place(), |i| {
                i.key_id = key_id;
                if let ItemKind::Key(k) = &mut i.kind {
                    k.key_id = Some(key_id);
                }
            })?;
        }
    }
    Ok(ring)
}

/// zombie.inventory.InventoryItem.setName: at most 256 characters.
fn set_name(item: &Rc<dyn Userdata>, name: &str) -> Result<(), Fail> {
    let name: Vec<u16> = name.encode_utf16().take(256).collect();
    let name = String::from_utf16_lossy(&name);
    write_item(&item_of(item)?.place(), |i| i.name = Some(name))
}

/// The forename and surname of a SurvivorDesc: one of its own or a character's.
fn descriptor_names(o: &Object) -> Result<(String, String), Fail> {
    let Object::Userdata(u) = o else {
        return Err(type_error("SurvivorDesc", o));
    };
    if let Some(d) = u.as_any().downcast_ref::<SurvivorDescObject>() {
        let d = d.0.borrow();
        return Ok((d.forename.clone(), d.surname.clone()));
    }
    super::exposed_character::with_descriptor(u, |d| (d.forename.clone(), d.surname.clone()))
        .unwrap_or_else(|| Err(type_error("SurvivorDesc", o)))
}

/// zombie.inventory.InventoryItem.nameAfterDescriptor / monogramAfterDescriptor: the script's display name, then the
/// person's full name or initials; nothing for a null descriptor.
fn name_after(s: &Rc<JavaStatics>, cf: &FrameRef, n: i32, monogram: bool) -> super::exposer::Ret {
    want_args(n, true, 1)?;
    let item = super::exposed_inventory_item::item_arg(cf, 0)?;
    let desc = match cf.get(1) {
        Object::Nil => return Ok(0),
        o => descriptor_names(&o)?,
    };
    let client = client(s)?;
    let full_type = super::item_place::read_item(&item, |i| Ok(i.full_type.clone()))?;
    let script = shared(&client)?.scripts.item(&full_type).ok_or_else(npe)?;
    let display = match script.get("displayName") {
        Some(Value::Str(Some(n))) => n.clone(),
        _ => full_type,
    };
    let mut translator = client.translator.borrow_mut();
    let display = translator.get_text(&display, &[]).map_err(lua)?;
    drop(translator);
    let first = |s: &str| {
        let c = s.encode_utf16().next();
        c.map(|c| String::from_utf16_lossy(&[c])).ok_or_else(|| {
            lua("java.lang.StringIndexOutOfBoundsException: Index 0 out of bounds for length 0")
        })
    };
    let name = if monogram {
        format!("{display}: {}{}", first(&desc.0)?, first(&desc.1)?)
    } else {
        format!("{display}: {} {}", desc.0, desc.1)
    };
    set_name(&item, &name)?;
    Ok(0)
}

pub(super) type Rgb = [i32; 3];

/// HaloTextHelper.getGoodColor / getBadColor: `(int)getR() * 255`, so 0 or 255.
pub(super) fn highlight(s: &Rc<JavaStatics>, good: bool) -> Rgb {
    let core = super::exposed_methods::core(s);
    let c = if good {
        &core.good_highlited_color
    } else {
        &core.bad_highlited_color
    };
    [&c.r, &c.g, &c.b].map(|v| (v.get() as i32).wrapping_mul(255))
}

pub(super) fn coloured(text: &str, [r, g, b]: Rgb) -> String {
    format!("[col={r},{g},{b}]{text}[/]")
}

/// zombie.characters.HaloTextHelper.addTextWithArrow
pub(super) fn add_text_with_arrow(
    s: &Rc<JavaStatics>,
    p: &IsoPlayerObject,
    text: &str,
    separator: &str,
    arrow_is_up: bool,
    color: Rgb,
    [r, g, b]: Rgb,
) {
    let arrow = if arrow_is_up {
        "ArrowUp.png"
    } else {
        "ArrowDown.png"
    };
    let text = coloured(text, color);
    let text = format!("{text} [img=media/ui/{arrow},{r},{g},{b}]");
    add_text(s, p, &text, separator);
}

/// zombie.characters.HaloTextHelper.addText(IsoPlayer, String, String): queued unless it is over the head or queued.
pub(super) fn add_text(s: &Rc<JavaStatics>, p: &IsoPlayerObject, text: &str, separator: &str) {
    let mut h = s.state.halo_text.borrow_mut();
    let num = p.player_index as usize;
    if std::mem::take(&mut h.ignore_overhead_check_once) {
        // overheadContains: false once
    } else if (h.current_lines[num].as_deref()).is_some_and(|l| l.contains(text)) {
        return;
    }
    h.queued_lines[num] = Some(match h.queued_lines[num].take() {
        None => text.to_string(),
        Some(queued) if queued.contains(text) => queued,
        Some(queued) => format!("{queued}{separator}{text}"),
    });
}

pub(super) const SEPARATOR: &str = "[col=175,175,175], [/]";

/// HaloTextHelper.addText / addGoodText / addBadText (IsoPlayer, String[, String separator]).
fn halo_text(
    s: &Rc<JavaStatics>,
    cf: &FrameRef,
    n: i32,
    good: Option<bool>,
) -> super::exposer::Ret {
    if n != 2 && n != 3 {
        return Err(not_ported("HaloTextHelper.addText with these arguments"));
    }
    let p = character_arg(cf, 0)?;
    let text = string_arg(cf, 1)?;
    if text.is_none() && good.is_none() {
        // `contains(null)` throws when something is over the head or queued; else null is queued: nothing
        let mut h = s.state.halo_text.borrow_mut();
        let num = p.player_index as usize;
        let skip = std::mem::take(&mut h.ignore_overhead_check_once);
        let throws = !skip && h.current_lines[num].is_some() || h.queued_lines[num].is_some();
        return if throws { Err(npe()) } else { Ok(0) };
    }
    let text = text.unwrap_or_else(|| "null".into());
    let separator = match n {
        3 => string_arg(cf, 2)?.unwrap_or_else(|| "null".into()),
        _ => SEPARATOR.to_string(),
    };
    let text = match good {
        Some(good) => coloured(&text, highlight(s, good)),
        None => text,
    };
    add_text(s, &p, &text, &separator);
    Ok(0)
}

/// One turn of the loop of zombie.scripting.objects.Item.researchRecipes: the recipe is learned, and the note over the
/// head tells it.
pub(super) fn learn_researched(
    s: &Rc<JavaStatics>,
    p: &Rc<IsoPlayerObject>,
    recipe: &str,
) -> Result<(), Fail> {
    learn_recipe_named(s, p, recipe)?;
    let name = client(s)?.translator.borrow().get_recipe_name(recipe);
    let name = crate::java_formatter::FormatArg::Str(name);
    let text =
        super::exposed_methods::translator_get_text(s, "IGUI_HaloNote_LearnedRecipe", &[name])?;
    add_text(s, p, &coloured(&text, highlight(s, true)), "[br/]");
    Ok(())
}

/// A PerkFactory.Perk argument's id.
pub(super) fn perk_arg(cf: &FrameRef, i: i32) -> Result<&'static str, Fail> {
    match cf.get(i) {
        Object::Userdata(u) if u.class().name == PERK => {
            let o = u.as_any().downcast_ref::<JavaObject>().ok_or_else(npe)?;
            Ok(o.id)
        }
        Object::Nil => Err(npe()),
        o => Err(type_error("Perk", &o)),
    }
}

pub fn static_method(class: &str, name: &str) -> Option<Imp> {
    Some(match (class, name) {
        // Translator.getText(String, Object...)
        ("zombie.core.Translator", "getText") => |s, _, cf, n| {
            let Some(key) = string_arg(cf, 0)? else {
                return Err(npe());
            };
            let args = super::exposed_methods::format_args(cf, n)?;
            let text = super::exposed_methods::translator_get_text(s, &key, &args)?;
            ret_str(cf, Some(&text))
        },
        // PerkFactory.Perks.FromString(String): the perk of that id, Perks.MAX for none
        (PERKS, "FromString") => |s, _, cf, n| {
            want_args(n, false, 1)?;
            let id = string_arg(cf, 0)?;
            ret(
                cf,
                s.field(PERKS, perk_field(id.as_deref().unwrap_or("MAX"))),
            )
        },
        (HALO, "addText") => |s, _, cf, n| halo_text(s, cf, n, None),
        (HALO, "addGoodText") => |s, _, cf, n| halo_text(s, cf, n, Some(true)),
        (HALO, "addBadText") => |s, _, cf, n| halo_text(s, cf, n, Some(false)),
        (HALO, "forceNextAddText") => |s, _, _, n| {
            want_args(n, false, 0)?;
            s.state.halo_text.borrow_mut().ignore_overhead_check_once = true;
            Ok(0)
        },
        _ => return None,
    })
}

/// LuaManager.GlobalObject's functions this module owns.
pub fn global(name: &str) -> Option<Imp> {
    Some(match name {
        // Translator.getRecipeName
        "getRecipeDisplayName" => |s, _, cf, n| {
            want_args(n, false, 1)?;
            let name = string_arg(cf, 0)?;
            let client = client(s)?;
            let v = name.map(|name| client.translator.borrow().get_recipe_name(&name));
            ret_str(cf, v.as_deref())
        },
        _ => return None,
    })
}

pub fn instance_method(class: &str, name: &str) -> Option<Imp> {
    Some(match (class, name) {
        ("zombie.scripting.ScriptManager", "checkAutoLearn") => |s, _, cf, n| {
            want_args(n, true, 1)?;
            let client = client(s)?;
            check_auto_learn(shared(&client)?, &*character_arg(cf, 1)?);
            Ok(0)
        },
        ("zombie.scripting.ScriptManager", "checkMetaRecipes") => |s, _, cf, n| {
            want_args(n, true, 1)?;
            let client = client(s)?;
            check_meta_recipes(shared(&client)?, &*character_arg(cf, 1)?);
            Ok(0)
        },
        // CharacterTraits.add / remove: `set(trait, true / false)`
        (CHARACTER_TRAITS, "add") => |_, _, cf, n| {
            want_args(n, true, 1)?;
            let p = owner(cf, CHARACTER_TRAITS)?;
            let t = trait_arg(cf, 1)?;
            p.player.borrow_mut().character.traits.add(t);
            Ok(0)
        },
        (CHARACTER_TRAITS, "remove") => |_, _, cf, n| {
            want_args(n, true, 1)?;
            let p = owner(cf, CHARACTER_TRAITS)?;
            let t = trait_arg(cf, 1)?;
            p.player.borrow_mut().character.traits.remove(t);
            Ok(0)
        },
        (FITNESS, name) if super::exercise::is_method(name) => {
            return super::exercise::method(name)
        }
        (FITNESS, "init") => |s, _, cf, n| {
            want_args(n, true, 0)?;
            fitness_init(s, &*owner(cf, FITNESS)?)?;
            Ok(0)
        },
        // SurvivorDesc.isCharacterProfession: the same constant
        ("zombie.characters.SurvivorDesc", "isCharacterProfession") => |_, _, cf, n| {
            want_args(n, true, 1)?;
            let asked = super::exposed_definitions::registry_arg(cf, 1, PROFESSION)?;
            let own = super::exposed_boot::with_desc(cf, |d| d.profession.clone())?;
            let own = if own.is_empty() { "unemployed" } else { &own };
            ret_bool(
                cf,
                asked.is_some() && asked == ResourceLocation::of(own).ok(),
            )
        },
        (_, "nameAfterDescriptor") if is_item(class) => |s, _, cf, n| name_after(s, cf, n, false),
        (_, "monogramAfterDescriptor") if is_item(class) => {
            |s, _, cf, n| name_after(s, cf, n, true)
        }
        ("zombie.characters.IsoPlayer", _) => return player_method(name),
        _ => return None,
    })
}

fn is_item(class: &str) -> bool {
    class == "zombie.inventory.InventoryItem" || class.starts_with("zombie.inventory.types.")
}

fn player_method(name: &str) -> Option<Imp> {
    Some(match name {
        // IsoGameCharacter.getFitness: `fitness`, one object
        "getFitness" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            part(cf, &*player_receiver(cf)?, FITNESS)
        },
        // IsoGameCharacter.getKnownRecipes. PLACEHOLDER: a copy of `knownRecipes`, what Lua adds to it is lost (only the
        // debug scenarios do)
        "getKnownRecipes" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            let p = player_receiver(cf)?;
            let player = p.player.borrow();
            let list = &player.character.known_recipes;
            let v = list.iter().map(|r| Object::str(r)).collect();
            ret(cf, ud(Rc::new(ArrayListObject(std::cell::RefCell::new(v)))))
        },
        // IsoGameCharacter.learnRecipe(String[, boolean checkMetaRecipe])
        "learnRecipe" => |s, _, cf, n| {
            if n != 3 {
                want_args(n, true, 1)?;
            }
            let p = player_receiver(cf)?;
            let name = string_arg(cf, 1)?.ok_or_else(npe)?;
            let check = n < 3 || bool_arg(cf, 2)?;
            let client = client(s)?;
            ret_bool(cf, learn_recipe(shared(&client)?, &p, &name, check))
        },
        // IsoGameCharacter.setPerkLevelDebug(Perk, int): no event, no limit
        "setPerkLevelDebug" => |_, _, cf, n| {
            want_args(n, true, 2)?;
            let (p, perk, level) = (player_receiver(cf)?, perk_arg(cf, 1)?, int_arg(cf, 2)?);
            let mut player = p.player.borrow_mut();
            let list = &mut player.character.xp.perk_list;
            match list.iter_mut().find(|(id, _)| id == perk) {
                Some((_, l)) => *l = level,
                None => list.push((perk.to_string(), level)),
            }
            Ok(0)
        },
        // IsoGameCharacter.LevelPerk(Perk[, boolean]): the boolean is not read
        "LevelPerk" => |s, t, cf, n| {
            if n != 3 {
                want_args(n, true, 1)?;
            }
            let (p, perk) = (player_receiver(cf)?, perk_arg(cf, 1)?);
            level_perk(s, t, &p, perk)?;
            Ok(0)
        },
        // IsoGameCharacter.createKeyRing([ItemKey]): ItemKey.Container.KEY_RING without one
        "createKeyRing" => |s, t, cf, n| {
            if n != 2 {
                want_args(n, true, 0)?;
            }
            let p = player_receiver(cf)?;
            let key = match n {
                2 => super::container_search::type_arg(cf, 1)?.ok_or_else(npe)?,
                _ => "Base.KeyRing".to_string(),
            };
            let ring = create_key_ring(s, t, &p, &key)?;
            ret(cf, ring)
        },
        _ => return None,
    })
}
