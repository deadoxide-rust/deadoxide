//! zombie.characters.animals.AnimalTracks: a sign an animal left on the map (footstep, dung, broken twigs...), kept by
//! the chunk of the virtual population until a hunter finds it.
use std::cell::{Cell, RefCell};
use std::rc::Rc;

use super::animal_gene::Rand;
use super::animal_tracks_definitions::{get_track_type, AnimalTracksType, TracksDefs};
use super::virtual_animal::VirtualAnimal;
use crate::java_nio::{read_string, write_string, ByteBuffer, ByteBufferWriter};
use crate::se::krka::kahlua::vm::object::Object;
use crate::zombie::core::math::pz_math;
use crate::zombie::iso::iso_directions::IsoDirections;

/// zombie.characters.animals.AnimalTracks
#[derive(Clone, Debug, Default)]
pub struct AnimalTracks {
    pub animal_type: Option<String>,
    pub added_time: i64,
    pub track_type: Option<String>,
    pub dir: Option<IsoDirections>,
    pub x: i32,
    pub y: i32,
    /// `minSkill`, which nothing writes
    pub min_skill: i32,
    pub added_to_world: Cell<bool>,
    /// The InventoryItem on the ground, for a track that is one
    pub item: RefCell<Option<Object>>,
}

/// `((GameTime.getInstance().getCalender().getTimeInMillis() - addedTime) / 60000L)` through a float
fn age_minutes(now_millis: i64, added_time: i64) -> i32 {
    pz_math::fastfloor((now_millis.wrapping_sub(added_time) / 60_000) as f32)
}

impl AnimalTracks {
    fn of(
        animal: &VirtualAnimal,
        (x, y): (i32, i32),
        track_type: Option<&Rc<AnimalTracksType>>,
        added_time: i64,
    ) -> Result<Self, String> {
        let t = track_type.ok_or("java.lang.NullPointerException: AnimalTracksType")?;
        let [fx, fy] = animal.forward_direction;
        Ok(AnimalTracks {
            animal_type: animal.migration_group.clone(),
            track_type: Some(t.type_.clone()),
            dir: t.need_dir.then(|| IsoDirections::from_angle_xy(fx, fy)),
            x,
            y,
            added_time,
            ..AnimalTracks::default()
        })
    }

    /// zombie.characters.animals.AnimalTracks.addAnimalTrack: up to two squares from the animal
    pub fn add_animal_track(
        animal: &VirtualAnimal,
        track_type: Option<&Rc<AnimalTracksType>>,
        now_millis: i64,
        rand: &mut Rand,
    ) -> Result<Self, String> {
        // a null type throws before the draws
        let mut track = AnimalTracks::of(animal, (0, 0), track_type, now_millis)?;
        let (x, y) = (animal.x as i32, animal.y as i32);
        track.x = rand.next_range(x - 2, x + 2);
        track.y = rand.next_range(y - 2, y + 2);
        Ok(track)
    }

    /// zombie.characters.animals.AnimalTracks.addAnimalTrackAtPos
    pub fn add_animal_track_at_pos(
        animal: &VirtualAnimal,
        at: (i32, i32),
        track_type: Option<&Rc<AnimalTracksType>>,
        now_millis: i64,
        time_minus: i64,
    ) -> Result<Self, String> {
        AnimalTracks::of(animal, at, track_type, now_millis.wrapping_sub(time_minus))
    }

    /// zombie.characters.animals.AnimalTracks.save
    pub fn save(&self, output: &mut ByteBufferWriter) {
        write_string(output, self.animal_type.as_deref());
        write_string(output, self.track_type.as_deref());
        output.put_int(self.x);
        output.put_int(self.y);
        match self.dir {
            Some(dir) => {
                output.put(1);
                output.put_int(dir.ordinal() as i32);
            }
            None => output.put(0),
        }
        output.put_long(self.added_time);
        output.put(i8::from(self.added_to_world.get()));
    }

    /// zombie.characters.animals.AnimalTracks.load
    pub fn load(input: &mut ByteBuffer) -> Result<Self, String> {
        let animal_type = Some(read_string(input)?);
        let track_type = Some(read_string(input)?);
        let (x, y) = (input.get_int()?, input.get_int()?);
        let dir = if input.get()? != 0 {
            Some(IsoDirections::from_index(input.get_int()?))
        } else {
            None
        };
        Ok(AnimalTracks {
            animal_type,
            track_type,
            x,
            y,
            dir,
            added_time: input.get_long()?,
            added_to_world: Cell::new(input.get()? != 0),
            ..AnimalTracks::default()
        })
    }

    /// The chance zombie.characters.animals.AnimalTracks.canFindTrack rolls (`Rand.NextBool` of it): `None` when the
    /// track cannot be found at all. `square` is the character's, `tracking` its level.
    pub fn find_chance(&self, defs: &TracksDefs, square: (i32, i32), tracking: i32) -> Option<i32> {
        let def = defs.get(self.animal_type.as_deref()?)?;
        let track = get_track_type(
            defs,
            self.animal_type.as_deref(),
            self.track_type.as_deref(),
        )?;
        if tracking < track.min_skill {
            return None;
        }
        let mut total = def
            .chance_to_find_track
            .wrapping_add(track.chance_to_find_track) as f32;
        total /= (tracking + 1) as f32 / 0.7;
        let mut dist = self.dist_to_proper(square);
        if dist < 20.0 {
            dist = (20.0 - dist) / 20.0;
            total /= dist + 2.0;
        }
        if dist < 4.0 {
            total /= 20.0;
        }
        Some(total as i32)
    }

    /// zombie.iso.IsoGridSquare.DistToProper(int, int) of the square: the Manhattan distance between the centres
    pub fn dist_to_proper(&self, (x, y): (i32, i32)) -> f32 {
        let (fx, fy) = (self.x as f32 + 0.5, self.y as f32 + 0.5);
        (x as f32 + 0.5 - fx).abs() + (y as f32 + 0.5 - fy).abs()
    }

    /// zombie.characters.animals.AnimalTracks.getTrackAge
    pub fn get_track_age(&self, now_millis: i64) -> String {
        format!("{} mins ago", age_minutes(now_millis, self.added_time))
    }

    /// zombie.characters.animals.AnimalTracks.getTrackAgeDays
    pub fn get_track_age_days(&self, now_millis: i64) -> i32 {
        age_minutes(now_millis, self.added_time) / 1440
    }

    /// zombie.characters.animals.AnimalTracks.getTrackHours
    pub fn get_track_hours(&self, now_millis: i64) -> i32 {
        age_minutes(now_millis, self.added_time) / 60
    }

    /// zombie.characters.animals.AnimalTracks.getTrackItem
    pub fn get_track_item(&self, defs: &TracksDefs) -> Option<String> {
        let track = get_track_type(
            defs,
            self.animal_type.as_deref(),
            self.track_type.as_deref(),
        )?;
        track.item.clone()
    }

    /// zombie.characters.animals.AnimalTracks.isItem
    pub fn is_item(&self, defs: &TracksDefs) -> bool {
        self.get_track_item(defs).is_some_and(|i| !i.is_empty())
    }

    /// zombie.characters.animals.AnimalTracks.getTrackSprite
    pub fn get_track_sprite(&self, defs: &TracksDefs) -> Option<String> {
        let track = get_track_type(
            defs,
            self.animal_type.as_deref(),
            self.track_type.as_deref(),
        )?;
        if let (Some(sprites), Some(dir)) = (&track.sprites, self.dir) {
            return sprites[dir.ordinal()].clone();
        }
        track.sprite.clone().filter(|s| !s.is_empty())
    }

    /// The translation key of zombie.characters.animals.AnimalTracks.getFreshnessString
    pub fn freshness_key(&self, tracking_level: i32, now_millis: i64) -> &'static str {
        let hour = self.get_track_hours(now_millis);
        if tracking_level > 6 {
            match hour {
                h if h < 12 => "IGUI_AnimalTracks_Time_12Hours",
                h if h < 24 => "IGUI_AnimalTracks_Time_24Hours",
                h if h < 48 => "IGUI_AnimalTracks_Time_2Days",
                h if h < 72 => "IGUI_AnimalTracks_Time_3Days",
                h if h < 96 => "IGUI_AnimalTracks_Time_4Days",
                _ => "IGUI_AnimalTracks_Time_5Days",
            }
        } else if tracking_level > 3 {
            match hour {
                h if h < 24 => "IGUI_AnimalTracks_Time_VeryRecent",
                h if h < 48 => "IGUI_AnimalTracks_Time_Recent",
                h if h < 72 => "IGUI_AnimalTracks_Time_SomeDays",
                _ => "IGUI_AnimalTracks_Time_Old",
            }
        } else {
            match hour {
                h if h < 24 => "IGUI_AnimalTracks_Time_Recent",
                h if h < 72 => "IGUI_AnimalTracks_Time_SomeDays",
                _ => "IGUI_AnimalTracks_Time_Old",
            }
        }
    }

    /// The squares zombie.characters.animals.AnimalTracks.addToWorld covers: x1, x2, y1, y2 (inclusive); a track without
    /// a direction is its own square only
    pub fn world_area(&self) -> Option<[i32; 4]> {
        use IsoDirections::*;
        let (dx, dy) = match self.dir? {
            N | S | W | E => (1, 5),
            NE | SE => (2, 4),
            NW | SW => (4, 2),
        };
        Some([self.x - dx, self.x + dx, self.y - dy, self.y + dy])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_track_round_trips() -> Result<(), String> {
        let track = AnimalTracks {
            animal_type: Some("deer".into()),
            track_type: Some("footstep".into()),
            dir: Some(IsoDirections::SW),
            x: 8000,
            y: -5,
            added_time: 123_456_789,
            added_to_world: Cell::new(true),
            ..AnimalTracks::default()
        };
        let mut w = ByteBufferWriter::new();
        track.save(&mut w);
        let mut input = ByteBuffer::wrap(w.bytes());
        let back = AnimalTracks::load(&mut input)?;
        assert_eq!(input.remaining(), 0);
        let mut again = ByteBufferWriter::new();
        back.save(&mut again);
        assert_eq!(w.bytes(), again.bytes());
        assert_eq!(
            (back.x, back.y, back.dir),
            (8000, -5, Some(IsoDirections::SW))
        );
        Ok(())
    }

    #[test]
    fn the_age_text_depends_on_the_skill() {
        let track = AnimalTracks::default();
        let day_and_a_half = 36 * 3_600_000;
        assert_eq!(track.get_track_hours(day_and_a_half), 36);
        assert_eq!(track.get_track_age_days(day_and_a_half), 1);
        let keys = [0, 4, 7].map(|level| track.freshness_key(level, day_and_a_half));
        assert_eq!(
            keys,
            [
                "IGUI_AnimalTracks_Time_SomeDays",
                "IGUI_AnimalTracks_Time_Recent",
                "IGUI_AnimalTracks_Time_2Days"
            ]
        );
    }
}
