//! What the objects of the animals save after `IsoObject.save`: zombie.iso.objects.IsoFeedingTrough, IsoHutch and
//! IsoAnimalTrack (zombie.iso.IsoButcherHook saves nothing of its own). The animals and the eggs of a hutch stay the
//! bytes they were read from until the live animals take them (`LiveAnimals::load_hutch`): reading them needs the
//! animal definitions, which the chunk loader does not have.
use crate::java_nio::{read_string, write_string, ByteBuffer, ByteBufferWriter};
use crate::zombie::characters::animals::animal_tracks::AnimalTracks;
use crate::zombie::characters::animals::iso_animal::skip_saved_layer;
use crate::zombie::iso::iso_directions::IsoDirections;

/// The fields zombie.iso.objects.IsoFeedingTrough.save writes
#[derive(Clone, Debug, Default, PartialEq)]
pub struct FeedingTroughSave {
    /// `feedingTypes`, a HashMap: kept in the order of the file
    pub feeding_types: Vec<(String, f32)>,
    pub water: f32,
    pub linked_x: i32,
    pub linked_y: i32,
    pub north: bool,
}

impl FeedingTroughSave {
    /// zombie.iso.objects.IsoFeedingTrough.isSlave
    pub fn is_slave(&self) -> bool {
        self.linked_x > 0 && self.linked_y > 0
    }
    /// zombie.iso.objects.IsoFeedingTrough.load, after `super.load`
    pub fn load(b: &mut ByteBuffer) -> Result<Self, String> {
        let mut v = FeedingTroughSave::default();
        for _ in 0..b.get_int()? {
            v.feeding_types.push((read_string(b)?, b.get_float()?));
        }
        v.water = b.get_float()?;
        if b.get()? != 0 {
            v.linked_x = b.get_int()?;
            v.linked_y = b.get_int()?;
        }
        v.north = b.get()? != 0;
        Ok(v)
    }
    /// zombie.iso.objects.IsoFeedingTrough.save, after `super.save`
    pub fn save(&self, w: &mut ByteBufferWriter) {
        w.put_int(self.feeding_types.len() as i32);
        for (kind, amount) in &self.feeding_types {
            write_string(w, Some(kind));
            w.put_float(*amount);
        }
        w.put_float(self.water);
        if self.is_slave() {
            w.put(1);
            w.put_int(self.linked_x);
            w.put_int(self.linked_y);
        } else {
            w.put(0);
        }
        w.put(i8::from(self.north));
    }
}

/// zombie.characters.animals.AnimalTracks as zombie.iso.objects.IsoAnimalTrack.save writes them
#[derive(Clone, Debug, Default, PartialEq)]
pub struct AnimalTrackSave {
    pub animal_type: Option<String>,
    pub track_type: Option<String>,
    pub x: i32,
    pub y: i32,
    pub dir: Option<IsoDirections>,
    pub added_time: i64,
    pub added_to_world: bool,
}

impl AnimalTrackSave {
    pub fn of(t: &AnimalTracks) -> Self {
        AnimalTrackSave {
            animal_type: t.animal_type.clone(),
            track_type: t.track_type.clone(),
            x: t.x,
            y: t.y,
            dir: t.dir,
            added_time: t.added_time,
            added_to_world: t.added_to_world.get(),
        }
    }
    pub fn tracks(&self) -> AnimalTracks {
        let t = AnimalTracks {
            animal_type: self.animal_type.clone(),
            track_type: self.track_type.clone(),
            x: self.x,
            y: self.y,
            dir: self.dir,
            added_time: self.added_time,
            ..AnimalTracks::default()
        };
        t.added_to_world.set(self.added_to_world);
        t
    }
    /// zombie.iso.objects.IsoAnimalTrack.load, after `super.load`
    pub fn load(b: &mut ByteBuffer) -> Result<Self, String> {
        Ok(Self::of(&AnimalTracks::load(b)?))
    }
    /// zombie.iso.objects.IsoAnimalTrack.save, after `super.save`
    pub fn save(&self, w: &mut ByteBufferWriter) {
        self.tracks().save(w);
    }
}

/// zombie.iso.objects.IsoHutch.NestBox as saved
#[derive(Clone, Debug, Default, PartialEq)]
pub struct NestBoxSave {
    /// Each egg as `saveWithSize` wrote it
    pub eggs: Vec<Vec<u8>>,
    /// The bytes of `IsoAnimal.save(output, false, false)`
    pub animal: Option<Vec<u8>>,
}

/// The fields zombie.iso.objects.IsoHutch.save writes for a master
#[derive(Clone, Debug, Default, PartialEq)]
pub struct HutchMasterSave {
    pub sprite_name: String,
    pub open: bool,
    pub open_egg_hatch: bool,
    /// `savedX`, `savedY`, `savedZ`
    pub saved: (i32, i32, i32),
    /// How many animals are inside, and the bytes of each `IsoAnimal.save`, one after the other
    pub animals: (i8, Vec<u8>),
    pub hutch_dirt: f32,
    pub nest_box_dirt: f32,
    pub nest_boxes: Vec<NestBoxSave>,
}

/// zombie.iso.objects.IsoHutch as saved
#[derive(Clone, Debug, Default, PartialEq)]
pub struct HutchSave {
    /// `linkedX`, `linkedY`, `linkedZ`
    pub linked: (i32, i32, i32),
    /// None for a slave
    pub master: Option<Box<HutchMasterSave>>,
}

impl HutchSave {
    /// zombie.iso.objects.IsoHutch.load, after `super.load`. NOT PORTED: world versions before 212, whose animals have
    /// no length before them.
    pub fn load(b: &mut ByteBuffer, world_version: i32) -> Result<Self, String> {
        let linked = (b.get_int()?, b.get_int()?, b.get_int()?);
        if linked.0 > 0 && linked.1 > 0 {
            return Ok(HutchSave {
                linked,
                master: None,
            });
        }
        if world_version < 212 {
            return Err("hutches of world versions before 212 are not ported".into());
        }
        let sprite_name = read_string(b)?;
        let open = b.get()? != 0;
        let open_egg_hatch = b.get()? != 0;
        let saved = (b.get_int()?, b.get_int()?, b.get_int()?);
        let size = usize::try_from(b.get_int()?).unwrap_or(0).max(1);
        let count = b.get()?;
        let animals = (count, b.get_bytes(size - 1)?.to_vec());
        let hutch_dirt = b.get_float()?;
        let nest_box_dirt = b.get_float()?;
        let mut nest_boxes = Vec::new();
        for _ in 0..b.get()? {
            // IsoHutch.NestBox.load
            let mut nest = NestBoxSave::default();
            for _ in 0..b.get()? {
                let start = b.position();
                let size = usize::try_from(b.get_int()?).map_err(|e| e.to_string())?;
                b.get_bytes(size)?;
                let egg = b.array().get(start..b.position());
                nest.eggs.push(egg.unwrap_or_default().to_vec());
            }
            if b.get()? != 0 {
                let start = b.position();
                skip_saved_layer(b, world_version)?;
                let animal = b.array().get(start..b.position());
                nest.animal = Some(animal.unwrap_or_default().to_vec());
            }
            nest_boxes.push(nest);
        }
        Ok(HutchSave {
            linked,
            master: Some(Box::new(HutchMasterSave {
                sprite_name,
                open,
                open_egg_hatch,
                saved,
                animals,
                hutch_dirt,
                nest_box_dirt,
                nest_boxes,
            })),
        })
    }

    /// zombie.iso.objects.IsoHutch.save, after `super.save`
    pub fn save(&self, w: &mut ByteBufferWriter) {
        w.put_int(self.linked.0);
        w.put_int(self.linked.1);
        w.put_int(self.linked.2);
        let Some(m) = self.master.as_deref() else {
            return;
        };
        write_string(w, Some(&m.sprite_name));
        w.put(i8::from(m.open));
        w.put(i8::from(m.open_egg_hatch));
        w.put_int(m.saved.0);
        w.put_int(m.saved.1);
        w.put_int(m.saved.2);
        w.put_int(m.animals.1.len() as i32 + 1);
        w.put(m.animals.0);
        w.put_bytes(&m.animals.1);
        w.put_float(m.hutch_dirt);
        w.put_float(m.nest_box_dirt);
        w.put(m.nest_boxes.len() as i8);
        for nest in &m.nest_boxes {
            w.put(nest.eggs.len() as i8);
            for egg in &nest.eggs {
                w.put_bytes(egg);
            }
            w.put(i8::from(nest.animal.is_some()));
            if let Some(animal) = &nest.animal {
                w.put_bytes(animal);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What a trough, a track and a hutch write comes back, and the reader takes every byte.
    #[test]
    fn the_animals_objects_round_trip() -> Result<(), String> {
        let trough = FeedingTroughSave {
            feeding_types: vec![("Hay".into(), 2.5)],
            water: 3.0,
            linked_x: 7,
            linked_y: 9,
            north: true,
        };
        let track = AnimalTrackSave {
            animal_type: Some("deer".into()),
            track_type: Some("footstep".into()),
            x: 4,
            y: 5,
            dir: Some(IsoDirections::S),
            added_time: 60_000,
            added_to_world: true,
        };
        let hutch = HutchSave {
            linked: (0, 0, 0),
            master: Some(Box::new(HutchMasterSave {
                sprite_name: "location_farm_accesories_01_10".into(),
                open: true,
                saved: (1, 2, 0),
                animals: (0, Vec::new()),
                hutch_dirt: 12.0,
                nest_boxes: vec![NestBoxSave {
                    eggs: vec![vec![0, 0, 0, 2, 9, 9]],
                    animal: None,
                }],
                ..HutchMasterSave::default()
            })),
        };
        let mut w = ByteBufferWriter::new();
        trough.save(&mut w);
        track.save(&mut w);
        hutch.save(&mut w);
        let mut b = ByteBuffer::wrap(w.bytes());
        assert_eq!(FeedingTroughSave::load(&mut b)?, trough);
        assert_eq!(AnimalTrackSave::load(&mut b)?, track);
        assert_eq!(HutchSave::load(&mut b, 253)?, hutch);
        assert_eq!(b.remaining(), 0);
        Ok(())
    }
}
