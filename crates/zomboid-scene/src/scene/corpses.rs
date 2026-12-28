//! Corpses on the map (`IsoGridSquare.staticMovingObjects`): those a chunk's save holds, and those zombies leave.
use super::{InventoryItemFactory, Scene};
use zomboid_engine::zombie::core::skinnedmodel::population::{
    clothing_decals::ClothingDecals, zombie_outfits::OutfitGarment,
};
use zomboid_engine::zombie::inventory::inventory_item::InventoryItem;
use zomboid_engine::zombie::inventory::item_container::ItemContainer;
use zomboid_engine::zombie::inventory::runtime::{corpse_inventory::dress_corpse, Scripts};
use zomboid_engine::zombie::iso::objects::iso_dead_body::IsoDeadBody;

/// A zombie that became a corpse, on its way to the scene that owns the chunks.
#[derive(Clone, Debug)]
pub struct CorpseDrop {
    pub at: (i32, i32, i32),
    pub body: IsoDeadBody,
    /// What the zombie wore: made into items here, where the save's dictionary is.
    pub garments: Vec<OutfitGarment>,
    /// What it has besides, in its container
    pub carried: Vec<InventoryItem>,
    pub seed: i64,
    /// GrappledThrownIntoContainerState brought it to its container
    pub deposited: bool,
}

/// `ItemContainer.setExplored(true)`, in its saved bytes too
fn set_explored(c: &mut ItemContainer) -> Result<(), String> {
    if !c.explored {
        c.explored = true;
        // the type's length and its bytes, then `explored`
        let flag = 2 + c.r#type.len();
        *c.raw.get_mut(flag).ok_or("a container without bytes")? = 1;
    }
    Ok(())
}

impl Scene {
    /// The corpse at that place, whose chunk is then written again.
    fn corpse_mut(
        &mut self,
        (x, y, z): (i32, i32, i32),
        place: [f32; 4],
    ) -> Result<&mut IsoDeadBody, String> {
        let st = self.state.as_mut().ok_or("no scene for the corpse")?;
        if !super::can_change_chunks(st, (x, y, z), 0) {
            return Err("a chunk that is not written back".into());
        }
        self.touch_window_square((x, y, z));
        let st = self.state.as_mut().ok_or("no scene for the corpse")?;
        let ci = st.chunk(x, y).ok_or("chunk not resident")?;
        st.chunks[ci]
            .get_grid_square_mut(x.rem_euclid(8), y.rem_euclid(8), z)
            .and_then(|sq| sq.save.as_mut())
            .and_then(|s| {
                let mut all = s.static_moving_objects.iter_mut();
                all.find(|b| b.place() == place)
            })
            .ok_or_else(|| "the corpse is gone".into())
    }

    /// What the session's Lua changed in a corpse.
    pub(super) fn set_corpse(
        &mut self,
        at: (i32, i32, i32),
        now: &IsoDeadBody,
    ) -> Result<(), String> {
        let body = self.corpse_mut(at, now.place())?;
        body.container.clone_from(&now.container);
        body.worn_items.clone_from(&now.worn_items);
        body.attached_items.clone_from(&now.attached_items);
        // what an animal's changes: its rot, its parts, its mod data
        if now.animal.is_some() {
            body.animal.clone_from(&now.animal);
            body.animal_rot_stage_at_death = now.animal_rot_stage_at_death;
            body.death_time = now.death_time;
            body.moving.table.clone_from(&now.moving.table);
        }
        Ok(())
    }

    /// `getStaticMovingObjects().remove(body)`
    pub(super) fn remove_corpse(
        &mut self,
        at: (i32, i32, i32),
        place: [f32; 4],
    ) -> Result<(), String> {
        // it is there, and its chunk is written again
        self.corpse_mut(at, place)?;
        let (x, y, z) = at;
        let st = self.state.as_mut().ok_or("no scene for the corpse")?;
        let ci = st.chunk(x, y).ok_or("chunk not resident")?;
        let sq = st.chunks[ci].get_grid_square_mut(x.rem_euclid(8), y.rem_euclid(8), z);
        if let Some(save) = sq.and_then(|sq| sq.save.as_mut()) {
            let i = (save.static_moving_objects.iter()).position(|b| b.place() == place);
            if let Some(i) = i {
                save.static_moving_objects.remove(i);
            }
        }
        Ok(())
    }

    /// What IsoDeadBody.updateRotting changed in a corpse
    pub(super) fn age_corpse(
        &mut self,
        at: (i32, i32, i32),
        place: [f32; 4],
        now: &zomboid_engine::zombie::iso::objects::dead_body_rot::Aged,
    ) -> Result<(), String> {
        let body = self.corpse_mut(at, place)?;
        body.age(now);
        if now.skeleton.is_none() {
            return Ok(());
        }
        // `getContainer().clear()`
        let mut body = body.clone();
        let mut empty = body.container.take().unwrap_or_default();
        empty.items.clear();
        let st = self.state.as_ref().ok_or("no scene for the corpse")?;
        let sv = st.stream.as_ref().and_then(|s| s.save.as_ref());
        let sv = sv.ok_or("no save for the corpse")?;
        let factory = InventoryItemFactory::new(
            &sv.dictionary,
            &sv.scripts,
            sv.recorded_media.clone(),
            &sv.recorded_media_lua,
        );
        body.set_container(&empty, &[], &[], &factory, &mut Vec::new())?;
        *self.corpse_mut(at, place)? = body;
        Ok(())
    }

    /// `ItemContainer.setExplored(true)` of a corpse's container: what follows ItemPicker.fillContainer in Lua.
    pub(super) fn explore_corpse(
        &mut self,
        at: (i32, i32, i32),
        place: [f32; 4],
    ) -> Result<(), String> {
        if let Some(c) = &mut self.corpse_mut(at, place)?.container {
            set_explored(c)?;
        }
        Ok(())
    }

    /// ItemPickerJava.fillContainer of a corpse's container, explored after it.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn fill_corpse(
        &mut self,
        at: (i32, i32, i32),
        place: [f32; 4],
        loot: &mut crate::new_chunk_loot::NewChunkLoot,
        clock: &zomboid_engine::zombie::game_time::GameTime,
    ) -> Result<(), String> {
        let mut body = self.corpse_mut(at, place)?.clone();
        if body.container.as_ref().is_none_or(|c| c.explored) {
            return Ok(());
        }
        let st = self.state.as_mut().ok_or("no scene for the corpse")?;
        let stream = st.stream.as_mut().ok_or("no save for the loot")?;
        let sv = stream.save.as_ref().ok_or("no save for the loot")?;
        let factory = InventoryItemFactory::new(
            &sv.dictionary,
            &sv.scripts,
            sv.recorded_media.clone(),
            &sv.recorded_media_lua,
        );
        let scripts = Scripts::from_dictionary(&sv.scripts, &sv.dictionary);
        loot.fill_corpse(&mut body, at, &scripts, &factory, clock, &mut stream.rand)
            .map_err(|e| format!("{e:#}"))?;
        *self.corpse_mut(at, place)? = body;
        Ok(())
    }

    /// The loot of a new vehicle's containers, drawn from the save's tables.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn fill_vehicle(
        &mut self,
        v: &crate::new_chunk_loot::vehicles::VehicleLoot,
        loot: &mut crate::new_chunk_loot::NewChunkLoot,
        clock: &zomboid_engine::zombie::game_time::GameTime,
    ) -> anyhow::Result<crate::new_chunk_loot::vehicles::FilledContainers> {
        let st = self.state.as_mut();
        let stream = st
            .and_then(|s| s.stream.as_mut())
            .ok_or_else(|| anyhow::anyhow!("no save for the loot"))?;
        let sv = stream
            .save
            .as_ref()
            .ok_or_else(|| anyhow::anyhow!("no save for the loot"))?;
        let scripts = Scripts::from_dictionary(&sv.scripts, &sv.dictionary);
        loot.fill_vehicle(v, &scripts, clock, &mut stream.rand)
    }

    /// `new IsoDeadBody(died)`: `sq.getStaticMovingObjects().add(this)`. Without a save there is no dictionary to make the
    /// clothes with, and the corpse is naked.
    pub fn add_corpse_unrebuilt(&mut self, drop: &CorpseDrop) -> Result<(), String> {
        let (x, y, z) = drop.at;
        let key = (x.div_euclid(8), y.div_euclid(8));
        let st = self.state.as_mut().ok_or("no scene for the corpse")?;
        let mut body = drop.body.clone();
        let stream = st.stream.as_ref();
        // a player's corpse comes with its inventory: only a zombie's is made from garments
        let zombie = body.was_zombie;
        if let Some((stream, sv)) = stream
            .and_then(|s| Some((s, s.save.as_ref()?)))
            .filter(|_| zombie)
        {
            let factory = InventoryItemFactory::new(
                &sv.dictionary,
                &sv.scripts,
                sv.recorded_media.clone(),
                &sv.recorded_media_lua,
            );
            let mut scripts = Scripts::from_dictionary(&sv.scripts, &sv.dictionary);
            // `ClothingDecals.instance`, read once
            static DECALS: std::sync::OnceLock<Option<ClothingDecals>> = std::sync::OnceLock::new();
            let decals = DECALS
                .get_or_init(|| ClothingDecals::init(&stream.root))
                .clone();
            for e in dress_corpse(
                &mut body,
                &drop.garments,
                &mut scripts,
                &factory,
                decals,
                drop.seed,
            )? {
                log::warn!("a corpse without {e}");
            }
            if let Some(mut c) = body.container.clone().filter(|_| !drop.carried.is_empty()) {
                c.items.extend(drop.carried.iter().cloned());
                let worn = body.places(&body.worn_items);
                let attached = body.places(&body.attached_items);
                let mut not_written = Vec::new();
                body.set_container(&c, &worn, &attached, &factory, &mut not_written)?;
                for e in not_written {
                    log::warn!("a corpse without {e}");
                }
            }
            // one that woke and died again: its loot was made the first time
            if drop.body.container.as_ref().is_some_and(|c| c.explored) {
                if let Some(c) = &mut body.container {
                    set_explored(c)?;
                }
            }
        }
        let chunk = match st.chunk_index.get(&key) {
            Some(&i) => st.chunks.get_mut(i),
            None => st.stream.as_mut().and_then(|s| s.parked.get_mut(&key)),
        };
        chunk
            .and_then(|c| c.get_grid_square_mut(x.rem_euclid(8), y.rem_euclid(8), z))
            .ok_or("the corpse's square is not resident")?
            .add_static_moving_object(body);
        self.touch_window_square(drop.at);
        Ok(())
    }

    /// The corpses of a resident chunk.
    pub fn corpses(&self, chunk: (i32, i32)) -> impl Iterator<Item = &IsoDeadBody> {
        self.state
            .as_ref()
            .and_then(|st| st.chunks.get(*st.chunk_index.get(&chunk)?))
            .into_iter()
            .flat_map(|c| {
                (c.get_min_level()..=c.get_max_level()).flat_map(move |z| {
                    (0..64).filter_map(move |i| c.get_grid_square(i % 8, i / 8, z)?.save.as_ref())
                })
            })
            .flat_map(|s| &s.static_moving_objects)
    }
}
