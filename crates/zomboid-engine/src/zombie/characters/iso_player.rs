//! zombie.characters.IsoPlayer: the player character as a save stores it (`players.db`), and
//! zombie.savefile.PlayerDB's local-player reading.
use std::collections::{BTreeMap, BTreeSet};

use super::body_damage::body_damage::BodyDamage;
use super::body_damage::body_part::BodySandbox;
use super::body_damage::fitness::Fitness;
use super::body_damage::nutrition::Nutrition;
use super::iso_game_character::IsoGameCharacter;
use super::iso_game_character::Xp;
use super::live_body::SleepingPills;
use super::player_cheats::PlayerCheats;
use super::player_craft_history::PlayerCraftHistory;
use super::stats::Stats;
use super::survivor_desc::SurvivorDesc;
use super::traits::character_traits::CharacterTraits;
use crate::java::JavaRandom;
use crate::java_nio::{read_string, write_string, ByteBuffer, ByteBufferWriter};
use crate::zombie::core::random::rand_abstract::RandAbstract;
use crate::zombie::core::skinnedmodel::visual::human_visual::HumanVisual;
use crate::zombie::inventory::inventory_item::ItemFactory;
use crate::zombie::inventory::item_container::ItemContainer;
use crate::zombie::iso::iso_moving_object::IsoMovingObject;
use crate::zombie::scripting::objects::resource_location::ResourceLocation;
use crate::zombie::world::dictionary_data::DictionaryData;

/// `savedVehicleX`, `savedVehicleY`, `savedVehicleSeat`, `savedVehicleRunning`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SavedVehicle {
    pub x: f32,
    pub y: f32,
    pub seat: i8,
    pub running: bool,
}

/// zombie.characters.IsoPlayer, the saved fields.
#[derive(Clone, Debug, PartialEq)]
pub struct IsoPlayer {
    pub character: IsoGameCharacter,
    pub hours_survived: f64,
    pub zombie_kills: i32,
    /// (body location, index into `saved_items`) for each saved worn item whose index is in range. The original also
    /// drops locations its `BodyLocationGroup` does not know and lets `WornItems.setItem` replace conflicting items;
    /// these rules are applied by `player_db::load_saved_player` after the group is available.
    pub worn_items: Vec<(ResourceLocation, usize)>,
    pub survivor_kills: i32,
    pub nutrition: Nutrition,
    /// `sleepingPillsTaken` and `lastPillsTaken`, which no save holds
    pub sleeping_pills: SleepingPills,
    pub all_chat_muted: bool,
    pub tag_prefix: String,
    pub tag_color: [f32; 3],
    pub display_name: String,
    pub show_tag: bool,
    pub faction_pvp: bool,
    /// `None` before world version 239 (the field initialiser stays).
    pub auto_drink: Option<bool>,
    /// IsoPlayer.extraInfoFlags: 253 stores a second PlayerCheats set. Legacy staged saves
    /// retain their original byte so a 249 database row always has a 249 payload.
    pub extra_info_flags: ExtraInfoFlags,
    pub saved_vehicle: Option<SavedVehicle>,
    /// `mechanicsItem` (a HashMap in the original; ordered here).
    pub mechanics_item: BTreeMap<i64, i64>,
    pub fitness: Fitness,
    /// Full types of `alreadyReadBook`, in save order (registry ids the dictionary does not know are dropped).
    pub already_read_book: Vec<String>,
    pub known_media_lines: BTreeSet<String>,
    pub craft_history: PlayerCraftHistory,
}

impl IsoPlayer {
    /// zombie.characters.IsoPlayer.IsoPlayer(IsoCell): construct the saved fields of a new local player before
    /// the game's spawn and outfit callbacks populate its descriptor, visual, inventory and position.
    pub fn new_local(
        x: f32,
        y: f32,
        z: f32,
        descriptor: SurvivorDesc,
        visual: HumanVisual,
    ) -> Self {
        IsoPlayer {
            character: IsoGameCharacter {
                moving: IsoMovingObject {
                    dir: 2,
                    ..IsoMovingObject::at(x, y, z)
                },
                descriptor: Some(descriptor),
                visual,
                inventory: ItemContainer {
                    r#type: "none".into(),
                    explored: true,
                    capacity: 50,
                    ..ItemContainer::default()
                },
                saved_items: Vec::new(),
                saved_inventory: Vec::new(),
                asleep: false,
                force_wake_up_time: -1.0,
                stats: Stats::default(),
                body_damage: BodyDamage::new(true),
                traits: CharacterTraits::default(),
                xp: Xp::default(),
                left_hand: None,
                right_hand: None,
                depress_effect: 0.0,
                depress_first_take_time: -1.0,
                beta_effect: 0.0,
                beta_delta: 0.0,
                pain_effect: 0.0,
                pain_delta: 0.0,
                sleeping_tablet_effect: 0.0,
                sleeping_tablet_delta: 1.0,
                read_books: Vec::new(),
                reduce_infection_power: 0.0,
                known_recipes: Vec::new(),
                last_hour_sleeped: 0,
                time_since_last_smoke: 0.0,
                beard_grow_timing: -1.0,
                hair_grow_timing: -1.0,
                cheat_flags: vec![false; 13],
                sneaking: false,
                death_drag_down: false,
                read_literature: BTreeMap::new(),
                read_print_media: BTreeSet::new(),
                last_animal_pet: 0,
                cheats: PlayerCheats::default(),
                safety: super::safety::Safety::new(),
            },
            hours_survived: 0.0,
            zombie_kills: 0,
            worn_items: Vec::new(),
            survivor_kills: 0,
            nutrition: Nutrition::new(),
            sleeping_pills: SleepingPills::default(),
            all_chat_muted: false,
            tag_prefix: String::new(),
            tag_color: [1.0; 3],
            display_name: String::new(),
            show_tag: true,
            faction_pvp: false,
            auto_drink: Some(true),
            extra_info_flags: ExtraInfoFlags::Current(PlayerCheats::default()),
            saved_vehicle: None,
            mechanics_item: BTreeMap::new(),
            fitness: Fitness::default(),
            already_read_book: Vec::new(),
            known_media_lines: BTreeSet::new(),
            craft_history: PlayerCraftHistory::default(),
        }
    }

    /// zombie.characters.IsoPlayer.save: append the player fields to IsoGameCharacter.save, with an empty starting
    /// inventory. Nonempty starting inventories require the live inventory arena's item writer.
    pub fn save(&self, dictionary: &DictionaryData) -> Result<Vec<u8>, String> {
        self.save_with(dictionary, None)
    }

    /// The inventory as it was loaded, for `save_with`: the container's own bytes and the indexes into it.
    pub fn loaded_inventory_blob(
        &self,
    ) -> crate::zombie::inventory::runtime::dress_up::PlayerInventoryBlob {
        let c = &self.character;
        let index = |hand: Option<usize>| hand.map_or(-1, |i| i as i32);
        crate::zombie::inventory::runtime::dress_up::PlayerInventoryBlob {
            container: c.saved_inventory.clone(),
            left_hand: index(c.left_hand),
            right_hand: index(c.right_hand),
            worn: self
                .worn_items
                .iter()
                .map(|(location, i)| (location.to_string(), *i as i16))
                .collect(),
            primary: index(c.left_hand) as i16,
            secondary: index(c.right_hand) as i16,
        }
    }

    /// What IsoPlayer.load does with a player from before 253, whose flags byte it drops: `save` then writes the
    /// present version.
    pub fn leave_legacy_version(&mut self) {
        if let ExtraInfoFlags::Legacy(_) = self.extra_info_flags {
            self.extra_info_flags = ExtraInfoFlags::Current(PlayerCheats::default());
        }
    }

    /// `save` with the inventory of a live arena (`player_inventory_blob`): its container, hand indexes and the worn
    /// slots it carries replace the loaded view's.
    pub fn save_with(
        &self,
        dictionary: &DictionaryData,
        live: Option<&crate::zombie::inventory::runtime::dress_up::PlayerInventoryBlob>,
    ) -> Result<Vec<u8>, String> {
        let worn_count = live.map_or(self.worn_items.len(), |b| b.worn.len());
        if worn_count > 127 {
            return Err("too many worn items".into());
        }
        let mut output = ByteBufferWriter::new();
        self.character.save_player_with(&mut output, live)?;
        output.put_double(self.hours_survived);
        output.put_int(self.zombie_kills);
        output.put(worn_count as i8);
        match live {
            Some(blob) => {
                for (location, index) in &blob.worn {
                    write_string(&mut output, Some(location));
                    output.put_short(*index);
                }
                output.put_short(blob.primary);
                output.put_short(blob.secondary);
            }
            None => {
                for (location, index) in &self.worn_items {
                    write_string(&mut output, Some(&location.to_string()));
                    output.put_short(*index as i16);
                }
                output.put_short(self.character.left_hand.map_or(-1, |i| i as i16));
                output.put_short(self.character.right_hand.map_or(-1, |i| i as i16));
            }
        }
        output.put_int(self.survivor_kills);
        self.nutrition.save(&mut output);
        output.put(i8::from(self.all_chat_muted));
        write_string(&mut output, Some(&self.tag_prefix));
        for color in self.tag_color {
            output.put_float(color);
        }
        write_string(&mut output, Some(&self.display_name));
        output.put(i8::from(self.show_tag));
        output.put(i8::from(self.faction_pvp));
        output.put(i8::from(self.auto_drink.unwrap_or(false)));
        match &self.extra_info_flags {
            ExtraInfoFlags::Current(flags) => flags.save(&mut output),
            ExtraInfoFlags::Legacy(byte) => output.put(*byte),
        }
        if let Some(v) = self.saved_vehicle {
            output.put(1);
            output.put_float(v.x);
            output.put_float(v.y);
            output.put(v.seat);
            output.put(i8::from(v.running));
        } else {
            output.put(0);
        }
        output.put_int(self.mechanics_item.len() as i32);
        for (id, time) in &self.mechanics_item {
            output.put_long(*id);
            output.put_long(*time);
        }
        self.fitness.save(&mut output);
        output.put_short(self.already_read_book.len() as i16);
        for full_type in &self.already_read_book {
            output.put_short(*dictionary.item_types.get(full_type).unwrap_or(&-1));
        }
        output.put_short(self.known_media_lines.len() as i16);
        for guid in &self.known_media_lines {
            write_string(&mut output, Some(guid));
        }
        output.put(
            self.character
                .descriptor
                .as_ref()
                .map_or(0, |d| d.voice_type as i8),
        );
        self.craft_history.save(&mut output);
        Ok(output.bytes().to_vec())
    }

    /// zombie.characters.IsoPlayer.load: the serialise flag and object class id, IsoGameCharacter.load, then the
    /// player's fields. The random speech colour (three `Rand` draws) and the sprite/visual refresh are not modelled.
    pub fn load<R: JavaRandom>(
        b: &mut ByteBuffer,
        world_version: i32,
        factory: &dyn ItemFactory,
        dictionary: &DictionaryData,
        sb: &BodySandbox,
        rand: &mut RandAbstract<R>,
    ) -> Result<Self, String> {
        let _serialise = b.get()?;
        let _object_id = b.get()?;
        let mut character = IsoGameCharacter::load(b, world_version, factory, sb, rand)?;
        let hours_survived = b.get_double()?;
        if character.descriptor.is_none() {
            return Err(
                "java.lang.NullPointerException: IsoPlayer.load without a descriptor".into(),
            );
        }
        let zombie_kills = b.get_int()?;
        let n_items = character.saved_items.len();
        let in_range = |i: i16| usize::try_from(i).ok().filter(|&i| i < n_items);
        let worn_count = b.get()?;
        let mut worn_items = Vec::new();
        for _ in 0..worn_count {
            let location = ResourceLocation::of(&read_string(b)?)?;
            let index = b.get_short()?;
            if let Some(i) = in_range(index) {
                worn_items.push((location, i));
            }
        }
        if let Some(i) = in_range(b.get_short()?) {
            character.left_hand = Some(i);
        }
        if let Some(i) = in_range(b.get_short()?) {
            character.right_hand = Some(i);
        }
        let survivor_kills = b.get_int()?;
        let nutrition = Nutrition::load(b)?;
        let all_chat_muted = b.get()? != 0;
        let tag_prefix = read_string(b)?;
        let tag_color = [b.get_float()?, b.get_float()?, b.get_float()?];
        let display_name = read_string(b)?;
        let show_tag = b.get()? != 0;
        let faction_pvp = b.get()? != 0;
        let auto_drink = if world_version >= 239 {
            Some(b.get()? != 0)
        } else {
            None
        };
        let extra_info_flags = if world_version >= 253 {
            let mut flags = PlayerCheats::default();
            flags.load(b)?;
            ExtraInfoFlags::Current(flags)
        } else {
            ExtraInfoFlags::Legacy(b.get()?)
        };
        let saved_vehicle = if b.get()? != 0 {
            let v = SavedVehicle {
                x: b.get_float()?,
                y: b.get_float()?,
                seat: b.get()?,
                running: b.get()? != 0,
            };
            character.moving.z = 0.0;
            Some(v)
        } else {
            None
        };
        let mut mechanics_item = BTreeMap::new();
        for _ in 0..b.get_int()? {
            let k = b.get_long()?;
            mechanics_item.insert(k, b.get_long()?);
        }
        let fitness = Fitness::load(b)?;
        let mut already_read_book = Vec::new();
        for _ in 0..b.get_short()? {
            let id = b.get_short()?;
            if let Some(t) = dictionary.get_item_type_from_id(id) {
                already_read_book.push(t.to_string());
            }
        }
        // loadKnownMediaLines
        let mut known_media_lines = BTreeSet::new();
        for _ in 0..b.get_short()? {
            known_media_lines.insert(read_string(b)?);
        }
        if world_version >= 203 {
            let v = i32::from(b.get()?).clamp(0, 3);
            if let Some(d) = &mut character.descriptor {
                d.voice_type = v;
            }
        }
        let craft_history = if world_version >= 228 {
            PlayerCraftHistory::load(b)?
        } else {
            PlayerCraftHistory::default()
        };
        Ok(IsoPlayer {
            character,
            hours_survived,
            zombie_kills,
            worn_items,
            survivor_kills,
            nutrition,
            sleeping_pills: SleepingPills::default(),
            all_chat_muted,
            tag_prefix,
            tag_color,
            display_name,
            show_tag,
            faction_pvp,
            auto_drink,
            extra_info_flags,
            saved_vehicle,
            mechanics_item,
            fitness,
            already_read_book,
            known_media_lines,
            craft_history,
        })
    }
    /// zombie.characters.IsoPlayer.load: resolve the saved worn slots with the running game's
    /// BodyLocationGroup. An obsolete/unavailable inventory item clears the slot.
    #[cfg(not(target_arch = "wasm32"))]
    fn resolve_worn_items(
        &mut self,
        group: &super::worn_items::body_locations::BodyLocationGroup,
    ) -> Result<(), String> {
        use super::player_equipment::set_worn_entry;
        let mut worn = Vec::new();
        for (location, index) in &self.worn_items {
            let location_name = location.to_string();
            if group
                .locations
                .borrow()
                .iter()
                .any(|l| l.id.java_to_string() == location_name)
            {
                let item = self.character.saved_items[*index].as_ref().map(|_| *index);
                set_worn_entry(&mut worn, group, location, item)?;
            }
        }
        self.worn_items = worn
            .into_iter()
            .map(|entry| (entry.location, entry.item))
            .collect();
        Ok(())
    }
}

/// zombie.savefile.PlayerDB.PlayerData: one row of `localPlayers`.
#[derive(Clone, Debug, PartialEq)]
pub struct PlayerData {
    pub sql_id: i32,
    pub name: Option<String>,
    pub x: f32,
    pub y: f32,
    pub z: f32,
    pub world_version: i32,
    pub is_dead: bool,
    pub data: Vec<u8>,
}

/// zombie.savefile.PlayerDB.SQLPlayerStore, the reading part.
/// The `Rand` of a load outside a session: it only decides how long a saved bullet wound still bleeds.
pub fn load_rand() -> RandAbstract<crate::java::Random> {
    RandAbstract::new(crate::java::Random::new(1))
}

#[cfg(not(target_arch = "wasm32"))]
pub mod player_db {
    use super::{load_rand, IsoPlayer, PlayerData};
    use crate::zombie::characters::worn_items::body_locations::BodyLocationGroup;
    use crate::zombie::lua::lua_manager::{run_lua, LuaManager};
    use crate::zombie::scripting::script_manager::ScriptManager;
    use std::cell::RefCell;
    use std::path::{Path, PathBuf};
    use std::rc::Rc;

    /// zombie.savefile.PlayerDB.loadPlayer: load the selected row with this save's dictionary and
    /// sandbox, resolving worn inventory references against the Human group initialized by Lua.
    pub fn load_saved_player(
        game: &Path,
        db: &Path,
        sql_id: i32,
        scripts: &ScriptManager,
    ) -> Result<IsoPlayer, String> {
        use crate::java_nio::ByteBuffer;
        use crate::zombie::characters::body_damage::body_part::BodySandbox;
        use crate::zombie::inventory::inventory_item_factory::InventoryItemFactory;
        use crate::zombie::radio::media::recorded_media::RecordedMedia;
        use crate::zombie::sandbox_options::SandboxOptions;
        use crate::zombie::world::dictionary_data::DictionaryData;

        let row = read_row(&open_read_only(db)?, sql_id)?;
        let save = db.parent().ok_or("players.db has no parent directory")?;
        let read =
            |path: &Path| std::fs::read(path).map_err(|e| format!("{}: {e}", path.display()));
        let dictionary =
            DictionaryData::load_from_byte_buffer(&read(&save.join("WorldDictionary.bin"))?)?;
        let mut sandbox = SandboxOptions::new();
        let sandbox_path = save.join("map_sand.bin");
        if sandbox_path.try_exists().map_err(|e| e.to_string())? {
            sandbox.load(&read(&sandbox_path)?)?;
        }
        let opt = |name| sandbox.get_int(name).unwrap_or(0);
        let body = BodySandbox {
            transmission: opt("ZombieLore.Transmission"),
            mortality: opt("ZombieLore.Mortality"),
            injury_severity: opt("InjurySeverity"),
        };
        let media_file = save.join("recorded_media.bin");
        let recorded_media = if media_file.try_exists().map_err(|e| e.to_string())? {
            RecordedMedia::load(&read(&media_file)?)?
        } else {
            RecordedMedia::default()
        };
        let path = game.join("media/lua/shared/RecordedMedia/recorded_media.lua");
        let media_lua =
            std::fs::read_to_string(&path).map_err(|e| format!("{}: {e}", path.display()))?;
        let factory = InventoryItemFactory::new(&dictionary, scripts, recorded_media, &media_lua);
        let mut player = IsoPlayer::load(
            &mut ByteBuffer::wrap(&row.data),
            row.world_version,
            &factory,
            &dictionary,
            &body,
            &mut load_rand(),
        )?;
        if row.is_dead {
            player.character.body_damage.overall_body_health = 0.0;
        }
        let group = human_body_locations(game)?;
        player.resolve_worn_items(&group)?;
        Ok(player)
    }

    /// zombie.characters.WornItems.BodyLocations.getGroup("Human") as `BodyLocations.lua` fills it. The game's file does
    /// not change while it runs, and each hot save reads the player again: a Lua is started for it once per thread.
    fn human_body_locations(game: &Path) -> Result<Rc<BodyLocationGroup>, String> {
        thread_local! {
            static HUMAN: RefCell<Option<(PathBuf, Rc<BodyLocationGroup>)>> = const { RefCell::new(None) };
        }
        let known = HUMAN.with_borrow(|h| {
            h.as_ref()
                .filter(|(g, _)| g.as_path() == game)
                .map(|h| h.1.clone())
        });
        if let Some(group) = known {
            return Ok(group);
        }
        let mut lua = LuaManager::init(game).map_err(|e| format!("{e:?}"))?;
        let filename = lua
            .loader
            .borrow()
            .get_absolute_path("media/lua/shared/NPCs/BodyLocations.lua")
            .ok_or("missing BodyLocations.lua")?;
        let prior_logs = lua.loader.borrow().log.len();
        run_lua(
            &lua.loader,
            &lua.platform,
            &lua.env,
            &mut lua.thread,
            &filename,
        )
        .map_err(|e| format!("{e:?}"))?;
        if let Some(error) = lua.loader.borrow().log.get(prior_logs) {
            return Err(error.clone());
        }
        let group = lua
            .statics
            .state
            .body_locations
            .borrow_mut()
            .get_group("Human")
            .map_err(|e| format!("{e:?}"))?;
        lua.release();
        HUMAN.set(Some((game.to_path_buf(), group.clone())));
        Ok(group)
    }

    /// zombie.savefile.PlayerDB.SQLPlayerStore: the ids of `localPlayers` (`SELECT id FROM localPlayers`) and each row
    /// as `load(PlayerData)` reads it. Opened read-only.
    pub fn load_local_players(db: &std::path::Path) -> Result<Vec<PlayerData>, String> {
        let conn = open_read_only(db)?;
        let ids: Vec<i32> = {
            let mut st = conn
                .prepare("SELECT id FROM localPlayers")
                .map_err(|e| e.to_string())?;
            let rows = st.query_map([], |r| r.get(0)).map_err(|e| e.to_string())?;
            rows.collect::<Result<_, _>>().map_err(|e| e.to_string())?
        };
        let mut out = Vec::new();
        for id in ids {
            let row = read_row(&conn, id)?;
            out.push(row);
        }
        Ok(out)
    }

    /// zombie.savefile.PlayerDBHelper.create and PlayerDB.SQLPlayerStore.add: create the local-player tables and
    /// insert one already serialized player row. IsoPlayer.save, which produces `row.data`, is still NOT PORTED.
    pub fn write_local_player(db: &Path, row: &PlayerData) -> Result<(), String> {
        use std::io::{Seek as _, Write as _};

        let fresh = !db.try_exists().map_err(|e| e.to_string())?;
        if let Some(parent) = db.parent() {
            std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        }
        let mut conn = rusqlite::Connection::open(db).map_err(|e| e.to_string())?;
        if fresh {
            conn.execute_batch(
                "CREATE TABLE localPlayers (id   INTEGER PRIMARY KEY NOT NULL,name STRING,wx    INTEGER,wy    INTEGER,x    FLOAT,y    FLOAT,z    FLOAT,worldversion    INTEGER,data BLOB,isDead BOOLEAN);\
                 CREATE TABLE networkPlayers (id   INTEGER PRIMARY KEY NOT NULL,world TEXT,username TEXT,playerIndex   INTEGER,name STRING,steamid STRING,x    FLOAT,y    FLOAT,z    FLOAT,worldversion    INTEGER,data BLOB,isDead BOOLEAN,splitUsername STRING);\
                 CREATE INDEX inpusername ON networkPlayers (username);",
            )
            .map_err(|e| e.to_string())?;
        }
        conn.execute_batch("PRAGMA JOURNAL_MODE=TRUNCATE;")
            .map_err(|e| e.to_string())?;
        let tx = conn.transaction().map_err(|e| e.to_string())?;
        let wx = (row.x.floor() as i32) / 8;
        let wy = (row.y.floor() as i32) / 8;
        tx.execute(
            "INSERT INTO localPlayers(wx,wy,x,y,z,worldversion,data,isDead,name,id) VALUES(?,?,?,?,?,?,?,?,?,?)",
            rusqlite::params![
                wx,
                wy,
                f64::from(row.x),
                f64::from(row.y),
                f64::from(row.z),
                row.world_version,
                &row.data,
                row.is_dead,
                row.name,
                row.sql_id,
            ],
        )
        .map_err(|e| e.to_string())?;
        tx.commit().map_err(|e| e.to_string())?;
        drop(conn);
        // org.sqlite's SQLite 3.48.0 writes its library version at header offset 96. The bundled SQLite used by
        // rusqlite is 3.46.0; this field is the only byte difference for the same SQL statements and player row.
        let mut file = std::fs::OpenOptions::new()
            .write(true)
            .open(db)
            .map_err(|e| e.to_string())?;
        file.seek(std::io::SeekFrom::Start(96))
            .map_err(|e| e.to_string())?;
        file.write_all(&3_048_000u32.to_be_bytes())
            .map_err(|e| e.to_string())
    }

    /// zombie.savefile.PlayerDB.SQLPlayerStore.update: replace a local player's saved row and commit it.
    pub fn update_local_player(db: &Path, row: &PlayerData) -> Result<(), String> {
        crate::zombie::iso::chunk_save_worker::finish();
        let mut conn = rusqlite::Connection::open(db).map_err(|e| e.to_string())?;
        let tx = conn.transaction().map_err(|e| e.to_string())?;
        let count = tx
            .execute(
                "UPDATE localPlayers SET wx = ?, wy = ?, x = ?, y = ?, z = ?, worldversion = ?, data = ?, isDead = ?, name = ? WHERE id=?",
                rusqlite::params![
                    (row.x / 8.0).floor() as i32,
                    (row.y / 8.0).floor() as i32,
                    row.x,
                    row.y,
                    row.z,
                    row.world_version,
                    &row.data,
                    row.is_dead,
                    row.name,
                    row.sql_id,
                ],
            )
            .map_err(|e| e.to_string())?;
        if count != 1 {
            return Err(format!("local player {} is missing", row.sql_id));
        }
        tx.commit().map_err(|e| e.to_string())
    }

    fn open_read_only(db: &Path) -> Result<rusqlite::Connection, String> {
        crate::zombie::iso::chunk_save_worker::finish();
        rusqlite::Connection::open_with_flags(
            db,
            rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY | rusqlite::OpenFlags::SQLITE_OPEN_NO_MUTEX,
        )
        .map_err(|e| format!("{}: {e}", db.display()))
    }

    /// zombie.savefile.PlayerDB.SQLPlayerStore.load: read just the row for the requested SQL ID.
    fn read_row(conn: &rusqlite::Connection, id: i32) -> Result<PlayerData, String> {
        let mut st = conn
            .prepare("SELECT data,worldversion,x,y,z,isDead,name FROM localPlayers WHERE id=?")
            .map_err(|e| e.to_string())?;
        st.query_row([id], |r| {
            Ok(PlayerData {
                sql_id: id,
                data: r.get(0)?,
                world_version: r.get(1)?,
                x: r.get::<_, f64>(2)? as f32,
                y: r.get::<_, f64>(3)? as f32,
                z: r.get::<_, f64>(4)? as f32,
                is_dead: r.get::<_, Option<i64>>(5)?.unwrap_or(0) != 0,
                name: r.get(6)?,
            })
        })
        .map_err(|e| e.to_string())
    }

    /// zombie.savefile.PlayerDB.SQLPlayerStore.loadEverythingExceptBytes: the row `sqlId` of `localPlayers` without its
    /// data (`SELECT worldversion,x,y,z,isDead,name FROM localPlayers WHERE id=?`); None when there is no such row.
    /// Opened read-only.
    pub fn load_everything_except_bytes(
        db: &std::path::Path,
        sql_id: i32,
    ) -> Result<Option<PlayerData>, String> {
        let conn = rusqlite::Connection::open_with_flags(
            db,
            rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY | rusqlite::OpenFlags::SQLITE_OPEN_NO_MUTEX,
        )
        .map_err(|e| format!("{}: {e}", db.display()))?;
        let mut st = conn
            .prepare("SELECT worldversion,x,y,z,isDead,name FROM localPlayers WHERE id=?")
            .map_err(|e| e.to_string())?;
        let mut rows = st.query([sql_id]).map_err(|e| e.to_string())?;
        let Some(r) = rows.next().map_err(|e| e.to_string())? else {
            return Ok(None);
        };
        // ResultSet.getInt / getFloat / getBoolean: SQL NULL reads as 0
        let f = |i: usize| -> Result<f32, String> {
            Ok(r.get::<_, Option<f64>>(i)
                .map_err(|e| e.to_string())?
                .unwrap_or(0.0) as f32)
        };
        Ok(Some(PlayerData {
            sql_id,
            world_version: r
                .get::<_, Option<i32>>(0)
                .map_err(|e| e.to_string())?
                .unwrap_or(0),
            x: f(1)?,
            y: f(2)?,
            z: f(3)?,
            is_dead: r
                .get::<_, Option<i64>>(4)
                .map_err(|e| e.to_string())?
                .unwrap_or(0)
                != 0,
            name: r.get(5).map_err(|e| e.to_string())?,
            data: Vec::new(),
        }))
    }

    /// PlayerDB.SQLPlayerStore.update, scoped to a privately staged database.
    /// Compare the entire selected row before changing anything. The caller
    /// must own the copy; this is not an in-place save editing API.
    pub fn update_staged_player(
        db: &std::path::Path,
        expected: &PlayerData,
        next: &PlayerData,
    ) -> Result<(), String> {
        use rusqlite::{params, Connection, OpenFlags, TransactionBehavior};
        if expected.sql_id < 1
            || expected.sql_id != next.sql_id
            || !matches!(expected.world_version, 249 | 253)
            || next.world_version != expected.world_version
            || expected.is_dead
            || next.is_dead
            || expected.name != next.name
            || ![next.x, next.y, next.z].into_iter().all(f32::is_finite)
            || next.data.len() < 26
        {
            return Err("unsupported native player update".into());
        }
        if next.data.get(..2) != Some(&[1, 1])
            || [next.x, next.y, next.z].iter().enumerate().any(|(i, v)| {
                next.data.get(10 + i * 4..14 + i * 4) != Some(v.to_be_bytes().as_slice())
            })
        {
            return Err("native player BLOB and database coordinates disagree".into());
        }
        let mut conn = Connection::open_with_flags(db, OpenFlags::SQLITE_OPEN_READ_WRITE)
            .map_err(|e| e.to_string())?;
        let tx = conn
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(|e| e.to_string())?;
        let actual = tx
            .query_row(
                "SELECT data,worldversion,x,y,z,isDead,name FROM localPlayers WHERE id=?",
                [expected.sql_id],
                |r| {
                    Ok(PlayerData {
                        sql_id: expected.sql_id,
                        data: r.get(0)?,
                        world_version: r.get(1)?,
                        x: r.get(2)?,
                        y: r.get(3)?,
                        z: r.get(4)?,
                        is_dead: r.get::<_, Option<i64>>(5)?.unwrap_or(0) != 0,
                        name: r.get(6)?,
                    })
                },
            )
            .map_err(|e| e.to_string())?;
        if actual != *expected {
            return Err("original player row changed since restore".into());
        }
        let wx = crate::zombie::core::math::pz_math::fastfloor(next.x / 8.);
        let wy = crate::zombie::core::math::pz_math::fastfloor(next.y / 8.);
        let n=tx.execute("UPDATE localPlayers SET wx=?,wy=?,x=?,y=?,z=?,worldversion=?,data=?,isDead=?,name=? WHERE id=?",
            params![wx,wy,next.x,next.y,next.z,next.world_version,next.data,next.is_dead,next.name,next.sql_id]).map_err(|e|e.to_string())?;
        if n != 1 {
            return Err("player update did not affect exactly one row".into());
        }
        tx.commit().map_err(|e| e.to_string())?;
        let result: String = conn
            .query_row("PRAGMA quick_check", [], |r| r.get(0))
            .map_err(|e| e.to_string())?;
        if result != "ok" {
            return Err(format!("staged player database check: {result}"));
        }
        drop(conn);
        let rows = load_local_players(db)?;
        if rows.iter().find(|p| p.sql_id == next.sql_id) != Some(next) {
            return Err("staged player readback mismatch".into());
        }
        Ok(())
    }
}

/// zombie.characters.IsoPlayer.load: representation of the versioned flags field.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ExtraInfoFlags {
    Legacy(i8),
    Current(PlayerCheats),
}
