//! The blood on the ground of the scene's chunks (`zomboid_engine::zombie::iso::floor_blood`). Both copies of the map, the
//! one that is saved and the one that is drawn, take each splat by themselves: a snapshot of a whole chunk for a drop of
//! blood would cost its sprites, its lights and its collisions.
use super::*;
use zomboid_engine::zombie::iso::floor_blood::Spill;

/// What the blood asks of the scene
#[derive(Default)]
pub struct Blood {
    /// `GameTime.getWorldAgeHours()` when it was last told; None: nobody told it yet
    world_age: Option<f32>,
    /// The chunks whose picture shows other blood than before
    changed: HashSet<(i32, i32)>,
}

impl Blood {
    /// renderOneLevel_Blood draws the splats up to one square outside of the chunk too
    fn touched(&mut self, x: i32, y: i32) {
        for dx in [-1, 1] {
            for dy in [-1, 1] {
                self.changed
                    .insert(((x + dx).div_euclid(8), (y + dy).div_euclid(8)));
            }
        }
    }
}

impl Scene {
    /// Once per game hour. The first time ages the blood of the chunks there are (`IsoChunk.load`); the ones that come
    /// later are aged as they come.
    pub fn set_world_age(&mut self, hours: f32) {
        let first = self.blood.world_age.replace(hours).is_none();
        let Some(st) = self.state.as_mut().filter(|_| first) else {
            return;
        };
        let lifespan = st.stream.as_ref().map_or(0, |s| s.blood_lifespan);
        for c in &mut st.chunks {
            c.age_blood(lifespan, hours);
        }
    }

    pub fn blood_age(&self) -> Option<f32> {
        self.blood.world_age
    }

    pub(super) fn spill_blood(&mut self, spills: &[Spill], world_age: f32) {
        let Some(st) = self.state.as_mut() else {
            return;
        };
        for spill in spills {
            let key = spill.chunk();
            let chunk = match st.chunk_index.get(&key) {
                Some(&i) => st.chunks.get_mut(i),
                None => (st.stream.as_mut()).and_then(|s| s.parked.get_mut(&key)),
            };
            // `sq.getChunk()` of a chunk that left: the splat is lost, as in the original
            if !chunk.is_some_and(|c| c.add_blood_splat(spill, world_age)) {
                continue;
            }
            if let Some(stream) = st.stream.as_mut() {
                if !stream.kept_files.contains(&key) {
                    stream.dirty.insert(key);
                }
            }
            let (x, y) = (spill.at[0].floor() as i32, spill.at[1].floor() as i32);
            self.blood.touched(x, y);
        }
    }

    /// zombie.iso.IsoGridSquare.removeBlood; the walls are part of the chunk's objects
    pub(super) fn remove_blood(
        &mut self,
        at: (i32, i32, i32),
        only_wall: bool,
    ) -> Result<(), String> {
        let st = self.state.as_mut().ok_or("player world unavailable")?;
        let ci = st.chunk(at.0, at.1).ok_or("chunk not resident")?;
        st.chunks[ci].remove_blood(at, only_wall);
        self.blood_near_changed(at);
        self.touch_window_square(at);
        Ok(())
    }

    /// The ground part of `remove_blood` alone, for the scene that is drawn: the walls come with the other's next copy.
    pub fn remove_floor_blood(&mut self, at: (i32, i32, i32)) {
        let chunk = self.state.as_mut().and_then(|st| {
            let ci = st.chunk(at.0, at.1)?;
            st.chunks.get_mut(ci)
        });
        if chunk.is_some_and(|c| c.remove_floor_blood((at.0, at.1))) {
            self.blood_near_changed(at);
        }
    }

    fn blood_near_changed(&mut self, at: (i32, i32, i32)) {
        for dx in [-1, 1] {
            for dy in [-1, 1] {
                self.blood.touched(at.0 + dx, at.1 + dy);
            }
        }
    }

    /// The chunks with blood in them or beside such a chunk
    pub fn chunks_with_blood(&self) -> HashSet<(i32, i32)> {
        let all = self.state.iter().flat_map(|st| &st.chunks);
        let all: Vec<_> = all.map(|c| (c.wx, c.wy)).collect();
        self.blood_reaches(&all)
    }

    /// Those of `chunks` with blood in them, and the chunks beside each
    pub fn blood_reaches(&self, chunks: &[(i32, i32)]) -> HashSet<(i32, i32)> {
        let Some(state) = &self.state else {
            return HashSet::new();
        };
        let bloody = |c: &&(i32, i32)| {
            let c = state.chunk_at(c.0, c.1);
            c.is_some_and(|c| !c.blood().is_empty())
        };
        let around = |c: &(i32, i32)| {
            let c = *c;
            (0..9).map(move |i| (c.0 + i % 3 - 1, c.1 + i / 3 - 1))
        };
        chunks.iter().filter(bloody).flat_map(around).collect()
    }

    /// The chunks to draw again for their blood alone, since the last call
    pub fn take_changed_blood(&mut self) -> HashSet<(i32, i32)> {
        std::mem::take(&mut self.blood.changed)
    }
}

/// The blood a newer copy of a chunk keeps: this side has every splat already, the copy may have been made before the last.
pub(super) fn keep(old: &mut IsoChunk, new: &mut IsoChunk) {
    let mine = match old.save.as_deref_mut() {
        Some(s) => std::mem::take(&mut s.floor_blood_splats),
        None => Vec::new(),
    };
    if let Some(s) = new.save.as_deref_mut() {
        s.floor_blood_splats = mine;
    } else if !mine.is_empty() {
        new.save.get_or_insert_with(Box::default).floor_blood_splats = mine;
    }
}
