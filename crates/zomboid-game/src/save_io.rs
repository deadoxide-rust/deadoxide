//! Save loading and JSON snapshot persistence for `GameSession`.
//!
//! Reads real Project Zomboid build 42 saves (`map_t.bin`, `map_sand.bin`, `players.db`,
//! `WorldDictionary.bin`, `recorded_media.bin`) using `zomboid-content` and `zomboid-engine`,
//! and provides clean JSON snapshot persistence for live sessions.
use crate::session::GameSession;
use crate::snapshot::{ContainerSnapshot, GameSnapshot, ItemSnapshot};
use anyhow::{anyhow, Context, Result};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use zomboid_engine::java_nio::ByteBuffer;
use zomboid_engine::zombie::characters::body_damage::body_part::BodySandbox;
use zomboid_engine::zombie::characters::iso_player::{player_db, IsoPlayer};
use zomboid_engine::zombie::characters::stats::CharacterStat;
use zomboid_engine::zombie::inventory::inventory_item::{InventoryItem, ItemType};
use zomboid_engine::zombie::inventory::inventory_item_factory::InventoryItemFactory;
use zomboid_engine::zombie::radio::media::recorded_media::RecordedMedia;
use zomboid_engine::zombie::sandbox_options::SandboxOptions;
use zomboid_engine::zombie::scripting::item::{Item as ScriptItem, Value as ScriptValue};
use zomboid_engine::zombie::scripting::script_manager::ScriptManager;
use zomboid_engine::zombie::world::dictionary_data::DictionaryData;

impl GameSession {
    /// Load a live `GameSession` from a Project Zomboid save directory (or direct `players.db` path).
    ///
    /// - Reads world clock & calendar from `map_t.bin` (`zomboid_content::save::load_game_time`).
    /// - Reads day length from `map_sand.bin` when present.
    /// - Reads the local player from `players.db` (`zomboid_content::save::load_player`), and when
    ///   `WorldDictionary.bin` and `game_root/media/scripts` are available, decodes full `IsoPlayer`
    ///   state (`BodyDamage`, `Stats`, saved inventory) via `zomboid-engine`.
    /// - Populates nearby containers with authentic items backed by `ScriptManager` definitions.
    pub fn from_save(save_dir: &Path, game_root: &Path) -> Result<Self> {
        let (folder, players_db) = resolve_save_paths(save_dir);
        if !players_db.is_file() {
            return Err(anyhow!(
                "save does not contain players.db at {}",
                players_db.display()
            ));
        }

        // 1. Basic player row from SQLite (always fast, includes WAL).
        let saved_player = zomboid_content::save::load_player(&players_db)
            .map_err(|e| anyhow!("load_player({}): {e}", players_db.display()))?
            .ok_or_else(|| anyhow!("no local player rows in {}", players_db.display()))?;

        let mut session = Self::new(saved_player.x as f32, saved_player.y as f32, saved_player.z);
        if saved_player.dead {
            session.body_damage.overall_body_health = 0.0;
        }

        // 2. Real world clock & calendar from `map_t.bin`.
        let map_t = folder.join("map_t.bin");
        if map_t.is_file() {
            let saved_time = zomboid_content::save::load_game_time(&map_t)
                .map_err(|e| anyhow!("load_game_time({}): {e}", map_t.display()))?;
            session.game_time.time_of_day = saved_time.time_of_day;
            session.game_time.day = saved_time.day_index;
            session.game_time.month = saved_time.month_index;
            session.game_time.year = saved_time.year;
            session.game_time.nights_survived = saved_time.nights_survived;
            session.game_time.set_minutes_stamp();
        }

        // 3. Sandbox day length from `map_sand.bin` (optional).
        let map_sand = folder.join("map_sand.bin");
        if map_sand.is_file() {
            if let Ok(day_len) = zomboid_content::sandbox::load_day_length(&map_sand) {
                session.game_time.minutes_per_day = day_len.minutes as f32;
            }
        }

        // 4. Optional full `ScriptManager` + `IsoPlayer` binary decode for real health, stats & items.
        let scripts = load_script_manager_opt(game_root);
        let script_index: HashMap<String, &ScriptItem> = scripts
            .as_ref()
            .map(|sm| sm.items.iter().map(|it| (it.full_name(), it)).collect())
            .unwrap_or_default();

        if let Some(sm) = scripts.as_ref() {
            if let Some(iso_player) = try_load_iso_player(&folder, &players_db, game_root, sm) {
                apply_iso_player(&mut session, &iso_player, &script_index);
            }
        }

        // 5. Populate nearby room containers using real script item metadata (with vanilla fallback).
        let room_name =
            detect_player_room(game_root, saved_player.x, saved_player.y, saved_player.z);
        populate_nearby_containers(&mut session, room_name.as_deref(), &script_index);

        // 6. Recompute authentic climate for the loaded calendar & time of day.
        session.refresh_climate();
        Ok(session)
    }

    /// Persist the current live session snapshot as pretty-printed JSON.
    pub fn save_snapshot_json(&self, path: &Path) -> Result<()> {
        if let Some(parent) = path.parent() {
            if !parent.as_os_str().is_empty() {
                std::fs::create_dir_all(parent)
                    .with_context(|| format!("create parent dir {}", parent.display()))?;
            }
        }
        let snap = self.snapshot();
        let json = serde_json::to_string_pretty(&snap).context("serialize GameSnapshot")?;
        std::fs::write(path, json).with_context(|| format!("write snapshot {}", path.display()))?;
        Ok(())
    }

    /// Restore a `GameSession` from a JSON snapshot previously written by `save_snapshot_json`.
    pub fn from_snapshot_json(path: &Path) -> Result<Self> {
        let json = std::fs::read_to_string(path)
            .with_context(|| format!("read snapshot {}", path.display()))?;
        let snap: GameSnapshot = serde_json::from_str(&json)
            .with_context(|| format!("parse snapshot {}", path.display()))?;
        Ok(Self::from_snapshot(&snap))
    }
}

fn resolve_save_paths(save_dir: &Path) -> (PathBuf, PathBuf) {
    if save_dir.is_file() {
        let folder = save_dir
            .parent()
            .map(Path::to_path_buf)
            .unwrap_or_else(|| PathBuf::from("."));
        (folder, save_dir.to_path_buf())
    } else {
        (save_dir.to_path_buf(), save_dir.join("players.db"))
    }
}

fn load_script_manager_opt(game_root: &Path) -> Option<ScriptManager> {
    if !game_root.join("media").join("scripts").is_dir() {
        return None;
    }
    ScriptManager::load(game_root).ok()
}

fn try_load_iso_player(
    folder: &Path,
    players_db: &Path,
    game_root: &Path,
    scripts: &ScriptManager,
) -> Option<IsoPlayer> {
    let dict_bytes = std::fs::read(folder.join("WorldDictionary.bin")).ok()?;
    let dictionary = DictionaryData::load_from_byte_buffer(&dict_bytes).ok()?;
    let media_bytes = std::fs::read(folder.join("recorded_media.bin")).ok()?;
    let recorded_media = RecordedMedia::load(&media_bytes).ok()?;
    let lua_path = game_root.join("media/lua/shared/RecordedMedia/recorded_media.lua");
    let lua_src = std::fs::read_to_string(lua_path).ok()?;
    let factory = InventoryItemFactory::new(&dictionary, scripts, recorded_media, &lua_src);

    let sandbox = SandboxOptions::new();
    let opt = |n: &str| sandbox.get_int(n).unwrap_or(0);
    let body_sandbox = BodySandbox {
        transmission: opt("ZombieLore.Transmission"),
        mortality: opt("ZombieLore.Mortality"),
        injury_severity: opt("InjurySeverity"),
    };

    let rows = player_db::load_local_players(players_db).ok()?;
    let pd = rows.into_iter().next()?;
    let mut buf = ByteBuffer::wrap(&pd.data);
    IsoPlayer::load(
        &mut buf,
        pd.world_version,
        &factory,
        &dictionary,
        &body_sandbox,
        &mut zomboid_engine::zombie::characters::iso_player::load_rand(),
    )
    .ok()
}

fn apply_iso_player(
    session: &mut GameSession,
    iso: &IsoPlayer,
    scripts: &HashMap<String, &ScriptItem>,
) {
    let ch = &iso.character;
    session.body_damage = ch.body_damage.clone();

    let stats = &ch.stats;
    session.set_stats(
        stats.get(CharacterStat::Endurance),
        stats.get(CharacterStat::Fatigue),
        stats.get(CharacterStat::Hunger),
        stats.get(CharacterStat::Thirst),
        (stats.get(CharacterStat::Panic) / 100.0).clamp(0.0, 1.0),
        stats.get(CharacterStat::Stress),
        stats.get(CharacterStat::Temperature),
    );

    let mut loaded_items = Vec::new();
    let mut equipped_slot = None;
    for (idx, maybe_item) in ch.saved_items.iter().enumerate() {
        let Some(item) = maybe_item else {
            continue;
        };
        let is_equipped = ch.right_hand == Some(idx) || ch.left_hand == Some(idx);
        let snap = inventory_item_to_snapshot(item, is_equipped, scripts);
        if is_equipped && equipped_slot.is_none() {
            equipped_slot = Some(loaded_items.len());
        }
        loaded_items.push(snap);
    }

    if !loaded_items.is_empty() {
        session.replace_inventory(loaded_items, equipped_slot);
    }
}

fn inventory_item_to_snapshot(
    item: &InventoryItem,
    equipped: bool,
    scripts: &HashMap<String, &ScriptItem>,
) -> ItemSnapshot {
    let script = scripts.get(&item.full_type).copied();
    let name = item
        .name
        .clone()
        .or_else(|| script.and_then(script_display_name))
        .unwrap_or_else(|| short_item_name(&item.full_type));
    let category = script
        .and_then(script_display_category)
        .unwrap_or_else(|| item_type_category(item.item_type).to_string());
    let weight = item
        .custom_weight
        .or_else(|| script.and_then(script_weight))
        .unwrap_or(0.5);
    let condition_max = item.condition_max.max(1);
    let condition = item.condition.clamp(0, condition_max);
    ItemSnapshot {
        id: item.id,
        full_type: item.full_type.clone(),
        name,
        category,
        weight,
        condition,
        condition_max,
        count: item.uses.max(1),
        equipped,
    }
}

fn script_display_name(item: &ScriptItem) -> Option<String> {
    match item.get("displayName") {
        Some(ScriptValue::Str(Some(s))) if !s.is_empty() => Some(s.clone()),
        _ => None,
    }
}

fn script_display_category(item: &ScriptItem) -> Option<String> {
    match item.get("displayCategory") {
        Some(ScriptValue::Str(Some(s))) if !s.is_empty() => Some(s.clone()),
        _ => None,
    }
}

fn script_condition_max(item: &ScriptItem) -> i32 {
    match item.get("conditionMax") {
        Some(ScriptValue::I32(v)) if *v > 0 => *v,
        _ => 10,
    }
}

fn script_weight(item: &ScriptItem) -> Option<f32> {
    item.unported
        .iter()
        .rev()
        .find(|(k, _)| k == "weight")
        .and_then(|(_, v)| v.parse::<f32>().ok())
        .filter(|w| w.is_finite() && *w >= 0.0)
}

fn short_item_name(full_type: &str) -> String {
    full_type
        .rsplit('.')
        .next()
        .unwrap_or(full_type)
        .to_string()
}

fn item_type_category(t: ItemType) -> &'static str {
    match t {
        ItemType::Weapon | ItemType::WeaponPart => "Weapon",
        ItemType::Food => "Food",
        ItemType::Clothing | ItemType::AlarmClockClothing => "Clothing",
        ItemType::Literature | ItemType::Map => "Literature",
        ItemType::Container => "Container",
        _ => "Item",
    }
}

fn detect_player_room(game_root: &Path, x: f64, y: f64, z: i32) -> Option<String> {
    let (cx, cy) = zomboid_content::save::cell_of(x, y);
    let hdr_path = game_root
        .join("media/maps/Muldraugh, KY")
        .join(format!("{cx}_{cy}.lotheader"));
    let bytes = std::fs::read(hdr_path).ok()?;
    let header = zomboid_content::lot::parse_lotheader(&bytes).ok()?;
    let (rooms, _) = zomboid_content::lot::parse_rooms(&bytes, &header).ok()?;
    let lx = (x.floor() as i32).rem_euclid(256);
    let ly = (y.floor() as i32).rem_euclid(256);
    rooms
        .into_iter()
        .find(|r| r.level == z && r.contains(lx, ly))
        .map(|r| r.name)
}

fn make_scripted_item(
    session: &mut GameSession,
    full_type: &str,
    fallback_name: &str,
    fallback_category: &str,
    fallback_weight: f32,
    fallback_cond: i32,
    scripts: &HashMap<String, &ScriptItem>,
) -> ItemSnapshot {
    let id = session.alloc_item_id();
    if let Some(script) = scripts.get(full_type).copied() {
        let name = script_display_name(script).unwrap_or_else(|| fallback_name.to_string());
        let category =
            script_display_category(script).unwrap_or_else(|| fallback_category.to_string());
        let weight = script_weight(script).unwrap_or(fallback_weight);
        let cond = script_condition_max(script);
        ItemSnapshot {
            id,
            full_type: full_type.to_string(),
            name,
            category,
            weight,
            condition: cond,
            condition_max: cond,
            count: 1,
            equipped: false,
        }
    } else {
        ItemSnapshot {
            id,
            full_type: full_type.to_string(),
            name: fallback_name.to_string(),
            category: fallback_category.to_string(),
            weight: fallback_weight,
            condition: fallback_cond,
            condition_max: fallback_cond,
            count: 1,
            equipped: false,
        }
    }
}

fn build_container(
    id: &str,
    label: &str,
    x: i32,
    y: i32,
    z: i32,
    capacity: f32,
    items: Vec<ItemSnapshot>,
) -> ContainerSnapshot {
    let weight: f32 = items.iter().map(|i| i.weight).sum();
    ContainerSnapshot {
        id: id.to_string(),
        label: label.to_string(),
        x,
        y,
        z,
        capacity,
        weight,
        items,
    }
}

fn populate_nearby_containers(
    session: &mut GameSession,
    room_name: Option<&str>,
    scripts: &HashMap<String, &ScriptItem>,
) {
    let px = session.player_x.floor() as i32;
    let py = session.player_y.floor() as i32;
    let pz = session.player_z;

    let primary_label = match room_name {
        Some("livingroom") => "Living Room Shelf",
        Some("kitchen") => "Kitchen Counter",
        Some("bedroom") => "Bedroom Dresser",
        Some("bathroom") => "Bathroom Cabinet",
        Some("garage") | Some("shed") => "Tool Shelf",
        Some(other) if !other.is_empty() => other,
        _ => "Room Shelf",
    };

    let shelf_items = vec![
        make_scripted_item(
            session,
            "Base.TinnedBeans",
            "Canned Beans",
            "Food",
            0.8,
            1,
            scripts,
        ),
        make_scripted_item(
            session,
            "Base.WaterBottleFull",
            "Water Bottle",
            "Food",
            0.8,
            1,
            scripts,
        ),
        make_scripted_item(
            session,
            "Base.Bandage",
            "Bandage",
            "FirstAid",
            0.1,
            1,
            scripts,
        ),
        make_scripted_item(
            session,
            "Base.Torch",
            "Flashlight",
            "LightSource",
            1.0,
            10,
            scripts,
        ),
    ];
    session.add_container(build_container(
        "nearby_room_shelf",
        primary_label,
        px + 1,
        py,
        pz,
        25.0,
        shelf_items,
    ));

    let kitchen_items = vec![
        make_scripted_item(
            session,
            "Base.TinnedSoup",
            "Canned Soup",
            "Food",
            0.8,
            1,
            scripts,
        ),
        make_scripted_item(session, "Base.Crisps", "Chips", "Food", 0.2, 1, scripts),
        make_scripted_item(
            session,
            "Base.KitchenKnife",
            "Kitchen Knife",
            "Weapon",
            0.3,
            8,
            scripts,
        ),
    ];
    session.add_container(build_container(
        "nearby_kitchen_counter",
        "Kitchen Counter",
        px,
        py + 1,
        pz,
        30.0,
        kitchen_items,
    ));

    let first_aid_items = vec![
        make_scripted_item(
            session,
            "Base.AlcoholBandage",
            "Sterilized Bandage",
            "FirstAid",
            0.1,
            1,
            scripts,
        ),
        make_scripted_item(
            session,
            "Base.Disinfectant",
            "Bottle of Disinfectant",
            "FirstAid",
            0.3,
            1,
            scripts,
        ),
        make_scripted_item(
            session,
            "Base.Pills",
            "Painkillers",
            "FirstAid",
            0.2,
            1,
            scripts,
        ),
        make_scripted_item(session, "Base.Hammer", "Hammer", "Weapon", 1.0, 10, scripts),
    ];
    session.add_container(build_container(
        "nearby_supply_cabinet",
        "Supply Cabinet",
        px - 1,
        py,
        pz,
        20.0,
        first_aid_items,
    ));
}
