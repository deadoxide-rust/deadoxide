//! zombie.characters.animals.AnimalTracksDefinitions: what each migration group leaves behind it
//! (`AnimalTracksDefinitions.lua`).
use std::rc::Rc;

use super::animal_definitions::{boolean, table};
use super::animal_gene::Rand;
use super::migration_group_definitions::{float_int, sub_table, trimmed};
use crate::java::{self, JavaHashMap};
use crate::se::krka::kahlua::j2se::kahlua_table_impl::KahluaTableImpl;
use crate::se::krka::kahlua::vm::object::{Object, TableRef};
use crate::zombie::iso::iso_directions::IsoDirections;

/// `AnimalTracksDefinitions.tracksDefinitions`
pub type TracksDefs = JavaHashMap<AnimalTracksDefinitions>;

/// zombie.characters.animals.AnimalTracksDefinitions
#[derive(Clone, Debug, Default, PartialEq)]
pub struct AnimalTracksDefinitions {
    pub type_: String,
    pub tracks: Option<JavaTracks>,
    pub track_chance: Option<JavaChances>,
    pub skill_to_identify: i32,
    pub track_type: Option<String>,
    pub chance_to_find_track: i32,
}

/// `HashMap<String, AnimalTracksType>` with its keys, compared by its entries
#[derive(Clone, Debug, Default)]
pub struct JavaTracks(pub JavaHashMap<Rc<AnimalTracksType>>);
/// `HashMap<String, Integer>`
#[derive(Clone, Debug, Default)]
pub struct JavaChances(pub JavaHashMap<i32>);

impl PartialEq for JavaTracks {
    fn eq(&self, o: &Self) -> bool {
        self.0.values().eq(o.0.values())
    }
}
impl PartialEq for JavaChances {
    fn eq(&self, o: &Self) -> bool {
        self.0.iter().eq(o.0.iter())
    }
}

/// zombie.characters.animals.AnimalTracksDefinitions.AnimalTracksType
#[derive(Clone, Debug, Default, PartialEq)]
pub struct AnimalTracksType {
    pub type_: String,
    pub name: Option<String>,
    pub need_dir: bool,
    pub sprite: Option<String>,
    pub action_type: Option<String>,
    pub chance_to_find_track: i32,
    pub min_skill: i32,
    pub chance_to_spawn: i32,
    pub item: Option<String>,
    /// `sprites`, null without a table: the last sprite written for each direction
    pub sprites: Option<[Option<String>; 8]>,
}

/// zombie.characters.animals.AnimalTracksDefinitions.loadTracksDefinitions: `definitions` is the global
/// `AnimalTracksDefinitions`
pub fn load_tracks_definitions(definitions: Option<&TableRef>) -> Result<TracksDefs, String> {
    let mut defs = TracksDefs::default();
    let Some(definitions) = definitions else {
        return Ok(defs);
    };
    let list = sub_table(definitions, "animallist")?;
    let list = list.ok_or("java.lang.NullPointerException: AnimalTracksDefinitions.animallist")?;
    for (key, value) in KahluaTableImpl::iterate_snapshot(&list) {
        let mut def = AnimalTracksDefinitions {
            type_: key.java_to_string(),
            ..AnimalTracksDefinitions::default()
        };
        for (key, value) in KahluaTableImpl::iterate_snapshot(table(&value)?) {
            let value_str = trimmed(&value);
            match java::to_lower_case(&key.java_to_string()).as_str() {
                "skilltoidentify" => def.skill_to_identify = float_int(&value_str)?,
                "chancetofindtrack" => def.chance_to_find_track = float_int(&value_str)?,
                "tracktype" => def.track_type = Some(value_str),
                "tracks" => def.tracks = Some(load_tracks(&value)?),
                "trackchance" => def.track_chance = Some(load_track_chance(&value)?),
                _ => {}
            }
        }
        defs.put(def.type_.clone(), def);
    }
    Ok(defs)
}

/// zombie.characters.animals.AnimalTracksDefinitions.loadTrackChance
fn load_track_chance(track_def: &Object) -> Result<JavaChances, String> {
    let mut chances = JavaChances::default();
    for (key, value) in KahluaTableImpl::iterate_snapshot(table(track_def)?) {
        chances.0.put(trimmed(&key), float_int(&trimmed(&value))?);
    }
    Ok(chances)
}

/// zombie.characters.animals.AnimalTracksDefinitions.loadTracks
fn load_tracks(track_def: &Object) -> Result<JavaTracks, String> {
    let mut tracks = JavaTracks::default();
    for (key, value) in KahluaTableImpl::iterate_snapshot(table(track_def)?) {
        let mut def = AnimalTracksType {
            type_: key.java_to_string(),
            ..AnimalTracksType::default()
        };
        for (key, value) in KahluaTableImpl::iterate_snapshot(table(&value)?) {
            let value_str = trimmed(&value);
            match java::to_lower_case(&key.java_to_string()).as_str() {
                "name" => def.name = Some(value_str),
                "sprite" => def.sprite = Some(value_str),
                "actiontype" => def.action_type = Some(value_str),
                "chancetofindtrack" => def.chance_to_find_track = float_int(&value_str)?,
                "chancetospawn" => def.chance_to_spawn = float_int(&value_str)?,
                "minskill" => def.min_skill = float_int(&value_str)?,
                "needdir" => def.need_dir = boolean(&value_str),
                "item" => def.item = Some(value_str),
                "sprites" => def.sprites = Some(load_sprites(&value)?),
                _ => {}
            }
        }
        tracks.0.put(def.type_.clone(), Rc::new(def));
    }
    Ok(tracks)
}

/// zombie.characters.animals.AnimalTracksDefinitions.AnimalTracksType.loadSprites
fn load_sprites(track_def: &Object) -> Result<[Option<String>; 8], String> {
    let mut sprites: [Option<String>; 8] = Default::default();
    for (key, value) in KahluaTableImpl::iterate_snapshot(table(track_def)?) {
        let key = trimmed(&key);
        let dir = IsoDirections::from_string(&key);
        let dir = dir.ok_or_else(|| {
            format!("java.lang.IllegalArgumentException: No enum constant zombie.iso.IsoDirections.{key}")
        })?;
        sprites[dir.ordinal()] = Some(trimmed(&value));
    }
    Ok(sprites)
}

/// zombie.characters.animals.AnimalTracksDefinitions.getTrackType
pub fn get_track_type(
    defs: &TracksDefs,
    animal: Option<&str>,
    kind: Option<&str>,
) -> Option<Rc<AnimalTracksType>> {
    let def = defs.get(animal?)?;
    def.tracks.as_ref()?.0.get(kind?).cloned()
}

/// zombie.characters.animals.AnimalTracksDefinitions.getRandomTrack: `sandbox` is the option AnimalTrackChance
pub fn get_random_track(
    defs: &TracksDefs,
    animal_type: Option<&str>,
    action: &str,
    sandbox: i32,
    rand: &mut Rand,
) -> Result<Option<Rc<AnimalTracksType>>, String> {
    if sandbox == 1 {
        return Ok(None);
    }
    let Some(def) = animal_type.and_then(|t| defs.get(t)) else {
        return Ok(None);
    };
    let chance = def.track_chance.as_ref().and_then(|c| c.0.get(action));
    let chance =
        *chance.ok_or("java.lang.NullPointerException: AnimalTracksDefinitions.trackChance")?;
    let chance_mod = match sandbox {
        2 => 500,
        3 => 300,
        4 => 150,
        5 => 50,
        _ => 15,
    };
    if !rand.next_bool(chance.wrapping_mul(chance_mod)) {
        return Ok(None);
    }
    let all = def.tracks.as_ref();
    let all = all.ok_or("java.lang.NullPointerException: AnimalTracksDefinitions.tracks")?;
    let mut total_chance = 0i32;
    let mut list = Vec::new();
    for track in all.0.values() {
        let kind = track.action_type.as_deref();
        let kind = kind.ok_or("java.lang.NullPointerException: AnimalTracksType.actionType")?;
        if java::equals_ignore_case(kind, action) {
            list.push(track);
            total_chance = total_chance.wrapping_add(track.chance_to_spawn);
        }
    }
    let roll = rand.next(total_chance);
    let mut chance_index = 0;
    for track in list {
        if track.chance_to_spawn + chance_index >= roll {
            return Ok(Some(track.clone()));
        }
        chance_index += track.chance_to_spawn;
    }
    Ok(None)
}
