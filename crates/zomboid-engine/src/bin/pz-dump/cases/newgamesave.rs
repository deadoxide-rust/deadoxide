//! pz-dump newgamesave: bytes of the original new-game map version file.

use std::fmt::Write as _;
use std::path::Path;
use zomboid_engine::java_nio::{ByteBuffer, ByteBufferWriter};
use zomboid_engine::zombie::characters::body_damage::body_damage::BodyDamage;
use zomboid_engine::zombie::characters::body_damage::body_part::BodySandbox;
use zomboid_engine::zombie::characters::body_damage::{fitness::Fitness, nutrition::Nutrition};
use zomboid_engine::zombie::characters::iso_game_character::{Xp, XpMultiplier};
use zomboid_engine::zombie::characters::iso_player::{player_db, IsoPlayer};
use zomboid_engine::zombie::characters::player_cheats::PlayerCheats;
use zomboid_engine::zombie::characters::player_craft_history::{
    CraftHistoryEntry, PlayerCraftHistory,
};
use zomboid_engine::zombie::characters::stats::{CharacterStat, Stats};
use zomboid_engine::zombie::characters::survivor_desc::SurvivorDesc;
use zomboid_engine::zombie::characters::traits::character_traits::CharacterTraits;
use zomboid_engine::zombie::core::skinnedmodel::visual::human_visual::HumanVisual;
use zomboid_engine::zombie::core::skinnedmodel::visual::item_visual::ItemVisual;
use zomboid_engine::zombie::game_time::{CorePoisonous, GameTime};
use zomboid_engine::zombie::inventory::inventory_item::{
    InventoryItem, ItemFactory, ItemKind, ItemTemplate, ItemType,
};
use zomboid_engine::zombie::inventory::item_container::ItemContainer;
use zomboid_engine::zombie::inventory::types::clothing::{ClothingPatch, ClothingSave};
use zomboid_engine::zombie::iso::building_def::BuildingDef;
use zomboid_engine::zombie::iso::iso_meta_cell::IsoMetaCell;
use zomboid_engine::zombie::iso::iso_meta_grid::{BuildingRef, IsoMetaGrid, RoomRef};
use zomboid_engine::zombie::iso::map_meta::MapMeta;
use zomboid_engine::zombie::iso::room_def::RoomDef;
use zomboid_engine::zombie::iso::weather::climate_manager::ClimateManager;
use zomboid_engine::zombie::iso::world_version::write_map_ver;
use zomboid_engine::zombie::network::id::object_id_manager::write_new_game_ids;
use zomboid_engine::zombie::scripting::objects::resource_location::ResourceLocation;
use zomboid_engine::zombie::world::dictionary_data::DictionaryData;
use zomboid_engine::zombie::world::world_dictionary::init_new_game_empty;

/// zombie.GameWindow.save(boolean): write and print each `map_ver.bin` fixture in the scratch save.
fn newgamesave(scratch: &Path, source: &Path, source_db: &Path) -> Result<String, String> {
    struct NoItems;
    impl ItemFactory for NoItems {
        fn create_item(&self, registry_id: i16) -> Option<ItemTemplate> {
            (registry_id == -1).then(|| ItemTemplate {
                full_type: "Base.Plain".into(),
                item_type: ItemType::Normal,
                condition_max: 10,
                base_hunger: 0.0,
            })
        }
        fn is_obsolete(&self, _: &str) -> bool {
            false
        }
        fn media_data_from_index(&self, _: i16) -> Option<String> {
            None
        }
    }
    let cases = [
        ("rosewood", Some("Muldraugh, KY")),
        (
            "map-list",
            Some("Brandenburg, KY;Echo Creek, KY;Muldraugh, KY"),
        ),
        ("empty", Some("")),
        ("null", None),
        ("utf16", Some("Café € 😀")),
    ];
    let mut out = String::new();
    for (label, map) in cases {
        let dir = scratch.join(format!("rust-{label}"));
        std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
        let bytes = write_map_ver(map);
        std::fs::write(dir.join("map_ver.bin"), &bytes).map_err(|e| e.to_string())?;
        let _ = write!(out, "map_ver {label} {} ", bytes.len());
        for byte in bytes {
            let _ = write!(out, "{byte:02x}");
        }
        out.push('\n');
    }
    for (label, dictionary) in [
        ("empty", DictionaryData::new_empty()),
        (
            "loaded",
            DictionaryData::load_from_byte_buffer(
                &std::fs::read(source).map_err(|e| e.to_string())?,
            )?,
        ),
    ] {
        let dir = scratch.join(format!("rust-dictionary-{label}"));
        std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
        let bytes = dictionary.save_to_byte_buffer()?;
        std::fs::write(dir.join("WorldDictionary.bin"), &bytes).map_err(|e| e.to_string())?;
        let _ = write!(out, "dictionary {label} {} ", bytes.len());
        for byte in bytes {
            let _ = write!(out, "{byte:02x}");
        }
        out.push('\n');
    }
    let mut item_dictionary = DictionaryData::new_empty();
    item_dictionary.register_item_load_list(&[
        ("Base.Bag", "pz-vanilla", false),
        ("Base.Apple", "pz-vanilla", false),
        ("Other.Shoes", "custom-mod", false),
        ("Base.Obsolete", "pz-vanilla", true),
        ("Base.Bag2", "pz-vanilla", false),
    ])?;
    let bytes = item_dictionary.save_to_byte_buffer()?;
    let _ = write!(out, "dictionary items {} ", bytes.len());
    for byte in bytes {
        let _ = write!(out, "{byte:02x}");
    }
    out.push('\n');
    let init_dir = scratch.join("rust-init-empty");
    let _ = init_new_game_empty(&init_dir)?;
    let bytes = std::fs::read(init_dir.join("WorldDictionary.bin")).map_err(|e| e.to_string())?;
    let _ = write!(out, "dictionary init-empty {} ", bytes.len());
    for byte in bytes {
        let _ = write!(out, "{byte:02x}");
    }
    out.push('\n');
    let readable =
        std::fs::read(init_dir.join("WorldDictionaryReadable.lua")).map_err(|e| e.to_string())?;
    let _ = write!(out, "dictionary readable-empty {} ", readable.len());
    for byte in readable {
        let _ = write!(out, "{byte:02x}");
    }
    out.push('\n');
    let _ = writeln!(
        out,
        "dictionary transient-empty {} {}",
        init_dir.join("WorldDictionary.tmp").exists(),
        init_dir.join("WorldDictionaryLog.lua").exists()
    );
    let player_db_file = scratch.join("rust-playerdb/players.db");
    if player_db_file.try_exists().map_err(|e| e.to_string())? {
        std::fs::remove_file(&player_db_file).map_err(|e| e.to_string())?;
    }
    let player = player_db::load_local_players(source_db)?
        .into_iter()
        .find(|row| row.sql_id == 1)
        .ok_or("source player missing")?;
    player_db::write_local_player(&player_db_file, &player)?;
    let bytes = std::fs::read(player_db_file).map_err(|e| e.to_string())?;
    let _ = write!(out, "playerdb file {} ", bytes.len());
    for byte in bytes {
        let _ = write!(out, "{byte:02x}");
    }
    out.push('\n');
    let id_dir = scratch.join("rust-id-manager");
    let bytes = write_new_game_ids(&id_dir)?;
    let _ = write!(out, "id_manager new {} ", bytes.len());
    for byte in bytes {
        let _ = write!(out, "{byte:02x}");
    }
    out.push('\n');
    // the probe never calls StashSystem.init: allStashes is null
    let no_stashes = MapMeta {
        stash_system: None,
        ..MapMeta::default()
    };
    let mut grid = IsoMetaGrid::default();
    grid.create_step1(Path::new("."), &[], (0, 0, 1, 1))?;
    let mut buffer = ByteBufferWriter::new();
    grid.save_single_player(&no_stashes, &mut buffer);
    let bytes = buffer.bytes();
    let meta_dir = scratch.join("rust-mapmeta-empty");
    std::fs::create_dir_all(&meta_dir).map_err(|e| e.to_string())?;
    std::fs::write(meta_dir.join("map_meta.bin"), bytes).map_err(|e| e.to_string())?;
    let _ = write!(out, "map_meta empty {} ", bytes.len());
    for byte in bytes {
        let _ = write!(out, "{byte:02x}");
    }
    out.push('\n');
    let mut cell = IsoMetaCell::new(0, 0, Some(0));
    let mut room = RoomDef::new(1, "kitchen".into());
    room.meta_id = 0x123456789;
    room.explored = true;
    room.lights_active = true;
    room.roof_fixed = true;
    grid.room_defs.push(room);
    cell.room_list.push(RoomRef(0));
    let mut transient_room = RoomDef::new(2, "temporary".into());
    transient_room.user_defined = true;
    grid.room_defs.push(transient_room);
    cell.room_list.push(RoomRef(1));
    let building = BuildingDef {
        meta_id: 0x23456789a,
        alarmed: true,
        key_id: 44123,
        seen: true,
        has_been_visited: true,
        loot_respawn_hour: 18,
        alarm_decay: 77,
        ..Default::default()
    };
    grid.building_defs.push(building);
    cell.buildings.push(BuildingRef(0));
    grid.building_defs.push(BuildingDef {
        user_defined: true,
        ..Default::default()
    });
    cell.buildings.push(BuildingRef(1));
    grid.set_cell(0, cell);
    let mut buffer = ByteBufferWriter::new();
    grid.save_single_player(&no_stashes, &mut buffer);
    let bytes = buffer.bytes();
    let meta_dir = scratch.join("rust-mapmeta-populated");
    std::fs::create_dir_all(&meta_dir).map_err(|e| e.to_string())?;
    std::fs::write(meta_dir.join("map_meta.bin"), bytes).map_err(|e| e.to_string())?;
    let _ = write!(out, "map_meta populated {} ", bytes.len());
    for byte in bytes {
        let _ = write!(out, "{byte:02x}");
    }
    out.push('\n');
    let mut time = GameTime {
        multiplier: 1.25,
        nights_survived: 2,
        target_zombies: 743,
        last_time_of_day: 8.5,
        time_of_day: 9.75,
        day: 12,
        month: 6,
        year: 1993,
        helicopter_day1: 7,
        helicopter_time1_start: 15,
        helicopter_time1_end: 18,
        ..GameTime::default()
    };
    time.table = None;
    let core = CorePoisonous {
        poisonous_berry: Some("Base.Berry".into()),
        poisonous_mushroom: Some("Base.Mushroom".into()),
    };
    let mut climate = ClimateManager::default();
    climate.simplex_offset_a = 123.0;
    climate.simplex_offset_b = 8123.0;
    climate.simplex_offset_c = -456.0;
    climate.simplex_offset_d = -8765.0;
    let bytes = time.save_single_player(&core, &climate)?;
    let time_dir = scratch.join("rust-maptime");
    std::fs::create_dir_all(&time_dir).map_err(|e| e.to_string())?;
    std::fs::write(time_dir.join("map_t.bin"), &bytes).map_err(|e| e.to_string())?;
    let _ = write!(out, "map_t new {} ", bytes.len());
    for byte in bytes {
        let _ = write!(out, "{byte:02x}");
    }
    out.push('\n');
    let mut stats = Stats::default();
    stats.set(CharacterStat::Hunger, 0.375);
    stats.set(CharacterStat::Panic, 43.25);
    stats.set(CharacterStat::Boredom, 200.0);
    stats.set(CharacterStat::Temperature, 19.0);
    let mut buffer = ByteBufferWriter::new();
    stats.save(&mut buffer);
    let bytes = buffer.bytes();
    let _ = write!(out, "player stats {} ", bytes.len());
    for byte in bytes {
        let _ = write!(out, "{byte:02x}");
    }
    out.push('\n');
    let mut traits = CharacterTraits::default();
    traits.add(ResourceLocation::of("base:slowreader")?);
    traits.add(ResourceLocation::of("base:brave")?);
    traits.add(ResourceLocation::of("base:slowreader")?);
    let mut buffer = ByteBufferWriter::new();
    traits.save(&mut buffer);
    let bytes = buffer.bytes();
    let _ = write!(out, "player traits {} ", bytes.len());
    for byte in bytes {
        let _ = write!(out, "{byte:02x}");
    }
    out.push('\n');
    let nutrition = Nutrition {
        calories: 1234.5,
        proteins: -12.25,
        lipids: 44.5,
        carbohydrates: 9.75,
        weight: 72.25,
        ..Nutrition::new()
    };
    let mut buffer = ByteBufferWriter::new();
    nutrition.save(&mut buffer);
    let bytes = buffer.bytes();
    let _ = write!(out, "player nutrition {} ", bytes.len());
    for byte in bytes {
        let _ = write!(out, "{byte:02x}");
    }
    out.push('\n');
    let mut fitness = Fitness::default();
    fitness.stiffness_inc_map.insert("arms".into(), 1.5);
    fitness.stiffness_inc_map.insert("legs".into(), 2.25);
    fitness.stiffness_timer_map.insert("arms".into(), 11);
    fitness.regularity_map.insert("pushups".into(), 0.375);
    fitness.bodypart_to_inc_stiffness = vec!["arms".into(), "legs".into()];
    fitness.exe_timer.insert("pushups".into(), 123456789);
    let mut buffer = ByteBufferWriter::new();
    fitness.save(&mut buffer);
    let bytes = buffer.bytes();
    let _ = write!(out, "player fitness {} ", bytes.len());
    for byte in bytes {
        let _ = write!(out, "{byte:02x}");
    }
    out.push('\n');
    let mut body = BodyDamage::new(true);
    body.catch_a_cold = 0.75;
    body.pain_reduction = 2.25;
    let part = body
        .body_parts
        .get_mut(0)
        .ok_or("missing first body part")?;
    part.bandaged = true;
    part.bandage_life = 3.5;
    part.infected_wound = true;
    part.wound_infection_level = 0.25;
    part.splint = true;
    part.splint_factor = 0.5;
    part.cut_time = 2.5;
    part.wetness = 10.0;
    part.stiffness = 20.0;
    let mut buffer = ByteBufferWriter::new();
    body.save(&mut buffer);
    let bytes = buffer.bytes();
    let _ = write!(out, "player body {} ", bytes.len());
    for byte in bytes {
        let _ = write!(out, "{byte:02x}");
    }
    out.push('\n');
    let mut xp = Xp {
        total_xp: 13.5,
        level: 1,
        ..Xp::default()
    };
    xp.xp_map.insert("Cooking".into(), 12.25);
    xp.xp_map_multiplier.insert(
        "Cooking".into(),
        XpMultiplier {
            multiplier: 1.5,
            min_level: 2,
            max_level: 3,
        },
    );
    let mut buffer = ByteBufferWriter::new();
    xp.save(&CharacterTraits::default(), &mut buffer);
    let bytes = buffer.bytes();
    let _ = write!(out, "player xp {} ", bytes.len());
    for byte in bytes {
        let _ = write!(out, "{byte:02x}");
    }
    out.push('\n');
    let desc = SurvivorDesc {
        id: 7,
        forename: "Mia".into(),
        surname: "Trace".into(),
        torso: "FemaleBody01".into(),
        female: true,
        profession: "base:unemployed".into(),
        extra: vec!["Base.ExtraOne".into(), "Base.ExtraTwo".into()],
        xp_boosts: vec![("Cooking".into(), 2)],
        voice_prefix: "VoiceFemale".into(),
        voice_pitch: 1.125,
        voice_type: 2,
        ..SurvivorDesc::default()
    };
    let mut buffer = ByteBufferWriter::new();
    desc.save(&mut buffer);
    let bytes = buffer.bytes();
    let _ = write!(out, "player descriptor {} ", bytes.len());
    for byte in bytes {
        let _ = write!(out, "{byte:02x}");
    }
    out.push('\n');
    let mut human = HumanVisual {
        hair_color: Some([31, 63, 127]),
        beard_color: None,
        skin_color: Some([255, 200, 150]),
        hair_model: Some("Long".into()),
        beard_model: None,
        skin_texture_name: Some("FemaleBody01".into()),
        body_hair: 3,
        skin_texture: 2,
        zombie_rot_stage: 0,
        non_attached_hair: Some("LooseHair".into()),
        natural_hair_color: Some([0, 0, 0]),
        natural_beard_color: Some([0, 0, 0]),
        ..HumanVisual::default()
    };
    human.body_visuals.push(ItemVisual {
        full_type: "Base.Shirt".into(),
        clothing_item_name: "Shirt".into(),
        base_texture: 2,
        ..ItemVisual::default()
    });
    let mut buffer = ByteBufferWriter::new();
    human.save(&mut buffer)?;
    let bytes = buffer.bytes();
    let _ = write!(out, "player humanvisual {} ", bytes.len());
    for byte in bytes {
        let _ = write!(out, "{byte:02x}");
    }
    out.push('\n');
    let mut inventory = ItemContainer {
        r#type: "none".into(),
        capacity: 50,
        ..ItemContainer::default()
    };
    let mut buffer = ByteBufferWriter::new();
    inventory.save_empty(&mut buffer)?;
    let bytes = buffer.bytes();
    let _ = write!(out, "player inventory-empty {} ", bytes.len());
    for byte in bytes {
        let _ = write!(out, "{byte:02x}");
    }
    out.push('\n');
    inventory.r#type = "inventory".into();
    inventory.explored = true;
    inventory.has_been_looted = true;
    inventory.capacity = 17;
    let mut buffer = ByteBufferWriter::new();
    inventory.save_empty(&mut buffer)?;
    let bytes = buffer.bytes();
    let _ = write!(out, "player inventory-flags {} ", bytes.len());
    for byte in bytes {
        let _ = write!(out, "{byte:02x}");
    }
    out.push('\n');
    let mut history = PlayerCraftHistory::default();
    let mut buffer = ByteBufferWriter::new();
    history.save(&mut buffer);
    let bytes = buffer.bytes();
    let _ = write!(out, "player craft-empty {} ", bytes.len());
    for byte in bytes {
        let _ = write!(out, "{byte:02x}");
    }
    out.push('\n');
    history.craft_history.insert(
        "R\u{e9}cipe \u{1f372}".into(),
        CraftHistoryEntry {
            craft_count: 1,
            last_craft_time: 0.0,
        },
    );
    let mut buffer = ByteBufferWriter::new();
    history.save(&mut buffer);
    let bytes = buffer.bytes();
    let _ = write!(out, "player craft-one {} ", bytes.len());
    for byte in bytes {
        let _ = write!(out, "{byte:02x}");
    }
    out.push('\n');
    let mut cheats = PlayerCheats::default();
    let mut buffer = ByteBufferWriter::new();
    cheats.save(&mut buffer);
    let bytes = buffer.bytes();
    let _ = write!(out, "player cheats-empty {} ", bytes.len());
    for byte in bytes {
        let _ = write!(out, "{byte:02x}");
    }
    out.push('\n');
    cheats.cheats.insert(14);
    cheats.cheats.insert(5);
    let mut buffer = ByteBufferWriter::new();
    cheats.save(&mut buffer);
    let bytes = buffer.bytes();
    let _ = write!(out, "player cheats-two {} ", bytes.len());
    for byte in bytes {
        let _ = write!(out, "{byte:02x}");
    }
    out.push('\n');
    let mut plain = InventoryItem::new(
        -1,
        -1,
        ItemTemplate {
            full_type: "Base.Plain".into(),
            item_type: ItemType::Normal,
            condition_max: 10,
            base_hunger: 0.0,
        },
    );
    plain.id = 4242;
    plain.uses = 3;
    plain.condition = 7;
    plain.favorite = true;
    let mut buffer = ByteBufferWriter::new();
    plain.save_item_with_size(&mut buffer)?;
    let bytes = buffer.bytes();
    let _ = write!(out, "player item-plain {} ", bytes.len());
    for byte in bytes {
        let _ = write!(out, "{byte:02x}");
    }
    out.push('\n');
    let mut shirt = InventoryItem::new(
        -1,
        -1,
        ItemTemplate {
            full_type: "Base.Shirt".into(),
            item_type: ItemType::Clothing,
            condition_max: 10,
            base_hunger: 0.0,
        },
    );
    shirt.id = 4244;
    shirt.visual = Some(ItemVisual {
        full_type: "Base.Shirt".into(),
        clothing_item_name: "Shirt".into(),
        base_texture: 2,
        ..ItemVisual::default()
    });
    let mut clothing = ClothingSave {
        sprite_name: Some("ShirtSprite".into()),
        dirtyness: Some(12.5),
        blood_level: Some(3.25),
        wetness: 27.5,
        last_wetness_update: Some(2.5),
        ..ClothingSave::default()
    };
    clothing.patches = Some(
        std::iter::once((
            2,
            ClothingPatch {
                tailor_lvl: 10,
                fabric_type: 1,
                scratch_defense: 5,
                bite_defense: 0,
                has_hole: true,
                condition_gain: 0,
            },
        ))
        .collect(),
    );
    shirt.kind = ItemKind::Clothing(clothing, None);
    let mut buffer = ByteBufferWriter::new();
    shirt.save_item_with_size(&mut buffer)?;
    let bytes = buffer.bytes();
    let _ = write!(out, "player item-clothing {} ", bytes.len());
    for byte in bytes {
        let _ = write!(out, "{byte:02x}");
    }
    out.push('\n');
    let source_player =
        std::fs::read(scratch.join("new-player.blob")).map_err(|e| e.to_string())?;
    let dictionary = DictionaryData::new_empty();
    let mut read = ByteBuffer::wrap(&source_player);
    let player = IsoPlayer::load(
        &mut read,
        253,
        &NoItems,
        &dictionary,
        &BodySandbox {
            transmission: 0,
            mortality: 0,
            injury_severity: 0,
        },
        &mut zomboid_engine::zombie::characters::iso_player::load_rand(),
    )?;
    let bytes = player.save(&dictionary)?;
    let _ = write!(out, "player blob-empty {} ", bytes.len());
    for byte in bytes {
        let _ = write!(out, "{byte:02x}");
    }
    out.push('\n');
    let constructed = IsoPlayer::new_local(
        player.character.moving.x,
        player.character.moving.y,
        player.character.moving.z,
        player
            .character
            .descriptor
            .clone()
            .ok_or("missing descriptor")?,
        player.character.visual.clone(),
    );
    let bytes = constructed.save(&dictionary)?;
    let _ = write!(out, "player new-constructor {} ", bytes.len());
    for byte in bytes {
        let _ = write!(out, "{byte:02x}");
    }
    out.push('\n');
    let source_player =
        std::fs::read(scratch.join("new-player-plain.blob")).map_err(|e| e.to_string())?;
    let mut read = ByteBuffer::wrap(&source_player);
    let player = IsoPlayer::load(
        &mut read,
        253,
        &NoItems,
        &dictionary,
        &BodySandbox {
            transmission: 0,
            mortality: 0,
            injury_severity: 0,
        },
        &mut zomboid_engine::zombie::characters::iso_player::load_rand(),
    )?;
    let bytes = player.save(&dictionary)?;
    let _ = write!(out, "player blob-plain {} ", bytes.len());
    for byte in bytes {
        let _ = write!(out, "{byte:02x}");
    }
    out.push('\n');
    Ok(out)
}

pub fn route(a: &[String]) -> Option<Result<String, String>> {
    Some(match a.get(1).map(String::as_str) {
        Some("newgamesave") if a.len() == 6 => {
            newgamesave(Path::new(&a[3]), Path::new(&a[4]), Path::new(&a[5]))
        }
        _ => return None,
    })
}
