//! The save writes performed when a menu-created world first enters play.

use std::collections::BTreeMap;
use std::path::Path;
use std::sync::Arc;
use zomboid_engine::java::Random;
use zomboid_engine::java_nio::ByteBufferWriter;
use zomboid_engine::zombie::characters::body_damage::body_damage::BodyDamage;
use zomboid_engine::zombie::characters::body_damage::fitness::Fitness;
use zomboid_engine::zombie::characters::body_damage::nutrition::Nutrition;
use zomboid_engine::zombie::characters::iso_game_character::Xp;
use zomboid_engine::zombie::characters::iso_player::SavedVehicle;
use zomboid_engine::zombie::characters::iso_player::{player_db, IsoPlayer, PlayerData};
use zomboid_engine::zombie::characters::live_body::MedicineEffects;
use zomboid_engine::zombie::characters::stats::Stats;
use zomboid_engine::zombie::characters::traits::character_traits::CharacterTraits;
use zomboid_engine::zombie::core::random::pz_seed_generator::seed;
use zomboid_engine::zombie::core::random::rand_abstract::RandAbstract;
use zomboid_engine::zombie::core::skinnedmodel::visual::human_visual::HumanVisual;
use zomboid_engine::zombie::game_time::{CorePoisonous, GameTime};
use zomboid_engine::zombie::iso::chunk_save::WORLD_VERSION;
use zomboid_engine::zombie::iso::chunk_save_worker;
use zomboid_engine::zombie::iso::iso_meta_grid::IsoMetaGrid;
use zomboid_engine::zombie::iso::weather::climate_manager::ClimateManager;
use zomboid_engine::zombie::iso::world_version::write_map_ver;
use zomboid_engine::zombie::lua::character_spawn::SelectedCharacter;
use zomboid_engine::zombie::lua::game_save::write_keeping_world_lists;
use zomboid_engine::zombie::scripting::script_manager::ScriptManager;
use zomboid_engine::zombie::world::dictionary_data::DictionaryData;
use zomboid_engine::zombie::world::world_dictionary::{init, InitWorld};
use zomboid_scene::scene::MenuWorld;

use crate::desktop_player::DesktopPlayer;
use zomboid_engine::zombie::inventory::runtime::dress_up::{
    player_inventory_blob, PlayerInventoryBlob,
};
use zomboid_engine::zombie::inventory::runtime::Scripts;

/// zombie.GameWindow.save / zombie.world.WorldDictionary.init / zombie.savefile.PlayerDB.savePlayer:
/// write the first persistent state after the menu hands off its loaded world and selected player.
/// The `Generic` string register (XUI layouts, fluid filters) is PLACEHOLDER (empty, as the original's is over the installed scripts).
pub fn write_initial(
    save_dir: &Path,
    world: &MenuWorld,
    selected: &SelectedCharacter,
    position: (f32, f32, f32),
    game_map: &str,
    game_time: &GameTime,
    sandbox_bin: Option<&[u8]>,
) -> Result<(), String> {
    let db = save_dir.join("players.db");
    if db.is_file() {
        // continuing where the player had died: the world stays, the new character takes the dead one's row
        let rows = player_db::load_local_players(&db)?;
        if rows.iter().any(|r| r.sql_id == 1 && r.is_dead) {
            return write_respawned_player(save_dir, selected, position);
        }
        return Ok(());
    }
    std::fs::create_dir_all(save_dir).map_err(|e| e.to_string())?;
    let scripts = world.scripts.as_ref().ok_or("new game has no scripts")?;
    // Core.gameSaveWorld is the save folder's name; the log's times are the local wall clock, as in the original.
    let save_world = save_dir
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or_default();
    let now = chrono::Local::now();
    let dictionary = init(
        &InitWorld {
            save_dir,
            save_world,
            time: &now.format("%Y/%m/%d %H:%M:%S").to_string(),
            epoch_second: now.timestamp(),
        },
        scripts,
    )?;
    std::fs::write(save_dir.join("map_ver.bin"), write_map_ver(Some(game_map)))
        .map_err(|e| e.to_string())?;
    // GameWindow.save: `map_sand.bin` (SandboxOptions.instance.save) right after `map_ver.bin`. The client reads its
    // day length for the world clock (and so the climate and the lighting) and MainScreen's Continue its options.
    // Without the session's SandboxOptions instance, the defaults (PLACEHOLDER: the original always has the instance).
    let sandbox = sandbox_bin.map_or_else(
        || zomboid_engine::zombie::sandbox_options::SandboxOptions::new().save(),
        <[u8]>::to_vec,
    );
    std::fs::write(save_dir.join("map_sand.bin"), &sandbox).map_err(|e| e.to_string())?;
    save_meta_grid(save_dir, &world.meta_grid)?;
    let mut game_time = game_time.clone();
    apply_start_settings(&mut game_time, &sandbox)?;
    // the weather's four noise offsets are the world's own; the session writes its ClimateManager over these at a save
    let climate = ClimateManager::new(&mut RandAbstract::new(Random::new(seed(12345))));
    std::fs::write(
        save_dir.join("map_t.bin"),
        game_time.save_single_player(&CorePoisonous::default(), &climate)?,
    )
    .map_err(|e| e.to_string())?;

    let row = new_player_row(&dictionary, selected, position)?;
    player_db::write_local_player(&save_dir.join("players.db"), &row)?;
    Ok(())
}

/// The new character of the death screen: addPlayerToWorld gives it `sqlId = 1`, so its row takes the dead one's place.
pub fn write_respawned_player(
    save_dir: &Path,
    selected: &SelectedCharacter,
    position: (f32, f32, f32),
) -> Result<(), String> {
    let dictionary = DictionaryData::load_from_byte_buffer(
        &std::fs::read(save_dir.join("WorldDictionary.bin")).map_err(|e| e.to_string())?,
    )?;
    let row = new_player_row(&dictionary, selected, position)?;
    player_db::update_local_player(&save_dir.join("players.db"), &row)
}

/// players.db's row of a character fresh from the creation screens, before the scene gives it its inventory.
fn new_player_row(
    dictionary: &DictionaryData,
    selected: &SelectedCharacter,
    position: (f32, f32, f32),
) -> Result<PlayerData, String> {
    let desc = selected.descriptor.clone();
    let color = |value: Option<zomboid_engine::zombie::core::immutable_color::ImmutableColor>| {
        value.map(|c| [c.r, c.g, c.b].map(|v| (v.clamp(0.0, 1.0) * 255.0) as i32))
    };
    let live = &desc.human_visual;
    let visual = HumanVisual {
        skin_color: color(live.skin_color),
        skin_texture: live.skin_texture,
        skin_texture_name: live
            .skin_texture_name
            .clone()
            .or(Some(selected.skin_texture.clone())),
        zombie_rot_stage: live.zombie_rot_stage,
        hair_color: color(live.hair_color),
        beard_color: color(live.beard_color),
        natural_hair_color: color(live.natural_hair_color),
        natural_beard_color: color(live.natural_beard_color),
        hair_model: live.hair_model.clone(),
        beard_model: live.beard_model.clone(),
        body_hair: live.body_hair,
        non_attached_hair: live.non_attached_hair.clone(),
        // the menu's stubble; the worn clothes are inventory items (`write_player`), never body visuals
        body_visuals: live.body_visuals.clone(),
        ..HumanVisual::default()
    };
    let mut player = IsoPlayer::new_local(position.0, position.1, position.2, desc, visual);
    for trait_id in &selected.traits {
        player.character.traits.add(trait_id.clone());
    }
    let data = player.save(dictionary)?;
    Ok(PlayerData {
        sql_id: 1,
        name: Some(format!(
            "{} {}",
            selected.descriptor.forename, selected.descriptor.surname
        )),
        x: position.0,
        y: position.1,
        z: position.2,
        world_version: 253,
        is_dead: false,
        data,
    })
}

/// Saves the port made up to 2026-12-20 list the new character's clothes among HumanVisual.bodyVisuals, by clothing
/// asset. The original writes a body visual's full item type (`Base.F_Hair_Stubble`), so one without a module is ours.
pub fn drop_misfiled_clothes(visual: &mut HumanVisual) {
    visual
        .body_visuals
        .retain(|item| item.full_type.contains('.'));
}

/// zombie.SandboxOptions.applySettings, then zombie.GameTime.init for a new game: the start date, the day length and
/// the start time of day from the sandbox options. The helicopter's day and times (three draws of the world's Rand)
/// are NOT PORTED here: they stay 0.
fn apply_start_settings(time: &mut GameTime, sandbox: &[u8]) -> Result<(), String> {
    let mut options = zomboid_engine::zombie::sandbox_options::SandboxOptions::new();
    options.load(sandbox)?;
    let int = |name: &str| {
        options
            .get_int(name)
            .ok_or_else(|| format!("sandbox option {name} missing"))
    };
    // getFirstYear() is 1993
    time.year = 1993 + int("StartYear")? - 1;
    time.month = int("StartMonth")? - 1;
    time.day = int("StartDay")? - 1;
    let day = u8::try_from(int("DayLength")?).map_err(|e| e.to_string())?;
    time.minutes_per_day = zomboid_content::sandbox::day_length_minutes(day)
        .ok_or("unsupported DayLength value")? as f32;
    time.time_of_day = match int("StartTime")? {
        1 => 7.0,
        3 => 12.0,
        4 => 14.0,
        5 => 17.0,
        6 => 21.0,
        7 => 0.0,
        8 => 2.0,
        9 => 5.0,
        _ => 9.0,
    };
    Ok(())
}

/// What a save takes of the player in the world: a hot save hands it to the thread that writes.
struct LiveState {
    position: (f32, f32, f32),
    is_dead: bool,
    stats: Stats,
    body_damage: BodyDamage,
    traits: CharacterTraits,
    xp: Xp,
    nutrition: Nutrition,
    effects: MedicineEffects,
    fitness: Fitness,
    saved_vehicle: Option<SavedVehicle>,
    mechanics_item: Option<BTreeMap<i64, i64>>,
    /// `IsoPlayer.hoursSurvived`, `asleep`, `forceWakeUpTime`, `lastHourSleeped` of the session
    time: Option<(f64, bool, f32, i32)>,
    /// the inventory as the session's Lua left it; None before the session's first frame
    inventory: Option<PlayerInventoryBlob>,
}

impl LiveState {
    fn of(live: &DesktopPlayer) -> Self {
        let position = live.position();
        let p = &live.controller.player;
        Self {
            position: (position.x, position.y, position.z),
            is_dead: p.is_dead(),
            stats: p.stats.clone(),
            body_damage: p.body_damage.clone(),
            traits: p.traits.clone(),
            xp: p.xp.clone(),
            nutrition: p.nutrition,
            effects: p.effects,
            fitness: p.fitness.clone(),
            saved_vehicle: live.vehicle.map(|v| v.saved),
            mechanics_item: live.mechanics_item.clone(),
            time: crate::session_ui::world_time().map(|(_, t)| {
                (
                    t.hours_survived,
                    t.asleep,
                    t.force_wake_up_time,
                    t.last_hour_sleeped,
                )
            }),
            inventory: crate::session_ui::inventory(),
        }
    }

    fn give(self, player: &mut IsoPlayer) {
        let c = &mut player.character;
        (c.moving.x, c.moving.y, c.moving.z) = self.position;
        c.stats = self.stats;
        c.body_damage = self.body_damage;
        c.traits = self.traits;
        c.xp = self.xp;
        player.nutrition = self.nutrition;
        self.effects.give(&mut player.character);
        player.fitness = self.fitness;
        player.saved_vehicle = self.saved_vehicle;
        if let Some(items) = self.mechanics_item {
            player.mechanics_item = items;
        }
        if let Some((survived, asleep, wake_up, sleeped)) = self.time {
            player.hours_survived = survived;
            player.character.asleep = asleep;
            player.character.force_wake_up_time = wake_up;
            player.character.last_hour_sleeped = sleeped;
        }
    }
}

/// zombie.savefile.PlayerDB.savePlayers of a hot save (`chunk_save_worker`): the state is taken now, the file is read and
/// written later. False, with nothing asked, while the session has not given the inventory yet.
pub fn hot_save_player(
    root: &Path,
    save_dir: &Path,
    scripts: &Arc<ScriptManager>,
    live: &DesktopPlayer,
    new_game: bool,
) -> bool {
    let mut state = LiveState::of(live);
    let (root, save_dir) = (root.to_path_buf(), save_dir.to_path_buf());
    let scripts = Arc::clone(scripts);
    if state.inventory.is_none() {
        return false;
    }
    chunk_save_worker::write_player(move || {
        let saved = match state.inventory.take() {
            Some(blob) if new_game => {
                update_new_player(&root, &save_dir, &scripts, state, |_| Ok(blob))
            }
            inventory => {
                state.inventory = inventory;
                update_continued_player(&root, &save_dir, &scripts, state)
            }
        };
        saved.map_err(|e| format!("the player was not saved: {e}"))
    });
    true
}

/// Whether a game that starts from this save writes its chunks: only with its player. `write_continued_player` leaves the
/// player of another version as it is, and what the player took would then be in neither.
pub fn writes_chunks(save_dir: &Path) -> bool {
    let version = player_db::load_local_players(&save_dir.join("players.db"))
        .map(|rows| rows.iter().find(|r| r.sql_id == 1).map(|r| r.world_version));
    let writes = matches!(version, Ok(Some(249..=WORLD_VERSION)));
    if !writes {
        log::warn!("the map of this save is not written: its player cannot be ({version:?})");
    }
    writes
}

/// The same save for a player loaded by Continue: position, character state and the inventory as the session's Lua left
/// it (`MenuSession::changed_inventory`; the bytes it was loaded with before the session's first frame).
pub fn write_continued_player(
    root: &Path,
    save_dir: &Path,
    scripts: &ScriptManager,
    live: &DesktopPlayer,
) -> Result<(), String> {
    update_continued_player(root, save_dir, scripts, LiveState::of(live))
}

fn update_continued_player(
    root: &Path,
    save_dir: &Path,
    scripts: &ScriptManager,
    mut live: LiveState,
) -> Result<(), String> {
    let db = save_dir.join("players.db");
    let mut row = player_db::load_local_players(&db)?
        .into_iter()
        .find(|row| row.sql_id == 1)
        .ok_or("local player missing")?;
    // the items' own bytes of 249 to 252 are read alike in the present version (`IsoChunk::writes_back`)
    if !(249..=WORLD_VERSION).contains(&row.world_version) {
        return Err(format!("the save is of version {}", row.world_version));
    }
    let mut player = player_db::load_saved_player(root, &db, 1, scripts)?;
    (row.x, row.y, row.z) = live.position;
    row.is_dead = live.is_dead;
    let inventory = live.inventory.take();
    live.give(&mut player);
    player.leave_legacy_version();
    row.world_version = WORLD_VERSION;
    let dictionary = DictionaryData::load_from_byte_buffer(
        &std::fs::read(save_dir.join("WorldDictionary.bin")).map_err(|e| e.to_string())?,
    )?;
    let inventory = inventory.unwrap_or_else(|| player.loaded_inventory_blob());
    row.data = player.save_with(&dictionary, Some(&inventory))?;
    player_db::update_local_player(&db, &row)
}

/// zombie.savefile.PlayerDB.savePlayer / SQLPlayerStore.update: save the local player's current
/// position, ported character state and inventory (the outfit and the live items) on a controlled exit. World-state
/// changes remain PLACEHOLDER.
pub fn write_player(
    root: &Path,
    save_dir: &Path,
    scripts: &ScriptManager,
    meta_grid: &IsoMetaGrid,
    live: &DesktopPlayer,
) -> Result<(), String> {
    let mut state = LiveState::of(live);
    let inventory = state.inventory.take();
    update_new_player(root, save_dir, scripts, state, |dictionary| {
        if let Some(blob) = inventory {
            return Ok(blob);
        }
        // The inventory: the outfit Dressup made, then the live starting items and whatever was done with them.
        // The registry ids are the save's own: a world made by an older game numbers the items otherwise.
        let mut runtime_scripts = Scripts::new_with_clothing(scripts, root)?;
        runtime_scripts.use_dictionary(dictionary);
        let mut outfit = live.new_outfit.clone();
        let mut inventory = live.controller.player.inventory.clone();
        player_inventory_blob(
            &runtime_scripts,
            live.inventory_sandbox(),
            &DesktopPlayer::inventory_clock(None),
            live.equipped_multiplier(),
            outfit.as_mut().map(|o| (&mut o.inventory, &o.worn[..])),
            &mut inventory,
        )
    })?;
    save_meta_grid(save_dir, meta_grid)
}

fn update_new_player(
    root: &Path,
    save_dir: &Path,
    scripts: &ScriptManager,
    live: LiveState,
    inventory: impl FnOnce(&DictionaryData) -> Result<PlayerInventoryBlob, String>,
) -> Result<(), String> {
    let db = save_dir.join("players.db");
    let mut row = player_db::load_local_players(&db)?
        .into_iter()
        .find(|row| row.sql_id == 1)
        .ok_or("new-game local player missing")?;
    let mut player = player_db::load_saved_player(root, &db, 1, scripts)?;
    drop_misfiled_clothes(&mut player.character.visual);
    (row.x, row.y, row.z) = live.position;
    row.is_dead = live.is_dead;
    live.give(&mut player);
    let dictionary = DictionaryData::load_from_byte_buffer(
        &std::fs::read(save_dir.join("WorldDictionary.bin")).map_err(|e| e.to_string())?,
    )?;
    let blob = inventory(&dictionary)?;
    row.data = player.save_with(&dictionary, Some(&blob))?;
    player_db::update_local_player(&db, &row)
}

/// zombie.iso.IsoMetaGrid.save's `map_meta.bin`, the scene's half: its rooms and buildings (explored, lights, alarms,
/// keys). The world lists after them are the menu session's, which writes them when it saves next.
pub fn save_meta_grid(save_dir: &Path, meta_grid: &IsoMetaGrid) -> Result<(), String> {
    chunk_save_worker::finish();
    write_keeping_world_lists(
        &save_dir.join("map_meta.bin"),
        &rooms_and_buildings(meta_grid),
    )
}

/// The scene's half of `map_meta.bin`, which the session writes with its own after a hot save.
pub fn rooms_and_buildings(meta_grid: &IsoMetaGrid) -> Vec<u8> {
    let mut output = ByteBufferWriter::new();
    meta_grid.save_rooms_and_buildings(&mut output);
    output.bytes().to_vec()
}

#[cfg(test)]
mod tests {
    /// The chunks of a save are written only where its player is: a player of version 249 is saved in the present one.
    #[test]
    fn the_map_is_written_with_its_player() {
        let profile = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../profile");
        let old = profile.join("Saves/Sandbox/2026-11-28_18-31-51");
        let new = profile.join("Saves253/Sandbox/2026-11-28_18-31-51");
        if !old.is_dir() || !new.is_dir() {
            eprintln!("skipped: no saves");
            return;
        }
        assert!(super::writes_chunks(&old));
        assert!(super::writes_chunks(&new));
        assert!(!super::writes_chunks(&profile.join("no such save")));
    }
}
