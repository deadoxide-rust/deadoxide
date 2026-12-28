//! zombie.iso.IsoWorld.init: the world load the loading thread runs (`GameLoadingState`), and `readWorldVersion`.
//! Almost all of it is calls out of the class; those go to the host's [`WorldInitHost`] by the name of the Java member
//! they make, the package without `zombie.` (`h.call("iso.IsoMetaGrid.CreateStep2")`), with the arguments as Java
//! prints them (a String as is, null as `null`, any other object as `_`). The class's own work is here: the order,
//! the client/server/tutorial branches, the randomized story lists, the reads of `map_ver.bin`,
//! `id_manager_data.bin` and `important_area_data.bin`, the spawn position and the statics it writes.
//! What a call does is the host's: the oracle's host (`pz-dump worldinit`) only logs it; the game's (the
//! `MenuSession`'s loading host) runs the parts that are ported.
use crate::java;
use crate::java_nio::{read_string_stream, ByteBuffer};
use crate::zombie::core::math::pz_math::fastfloor;
use crate::zombie::randomized_world::{RandomizedWorldRegistry, StoryList};

/// zombie.iso.IsoWorld.LUA_CHECKSUM_TIMEOUT_MS: `TimeUnit.SECONDS.toMillis(60L)`.
pub const LUA_CHECKSUM_TIMEOUT_MS: i64 = 60_000;

/// The java.util.ArrayList the class's statics and the server's player array are (`IsoPlayer.players`, length 4).
const PLAYERS: usize = 4;

/// Everything `IsoWorld.init` reads or calls outside its own fields.
pub trait WorldInitHost {
    /// A call that returns nothing, a static or field write (`label=value`) or a constructor (`new Class`); may throw.
    fn call(&mut self, label: &str) -> Result<(), String>;
    /// A boolean call or a boolean static or field read.
    fn flag(&mut self, label: &str) -> Result<bool, String>;
    /// An int call or read.
    fn int(&mut self, label: &str) -> Result<i32, String>;
    /// A float call or read.
    fn float(&mut self, label: &str) -> Result<f32, String>;
    /// A String call or read (`None`: null).
    fn string(&mut self, label: &str) -> Result<Option<String>, String>;
    /// A call that returns an object: whether it is not null.
    fn object(&mut self, label: &str) -> Result<bool, String>;
    /// A call that returns a java.util collection (never null; the original only clears, counts or fills it).
    fn list(&mut self, label: &str) -> Result<(), String>;
    /// A call that returns an enum constant: its ordinal.
    fn ordinal(&mut self, label: &str, names: &[&str]) -> Result<usize, String>;
    /// A static object the class only calls through (`IsoSpriteManager.instance`, `IsoWorld.instance`'s `metaGrid`):
    /// whether it is not null. Not a call: nothing is logged.
    fn present(&mut self, label: &str) -> bool;
    /// `ZomboidFileSystem.instance.getFileInCurrentSave(name)` then a `FileInputStream` on it: the file's bytes,
    /// `None` when it does not exist (the `FileNotFoundException` every reader here catches).
    fn file_in_current_save(&mut self, name: &str) -> Result<Option<Vec<u8>>, String>;
    /// `new File(path).exists()`.
    fn file_exists(&mut self, path: &str) -> bool;
    fn current_time_millis(&mut self) -> i64;
    fn sleep(&mut self, millis: i64);
    /// `IsoChunkMap.SWorldX[0]` / `SWorldY[0]` as the last `LoadPlayerForInfo` wrote them (the probe's statics are
    /// untouched: `None`, the arrays keep what they held). Not a call: nothing is logged.
    fn loaded_player_chunk(&mut self) -> Option<(i32, i32)> {
        None
    }
}

/// The fields and statics of IsoWorld that `init` writes (explicit values instead of the singleton).
#[derive(Clone, Debug)]
pub struct IsoWorldInit {
    /// randomizedBuildingList, randomizedVehicleStoryList, randomizedZoneList: the class names, without `zombie.`.
    pub randomized_building_list: Vec<String>,
    pub randomized_vehicle_story_list: Vec<String>,
    pub randomized_zone_list: Vec<String>,
    /// The story objects of those lists, IsoWorld.rbBasic / randomizedWorldBase and the story bases' statics.
    pub randomized_world: RandomizedWorldRegistry,
    pub hydro_power_on: bool,
    /// currentCell is not null.
    pub current_cell: bool,
    /// IsoWorld.savedWorldVersion, worldX, worldY (statics).
    pub saved_world_version: i32,
    pub world_x: i32,
    pub world_y: i32,
    /// IsoPlayer.players: which slots hold a player.
    pub players: [bool; PLAYERS],
    /// IsoChunkMap.SWorldX / SWorldY (statics the saved player's chunk comes from).
    pub s_world_x: [i32; PLAYERS],
    pub s_world_y: [i32; PLAYERS],
    /// Where `init_step` goes on, and the locals of `init` it goes on with.
    pub(crate) step: InitStep,
    pub(crate) was_client: bool,
    pub(crate) sprites: String,
}

/// The parts `init` runs in, in order; scheduling only.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) enum InitStep {
    #[default]
    Start,
    Definitions,
    Tiles,
    Systems,
    MapZones,
    World,
}

impl Default for IsoWorldInit {
    fn default() -> Self {
        Self {
            randomized_building_list: Vec::new(),
            randomized_vehicle_story_list: Vec::new(),
            randomized_zone_list: Vec::new(),
            randomized_world: RandomizedWorldRegistry::new(),
            hydro_power_on: false,
            current_cell: false,
            saved_world_version: -1,
            world_x: 0,
            world_y: 0,
            players: [false; PLAYERS],
            s_world_x: [0; PLAYERS],
            s_world_y: [0; PLAYERS],
            step: InitStep::Start,
            was_client: false,
            sprites: String::new(),
        }
    }
}

/// The story classes zombie.iso.IsoWorld.init adds to each of its three lists, in its order.
pub fn randomized_story_classes() -> [(StoryList, &'static [&'static str]); 3] {
    [
        (StoryList::Building, &BUILDINGS[..]),
        (StoryList::Vehicle, &VEHICLE_STORIES[..]),
        (StoryList::Zone, &ZONE_STORIES[..]),
    ]
}

const BUILDINGS: [&str; 31] = [
    "RBSafehouse",
    "RBBurnt",
    "RBOther",
    "RBLooted",
    "RBBurntFireman",
    "RBBurntCorpse",
    "RBShopLooted",
    "RBKateAndBaldspot",
    "RBStripclub",
    "RBSchool",
    "RBSpiffo",
    "RBPizzaWhirled",
    "RBPileOCrepe",
    "RBCafe",
    "RBBar",
    "RBOffice",
    "RBHairSalon",
    "RBClinic",
    "RBGunstoreSiege",
    "RBPoliceSiege",
    "RBSWATStation",
    "RBHeatBreakAfternoon",
    "RBTrashed",
    "RBBarn",
    "RBDorm",
    "RBNolans",
    "RBJackieJaye",
    "RBJoanHartford",
    "RBMayorWestPoint",
    "RBTwiggy",
    "RBWoodcraft",
];
const VEHICLE_STORIES: [&str; 23] = [
    "RVSUtilityVehicle",
    "RVSConstructionSite",
    "RVSBurntCar",
    "RVSPoliceBlockadeShooting",
    "RVSPoliceBlockade",
    "RVSCarCrash",
    "RVSAmbulanceCrash",
    "RVSCarCrashCorpse",
    "RVSChangingTire",
    "RVSFlippedCrash",
    "RVSBanditRoad",
    "RVSTrailerCrash",
    "RVSCrashHorde",
    "RVSCarCrashDeer",
    "RVSDeadEnd",
    "RVSRegionalProfessionVehicle",
    "RVSRoadKill",
    "RVSRoadKillSmall",
    "RVSAnimalOnRoad",
    "RVSHerdOnRoad",
    "RVSAnimalTrailerOnRoad",
    "RVSRichJerk",
    "RVSPlonkies",
];
const ZONE_STORIES: [&str; 41] = [
    "RZSAttachedAnimal",
    "RZSBBQParty",
    "RZSBaseball",
    "RZSBeachParty",
    "RZSBurntWreck",
    "RZSBuryingCamp",
    "RZSCampsite",
    "RZSCharcoalBurner",
    "RZSDean",
    "RZSDuke",
    "RZSEscapedAnimal",
    "RZSEscapedHerd",
    "RZSFishingTrip",
    "RZSForestCamp",
    "RZSForestCampEaten",
    "RZSFrankHemingway",
    "RZSHermitCamp",
    "RZSHillbillyHoedown",
    "RZSHogWild",
    "RZSHunterCamp",
    "RZJackieJaye",
    "RZSKirstyKormick",
    "RZSMurderScene",
    "RZSMusicFest",
    "RZSMusicFestStage",
    "RZSNastyMattress",
    "RZSOccultActivity",
    "RZSOldFirepit",
    "RZSOldShelter",
    "RZSOrphanedFawn",
    "RZSRangerSmith",
    "RZSRockerParty",
    "RZSSadCamp",
    "RZSSexyTime",
    "RZSSirTwiggy",
    "RZSSurvivalistCamp",
    "RZSTragicPicnic",
    "RZSTrapperCamp",
    "RZSVanCamp",
    "RZSWasteDump",
    "RZSWaterPump",
];

/// zombie.iso.IsoWorld.TILE_DEFINITIONS_*: the tile definition files `init` loads (relative to `media/`), with their file numbers.
const TILE_DEFS: [(&str, i32); 7] = [
    ("tile_definitions/newtiledefinitions.tiles", 1),
    ("tile_definitions/tiledefinitions_erosion.tiles", 2),
    ("tile_definitions/tiledefinitions_overlays.tiles", 4),
    ("tile_definitions/tiledefinitions_b42chunkcaching.tiles", 5),
    (
        "tile_definitions/tiledefinitions_noiseworks.patch.tiles",
        -1,
    ),
    ("tile_definitions/jumbo_trees_big.tiles", 6),
    ("tile_definitions/jumbo_trees.tiles", 8),
];

/// What a Java object argument prints as.
fn obj(present: bool) -> &'static str {
    if present {
        "_"
    } else {
        "null"
    }
}

fn client(h: &mut impl WorldInitHost) -> Result<bool, String> {
    h.flag("network.GameClient.client")
}
fn server(h: &mut impl WorldInitHost) -> Result<bool, String> {
    h.flag("network.GameServer.server")
}
fn debugln(h: &mut impl WorldInitHost, text: &str) -> Result<(), String> {
    h.call(&format!("debug.DebugType.println({text})"))
}
fn text(h: &mut impl WorldInitHost, key: &str) -> Result<String, String> {
    Ok(h.string(&format!("core.Translator.getText({key}, _)"))?
        .unwrap_or_default())
}
fn loading_string(h: &mut impl WorldInitHost, value: &str) -> Result<(), String> {
    h.call(&format!(
        "gameStates.GameLoadingState.gameLoadingString={value}"
    ))
}
fn set_int(h: &mut impl WorldInitHost, name: &str, value: i32) -> Result<(), String> {
    h.call(&format!("{name}={value}"))
}
fn string_or_empty(h: &mut impl WorldInitHost, label: &str) -> Result<String, String> {
    Ok(h.string(label)?.unwrap_or_default())
}

/// A `DataInputStream.readInt` past the end of the file.
const EOF: &str = "java.io.EOFException";

/// `DataInputStream` over a file's bytes: `readInt` and `GameWindow.ReadString`.
fn read_int(b: &mut ByteBuffer) -> Result<i32, String> {
    b.get_int().map_err(|_| EOF.to_string())
}

/// zombie.iso.IsoWorld.readWorldVersion: on a server `map_t.bin`'s "GMTM" magic then its int, otherwise `map_ver.bin`'s
/// int; -1 for a missing file or another magic; a file too short is logged (`ExceptionLogger.logException`) and gives -1.
pub fn read_world_version(h: &mut impl WorldInitHost) -> Result<i32, String> {
    if server(h)? {
        let Some(data) = h.file_in_current_save("map_t.bin")? else {
            return Ok(-1);
        };
        let mut b = ByteBuffer::wrap(&data);
        let mut magic = [0u8; 4];
        for m in &mut magic {
            match b.get() {
                Ok(v) => *m = v as u8,
                Err(_) => {
                    h.call("core.logger.ExceptionLogger.logException(_)")?;
                    return Ok(-1);
                }
            }
        }
        if magic == *b"GMTM" {
            return match read_int(&mut b) {
                Ok(v) => Ok(v),
                Err(_) => {
                    h.call("core.logger.ExceptionLogger.logException(_)")?;
                    Ok(-1)
                }
            };
        }
        Ok(-1)
    } else {
        let Some(data) = h.file_in_current_save("map_ver.bin")? else {
            return Ok(-1);
        };
        match read_int(&mut ByteBuffer::wrap(&data)) {
            Ok(v) => Ok(v),
            Err(_) => {
                h.call("core.logger.ExceptionLogger.logException(_)")?;
                Ok(-1)
            }
        }
    }
}

/// `GameWindow.ReadString(DataInputStream)` on a file stream: a short file is an `EOFException`.
fn read_string(b: &mut ByteBuffer) -> Result<String, String> {
    read_string_stream(b).map_err(|e| {
        if e.contains("BufferUnderflow") {
            EOF.to_string()
        } else {
            e
        }
    })
}

/// The ServerOptions spawn point split as `IsoWorld.init` does (`String.split(",")`).
fn spawn_point(h: &mut impl WorldInitHost) -> Result<String, String> {
    string_or_empty(h, "ServerOptions.spawnPoint.getValue")
}
fn spawn_point_error(h: &mut impl WorldInitHost) -> Result<(), String> {
    let v = spawn_point(h)?;
    h.call(&format!(
        "debug.DebugType.println(ERROR: SpawnPoint must be x,y,z, got \"{v}\")"
    ))
}

/// `for (SafeHouse safe : SafeHouse.getSafehouseList())` as an index loop: the list is the host's and never holds
/// a safehouse here (the respawn branch is multiplayer, not ported).
fn safehouse_respawn(h: &mut impl WorldInitHost) -> Result<(), String> {
    h.list("iso.areas.SafeHouse.getSafehouseList")
}

impl IsoWorldInit {
    /// zombie.iso.IsoWorld.init: the whole world load, in the original's order. `Err` is the exception it throws
    /// (`java.io.EOFException`, `java.lang.RuntimeException: <message>`, `zombie.world.WorldDictionaryException`).
    pub fn init(&mut self, h: &mut impl WorldInitHost) -> Result<(), String> {
        while !self.init_step(h)? {}
        Ok(())
    }

    /// zombie.iso.IsoWorld.init, the next part of it; true once it returned. For a host that draws the loading screen on
    /// the thread that loads: the original loads on another one, so frames come between any two of its calls.
    pub fn init_step(&mut self, h: &mut impl WorldInitHost) -> Result<bool, String> {
        let next = match self.step {
            InitStep::Start => self.init_start(h).map(|()| Some(InitStep::Definitions)),
            InitStep::Definitions => {
                let goes_on = self.init_definitions(h);
                goes_on.map(|on| on.then_some(InitStep::Tiles))
            }
            InitStep::Tiles => {
                let goes_on = self.init_tiles(h);
                goes_on.map(|on| on.then_some(InitStep::Systems))
            }
            InitStep::Systems => self.load_systems(h).map(|()| Some(InitStep::MapZones)),
            InitStep::MapZones => self.load_map_zones(h).map(|()| Some(InitStep::World)),
            InitStep::World => self.load_world(h).map(|()| None),
        };
        self.step = next.clone().ok().flatten().unwrap_or_default();
        next.map(|n| n.is_none())
    }

    /// The part of `init` up to IsoMetaGrid.CreateStep1.
    fn init_start(&mut self, h: &mut impl WorldInitHost) -> Result<(), String> {
        self.was_client = client(h)?;
        if !h.flag("core.Core.tutorial")? {
            for (list, kind, package, names) in [
                (
                    &mut self.randomized_building_list,
                    StoryList::Building,
                    "randomizedBuilding",
                    &BUILDINGS[..],
                ),
                (
                    &mut self.randomized_vehicle_story_list,
                    StoryList::Vehicle,
                    "randomizedVehicleStory",
                    &VEHICLE_STORIES[..],
                ),
                (
                    &mut self.randomized_zone_list,
                    StoryList::Zone,
                    "randomizedZoneStory",
                    &ZONE_STORIES[..],
                ),
            ] {
                for name in names {
                    let class = format!("randomizedWorld.{package}.{name}");
                    h.call(&format!("new {class}"))?;
                    // the object itself (`randomized_world::constructors`)
                    self.randomized_world.add(kind, name)?;
                    list.push(class);
                }
            }
        }

        h.list("randomizedWorld.randomizedBuilding.RBBasic.getUniqueRDSSpawned")?;
        // RBBasic.getUniqueRDSSpawned().clear()
        self.randomized_world.unique_rds_spawned.clear();
        if !client(h)? && !server(h)? {
            h.call("network.BodyDamageSync.instance=null")?;
        } else {
            h.call("new network.BodyDamageSync")?;
            h.call("network.BodyDamageSync.instance=_")?;
        }

        if server(h)? {
            let name = string_or_empty(h, "network.GameServer.serverName")?;
            h.call(&format!("core.Core.gameSaveWorld({name})"))?;
            let save_folder = string_or_empty(h, "ZomboidFileSystem.getCurrentSaveDir")?;
            if !h.file_exists(&save_folder) {
                let id = h.int("core.random.Rand.Next(10000000)")?;
                set_int(h, "network.GameServer.resetId", id)?;
                let id = h.int("network.GameServer.resetId")?;
                h.call(&format!("ServerOptions.putSaveOption(ResetID, {id})"))?;
            }
            let world = string_or_empty(h, "core.Core.gameSaveWorld")?;
            h.call(&format!("Lua.LuaManager$GlobalObject.createWorld({world})"))?;
        }

        self.saved_world_version = read_world_version(h)?;
        if !server(h)? {
            if let Some(data) = h.file_in_current_save("map_ver.bin")? {
                let mut b = ByteBuffer::wrap(&data);
                let _world_version = read_int(&mut b)?;
                let map_dir = read_string(&mut b)?;
                if !client(h)? {
                    h.call(&format!("core.Core.gameMap({map_dir})"))?;
                }
            }
        }

        if !client(h)? {
            if let Some(data) = h.file_in_current_save("id_manager_data.bin")? {
                let version = read_int(&mut ByteBuffer::wrap(&data))?;
                h.object("network.id.ObjectIDManager.getInstance")?;
                h.call(&format!("network.id.ObjectIDManager.load(_, {version})"))?;
            }
        }

        if !client(h)? {
            if let Some(data) = h.file_in_current_save("important_area_data.bin")? {
                // SliceY.SliceBuffer: the whole file in one read, then the version
                if data.is_empty() {
                    return Err(
                        "java.lang.IllegalArgumentException: newLimit < 0: (-1 < 0)".to_string()
                    );
                }
                let version = ByteBuffer::wrap(&data)
                    .get_int()
                    .map_err(|_| "java.nio.BufferUnderflowException".to_string())?;
                h.object("core.ImportantAreaManager.getInstance")?;
                h.call(&format!("core.ImportantAreaManager.load(_, {version})"))?;
            }
        }

        // WorldGenParams.Result: CLIENT, NOT_PRESENT, DONE
        let wg = h.ordinal(
            "iso.worldgen.WorldGenParams.load",
            &["CLIENT", "NOT_PRESENT", "DONE"],
        )?;
        if wg == 0 || wg == 1 && server(h)? {
            let mut seed = string_or_empty(h, "ServerOptions.seed.getValue")?;
            if server(h)? && seed.is_empty() {
                seed = string_or_empty(h, "network.GameServer.seed")?;
                h.string(&format!("ServerOptions.changeOption(Seed, {seed})"))?;
            }
            h.call(&format!(
                "iso.worldgen.WorldGenParams.setSeedString({seed})"
            ))?;
            h.call("iso.worldgen.WorldGenParams.setMinXCell(-250)")?;
            h.call("iso.worldgen.WorldGenParams.setMaxXCell(250)")?;
            h.call("iso.worldgen.WorldGenParams.setMinYCell(-250)")?;
            h.call("iso.worldgen.WorldGenParams.setMaxYCell(250)")?;
        }

        if !server(h)? || !h.flag("network.GameServer.softReset")? {
            h.call("iso.IsoMetaGrid.CreateStep1")?;
        }
        Ok(())
    }

    /// The part of `init` before the tile definitions. `Ok(false)`: init returns.
    fn init_definitions(&mut self, h: &mut impl WorldInitHost) -> Result<bool, String> {
        for event in [
            "OnPreDistributionMerge",
            "OnDistributionMerge",
            "OnPostDistributionMerge",
        ] {
            h.call(&format!("Lua.LuaEventManager.triggerEvent({event})"))?;
        }
        debugln(h, "VehiclesDB2.init() start")?;
        h.call("vehicles.VehiclesDB2.init")?;
        debugln(h, "VehiclesDB2.init() end")?;
        debugln(h, "triggerEvent OnInitWorld")?;
        h.call("Lua.LuaEventManager.triggerEvent(OnInitWorld)")?;
        if !client(h)? {
            debugln(h, "SandboxOptions.load() start")?;
            h.call("SandboxOptions.load")?;
            debugln(h, "SandboxOptions.load() end")?;
        }

        debugln(h, "ItemPickerJava.Parse() start")?;
        h.call("inventory.ItemPickerJava.Parse")?;
        debugln(h, "ItemPickerJava.Parse() end")?;
        h.object("SandboxOptions.getInstance")?;
        self.hydro_power_on = h.flag("SandboxOptions.doesPowerGridExist")?;
        h.call("ZomboidGlobals.toLua")?;
        h.call("inventory.ItemPickerJava.InitSandboxLootSettings")?;
        h.call("iso.sprite.IsoSpriteManager.Dispose")?;
        if client(h)? && h.flag("ServerOptions.doLuaChecksum.getValue")? {
            debugln(h, "client: DoLuaChecksum start")?;
            match self.lua_checksum(h) {
                Ok(true) => {}
                Ok(false) => return Ok(false),
                Err(e) if is_exception(&e) => {
                    h.call("core.logger.ExceptionLogger.logException(_)")?
                }
                Err(e) => return Err(e),
            }
            debugln(h, "client: DoLuaChecksum end")?;
        }
        Ok(true)
    }

    /// The part of `init` from the tile definitions to `WorldConverter.convert`. `Ok(false)`: init returns.
    fn init_tiles(&mut self, h: &mut impl WorldInitHost) -> Result<bool, String> {
        let loading = text(h, "IGUI_MP_LoadTileDef")?;
        loading_string(h, &loading)?;
        let sprites = obj(h.present("iso.sprite.IsoSpriteManager.instance"));
        debugln(h, "LoadTileDefinitions start")?;
        for (file, number) in TILE_DEFS {
            let path = string_or_empty(h, &format!("ZomboidFileSystem.getMediaPath({file})"))?;
            h.call(&format!(
                "iso.IsoWorld.LoadTileDefinitionsPropertyStrings({sprites}, {path}, {number})"
            ))?;
        }
        h.call("ZomboidFileSystem.loadModTileDefPropertyStrings")?;
        h.call("iso.IsoWorld.SetCustomPropertyValues")?;
        h.call("iso.IsoWorld.GenerateTilePropertyLookupTables")?;
        for (file, number) in TILE_DEFS {
            let path = string_or_empty(h, &format!("ZomboidFileSystem.getMediaPath({file})"))?;
            h.call(&format!(
                "iso.IsoWorld.LoadTileDefinitions({sprites}, {path}, {number})"
            ))?;
        }
        h.call(&format!("iso.IsoWorld.registerFakeJumboTree({sprites}, 7)"))?;
        h.call("ZomboidFileSystem.loadModTileDefs")?;
        loading_string(h, "")?;
        debugln(h, "LoadTileDefinitions end")?;
        h.object("iso.sprite.IsoSpriteManager.AddSprite(media/ui/missing-tile.png)")?;
        h.call("scripting.ScriptManager.PostTileDefinitions")?;
        h.object("iso.BrokenFences.getInstance")?;
        h.call("iso.BrokenFences.onTileDefinitionsLoaded")?;
        debugln(h, "triggerEvent OnLoadedTileDefinitions")?;
        h.call(&format!(
            "Lua.LuaEventManager.triggerEvent(OnLoadedTileDefinitions, {sprites})"
        ))?;
        h.call("iso.IsoWorld.loadedTileDefinitions")?;
        h.object("characters.animals.AnimalDefinitions.getAnimalDefs")?;
        if server(h)? && h.flag("network.GameServer.softReset")? {
            h.call("iso.areas.isoregion.IsoRegions.init")?;
            h.call("iso.BentFences.init")?;
            h.call("iso.WorldConverter.softreset")?;
        }

        if let Err(e) = h.call("iso.weather.fx.WeatherFxMask.init") {
            if !is_exception(&e) {
                return Err(e);
            }
            h.call("core.logger.ExceptionLogger.logException(_)")?;
        }

        h.call("text.templating.TemplateText.Initialize")?;
        h.call("iso.areas.isoregion.IsoRegions.init")?;
        h.call("iso.BentFences.init")?;
        h.call("iso.objects.ObjectRenderEffects.init")?;
        let world = string_or_empty(h, "core.Core.gameSaveWorld")?;
        h.call(&format!("iso.WorldConverter.convert({world}, {sprites})"))?;
        self.sprites = sprites.to_string();
        Ok(!h.flag("gameStates.GameLoadingState.worldVersionError")?)
    }

    /// The part of `init` after `WorldConverter.convert`, when the save's version is not an error, to the map's zones.
    fn load_systems(&mut self, h: &mut impl WorldInitHost) -> Result<(), String> {
        let sprites = &self.sprites;
        h.call("SandboxOptions.handleOldZombiesFile2")?;
        debugln(h, "GameTime.init() and load() start")?;
        h.object("GameTime.getInstance")?;
        h.call("GameTime.init")?;
        h.object("GameTime.getInstance")?;
        h.call("GameTime.load")?;
        debugln(h, "GameTime.init() and load() end")?;
        h.call("iso.weather.fog.ImprovedFog.init")?;
        debugln(h, "ZomboidRadio.Init() start")?;
        h.object("radio.ZomboidRadio.getInstance")?;
        h.call(&format!(
            "radio.ZomboidRadio.Init({})",
            self.saved_world_version
        ))?;
        debugln(h, "ZomboidRadio.Init() end")?;
        debugln(h, "GlobalModData.init() start")?;
        h.call("world.moddata.GlobalModData.init")?;
        debugln(h, "GlobalModData.init() end")?;
        debugln(h, "InstanceTracker.load() start")?;
        h.call("iso.InstanceTracker.load")?;
        debugln(h, "InstanceTracker.load() end")?;
        if server(h)? {
            h.object("core.Core.getInstance")?;
            if h.string("core.Core.getPoisonousBerry")?.is_none() {
                h.object("core.Core.getInstance")?;
                h.call("core.Core.initPoisonousBerry")?;
            }
        }
        if server(h)? {
            h.object("core.Core.getInstance")?;
            if h.string("core.Core.getPoisonousMushroom")?.is_none() {
                h.object("core.Core.getInstance")?;
                h.call("core.Core.initPoisonousMushroom")?;
            }
        }

        debugln(h, "ErosionGlobals.Boot() start")?;
        h.call(&format!("erosion.ErosionGlobals.Boot({sprites})"))?;
        debugln(h, "ErosionGlobals.Boot() end")?;
        debugln(h, "WorldDictionary.init() start")?;
        h.call("world.WorldDictionary.init")?;
        h.call("scripting.ScriptManager.PostWorldDictionaryInit")?;
        debugln(h, "WorldDictionary.init() end")?;
        h.object("iso.FishSchoolManager.getInstance")?;
        h.call("iso.FishSchoolManager.init")?;
        h.call("iso.WorldMarkers.init")?;
        debugln(h, "GameEntityManager.Init() start")?;
        h.call(&format!(
            "entity.GameEntityManager.Init({})",
            self.saved_world_version
        ))?;
        debugln(h, "GameEntityManager.Init() end")?;
        if server(h)? {
            h.call("SharedDescriptors.initSharedDescriptors")?;
        }

        debugln(h, "PersistentOutfits.init() start")?;
        h.call("PersistentOutfits.init")?;
        debugln(h, "PersistentOutfits.init() end")?;
        h.call("vehicles.VehicleIDMap.Reset")?;
        h.call("new vehicles.VehicleManager")?;
        h.call("vehicles.VehicleManager.instance=_")?;
        let loading = text(h, "IGUI_MP_InitMap")?;
        loading_string(h, &loading)?;
        let grid = obj(h.present("iso.IsoWorld.metaGrid"));
        h.call("iso.IsoMetaGrid.CreateStep2")?;
        h.object("iso.weather.ClimateManager.getInstance")?;
        h.call(&format!("iso.weather.ClimateManager.init({grid})"))?;
        h.call("iso.areas.SafeHouse.init")?;
        h.call("VirtualZombieManager.init")?;
        h.call("core.stash.StashSystem.init")
    }

    /// The part of `init` that loads the map's zones.
    fn load_map_zones(&mut self, h: &mut impl WorldInitHost) -> Result<(), String> {
        h.object("basements.Basements.getInstance")?;
        h.call("basements.Basements.beforeOnLoadMapZones")?;
        h.call("Lua.LuaEventManager.triggerEvent(OnLoadMapZones)")?;
        if !client(h)? {
            h.object("basements.Basements.getInstance")?;
            h.call("basements.Basements.beforeLoadMetaGrid")?;
            h.object("buildingRooms.BuildingRoomsEditor.getInstance")?;
            h.call("buildingRooms.BuildingRoomsEditor.load")?;
            h.call("iso.IsoMetaGrid.load")?;
            h.object("basements.Basements.getInstance")?;
            h.call("basements.Basements.afterLoadMetaGrid")?;
            h.call("iso.IsoMetaGrid.load(map_zone.bin, _)")?;
            h.call(r"iso.IsoMetaGrid.loadCells(metagrid, metacell_(-?[0-9]+)_(-?[0-9]+)\.bin, _)")?;
            h.call("iso.IsoMetaGrid.load(map_animals.bin, _)")?;
            h.call("iso.IsoMetaGrid.processZones")?;
        } else {
            h.object("basements.Basements.getInstance")?;
            h.call("basements.Basements.beforeLoadMetaGrid")?;
        }
        Ok(())
    }

    /// The part of `init` after the map's zones.
    fn load_world(&mut self, h: &mut impl WorldInitHost) -> Result<(), String> {
        let grid = obj(h.present("iso.IsoWorld.metaGrid"));
        debugln(h, "triggerEvent OnLoadedMapZones")?;
        h.call("Lua.LuaEventManager.triggerEvent(OnLoadedMapZones)")?;
        if server(h)? {
            h.call(&format!("network.ServerMap.init({grid})"))?;
        }

        debugln(h, "ItemConfigurator.Preprocess() start")?;
        h.call("inventory.ItemConfigurator.Preprocess")?;
        debugln(h, "ItemConfigurator.Preprocess() end")?;
        let player_alive = if client(h)? {
            h.object("savefile.ClientPlayerDB.getInstance")?;
            h.flag("savefile.ClientPlayerDB.clientLoadNetworkPlayer")? && {
                h.object("savefile.ClientPlayerDB.getInstance")?;
                h.flag("savefile.ClientPlayerDB.isAliveMainNetworkPlayer")?
            }
        } else {
            let dir = string_or_empty(h, "ZomboidFileSystem.getCurrentSaveDir")?;
            h.flag(&format!("savefile.PlayerDBHelper.isPlayerAlive({dir}, 1)"))?
        };

        if server(h)? {
            h.call("savefile.ServerPlayerDB.setAllow(true)")?;
        }
        if !client(h)? && !server(h)? {
            h.call("savefile.PlayerDB.setAllow(true)")?;
        }

        let load_character;
        if player_alive {
            load_character = true;
            if !h.flag("iso.IsoWorld.LoadPlayerForInfo")? {
                return Ok(());
            }
            if let Some((x, y)) = h.loaded_player_chunk() {
                self.s_world_x[0] = x;
                self.s_world_y[0] = y;
            }
            let i = h.int("characters.IsoPlayer.getPlayerIndex")?;
            self.world_x = index(&self.s_world_x, i)?;
            let i = h.int("characters.IsoPlayer.getPlayerIndex")?;
            self.world_y = index(&self.s_world_y, i)?;
        } else {
            load_character = false;
            if client(h)? && !spawn_point(h)?.is_empty() {
                let value = spawn_point(h)?;
                let parts = java::split_char(&value, ',');
                if parts.len() == 3 {
                    let parsed = (|| -> Result<(), String> {
                        for (part, name) in
                            parts.iter().zip(["mpWorldXa", "mpWorldYa", "mpWorldZa"])
                        {
                            let v = parse_int(part)?;
                            set_int(h, &format!("iso.IsoChunkMap.{name}"), v)?;
                        }
                        Ok(())
                    })();
                    if let Err(e) = parsed {
                        if !e.starts_with("java.lang.NumberFormatException") {
                            return Err(e);
                        }
                        spawn_point_error(h)?;
                        for name in ["mpWorldXa", "mpWorldYa", "mpWorldZa"] {
                            set_int(h, &format!("iso.IsoChunkMap.{name}"), 0)?;
                        }
                    }
                } else {
                    spawn_point_error(h)?;
                }
            }

            if !client(h)?
                || h.int("iso.IsoChunkMap.mpWorldXa")? == 0
                    && h.int("iso.IsoChunkMap.mpWorldYa")? == 0
            {
                for (call, name) in [
                    ("getLuaPosX", "worldXa"),
                    ("getLuaPosY", "worldYa"),
                    ("getLuaPosZ", "worldZa"),
                ] {
                    let v = h.int(&format!("iso.IsoWorld.{call}"))?;
                    set_int(h, &format!("iso.IsoChunkMap.{name}"), v)?;
                }
                if client(h)? && h.flag("ServerOptions.safehouseAllowRespawn.getValue")? {
                    safehouse_respawn(h)?;
                }
            } else {
                for (mp, name) in [
                    ("mpWorldXa", "worldXa"),
                    ("mpWorldYa", "worldYa"),
                    ("mpWorldZa", "worldZa"),
                ] {
                    let v = h.int(&format!("iso.IsoChunkMap.{mp}"))?;
                    set_int(h, &format!("iso.IsoChunkMap.{name}"), v)?;
                }
            }
            self.world_x = fastfloor(h.int("iso.IsoChunkMap.worldXa")? as f32 / 8.0);
            self.world_y = fastfloor(h.int("iso.IsoChunkMap.worldYa")? as f32 / 8.0);
        }

        if h.object("se.krka.kahlua.vm.KahluaTable.rawget(selectedDebugScenario)")? {
            return Err("not ported: IsoWorld.init's selectedDebugScenario".to_string());
        }

        debugln(h, "MapCollisionData.init() start")?;
        let g = obj(h.object("iso.IsoWorld.getMetaGrid")?);
        h.call(&format!("MapCollisionData.init({g})"))?;
        debugln(h, "MapCollisionData.init() end")?;
        debugln(h, "AnimalPopulationManager.init() start")?;
        h.object("characters.animals.AnimalPopulationManager.getInstance")?;
        let g = obj(h.object("iso.IsoWorld.getMetaGrid")?);
        h.call(&format!(
            "characters.animals.AnimalPopulationManager.init({g})"
        ))?;
        debugln(h, "AnimalPopulationManager.init() end")?;
        debugln(h, "ZombiePopulationManager.init() start")?;
        let g = obj(h.object("iso.IsoWorld.getMetaGrid")?);
        h.call(&format!("popman.ZombiePopulationManager.init({g})"))?;
        debugln(h, "ZombiePopulationManager.init() end")?;
        debugln(h, "Pathfind init() start")?;
        let native = h.flag("DebugOptions.pathfindUseNativeCode.getValue")?;
        h.call(&format!(
            "pathfind.nativeCode.PathfindNative.useNativeCode={native}"
        ))?;
        if h.flag("pathfind.nativeCode.PathfindNative.useNativeCode")? {
            let g = obj(h.object("iso.IsoWorld.getMetaGrid")?);
            h.call(&format!("pathfind.nativeCode.PathfindNative.init({g})"))?;
        } else {
            let g = obj(h.object("iso.IsoWorld.getMetaGrid")?);
            h.call(&format!("pathfind.PolygonalMap2.init({g})"))?;
        }

        debugln(h, "Pathfind init() end")?;
        let g = obj(h.object("iso.IsoWorld.getMetaGrid")?);
        h.call(&format!("globalObjects.GlobalObjectLookup.init({g})"))?;
        if !server(h)? {
            let grid = obj(h.present("iso.IsoWorld.metaGrid"));
            h.call(&format!("iso.SpawnPoints.initSinglePlayer({grid})"))?;
        }

        debugln(h, "WorldStreamer.create() start")?;
        h.call("iso.WorldStreamer.create")?;
        debugln(h, "WorldStreamer.create() end")?;
        debugln(h, "CellLoader.LoadCellBinaryChunk start")?;
        self.current_cell = h.object(&format!(
            "iso.CellLoader.LoadCellBinaryChunk({}, {}, {})",
            self.sprites, self.world_x, self.world_y
        ))?;
        debugln(h, "CellLoader.LoadCellBinaryChunk start")?;
        h.object("iso.weather.ClimateManager.getInstance")?;
        h.call("iso.weather.ClimateManager.postCellLoadSetSnow")?;
        let loading = text(h, "IGUI_MP_LoadWorld")?;
        loading_string(h, &loading)?;
        h.call("MapCollisionData.start")?;
        if !server(h)? {
            debugln(h, "MapItem.LoadWorldMap() start")?;
            h.call("inventory.types.MapItem.LoadWorldMap")?;
            debugln(h, "MapItem.LoadWorldMap() start")?;
        }
        if client(h)? {
            h.call("worldMap.network.WorldMapClient.worldMapLoaded")?;
        }
        if server(h)? {
            h.call("worldMap.network.HiddenAuthors.read")?;
        }

        debugln(h, "WorldStreamer.isBusy() loop start")?;
        while h.flag("iso.WorldStreamer.isBusy")? {
            h.sleep(100);
        }
        debugln(h, "WorldStreamer.isBusy() loop end")?;
        if self.was_client && !client(h)? {
            return Ok(());
        }
        // the chunks the streamer loaded (none here: the host's queue is not modelled)
        h.call("util.CappedConcurrentQueue.copyTo(_)")?;
        h.call("iso.IsoChunkMap.calculateZExtentsForChunkMap")?;
        h.call("iso.IsoChunk.doServerRequests=true")?;
        if load_character && h.flag("SystemDisabler.doPlayerCreation")? {
            h.flag(&format!(
                "iso.IsoCell.LoadPlayer({})",
                self.saved_world_version
            ))?;
            if client(h)? {
                h.object("characters.IsoPlayer.getInstance")?;
                let user = string_or_empty(h, "network.GameClient.username")?;
                h.call(&format!("characters.IsoPlayer.setUsername({user})"))?;
            }
            h.object("radio.ZomboidRadio.getInstance")?;
            h.object("radio.ZomboidRadio.getRecordedMedia")?;
            let p = obj(h.object("characters.IsoPlayer.getInstance")?);
            h.call(&format!(
                "radio.media.RecordedMedia.handleLegacyListenedLines({p})"
            ))?;
        } else if client(h)? {
            self.client_player(h)?;
        } else {
            self.new_player(h)?;
        }

        if h.flag("savefile.PlayerDB.isAllow")? {
            h.object("savefile.PlayerDB.getInstance")?;
            h.call("savefile.PlayerDB.canSavePlayers=true")?;
        }

        h.call("ui.TutorialManager.activeControlZombies=false")?;
        h.call("ReanimatedPlayers.loadReanimatedPlayers")?;
        if h.object("characters.IsoPlayer.getInstance")? {
            if client(h)? {
                // the decompiler shows these as the reused booleans `isPlayerAlive` and `bLoadCharacter`
                let mut coords = [0; 3];
                for (c, axis) in coords.iter_mut().zip(["getX", "getY", "getZ"]) {
                    h.object("characters.IsoPlayer.getInstance")?;
                    *c = fastfloor(h.float(&format!("characters.IsoPlayer.{axis}"))?);
                }
                let [x, y, mut z] = coords;
                while z > 0 {
                    let sq = h.object(&format!(
                        "iso.IsoCell.getGridSquare({x}, {y}, {})",
                        fastfloor(z as f32)
                    ))?;
                    if sq && h.flag("iso.IsoGridSquare.TreatAsSolidFloor")? {
                        break;
                    }
                    h.object("characters.IsoPlayer.getInstance")?;
                    z -= 1;
                    h.float(&format!(
                        "characters.IsoPlayer.setZ({})",
                        java::float_to_string(z as f32)
                    ))?;
                }
            }
            for member in ["checkAutoLearn", "checkMetaRecipes"] {
                let p = obj(h.object("characters.IsoPlayer.getInstance")?);
                h.call(&format!("scripting.ScriptManager.{member}({p})"))?;
            }
            h.call("scripting.ScriptManager.VerifyAllCraftRecipesAreLearnable")?;
            h.object("characters.IsoPlayer.getInstance")?;
            h.call("characters.IsoPlayer.setCurrentSquareFromPosition")?;
        }

        h.call("iso.IsoWorld.PopulateCellWithSurvivors")?;
        if self.players[0] {
            h.list("iso.IsoCell.getObjectList")?;
            // `contains` is always false: the cell's list is new to the host each time
            h.list("iso.IsoCell.getObjectList")?;
        }

        h.call("iso.LightingThread.create")?;
        debugln(h, "MetaTracker.load() start")?;
        h.call("iso.MetaTracker.load")?;
        debugln(h, "MetaTracker.load() end")?;
        h.object("statistics.StatisticsManager.getInstance")?;
        h.call("statistics.StatisticsManager.load")?;
        loading_string(h, "")?;
        h.call("core.skinnedmodel.animation.debug.AnimationPlayerRecorder.initMessaging")?;
        h.call("world.WorldDictionary.onWorldLoaded")?;
        h.flag("iso.IsoCell.initWeatherFx")?;
        if script_errors(h)?
            || h.flag("entity.components.spriteconfig.SpriteConfigManager.HasLoadErrors")?
        {
            let scripts = script_errors(h)?;
            let sprites =
                h.flag("entity.components.spriteconfig.SpriteConfigManager.HasLoadErrors")?;
            h.call(&format!(
                "debug.DebugType.println(script error = {scripts}, sprite error = {sprites})"
            ))?;
            h.call("new world.WorldDictionaryException")?;
            return Err("zombie.world.WorldDictionaryException".to_string());
        }
        Ok(())
    }

    /// The client's wait for the server's checksum answer. `Ok(false)`: init returns.
    fn lua_checksum(&mut self, h: &mut impl WorldInitHost) -> Result<bool, String> {
        h.call("network.NetChecksum$Comparer.beginCompare")?;
        let loading = text(h, "IGUI_MP_Checksum")?;
        loading_string(h, &loading)?;
        let start = h.current_time_millis();
        let mut prev_second = start;
        while !h.flag("network.GameClient.checksumValid")? {
            if h.flag("GameWindow.serverDisconnected")? {
                return Ok(false);
            }
            if h.current_time_millis() > start + LUA_CHECKSUM_TIMEOUT_MS {
                debugln(h, "checksum: timed out waiting for the server to respond")?;
                h.call("core.raknet.UdpConnection.forceDisconnect(world-timeout-response)")?;
                h.call("GameWindow.serverDisconnected=true")?;
                let reason = text(h, "UI_GameLoad_TimedOut")?;
                h.call(&format!("GameWindow.kickReason={reason}"))?;
                return Ok(false);
            }
            if h.current_time_millis() > prev_second + 1000 {
                debugln(h, "checksum: waited one second")?;
                prev_second += 1000;
            }
            h.call("network.NetChecksum$Comparer.update")?;
            if h.flag("network.GameClient.checksumValid")? {
                break;
            }
            h.sleep(100);
        }
        Ok(true)
    }

    /// A client without a live player: ask the server for one and wait up to 30 s for it.
    fn client_player(&mut self, h: &mut impl WorldInitHost) -> Result<(), String> {
        h.object("radio.ZomboidRadio.getInstance")?;
        h.object("radio.ZomboidRadio.getRecordedMedia")?;
        h.call("radio.media.RecordedMedia.handleLegacyListenedLines(null)")?;
        let game_thread = obj(h.present("GameWindow.gameThread"));
        h.call(&format!(
            "se.krka.kahlua.vm.KahluaThread.debugOwnerThread={game_thread}"
        ))?;
        h.call(&format!(
            "se.krka.kahlua.vm.KahluaThread.debugOwnerThread={game_thread}"
        ))?;
        h.call("network.GameClient.sendCreatePlayer(0)")?;
        debugln(h, "Waiting for the server to send player data")?;
        let current = h.current_time_millis();
        let mut loaded = false;
        loop {
            if self.players[0] {
                loaded = true;
            }
            if h.current_time_millis() - current > 30_000 || loaded {
                break;
            }
            h.sleep(100);
        }
        let loader = obj(h.present("gameStates.GameLoadingState.loader"));
        h.call(&format!(
            "se.krka.kahlua.vm.KahluaThread.debugOwnerThread={loader}"
        ))?;
        h.call(&format!(
            "se.krka.kahlua.vm.KahluaThread.debugOwnerThread={loader}"
        ))?;
        if !loaded {
            return Err(
                "java.lang.RuntimeException: Timed out waiting for the server to send player data"
                    .to_string(),
            );
        }
        debugln(h, "Player data received from the server")?;
        for (call, name) in [
            ("getXi", "worldXa"),
            ("getYi", "worldYa"),
            ("getZi", "worldZa"),
        ] {
            let v = h.int(&format!("characters.IsoPlayer.{call}"))?;
            set_int(h, &format!("iso.IsoChunkMap.{name}"), v)?;
        }
        let (x, y, z) = (
            h.int("iso.IsoChunkMap.worldXa")?,
            h.int("iso.IsoChunkMap.worldYa")?,
            h.int("iso.IsoChunkMap.worldZa")?,
        );
        let sq = h.object(&format!("iso.IsoCell.getGridSquare({x}, {y}, {z})"))?;
        if sq && h.object("iso.IsoGridSquare.getRoom")? {
            if h.int("SandboxOptions.lore.playerSpawnZombieRemoval.getValue")? < 4 {
                h.object("iso.IsoGridSquare.getRoom")?;
                h.call("iso.RoomDef.setExplored(true)")?;
            } else if h.int("SandboxOptions.lore.playerSpawnZombieRemoval.getValue")? < 3 {
                h.object("iso.IsoGridSquare.getRoom")?;
                h.object("iso.IsoGridSquare.getRoom")?;
                h.call("iso.areas.IsoBuilding.setAllExplored(true, _)")?;
                h.call("iso.IsoWorld.setBasementAllExplored(null)")?;
            }
            if !server(h)? && !client(h)? {
                let (x, y, z) = square_xyz(h)?;
                h.call(&format!(
                    "popman.ZombiePopulationManager.playerSpawnedAt({x}, {y}, {z})"
                ))?;
            }
        }
        if !client(h)? {
            h.object("core.Core.getInstance")?;
            h.call("core.Core.initPoisonousBerry")?;
            h.object("core.Core.getInstance")?;
            h.call("core.Core.initPoisonousMushroom")?;
        }
        h.call(&format!(
            "Lua.LuaEventManager.triggerEvent(OnNewGame, _, {})",
            obj(sq)
        ))
    }

    /// Single player without a live player: the spawn square and, with player creation on, a new player from the Lua
    /// descriptor.
    fn new_player(&mut self, h: &mut impl WorldInitHost) -> Result<(), String> {
        h.object("radio.ZomboidRadio.getInstance")?;
        h.object("radio.ZomboidRadio.getRecordedMedia")?;
        h.call("radio.media.RecordedMedia.handleLegacyListenedLines(null)")?;
        if h.int("characters.IsoPlayer.numPlayers")? == 0 {
            set_int(h, "characters.IsoPlayer.numPlayers", 1)?;
        }
        let xa = h.int("iso.IsoChunkMap.worldXa")?;
        let ya = h.int("iso.IsoChunkMap.worldYa")?;
        let za = h.int("iso.IsoChunkMap.worldZa")?;
        if client(h)? && !spawn_point(h)?.is_empty() {
            return Err(
                "not ported: IsoWorld.init's client spawn point without a player".to_string(),
            );
        }

        let sq = h.object(&format!("iso.IsoCell.getGridSquare({xa}, {ya}, {za})"))?;
        if h.flag("SystemDisabler.doPlayerCreation")? && !server(h)? {
            if sq
                && h.flag("iso.IsoGridSquare.isFree(false)")?
                && h.object("iso.IsoGridSquare.getRoom")?
            {
                h.object("iso.IsoGridSquare.getRoom")?;
                // a null free tile keeps the square
                h.object("iso.areas.IsoRoom.getFreeTile")?;
            }

            let mut player = false;
            if h.object("iso.IsoWorld.getLuaPlayerDesc")? {
                if client(h)? && h.flag("ServerOptions.safehouseAllowRespawn.getValue")? {
                    return Err("not ported: IsoWorld.init's safehouse respawn".to_string());
                }
                if !sq {
                    return Err(format!(
                        "java.lang.RuntimeException: can't create player at x,y,z={xa},{ya},{za} because the square is null"
                    ));
                }
                h.call("core.physics.WorldSimulation.create")?;
                h.object("iso.IsoWorld.getLuaPlayerDesc")?;
                square_xyz(h)?;
                h.call("new characters.IsoPlayer")?;
                if client(h)? {
                    let user = string_or_empty(h, "network.GameClient.username")?;
                    h.call(&format!("characters.IsoPlayer.setUsername({user})"))?;
                }
                h.call("characters.IsoPlayer.setDir(SE)")?;
                h.call("characters.IsoPlayer.sqlId=1")?;
                self.players[0] = true;
                h.call("characters.IsoPlayer.setInstance(_)")?;
                h.flag("iso.IsoCamera.setCameraCharacter(_)")?;
                player = true;
            }

            h.object("characters.IsoPlayer.getInstance")?;
            h.list("iso.IsoWorld.getLuaTraits")?;
            h.call("characters.IsoPlayer.applyTraits(_)")?;
            h.object("characters.IsoPlayer.getDescriptor")?;
            let profession = obj(h.object("characters.SurvivorDesc.getCharacterProfession")?);
            h.object(&format!(
                "characters.professions.CharacterProfessionDefinition.getCharacterProfessionDefinition({profession})"
            ))?;
            if h.flag("characters.professions.CharacterProfessionDefinition.hasGrantedRecipes")? {
                h.list("characters.IsoPlayer.getKnownRecipes")?;
                h.list("characters.professions.CharacterProfessionDefinition.getGrantedRecipes")?;
            }
            // the traits the Lua chose: none reach the host's list here
            h.list("iso.IsoWorld.getLuaTraits")?;

            if sq && h.object("iso.IsoGridSquare.getRoom")? {
                h.object("iso.IsoGridSquare.getRoom")?;
                h.call("iso.RoomDef.setExplored(true)")?;
                h.object("iso.IsoGridSquare.getRoom")?;
                h.call("iso.areas.IsoBuilding.setAllExplored(true)")?;
                h.object("iso.IsoGridSquare.getRoom")?;
                let building = obj(h.object("iso.areas.IsoRoom.getBuilding")?);
                h.call(&format!("iso.IsoWorld.setBasementAllExplored({building})"))?;
                if !server(h)? && !client(h)? {
                    let (x, y, z) = square_xyz(h)?;
                    h.call(&format!(
                        "popman.ZombiePopulationManager.playerSpawnedAt({x}, {y}, {z})"
                    ))?;
                }
            }
            if !client(h)? {
                h.object("core.Core.getInstance")?;
                h.call("core.Core.initPoisonousBerry")?;
                h.object("core.Core.getInstance")?;
                h.call("core.Core.initPoisonousMushroom")?;
            }
            h.call(&format!(
                "Lua.LuaEventManager.triggerEvent(OnNewGame, {}, {})",
                obj(player),
                obj(sq)
            ))?;
        }
        Ok(())
    }
}

/// `sqx.getX(), sqx.getY(), sqx.getZ()`.
fn square_xyz(h: &mut impl WorldInitHost) -> Result<(i32, i32, i32), String> {
    Ok((
        h.int("iso.IsoGridSquare.getX")?,
        h.int("iso.IsoGridSquare.getY")?,
        h.int("iso.IsoGridSquare.getZ")?,
    ))
}

fn script_errors(h: &mut impl WorldInitHost) -> Result<bool, String> {
    let debug = h.flag("core.Core.debug")?;
    h.flag(&format!(
        "scripting.ScriptManager.hasLoadErrors({})",
        !debug
    ))
}

/// `Integer.parseInt(s.trim())`.
fn parse_int(s: &str) -> Result<i32, String> {
    let t = java::trim(s);
    java::parse_int(t).ok_or_else(|| {
        format!(
            "java.lang.NumberFormatException: {}",
            java::number_format_message(t)
        )
    })
}

/// A static int array of length 4 read at `i`.
fn index(a: &[i32; PLAYERS], i: i32) -> Result<i32, String> {
    usize::try_from(i).ok().and_then(|u| a.get(u).copied()).ok_or_else(|| {
        format!("java.lang.ArrayIndexOutOfBoundsException: Index {i} out of bounds for length {PLAYERS}")
    })
}

/// Whether an `Err` is a Java exception a `catch (Exception)` takes (not a host failure such as `not ported`).
fn is_exception(e: &str) -> bool {
    !e.starts_with("not ported")
}
