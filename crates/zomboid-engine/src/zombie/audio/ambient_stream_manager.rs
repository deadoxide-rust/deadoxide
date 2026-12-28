//! zombie.AmbientStreamManager with its global parameters (`zombie.audio.parameters`): the ambience of the world, one event that
//! never ends and hears the weather, the hour, the zones around and the room.
use crate::fmod::fmod::fmod_sound_emitter::{ParameterId, ParameterListId};
use crate::zombie::audio::ambient_walls::{own_emitter, AmbientWorld, FloodFill};
use crate::zombie::audio::audio_system::{AudioSystem, EmitterId};
use crate::zombie::iso::iso_meta_grid::{IsoMetaGrid, RoomRef};
use crate::zombie::iso::sprite_details::iso_flag_type::IsoFlagType as F;
use crate::zombie::iso::zones::zone::Zone;

/// zombie.audio.parameters.ParameterRoomTypeEx.RoomType: the names in the order of their labels.
#[rustfmt::skip]
const ROOM_TYPES: [&str; 266] = [
    "Generic", "AbandonedGrainmill", "Airport", "AirstripOffice", "AnimalsanctuaryKennels", "AnimalsanctuaryMain", "AnimalShelter", "ApartmentBuilding", "Arena01Derby", "Arena02Stables", "Arena04Publicbathroom", "Arena07Offices", "Arena08Changerooms", "Arena10Broadcasting", "Arena12Baseball", "Arena13Indoors", "Bakery", "Bank", "BarWood", "BarStone", "Bargnclothes", "Barn", "BasementApartmnetBuilding", "BasementBank", "BasementBar", "BasementDestroyedBuilding", "BasementChurch", "BasementColdwarBunker", "BasementConstruction01Factory", "BasementDetentionCentre", "BasementFactoryAbandoned", "BasementFirestation", "BasementGas", "BasementGeneralstore", "BasementGovernmentSecret", "BasementGunclub", "BasementHouse", "BasementHouseEastereggSpiffo", "BasementIndustrialMedium", "BasementOffices", "BasementPaddlewheeler", "BasementPlaza", "BasementPolice", "BasementRestaurant", "BasementSchool", "BasementStorefront", "Bedandbreakfast", "Boatclub", "Boathouse", "Bookstore", "Bowlingalley", "Brewery", "BrownbrickTownhouse", "BuildingDestroyed", "Busshelter", "Cabin", "CabinAbandoned", "Cardealership", "Carsupplystore", "Cattleauction", "Cattlelot", "Changerooms", "Church", "ChurchAbandoned", "ChurchBurnt", "CivilianMedia", "CivilianTent", "Cleaningservices", "Clothesstore", "Coffeeshop", "CaldwarBunker", "CommunityCentre", "ConvenienceStoreBurnt", "ConventionHall", "Cornerstore", "Countryclub", "CountryclubGolfcarts", "CountryclubMaintenance", "CountryclubMechanic", "CountryclubClubhouse", "CountryclubChangerooms", "CountryclubSauna", "CountryclubSnackbar", "CountryclubGuardbooth", "Departmentstore", "Depository", "Detentioncenter", "Diner", "Distillery", "Dock", "Emptystore", "Factory", "FarmStorage", "Farmhouse", "Farmhousing", "Farmstore", "Firestation", "Fishbait", "Fitnesscenter", "Freight", "Funeralhome", "Furniturestore", "Gallery", "GarageBurnt", "Garage", "Garagestorage", "Gardenstore", "Gas", "GasBurnt", "Gatehouse", "Generalstore", "Government", "Greenhouse", "Grocery", "Groundskeeper", "Guardbooth", "Gunclub", "Gym", "Hairdresser", "Hanger", "Hayshipping", "HighriseMgCenter", "HorseridingCentre", "Hospital", "Hotel", "HouseAbandoned", "HouseBurnt", "HouseCountry", "HouseDestroyed", "HouseGarage", "HouseGarageDamaged", "HouseLake", "HouseLarge", "HouseMedium", "HouseMediumDamaged", "HouseSmall", "HouseSmallDamaged", "HouseSuburb", "HouseSuburbGarage", "HouseTrapper", "IndustrialWarehouse", "IndustryDorm", "Kicthenshowroom", "Lakehouse", "Lasertag", "Laundromat", "LaundromatBurnt", "Library", "LibraryBurnt", "Liquorstore", "Lofts", "Mall", "Mansion", "Mausoleum", "Mechanic", "Medical", "MilitaryApartments", "MilitaryBorder", "MilitaryCommunications", "MilitaryHouse", "MilitaryTent", "MilitaryTower", "MilitaryTownhouse", "MilitaryTrailer", "Motel", "MotelDestroyed", "Movierental", "MusicfestivalTower", "MusicfestivalTrailer", "Musicstore", "Nursinghome", "Offices", "Officesupplies", "Optometrist", "Outhouse", "Paddlewheeler", "Paintshop", "ParkTreehouse", "ParkRestrooms", "ParkPlayhouse", "Pawnshop", "Paybooth", "Pharmacy", "Photobooth", "Pizzawhirled", "PizaawhirledBurnt", "Plaza", "PlazaBurnt", "Police", "PoliceBurnt", "Portacabin", "Post", "Prison", "PrisonGuardbooth", "PrisonGuardtower", "Publicwashroom", "RadioTowerHouse", "RadioTowerStation", "Radiostation", "Rangerstation", "Reccenter", "Recordingstudio", "RedbrickTownhouse", "Refinery", "Resort", "ResortCabin", "RestareaBathrooms", "Restaurant", "Rollerrink", "Sanatorium", "School", "SchoolColege", "SchoolDorms", "ScrapyardGarage", "Security", "Shack", "Shed", "Shelter", "Shootingrange", "ShopCamping", "ShopHunting", "Singleapartment", "Slaughterhouse", "Spa", "Speedway", "Sportstore", "Stables", "StoreAbandoned", "Storefront", "Summercamp", "Taxi", "TaxiGarage", "Theatre", "Thermalpowerstation", "Tobaccostore", "Tollbooth", "Toolstore", "Tornadoshelter", "Townhouse", "Trailer", "TrailerBurnt", "TrailerNice", "TrailerOffice", "Traincar", "Trainstation", "TrainstationAbadoned", "Trainyard", "TrainyardOffice", "Transportcompany", "Treehouse", "Truck", "Tvstudio", "Vetrenarian", "WadsworthBasemenet", "Warehousestorage", "WaterpurificationCheckpoint", "WaterpurificationMainBuilding", "WaterpurificationOffice", "Weddingstore", "Weldingshop", "Westpointcaboose", "Wildwestoffice", "WoodCabin", "WreckingyardOffice", "Zippee", "Victorian",
];

/// What the weather, the clock and the listener say to the ambience. The defaults are the values of a world without them.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct AmbientFacts {
    pub fog: f32,
    pub rain: f32,
    pub snow: f32,
    /// ErosionSeason.getSeason of the current day, with its dawn and dusk; none before the first day
    pub season: Option<(i32, f32, f32)>,
    pub thunder_storm: bool,
    pub tropical_storm: bool,
    pub blizzard: bool,
    pub temperature: f32,
    pub time_of_day: f32,
    pub wind: f32,
    pub streamer_mode: bool,
    /// ParameterCameraZoom: the place of the zoom between the nearest and the farthest
    pub camera_zoom: f32,
    pub hydro_power: bool,
    pub water_supply: bool,
    pub panic: f32,
    pub hard_of_hearing: bool,
    pub deaf: bool,
    pub in_vehicle: bool,
    pub x: f32,
    pub y: f32,
    pub z: f32,
    pub square: Option<(i32, i32, i32)>,
}

/// zombie.audio.parameters.ParameterSeason
fn season(f: &AmbientFacts) -> f32 {
    match f.season {
        None | Some((1, ..)) => 0.0,
        Some((4, ..)) => 2.0,
        Some((5, ..)) => 3.0,
        Some(_) => 1.0,
    }
}

/// zombie.audio.parameters.ParameterStorm
fn storm(f: &AmbientFacts) -> f32 {
    if f.thunder_storm {
        1.0
    } else if f.tropical_storm {
        2.0
    } else if f.blizzard {
        3.0
    } else {
        0.0
    }
}

/// zombie.audio.parameters.ParameterTimeOfDay
fn time_of_day(f: &AmbientFacts) -> f32 {
    let Some((_, dawn, dusk)) = f.season else {
        return 1.0;
    };
    let t = f.time_of_day;
    let within = |a: f32, b: f32| t >= a && t < b;
    if within(dawn - 1.0, dawn + 1.0) {
        0.0
    } else if within(dawn + 1.0, dawn + 2.0) {
        1.0
    } else if within(dawn + 2.0, dusk - 2.0) {
        2.0
    } else if within(dusk - 2.0, dusk - 1.0) {
        3.0
    } else if within(dusk - 1.0, dusk + 1.0) {
        4.0
    } else {
        5.0
    }
}

const ZONES: [(&str, &str); 7] = [
    ("ZoneDeepForest", "DeepForest"),
    ("ZoneFarm", "Farm"),
    ("ZoneForest", "Forest"),
    ("ZoneNav", "Nav"),
    ("ZoneVegetation", "Vegitation"),
    ("ZoneTown", "TownZone"),
    ("ZoneTrailerPark", "TrailerPark"),
];

/// zombie.audio.parameters.ParameterZone.zoneMatches
fn zone_matches(wanted: &str, zone: &str) -> bool {
    if wanted == "Forest" && !zone.eq_ignore_ascii_case("DeepForest") && zone.ends_with("Forest") {
        return true;
    }
    wanted == "Farm" && zone.eq_ignore_ascii_case("FarmLand") || wanted.eq_ignore_ascii_case(zone)
}

/// zombie.audio.parameters.ParameterZone.calculateCurrentValue over the zones that meet the 80x80 tiles around (x, y)
fn zone_distance(near: &mut [Zone], wanted: &str, x: f32, y: f32) -> f32 {
    let (xi, yi) = (x.floor() as i32, y.floor() as i32);
    let mut closest = f32::MAX;
    for zone in near {
        if !zone_matches(wanted, zone.type_.as_deref().unwrap_or("")) {
            continue;
        }
        if zone.contains(xi, yi, 0) {
            return 0.0;
        }
        let (w, h) = (zone.w as f32, zone.h as f32);
        let dx = ((x - (zone.x as f32 + w / 2.0)).abs() - w / 2.0).max(0.0);
        let dy = ((y - (zone.y as f32 + h / 2.0)).abs() - h / 2.0).max(0.0);
        closest = closest.min(dx * dx + dy * dy);
    }
    closest.sqrt().clamp(0.0, 40.0).trunc()
}

/// `IsoMetaGrid.getZonesIntersecting(xi - 40, yi - 40, 0, 80, 80)`
fn zones_near(meta: &IsoMetaGrid, xi: i32, yi: i32) -> Vec<Zone> {
    let mut seen = Vec::new();
    for cy in (yi - 40).div_euclid(8)..=(yi + 40).div_euclid(8) {
        for cx in (xi - 40).div_euclid(8)..=(xi + 40).div_euclid(8) {
            let Some(chunk) = meta.get_chunk_data_from_tile(cx * 8, cy * 8) else {
                continue;
            };
            for &r in chunk.zones() {
                if !seen.contains(&r) {
                    seen.push(r);
                }
            }
        }
    }
    let mut zones: Vec<Zone> = seen
        .iter()
        .map(|r| meta.zones[r.0 as usize].clone())
        .collect();
    zones.retain_mut(|z| z.intersects(xi - 40, yi - 40, 0, 80, 80));
    zones
}

/// zombie.iso.NearestWalls.ClosestWallDistance: the walls of the row and the column of the square, within its chunk and
/// three more on each side.
pub fn closest_wall_distance(w: &AmbientWorld, (x, y, z): (i32, i32, i32), exterior: bool) -> i32 {
    let is_wall = |x: i32, y: i32, north: bool| {
        let Some(s) = w.square(x, y, z) else {
            return false;
        };
        let (flags, beside) = if north {
            ([F::WallN, F::DoorWallN, F::WallNW, F::WindowN], (x, y - 1))
        } else {
            ([F::WallW, F::DoorWallW, F::WallNW, F::WindowW], (x - 1, y))
        };
        flags.iter().any(|&f| s.has(f))
            && (!exterior
                || w.square(beside.0, beside.1, z)
                    .is_some_and(|b| s.room.is_some() != b.room.is_some()))
    };
    let (cx, cy) = (x.div_euclid(8) * 8, y.div_euclid(8) * 8);
    let west = (cx - 24..=x).rev().find(|&i| is_wall(i, y, false));
    let east = (x + 1..cx + 32).find(|&i| is_wall(i, y, false));
    let north = (cy - 24..=y).rev().find(|&i| is_wall(x, i, true));
    let south = (y + 1..cy + 32).find(|&i| is_wall(x, i, true));
    let sides = [
        west.map(|i| x - i),
        east.map(|i| i - x - 1),
        north.map(|i| y - i),
        south.map(|i| i - y - 1),
    ];
    let nearest = || sides.iter().flatten().copied().min().unwrap_or(127);
    if exterior {
        return nearest();
    }
    let across = [west.zip(east), north.zip(south)];
    if let Some(d) = across.iter().flatten().map(|(a, b)| b - a).min() {
        return d;
    }
    // `square.isOutside()`: the exterior flag of the floor
    if w.square(x, y, z).is_some_and(|s| s.has(F::exterior)) {
        nearest()
    } else {
        127
    }
}

/// zombie.audio.parameters.ParameterRoomTypeEx.getRoomType
fn room_type(meta: &IsoMetaGrid, current: Option<RoomRef>, x: f32, y: f32) -> usize {
    let Some(current) = current else { return 0 };
    let building = meta.room(current).building;
    if building.is_none() {
        return 0;
    }
    let level = meta.room(current).level;
    let label = |name: Option<&str>| {
        name.and_then(|n| ROOM_TYPES.iter().position(|t| t.eq_ignore_ascii_case(n)))
            .unwrap_or(0)
    };
    let (cx, cy) = ((x / 256.0).floor() as i32, (y / 256.0).floor() as i32);
    for dy in -1..=1 {
        for dx in -1..=1 {
            let Some(cell) = meta.get_cell_data(cx + dx, cy + dy) else {
                continue;
            };
            let mut whole: Option<&crate::zombie::iso::zones::room_tone::RoomTone> = None;
            for tone in &cell.room_tones {
                let Some(room) = meta.get_room_at(tone.x, tone.y, tone.z) else {
                    continue;
                };
                if room == current {
                    return label(tone.enum_value.as_deref());
                }
                if tone.entire_building
                    && meta.room(room).building == building
                    && whole.is_none_or(|b| level < b.z && level >= tone.z)
                {
                    whole = Some(tone);
                }
            }
            if let Some(t) = whole {
                return label(t.enum_value.as_deref());
            }
        }
    }
    0
}

/// What the player's tile fixes until he leaves it.
#[derive(Default)]
struct TileFacts {
    tile: Option<(i32, i32, i32)>,
    zones: Vec<Zone>,
    water_side: f32,
    room_type: usize,
    walls: (f32, f32),
}

/// zombie.audio.parameters.ParameterZoneWaterSide.calculate: the nearest chunk that is all water
fn water_side(w: &AmbientWorld, x: f32, y: f32) -> f32 {
    let (cx, cy) = ((x / 8.0).floor() as i32, (y / 8.0).floor() as i32);
    let mut closest = f32::MAX;
    for wy in cy - 6..=cy + 6 {
        for wx in cx - 6..=cx + 6 {
            let d = (x - (wx as f32 * 8.0 + 4.0)).powi(2) + (y - (wy as f32 * 8.0 + 4.0)).powi(2);
            let water = |i: i32| {
                w.square(wx * 8 + i % 8, wy * 8 + i / 8, 0)
                    .is_some_and(|s| {
                        s.objects.iter().filter_map(|o| o.sprite).any(|sp| {
                            let sprite = w.sprites.sprite(sp);
                            sprite.properties.has(F::water)
                        })
                    })
            };
            if d < closest && (0..64).all(water) {
                closest = d;
            }
        }
    }
    let d = closest.sqrt().clamp(0.0, 40.0).trunc();
    if d < 40.0 {
        (d - 4.0).clamp(0.0, 40.0)
    } else {
        d
    }
}

/// zombie.AmbientStreamManager: `worldAmbienceEmitter` and the parameters `update` sets.
#[derive(Default)]
pub struct AmbientStreamManager {
    parameters: Option<(ParameterListId, Vec<ParameterId>)>,
    emitter: Option<EmitterId>,
    instance: i64,
    pub flood_fill: FloodFill,
    inside: f32,
    tile: TileFacts,
}

impl AmbientStreamManager {
    /// AmbientStreamManager.isParameterInsideTrue
    pub fn is_parameter_inside_true(&self) -> bool {
        self.inside > 0.0
    }

    /// The global parameters in the order AmbientStreamManager.update sets them
    pub fn values(&mut self, w: &AmbientWorld, f: &AmbientFacts) -> Vec<(&'static str, f32)> {
        let (x, y) = (f.x, f.y);
        let (xi, yi) = (x.floor() as i32, y.floor() as i32);
        let tile = f.square.unwrap_or((xi, yi, f.z.floor() as i32));
        if self.tile.tile != Some(tile) {
            let walls = |exterior| {
                f.square
                    .filter(|&(x, y, z)| w.square(x, y, z).is_some())
                    .map_or(127, |s| closest_wall_distance(w, s, exterior)) as f32
            };
            let room = w.meta.get_room_at(tile.0, tile.1, tile.2);
            self.tile = TileFacts {
                tile: Some(tile),
                zones: zones_near(w.meta, xi, yi),
                water_side: water_side(w, x, y),
                room_type: room_type(w.meta, room, x, y),
                walls: (walls(false), walls(true)),
            };
        }
        self.inside = self.flood_fill.parameter_inside(w, f.square, f.in_vehicle);
        let room = w.meta.get_room_at(tile.0, tile.1, tile.2);
        let flag = |b: bool| f32::from(u8::from(b));
        let mut out = vec![
            ("FogIntensity", f.fog),
            ("RainIntensity", f.rain),
            ("Season", season(f)),
            ("SnowIntensity", f.snow),
            ("Storm", storm(f)),
            ("StreamerMode", flag(f.streamer_mode)),
            ("Temperature", (f.temperature * 100.0).trunc() / 100.0),
            ("TimeOfDay", time_of_day(f)),
            // ParameterWeatherEvent.event is final: None
            ("WeatherEvent", 0.0),
            ("WindIntensity", (f.wind * 1000.0).trunc() / 1000.0),
        ];
        for (name, wanted) in ZONES {
            out.push((name, zone_distance(&mut self.tile.zones, wanted, x, y)));
        }
        out.extend([
            ("ZoneWaterSide", self.tile.water_side),
            ("CameraZoom", f.camera_zoom),
            ("CharacterElevation", f.z),
            ("ClosestWallDistance", self.tile.walls.0),
            ("ClosestExteriorWallDistance", self.tile.walls.1),
            ("HardOfHearing", flag(f.hard_of_hearing)),
            ("Inside", self.inside),
            ("MoodlePanic", f.panic),
            ("Electricity", flag(f.hydro_power)),
            ("RoomSize", room.map_or(0, |r| w.meta.room(r).area) as f32),
            ("RoomTypeEx", self.tile.room_type as f32),
            ("Water", flag(f.water_supply)),
        ]);
        out
    }

    /// AmbientStreamManager.update: the parameters, then updateWorldAmbiance
    pub fn update(
        &mut self,
        a: &mut AudioSystem,
        values: &[(&'static str, f32)],
        f: &AmbientFacts,
    ) {
        if f.square.is_none() {
            return;
        }
        let (list, parameters) = self.parameters.get_or_insert_with(|| {
            let list = a.core.new_parameter_list();
            let new = |(name, _): &(&str, f32)| {
                let p = a.core.new_global_parameter(name);
                a.core.list_add(list, p);
                p
            };
            (list, values.iter().map(new).collect())
        });
        for (&p, (_, v)) in parameters.iter().zip(values) {
            a.core.parameters[p].next = *v;
        }
        a.core.list_update(*list);
        if f.deaf {
            self.stop_world_ambiance(a);
            return;
        }
        let id = *self.emitter.get_or_insert_with(|| own_emitter(a));
        let (e, core) = a.emitter(id);
        e.set_pos(f.x, f.y, 0.0);
        if self.instance == 0 || !e.is_playing(self.instance) {
            self.instance = e.play_sound(core, "WorldAmbiance");
            e.set_volume(self.instance, 1.0);
        }
        e.tick(core);
    }

    /// AmbientStreamManager.stopWorldAmbiance
    pub fn stop_world_ambiance(&mut self, a: &mut AudioSystem) {
        if let Some(id) = self.emitter.take() {
            let (e, core) = a.emitter(id);
            e.stop_all(core);
            a.drop_emitter(id);
        }
        self.instance = 0;
        self.tile = TileFacts::default();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn forest_zones_are_told_apart() {
        assert!(zone_matches("Forest", "BirchForest") && !zone_matches("Forest", "DeepForest"));
        assert!(zone_matches("DeepForest", "deepforest") && zone_matches("Farm", "FarmLand"));
        assert!(!zone_matches("TownZone", "Farm"));
    }
}
