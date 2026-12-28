//! A player row the real game wrote, loaded and saved again with its own inventory bytes, is the same row.
use std::path::Path;
use zomboid_engine::zombie::characters::iso_player::player_db;
use zomboid_engine::zombie::scripting::script_manager::ScriptManager;
use zomboid_engine::zombie::world::dictionary_data::DictionaryData;

#[test]
fn a_loaded_player_saves_back_to_the_same_bytes() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../..");
    let saves = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../profile/Saves253");
    let mut checked = 0;
    let modes = std::fs::read_dir(&saves).into_iter().flatten().flatten();
    for save in modes.flat_map(|m| std::fs::read_dir(m.path()).into_iter().flatten().flatten()) {
        let (dir, db) = (save.path(), save.path().join("players.db"));
        let Ok(rows) = player_db::load_local_players(&db) else {
            continue;
        };
        let scripts = ScriptManager::load(&root).expect("scripts");
        let dictionary = DictionaryData::load_from_byte_buffer(
            &std::fs::read(dir.join("WorldDictionary.bin")).expect("dictionary"),
        )
        .expect("dictionary");
        for row in rows {
            println!("{} version {}", dir.display(), row.world_version);
            if row.world_version != 253 {
                continue;
            }
            let player =
                player_db::load_saved_player(&root, &db, row.sql_id, &scripts).expect("player");
            // the second time the clothes' places are not read from the Lua again
            let again = player_db::load_saved_player(&root, &db, row.sql_id, &scripts);
            assert!(again.expect("again") == player, "{}", dir.display());
            let blob = player.loaded_inventory_blob();
            let data = player.save_with(&dictionary, Some(&blob)).expect("save");
            // the perks' experience is a HashMap over keys without a hashCode: its order changes from run to run
            let differs = |(a, b): (&u8, &u8)| a != b;
            let first = data.iter().zip(&row.data).position(differs).unwrap_or(0);
            let last = data.iter().zip(&row.data).rposition(differs).unwrap_or(0);
            let sorted = |bytes: &[u8]| {
                let mut v = bytes.to_vec();
                v.sort_unstable();
                v
            };
            assert_eq!(data.len(), row.data.len(), "{}", dir.display());
            assert!(last - first < 64, "{first}..{last} {}", dir.display());
            assert_eq!(sorted(&data), sorted(&row.data), "{}", dir.display());
            checked += 1;
        }
    }
    if checked == 0 {
        eprintln!("skipped: no save of this version in profile/Saves253 (<mode>/<save>, written by 42.23)");
    }
}

/// What the body went through is there after leaving and continuing: the needs, the wet clothes' body, the cold, the
/// medicines, the weight and the sleep, through the player's row in players.db.
#[test]
fn the_body_survives_leaving_and_continuing() {
    use zomboid_engine::zombie::characters::live_body::MedicineEffects;
    use zomboid_engine::zombie::characters::stats::ALL_STATS;
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../..");
    let saves = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../profile/Saves253");
    let modes = std::fs::read_dir(&saves).into_iter().flatten().flatten();
    let dirs = modes.flat_map(|m| std::fs::read_dir(m.path()).into_iter().flatten().flatten());
    let found = dirs.map(|d| d.path()).find_map(|dir| {
        let rows = player_db::load_local_players(&dir.join("players.db")).ok()?;
        let row = rows.into_iter().find(|r| r.world_version == 253)?;
        Some((dir, row))
    });
    let Some((dir, mut row)) = found else {
        eprintln!("skipped: no save of this version in profile/Saves253 (<mode>/<save>, written by 42.23)");
        return;
    };
    // the player's items are read with the dictionary beside the database
    let copy = std::env::temp_dir().join(format!("pz-body-{}", std::process::id()));
    std::fs::create_dir_all(&copy).expect("folder");
    for file in ["players.db", "WorldDictionary.bin"] {
        std::fs::copy(dir.join(file), copy.join(file)).expect("copy");
    }
    let db = copy.join("players.db");
    let scripts = ScriptManager::load(&root).expect("scripts");
    let dictionary = DictionaryData::load_from_byte_buffer(
        &std::fs::read(dir.join("WorldDictionary.bin")).expect("dictionary"),
    )
    .expect("dictionary");
    let mut p = player_db::load_saved_player(&root, &db, row.sql_id, &scripts).expect("player");
    // inside every stat's range, and another value for each
    for (i, stat) in ALL_STATS.into_iter().enumerate() {
        p.character.stats.set(stat, 0.1 + i as f32 / 100.0);
    }
    let body = &mut p.character.body_damage;
    body.has_a_cold = true;
    body.cold_strength = 35.5;
    body.body_parts[3].wetness = 62.5;
    body.body_parts[3].health = 81.25;
    p.nutrition.calories = -321.5;
    p.nutrition.weight = 71.25;
    p.character.sleeping_tablet_effect = 1234.5;
    p.character.pain_effect = 2700.0;
    p.character.asleep = true;
    p.character.force_wake_up_time = 6.75;
    p.character.last_hour_sleeped = 17;
    p.hours_survived = 40.125;
    let blob = p.loaded_inventory_blob();
    row.data = p.save_with(&dictionary, Some(&blob)).expect("save");
    player_db::update_local_player(&db, &row).expect("write");
    let q = player_db::load_saved_player(&root, &db, row.sql_id, &scripts).expect("continue");
    let _ = std::fs::remove_dir_all(&copy);
    for stat in ALL_STATS {
        let (was, is) = (p.character.stats.get(stat), q.character.stats.get(stat));
        assert_eq!(was, is, "{stat:?}");
    }
    let (was, is) = (&p.character.body_damage, &q.character.body_damage);
    assert_eq!((is.has_a_cold, is.cold_strength), (true, was.cold_strength));
    for (a, b) in was.body_parts.iter().zip(&is.body_parts) {
        assert_eq!((a.wetness, a.health), (b.wetness, b.health));
    }
    assert_eq!((q.nutrition.calories, q.nutrition.weight), (-321.5, 71.25));
    let effects = |c| MedicineEffects::of(c);
    assert_eq!(effects(&q.character).sleeping_tablet_effect, 1234.5);
    assert_eq!(effects(&q.character).pain_effect, 2700.0);
    let c = &q.character;
    assert_eq!(
        (c.asleep, c.force_wake_up_time, c.last_hour_sleeped),
        (true, 6.75, 17)
    );
    assert_eq!(q.hours_survived, 40.125);
}

/// A player of version 249 is saved in the present one, as the original does, and is the same player when read back.
#[test]
fn an_older_player_is_saved_in_the_present_version() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../..");
    let saves = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../profile/Saves");
    let modes = std::fs::read_dir(&saves).into_iter().flatten().flatten();
    let dirs = modes.flat_map(|m| std::fs::read_dir(m.path()).into_iter().flatten().flatten());
    let found = dirs.map(|d| d.path()).find_map(|dir| {
        let rows = player_db::load_local_players(&dir.join("players.db")).ok()?;
        let row = rows.into_iter().find(|r| r.world_version == 249)?;
        Some((dir, row))
    });
    let Some((dir, mut row)) = found else {
        eprintln!("skipped: no save of version 249 in profile/Saves");
        return;
    };
    let copy = std::env::temp_dir().join(format!("pz-older-{}", std::process::id()));
    std::fs::create_dir_all(&copy).expect("folder");
    for file in ["players.db", "WorldDictionary.bin"] {
        std::fs::copy(dir.join(file), copy.join(file)).expect("copy");
    }
    let db = copy.join("players.db");
    let scripts = ScriptManager::load(&root).expect("scripts");
    let dictionary = DictionaryData::load_from_byte_buffer(
        &std::fs::read(dir.join("WorldDictionary.bin")).expect("dictionary"),
    )
    .expect("dictionary");
    let mut p = player_db::load_saved_player(&root, &db, row.sql_id, &scripts).expect("player");
    p.leave_legacy_version();
    let blob = p.loaded_inventory_blob();
    row.data = p.save_with(&dictionary, Some(&blob)).expect("save");
    row.world_version = 253;
    player_db::update_local_player(&db, &row).expect("write");
    let q = player_db::load_saved_player(&root, &db, row.sql_id, &scripts).expect("continue");
    let _ = std::fs::remove_dir_all(&copy);
    assert!(!p.character.saved_inventory.is_empty());
    assert_eq!(q.character.saved_inventory, p.character.saved_inventory);
    assert_eq!(q.worn_items, p.worn_items);
    // what follows the flags in the row
    assert_eq!(q.extra_info_flags, p.extra_info_flags);
    assert_eq!(q.mechanics_item, p.mechanics_item);
    assert_eq!(q.already_read_book, p.already_read_book);
    assert_eq!(q.known_media_lines, p.known_media_lines);
}
