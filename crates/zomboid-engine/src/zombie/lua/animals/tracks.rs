//! zombie.characters.animals.AnimalTracks and zombie.iso.objects.IsoAnimalTrack as Lua values, and the virtual animals
//! of the session (zombie.characters.animals.AnimalPopulationManager), which leave them.
//!
//! PLACEHOLDER: `glow` marks nothing on screen.
use std::collections::HashMap;
use std::rc::Rc;

use super::super::building::{add_object, save};
use super::super::exposed_doors::{as_player, map_object, player_arg, square_or_nil};
use super::super::exposed_inventory_item::item_arg;
use super::super::exposed_methods::{
    hash, int_arg, npe, ret, ret_bool, ret_int, ret_str, this, translator_get_text, ud, want_args,
};
use super::super::exposed_player::{square_object, square_xyz, IsoPlayerObject, MapObjectObject};
use super::super::exposed_sprites::with_sprites;
use super::super::exposer::{class_named, Fail, Imp, JavaStatics};
use super::super::floor_items::add_world_inventory_item;
use super::super::item_place::{loose_item, read_item};
use super::super::new_game_player::{create_item, perk_level};
use super::objects::{list, object_of};
use super::paths::SessionPaths;
use super::{draw, is_loaded, thrown, tick_of};
use crate::se::krka::kahlua::j2se::kahlua_table_impl::KahluaTableImpl;
use crate::se::krka::kahlua::vm::coroutine::FrameRef;
use crate::se::krka::kahlua::vm::kahlua_thread::KahluaThread;
use crate::se::krka::kahlua::vm::object::{JavaClass, Object, TableRef, Userdata};
use crate::zombie::characters::animals::animal_population::{
    AnimalPaths, AnimalPopulation, PopulationCx,
};
use crate::zombie::characters::animals::animal_tracks::AnimalTracks;
use crate::zombie::characters::animals::animal_tracks_definitions::{
    load_tracks_definitions, TracksDefs,
};
use crate::zombie::characters::animals::iso_animal::AnimalDefs;
use crate::zombie::characters::animals::live::ground::Square;
use crate::zombie::characters::animals::migration_group_definitions::{
    load_migrations_definitions, MigrationDefs,
};
use crate::zombie::iso::chunk_save::ClassSave;
use crate::zombie::iso::iso_object::{IsoObject, ObjectKind};
use crate::zombie::iso::objects::animal_objects::AnimalTrackSave;

const TRACKS: &str = "zombie.characters.animals.AnimalTracks";
const ISO_TRACK: &str = "zombie.iso.objects.IsoAnimalTrack";

/// The virtual animals and what their tracks became
#[derive(Default)]
pub struct Tracks {
    /// None outside a game, or while its meta grid is not there
    pub population: Option<AnimalPopulation>,
    pub defs: Option<TracksDefs>,
    pub migration: Option<MigrationDefs>,
    /// IsoWorld.getZoneGenerator; None when it could not start (said once)
    pub generator: Option<super::paths::ZoneGenerator>,
    /// `InventoryItem.animalTracks`, by the item's id
    items: HashMap<i32, Rc<AnimalTracks>>,
}

pub struct TrackObject(Rc<AnimalTracks>);

impl Userdata for TrackObject {
    fn class(&self) -> &'static JavaClass {
        class_named(TRACKS)
    }
    fn java_to_string(&self) -> String {
        format!("{TRACKS}@{:x}", hash(self))
    }
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
}

fn global_table(s: &Rc<JavaStatics>, name: &str) -> Result<Option<TableRef>, Fail> {
    KahluaTableImpl::rawget_table(&s.env()?, name).map_err(Fail::Lua)
}

/// AnimalTracksDefinitions.loadTracksDefinitions and MigrationGroupDefinitions.loadMigrationsDefinitions, once
fn ensure_defs(s: &Rc<JavaStatics>) -> Result<(), Fail> {
    if s.state.live_animals.tracks.borrow().defs.is_some() {
        return Ok(());
    }
    let defs = global_table(s, "AnimalTracksDefinitions")?;
    let defs = load_tracks_definitions(defs.as_ref()).map_err(thrown)?;
    let migration = global_table(s, "MigrationGroupDefinitions")?;
    let migration = load_migrations_definitions(migration.as_ref()).map_err(thrown)?;
    let mut tracks = s.state.live_animals.tracks.borrow_mut();
    tracks.defs = Some(defs);
    tracks.migration = Some(migration);
    Ok(())
}

/// Runs `f` with the virtual animals; None when there are none (no meta grid)
pub fn with_population<R>(
    s: &Rc<JavaStatics>,
    t: &mut KahluaThread,
    f: impl FnOnce(&mut AnimalPopulation, &mut PopulationCx) -> R,
) -> Result<Option<R>, Fail> {
    super::super::exposed_animals::ensure_loaded(s).map_err(thrown)?;
    ensure_defs(s)?;
    let tick = tick_of(s, t)?;
    let (track_chance, chance) = {
        let mut v = super::super::vehicles::Cx { s, t };
        let track_chance = v.sandbox_int("AnimalTrackChance")?;
        (track_chance, v.sandbox_int("AnimalPathChance")?)
    };
    let state = s.state.animals.borrow();
    let (Some(all), Some(genome)) = (&state.animal_defs, &state.genome) else {
        return Err(npe());
    };
    let mut tracks = s.state.live_animals.tracks.borrow_mut();
    let tracks = &mut *tracks;
    let (Some(population), Some(defs), Some(migration)) =
        (&mut tracks.population, &tracks.defs, &tracks.migration)
    else {
        return Ok(None);
    };
    let paths = tracks.generator.as_ref().map(|generator| SessionPaths {
        s,
        generator,
        chance,
    });
    let r = draw(s, |rand| {
        let mut cx = PopulationCx {
            rand,
            defs: AnimalDefs { defs: all, genome },
            migration,
            tracks: defs,
            env: tick.env,
            world_age_hours: tick.world_age_hours,
            thirty_fps_multiplier: tick.thirty_fps_multiplier,
            track_chance,
            paths: paths.as_ref().map(|p| p as &dyn AnimalPaths),
        };
        f(population, &mut cx)
    })?;
    let log = std::mem::take(&mut population.log);
    s.state.live_animals.trouble.borrow_mut().extend(log);
    Ok(Some(r))
}

fn with_defs<R>(s: &Rc<JavaStatics>, f: impl FnOnce(&TracksDefs) -> R) -> Result<R, Fail> {
    ensure_defs(s)?;
    let tracks = s.state.live_animals.tracks.borrow();
    tracks.defs.as_ref().map(f).ok_or_else(npe)
}

/// The player as the Rc the experience wants
fn owner(u: &Rc<dyn Userdata>) -> Result<Rc<IsoPlayerObject>, Fail> {
    as_player(u)?.inventory.owner.upgrade().ok_or_else(npe)
}

/// zombie.characters.animals.AnimalTracks.canFindTrack, with addTrackingExp
fn can_find_track(
    s: &Rc<JavaStatics>,
    t: &mut KahluaThread,
    track: &AnimalTracks,
    chr: Option<&Rc<dyn Userdata>>,
) -> Result<bool, Fail> {
    if track.added_to_world.get() {
        return Ok(true);
    }
    let Some(chr) = chr else { return Ok(false) };
    let p = owner(chr)?;
    let Some((x, y, _)) = super::super::world_click::current(&p) else {
        return Ok(false);
    };
    let tracking = perk_level(&p, "Tracking");
    let Some(chance) = with_defs(s, |d| track.find_chance(d, (x, y), tracking))? else {
        return Ok(false);
    };
    let found = draw(s, |r| r.next_bool(chance))?;
    let amount = if found {
        Some(draw(s, |r| r.next_float(7.0, 15.0))?)
    } else if draw(s, |r| r.next_bool(10))? {
        Some(draw(s, |r| r.next_float(2.0, 4.0))?)
    } else {
        None
    };
    if let Some(amount) = amount {
        super::super::exposed_xp::add_xp(s, t, &p, "Tracking", amount, true, false)?;
    }
    Ok(found)
}

/// zombie.characters.animals.AnimalTracks.addItemToWorld
fn add_item_to_world(
    s: &Rc<JavaStatics>,
    t: &mut KahluaThread,
    track: &Rc<AnimalTracks>,
) -> Result<(), Fail> {
    if track.added_to_world.replace(true) {
        return Ok(());
    }
    if !is_loaded(s, (track.x, track.y, 0))? {
        return Ok(());
    }
    let item = with_defs(s, |d| track.get_track_item(d))?;
    let Some(kind) = item.filter(|v| !v.is_empty()) else {
        return Ok(());
    };
    let item = create_item(s, t, &kind)?.ok_or_else(npe)?;
    let id = item.id;
    let item = loose_item(item)?;
    let at = draw(s, |r| (r.next_float(0.0, 0.5), r.next_float(0.0, 0.5)))?;
    let q = square_object(&s.state, track.x, track.y, 0);
    add_world_inventory_item(s, &q, &item, (at.0, at.1, 0.0))?;
    *track.item.borrow_mut() = Some(Object::Userdata(item));
    let mut tracks = s.state.live_animals.tracks.borrow_mut();
    tracks.items.insert(id, track.clone());
    Ok(())
}

/// zombie.iso.objects.IsoAnimalTrack(sq, sprite, track)
fn new_iso_track(
    s: &Rc<JavaStatics>,
    at: Square,
    sprite: &str,
    track: &AnimalTracks,
) -> Result<Rc<MapObjectObject>, Fail> {
    let object = with_sprites(s, |t| {
        let r = t.sprites.get_sprite(sprite);
        let mut o = IsoObject::new(ObjectKind::IsoAnimalTrack, Some(r));
        let all = save(&mut o);
        all.sprite_id = t.sprites.sprite(r).id;
        all.class = ClassSave::AnimalTrack(Box::new(AnimalTrackSave::of(track)));
        Ok(o)
    })?;
    let o = MapObjectObject::loose(at, ISO_TRACK);
    *o.loose.object.borrow_mut() = Some(Box::new(object));
    let u: Rc<dyn Userdata> = o.clone();
    let q = square_object(&s.state, at.0, at.1, at.2);
    add_object(s, &q, &u, -1, true)?;
    Ok(o)
}

/// zombie.characters.animals.AnimalTracks.addToWorld
fn add_to_world(s: &Rc<JavaStatics>, track: &AnimalTracks) -> Result<(), Fail> {
    if track.added_to_world.replace(true) {
        return Ok(());
    }
    let sprite = with_defs(s, |d| track.get_track_sprite(d))?;
    let area = track.world_area();
    let [x1, x2, y1, y2] = area.unwrap_or([track.x, track.x, track.y, track.y]);
    let mut added = 0;
    for x in x1..x2 + 1 {
        for y in y1..y2 + 1 {
            if !is_loaded(s, (x, y, 0))? {
                continue;
            }
            let Some(sprite) = &sprite else { continue };
            if area.is_none() || added == 0 || draw(s, |r| r.next_bool(6))? {
                added += 1;
                new_iso_track(s, (x, y, 0), sprite, track)?;
            }
        }
    }
    Ok(())
}

/// zombie.characters.animals.AnimalTracks.getAndFindNearestTracks
fn get_and_find_nearest_tracks(
    s: &Rc<JavaStatics>,
    t: &mut KahluaThread,
    chr: &Rc<dyn Userdata>,
) -> Result<Object, Fail> {
    let p = as_player(chr)?;
    let (x, y) = {
        let p = p.player.borrow();
        (p.character.moving.x as i32, p.character.moving.y as i32)
    };
    let radius = 20 + perk_level(p, "Tracking") * 2;
    if !is_loaded(s, (x, y, 0))? {
        return Ok(Object::Nil);
    }
    let near = with_population(s, t, |all, cx| all.get_nearest_tracks((x, y), radius, cx))?;
    let Some(near) = near.flatten() else {
        return Ok(Object::Nil);
    };
    for track in &near {
        if can_find_track(s, t, track, Some(chr))? {
            if with_defs(s, |d| track.is_item(d))? {
                add_item_to_world(s, t, track)?;
            } else {
                add_to_world(s, track)?;
            }
        }
    }
    let near = near.into_iter().map(|t| ud(Rc::new(TrackObject(t))));
    Ok(list(near.collect()))
}

/// `IsoGridSquare.getAnimalTrack`: the first IsoAnimalTrack
fn track_on(s: &Rc<JavaStatics>, at: Square) -> Result<Object, Fail> {
    let first = object_of(s, at, "IsoAnimalTrack")?;
    Ok(first.map_or(Object::Nil, Object::Userdata))
}

fn track(cf: &FrameRef) -> Result<Rc<AnimalTracks>, Fail> {
    let u = this::<TrackObject>(cf)?;
    let o = u.as_any().downcast_ref::<TrackObject>().ok_or_else(npe)?;
    Ok(o.0.clone())
}

fn track_method(name: &str) -> Option<Imp> {
    Some(match name {
        "getAnimalType" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            ret_str(cf, track(cf)?.animal_type.as_deref())
        },
        "getTrackType" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            ret_str(cf, track(cf)?.track_type.as_deref())
        },
        "getX" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            ret_int(cf, track(cf)?.x)
        },
        "getY" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            ret_int(cf, track(cf)?.y)
        },
        "getMinSkill" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            ret_int(cf, track(cf)?.min_skill)
        },
        "getDir" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let dir = track(cf)?.dir;
            let dir = dir.map(|d| s.field("zombie.iso.IsoDirections", d.name()));
            ret(cf, dir.unwrap_or(Object::Nil))
        },
        "getSquare" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let t = track(cf)?;
            let at = (t.x, t.y, 0);
            ret(cf, square_or_nil(s, is_loaded(s, at)?.then_some(at)))
        },
        "isAddedToWorld" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            ret_bool(cf, track(cf)?.added_to_world.get())
        },
        "setAddedToWorld" => |_, _, cf, n| {
            want_args(n, true, 1)?;
            let b = super::super::exposed_methods::bool_arg(cf, 1)?;
            track(cf)?.added_to_world.set(b);
            Ok(0)
        },
        "isItem" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let t = track(cf)?;
            ret_bool(cf, with_defs(s, |d| t.is_item(d))?)
        },
        "getItem" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            let item = track(cf)?.item.borrow().clone();
            ret(cf, item.unwrap_or(Object::Nil))
        },
        "getTrackItem" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let t = track(cf)?;
            ret_str(cf, with_defs(s, |d| t.get_track_item(d))?.as_deref())
        },
        "getTrackSprite" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let t = track(cf)?;
            ret_str(cf, with_defs(s, |d| t.get_track_sprite(d))?.as_deref())
        },
        "getTrackAge" => |s, _, cf, n| {
            want_args(n, true, 1)?;
            ret_str(cf, Some(&track(cf)?.get_track_age(super::now_millis(s))))
        },
        "getTrackAgeDays" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            ret_int(cf, track(cf)?.get_track_age_days(super::now_millis(s)))
        },
        "getTrackHours" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            ret_int(cf, track(cf)?.get_track_hours(super::now_millis(s)))
        },
        "getFreshnessString" => |s, _, cf, n| {
            want_args(n, true, 1)?;
            let level = int_arg(cf, 1)?;
            let key = track(cf)?.freshness_key(level, super::now_millis(s));
            let v = translator_get_text(s, key, &[])?;
            ret_str(cf, Some(&v))
        },
        "canFindTrack" => |s, t, cf, n| {
            want_args(n, true, 1)?;
            let (track, chr) = (track(cf)?, player_arg(cf, 1)?);
            let found = can_find_track(s, t, &track, chr.as_ref())?;
            ret_bool(cf, found)
        },
        "addItemToWorld" => |s, t, cf, n| {
            want_args(n, true, 0)?;
            let track = track(cf)?;
            add_item_to_world(s, t, &track)?;
            let item = track.item.borrow().clone();
            ret(cf, item.unwrap_or(Object::Nil))
        },
        "addToWorld" => |s, _, cf, n| {
            // the Lua of the game does not read the list it gives: all the tracks around, here
            want_args(n, true, 0)?;
            let track = track(cf)?;
            add_to_world(s, &track)?;
            ret(cf, all_iso_tracks(s, &track)?)
        },
        "getAllIsoTracks" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let track = track(cf)?;
            ret(cf, all_iso_tracks(s, &track)?)
        },
        "getIsoAnimalTrack" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let t = track(cf)?;
            let at = (t.x, t.y, 0);
            if !is_loaded(s, at)? {
                return ret(cf, Object::Nil);
            }
            ret(cf, track_on(s, at)?)
        },
        _ => return None,
    })
}

/// zombie.characters.animals.AnimalTracks.getAllIsoTracks: null for every square without one
fn all_iso_tracks(s: &Rc<JavaStatics>, track: &AnimalTracks) -> Result<Object, Fail> {
    if !is_loaded(s, (track.x, track.y, 0))? {
        return Ok(Object::Nil);
    }
    let mut all = Vec::new();
    for x in track.x - 5..track.x + 6 {
        for y in track.y - 5..track.y + 6 {
            if is_loaded(s, (x, y, 0))? {
                all.push(track_on(s, (x, y, 0))?);
            }
        }
    }
    Ok(list(all))
}

pub fn instance_method(class: &str, name: &str) -> Option<Imp> {
    Some(match (class, name) {
        (TRACKS, _) => return track_method(name),
        (ISO_TRACK, "getAnimalTracks") => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let u = this::<MapObjectObject>(cf)?;
            let saved = map_object(&u)?.with(s, |o, _| {
                Ok(match o.save.as_ref().map(|v| &v.class) {
                    Some(ClassSave::AnimalTrack(t)) => Some(t.tracks()),
                    _ => None,
                })
            })?;
            ret(
                cf,
                saved.map_or(Object::Nil, |t| ud(Rc::new(TrackObject(Rc::new(t))))),
            )
        },
        // the outline of the object is the drawing's, which has none for these
        (ISO_TRACK, "glow" | "stopGlow") => |_, _, cf, n| {
            want_args(n, true, 1)?;
            this::<MapObjectObject>(cf)?;
            player_arg(cf, 1)?;
            Ok(0)
        },
        ("zombie.iso.IsoGridSquare", "getAnimalTrack") => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let at = square_xyz(cf)?;
            ret(cf, track_on(s, at)?)
        },
        // InventoryItem.getAnimalTracks, on any class of item
        (_, "getAnimalTracks") if class.starts_with("zombie.inventory.") => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let id = read_item(&item_arg(cf, 0)?, |i| Ok(i.id))?;
            let track = s.state.live_animals.tracks.borrow().items.get(&id).cloned();
            ret(
                cf,
                track.map_or(Object::Nil, |t| ud(Rc::new(TrackObject(t)))),
            )
        },
        (_, "setAnimalTracks") if class.starts_with("zombie.inventory.") => |s, _, cf, n| {
            want_args(n, true, 1)?;
            let id = read_item(&item_arg(cf, 0)?, |i| Ok(i.id))?;
            let track = match cf.get(1) {
                Object::Userdata(u) => {
                    let t = u.as_any().downcast_ref::<TrackObject>();
                    t.map(|t| t.0.clone())
                }
                _ => None,
            };
            let mut tracks = s.state.live_animals.tracks.borrow_mut();
            match track {
                Some(t) => tracks.items.insert(id, t),
                None => tracks.items.remove(&id),
            };
            Ok(0)
        },
        _ => return None,
    })
}

pub fn static_method(class: &str, name: &str) -> Option<Imp> {
    Some(match (class, name) {
        (TRACKS, "getAndFindNearestTracks") => FIND,
        (TRACKS, "getNearestTracks") => |s, t, cf, n| {
            want_args(n, false, 3)?;
            let (x, y, r) = (int_arg(cf, 0)?, int_arg(cf, 1)?, int_arg(cf, 2)?);
            if !is_loaded(s, (x, y, 0))? {
                return ret(cf, Object::Nil);
            }
            let near = with_population(s, t, |all, cx| all.get_nearest_tracks((x, y), r, cx))?;
            let near = near.flatten().map(|near| {
                let near = near.into_iter().map(|t| ud(Rc::new(TrackObject(t))));
                list(near.collect())
            });
            ret(cf, near.unwrap_or(Object::Nil))
        },
        (TRACKS, "getTrackStr") => |s, _, cf, n| {
            want_args(n, false, 1)?;
            let kind = super::super::exposed_methods::string_arg_nn(cf, 0)?;
            let v = translator_get_text(s, &format!("IGUI_AnimalTracks_{kind}"), &[])?;
            ret_str(cf, Some(&v))
        },
        _ => return None,
    })
}

/// zombie.Lua.LuaManager.GlobalObject.getAndFindNearestTracks
const FIND: Imp = |s, t, cf, n| {
    want_args(n, false, 1)?;
    let chr = player_arg(cf, 0)?.ok_or_else(npe)?;
    let found = get_and_find_nearest_tracks(s, t, &chr)?;
    ret(cf, found)
};

/// The global functions this module owns.
pub fn global(name: &str) -> Option<Imp> {
    (name == "getAndFindNearestTracks").then_some(FIND)
}
