//! The corpses the live zombies may eat (`IsoGridSquare.getDeadBody`, `IsoDeadBody.getEatingZombies`): the engine reads
//! them from `SinglePlayerWorld.bodies`, by numbers that stay the same while a zombie points at one.
use std::collections::{HashMap, VecDeque};
use std::rc::Rc;
use zomboid_engine::zombie::characters::iso_zombie::IsoZombie;
use zomboid_engine::zombie::characters::iso_zombie_eat::EatableBody;
use zomboid_engine::zombie::iso::objects::dead_body_rot::Resting;
use zomboid_engine::zombie::iso::objects::iso_dead_body::IsoDeadBody;
use zomboid_scene::scene::Scene;

type Bodies = Rc<[EatableBody]>;

/// How many ticks pass between two looks at the chunks
const LOOK: u32 = 30;
/// How many looks a corpse on its way to its chunk is waited for
const FLIGHT: u32 = 20;

struct Slot {
    place: [f32; 4],
    body: EatableBody,
    /// Looks left until its chunk must have it; 0 once it has
    flying: u32,
}

#[derive(Default)]
pub(super) struct Eatables {
    slots: Vec<Slot>,
    /// Slots no zombie points at any more
    free: Vec<usize>,
    /// The revision each chunk was read at
    chunks: HashMap<(i32, i32), u64>,
    /// What `updateBodies` reads of the corpses of each chunk that has some
    resting: HashMap<(i32, i32), Vec<Resting>>,
    /// The last corpses it took away: their chunks may still have them
    taken: VecDeque<[f32; 4]>,
    wait: u32,
    changed: bool,
}

fn chunk_of(place: [f32; 4]) -> (i32, i32) {
    let at = |v: f32| (v / 8.0).floor() as i32;
    (at(place[0]), at(place[1]))
}

/// One more or one less zombie eats that corpse.
pub(super) fn count(bodies: &mut Bodies, body: Option<usize>, by: i32) {
    if let Some(b) = body.and_then(|i| Rc::make_mut(bodies).get_mut(i)) {
        b.others += by;
    }
}

impl Eatables {
    /// The number of a corpse that is on its way to its chunk
    pub(super) fn add(&mut self, body: &IsoDeadBody) -> usize {
        self.insert(body, FLIGHT)
    }

    pub(super) fn position(&self, i: usize) -> Option<[f32; 3]> {
        let p = self.slots.get(i)?.place;
        Some([p[0], p[1], p[2]])
    }

    fn insert(&mut self, body: &IsoDeadBody, flying: u32) -> usize {
        self.changed = true;
        let place = body.place();
        let slot = Slot {
            place,
            body: EatableBody {
                x: place[0],
                y: place[1],
                z: place[2],
                // updateSearchForCorpse passes these by
                zombie: body.was_zombie || body.was_skeleton || body.animal.is_some(),
                others: 0,
                gone: false,
            },
            flying,
        };
        if let Some(i) = self.free.pop() {
            self.slots[i] = slot;
            return i;
        }
        self.slots.push(slot);
        self.slots.len() - 1
    }

    /// The corpses of people on the ground; those `keep` gives false for are taken away.
    pub(super) fn resting(&mut self, mut keep: impl FnMut(&mut Resting) -> bool) {
        let taken = &mut self.taken;
        for here in self.resting.values_mut() {
            here.retain_mut(|r| {
                let stays = keep(r);
                if !stays {
                    taken.push_back(r.place);
                }
                stays
            });
        }
        let old = taken.len().saturating_sub(64);
        taken.drain(..old);
    }

    /// Reads the chunks that changed, now and then, and tells the engine; then counts who eats what.
    pub(super) fn refresh(
        &mut self,
        scene: &Scene,
        actors: &[Option<IsoZombie>],
        bodies: &mut Bodies,
    ) {
        if self.wait == 0 {
            self.wait = LOOK;
            self.look(scene, actors);
        }
        self.wait -= 1;
        if std::mem::take(&mut self.changed) {
            *bodies = self.slots.iter().map(|s| s.body.clone()).collect();
        }
        if bodies.is_empty() {
            return;
        }
        let bodies = Rc::make_mut(bodies);
        for b in bodies.iter_mut() {
            b.others = 0;
        }
        for i in (actors.iter().flatten())
            .filter(|a| !a.is_dead())
            .filter_map(IsoZombie::eaten_body)
        {
            if let Some(b) = bodies.get_mut(i) {
                b.others += 1;
            }
        }
    }

    fn look(&mut self, scene: &Scene, actors: &[Option<IsoZombie>]) {
        let mut old = std::mem::take(&mut self.chunks);
        let mut read = Vec::new();
        for c in scene.state.iter().flat_map(|st| &st.chunks) {
            let at = (c.wx, c.wy);
            let revision = scene.fbo_chunk_revision(c.wx, c.wy);
            if old.remove(&at) != Some(revision) {
                read.push(at);
            }
            self.chunks.insert(at, revision);
        }
        // what is left in `old` was unloaded
        if read.is_empty() && old.is_empty() && self.slots.iter().all(|s| s.flying == 0) {
            return;
        }
        for chunk in read.iter().chain(old.keys()) {
            self.resting.remove(chunk);
        }
        for &chunk in &read {
            let here = scene.corpses(chunk).filter_map(Resting::of);
            let here: Vec<_> = here.filter(|r| !self.taken.contains(&r.place)).collect();
            if !here.is_empty() {
                self.resting.insert(chunk, here);
            }
        }
        let mut there: Vec<_> = read.iter().flat_map(|&c| scene.corpses(c)).collect();
        for s in self.slots.iter_mut().filter(|s| !s.body.gone) {
            let chunk = chunk_of(s.place);
            let loaded = self.chunks.contains_key(&chunk);
            if loaded && s.flying == 0 && !read.contains(&chunk) {
                continue;
            }
            if let Some(i) = there.iter().position(|b| b.place() == s.place) {
                there.swap_remove(i);
                s.flying = 0;
            } else if loaded && s.flying > 1 {
                s.flying -= 1;
            } else {
                s.body.gone = true;
                self.changed = true;
            }
        }
        if self.slots.iter().any(|s| s.body.gone) {
            let mut used = vec![false; self.slots.len()];
            for i in actors.iter().flatten().flat_map(IsoZombie::known_bodies) {
                if let Some(u) = used.get_mut(i) {
                    *u = true;
                }
            }
            let slots = self.slots.iter().zip(used).enumerate();
            self.free = slots
                .filter(|(_, (s, used))| s.body.gone && !used)
                .map(|(i, _)| i)
                .collect();
        }
        for body in there {
            self.insert(body, 0);
        }
    }
}
