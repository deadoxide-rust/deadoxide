//! zombie.iso.objects.IsoDeadBody: a corpse lying on a square (`IsoGridSquare.staticMovingObjects`), as a save
//! stores it. What an animal's has besides is in `animal_body`.
use crate::java_nio::{read_string, write_string, ByteBuffer, ByteBufferWriter};
use crate::zombie::characters::survivor_desc::SurvivorDesc;
use crate::zombie::core::skinnedmodel::visual::human_visual::HumanVisual;
use crate::zombie::inventory::inventory_item::ItemFactory;
use crate::zombie::inventory::item_container::ItemContainer;
use crate::zombie::iso::iso_moving_object::IsoMovingObject;

/// A worn or attached item: its location and `InventoryItem.id`.
pub type ItemPlace = (String, i32);

/// zombie.iso.objects.IsoDeadBody, the saved fields.
#[derive(Clone, Debug, PartialEq)]
pub struct IsoDeadBody {
    pub moving: IsoMovingObject,
    // zombie.iso.objects.IsoDeadBody.load
    pub female: bool,
    pub was_zombie: bool,
    /// zombie.network.id.ObjectID.ObjectIDShort: (id, type index)
    pub object_id: (i16, i8),
    pub server: bool,
    pub persistent_outfit_id: i32,
    /// `getHumanVisual().getOutfit().name`: no save keeps it, so None for a loaded corpse
    pub outfit: Option<String>,
    pub desc: Option<SurvivorDesc>,
    pub human_visual: HumanVisual,
    pub container: Option<ItemContainer>,
    /// (body location, index into the saved items)
    pub worn_items: Vec<(String, i16)>,
    /// (attachment location, index into the saved items)
    pub attached_items: Vec<(String, i16)>,
    pub death_time: f32,
    pub reanimate_time: f32,
    pub fall_on_front: bool,
    pub killed_by_fall: bool,
    pub was_skeleton: bool,
    pub angle: f32,
    pub zombie_rot_stage_at_death: i32,
    pub animal_rot_stage_at_death: i32,
    pub rotten_texture: Option<String>,
    pub skel_inv_icon: Option<String>,
    pub crawling: bool,
    pub fake_dead: bool,
    pub ragdoll_fall: bool,
    /// (bone id, position xyz, rotation xyzw, scale xyz) as saved.
    pub died_bone_transforms: Vec<(i32, [f32; 10])>,
    /// `isAnimal()`: `animalType` and what comes with it; `human_visual` then stands for nothing
    pub animal: Option<Box<super::animal_body::AnimalBody>>,
}

impl IsoDeadBody {
    /// What tells a corpse from the others: where it lies and how it is turned.
    pub fn place(&self) -> [f32; 4] {
        [self.moving.x, self.moving.y, self.moving.z, self.angle]
    }

    /// `worn_items` or `attached_items` by the items' ids. (An index counts the saved items, see `item_visuals`.)
    pub fn places(&self, saved: &[(String, i16)]) -> Vec<ItemPlace> {
        let items = self.container.as_ref().map_or(&[][..], |c| &c.items);
        let id = |i: i16| Some(items.get(usize::try_from(i).ok()?)?.id);
        saved
            .iter()
            .filter_map(|(at, i)| Some((at.clone(), id(*i)?)))
            .collect()
    }

    /// The corpse with these items: `container` as `ItemContainer.save` writes it, and the worn and attached items that are
    /// still in it (IsoDeadBody.checkClothing), as indexes of the saved items.
    pub fn set_container(
        &mut self,
        container: &ItemContainer,
        worn: &[ItemPlace],
        attached: &[ItemPlace],
        factory: &dyn ItemFactory,
        not_written: &mut Vec<String>,
    ) -> Result<(), String> {
        let (raw, saved) = container.save_items(factory, not_written)?;
        let indexes = |of: &[ItemPlace]| -> Vec<(String, i16)> {
            let index = |id| saved.iter().position(|i| container.items[*i].id == id);
            of.iter()
                .filter_map(|(at, id)| Some((at.clone(), i16::try_from(index(*id)?).ok()?)))
                .collect()
        };
        self.worn_items = indexes(worn);
        self.attached_items = indexes(attached);
        self.container = Some(ItemContainer {
            id: container.id,
            ..ItemContainer::from_saved_bytes(&raw, factory)?
        });
        Ok(())
    }

    /// zombie.iso.objects.IsoDeadBody.save (with zombie.iso.IsoMovingObject.save first: `Serialize()`, the class id 11).
    /// The container is written as the bytes it holds (`ItemContainer::raw`).
    pub fn save(&self, w: &mut ByteBufferWriter) -> Result<(), String> {
        w.put(1);
        w.put(11);
        w.put_float(self.moving.offset_x);
        w.put_float(self.moving.offset_y);
        w.put_float(self.moving.x);
        w.put_float(self.moving.y);
        w.put_float(self.moving.z);
        w.put_int(self.moving.dir & 7);
        match self.moving.table.as_ref().filter(|t| !t.entries.is_empty()) {
            Some(table) => {
                w.put(1);
                table.save(w);
            }
            None => w.put(0),
        }
        w.put(i8::from(self.female));
        w.put(i8::from(self.was_zombie));
        match &self.animal {
            Some(a) => {
                w.put(1);
                a.save(w);
            }
            None => w.put(0),
        }
        w.put_short(self.object_id.0);
        w.put(self.object_id.1);
        w.put(i8::from(self.server));
        w.put_int(self.persistent_outfit_id);
        match &self.desc {
            Some(desc) => {
                w.put(1);
                desc.save(w);
            }
            None => w.put(0),
        }
        match &self.animal {
            Some(a) => {
                w.put(1);
                a.save_visual(w);
            }
            None => {
                w.put(0);
                self.human_visual.save(w)?;
            }
        }
        match &self.container {
            Some(c) => {
                w.put(1);
                w.put_int(c.id);
                if c.raw.is_empty() {
                    c.save_empty(w)?;
                } else {
                    w.put_bytes(&c.raw);
                }
                for (list, what) in [
                    (&self.worn_items, "too many worn items"),
                    (&self.attached_items, "too many attached items"),
                ] {
                    w.put(i8::try_from(list.len()).map_err(|_| what)?);
                    for (location, index) in list {
                        write_string(w, Some(location));
                        w.put_short(*index);
                    }
                }
            }
            None => w.put(0),
        }
        w.put_float(self.death_time);
        w.put_float(self.reanimate_time);
        w.put(i8::from(self.fall_on_front) | (i8::from(self.killed_by_fall) << 1));
        w.put(i8::from(self.was_skeleton));
        w.put_float(self.angle);
        w.put(self.zombie_rot_stage_at_death as i8);
        w.put(self.animal_rot_stage_at_death as i8);
        write_string(w, self.rotten_texture.as_deref());
        write_string(w, self.skel_inv_icon.as_deref());
        w.put(i8::from(self.crawling));
        w.put(i8::from(self.fake_dead));
        w.put(i8::from(self.ragdoll_fall));
        if self.ragdoll_fall {
            w.put_int(self.died_bone_transforms.len() as i32);
            for (bone, transform) in &self.died_bone_transforms {
                w.put_int(*bone);
                for v in transform {
                    w.put_float(*v);
                }
            }
        }
        Ok(())
    }

    /// zombie.iso.objects.IsoDeadBody.getItemVisuals: the visuals of the worn items, in worn order. (An index counts the
    /// saved items, `container.items` those that could be made: the same list unless a script is gone.)
    pub fn item_visuals(
        &self,
    ) -> Vec<crate::zombie::core::skinnedmodel::visual::item_visual::ItemVisual> {
        let items = self.container.as_ref().map_or(&[][..], |c| &c.items);
        self.worn_items
            .iter()
            .filter_map(|(_, i)| items.get(usize::try_from(*i).ok()?)?.visual.clone())
            .collect()
    }

    /// zombie.iso.objects.IsoDeadBody.load (with zombie.iso.IsoMovingObject.load first). The worn and attached item
    /// lists are kept as saved; the original drops entries whose location its body-location group does not know.
    pub fn load(
        b: &mut ByteBuffer,
        world_version: i32,
        items: &dyn ItemFactory,
    ) -> Result<Self, String> {
        let mut moving = IsoMovingObject::load(b, world_version)?;
        // the saved offsets are read and dropped: the object keeps `IsoObject.offsetX/offsetY`
        (moving.offset_x, moving.offset_y) = (64.0, 192.0);
        let female = b.get()? != 0;
        let was_zombie = b.get()? != 0;
        let mut animal = if b.get()? != 0 {
            let a = super::animal_body::AnimalBody::load(b, world_version, items)?;
            Some(Box::new(a))
        } else {
            None
        };
        if world_version < 199 {
            return Err("corpses of world versions before 199 are not ported".into());
        }
        let object_id = (b.get_short()?, b.get()?);
        let server = b.get()? != 0;
        let persistent_outfit_id = b.get_int()?;
        let desc = if b.get()? != 0 {
            Some(SurvivorDesc::load(b, world_version)?)
        } else {
            None
        };
        let visual_type = b.get()?;
        let human_visual = match visual_type {
            0 => HumanVisual::load(b)?,
            1 => {
                let a = animal
                    .as_mut()
                    .ok_or("an animal visual on a corpse of no animal")?;
                a.load_visual(b)?;
                HumanVisual::default()
            }
            _ => return Err("java.io.IOException: invalid visualType for corpse".into()),
        };
        let mut container = None;
        let mut worn_items = Vec::new();
        let mut attached_items = Vec::new();
        if b.get()? != 0 {
            let mut c = ItemContainer {
                id: b.get_int()?,
                capacity: 50,
                ..ItemContainer::default()
            };
            c.load(b, world_version, items)?;
            let n = b.get()?;
            for _ in 0..n.max(0) {
                let location = read_string(b)?;
                worn_items.push((location, b.get_short()?));
            }
            let n = b.get()?;
            for _ in 0..n.max(0) {
                let location = read_string(b)?;
                attached_items.push((location, b.get_short()?));
            }
            container = Some(c);
        }
        let death_time = b.get_float()?;
        let reanimate_time = b.get_float()?;
        let flags = i32::from(b.get()?);
        let was_skeleton = b.get()? != 0;
        let angle = b.get_float()?;
        let zombie_rot_stage_at_death = i32::from(b.get()?) & 255;
        let animal_rot_stage_at_death = if world_version >= 222 {
            i32::from(b.get()?) & 255
        } else {
            0
        };
        let (rotten_texture, skel_inv_icon) = if world_version >= 225 {
            (Some(read_string(b)?), Some(read_string(b)?))
        } else {
            (None, None)
        };
        let crawling = b.get()? != 0;
        let fake_dead = b.get()? != 0;
        let ragdoll_fall = b.get()? != 0;
        let mut died_bone_transforms = Vec::new();
        if ragdoll_fall {
            let bone_count = b.get_int()?;
            for _ in 0..bone_count.max(0) {
                let bone_id = b.get_int()?;
                let mut t = [0.0f32; 10];
                for v in &mut t {
                    *v = b.get_float()?;
                }
                if bone_id >= 0 && bone_id < bone_count {
                    died_bone_transforms.push((bone_id, t));
                }
            }
        }
        Ok(IsoDeadBody {
            moving,
            female,
            was_zombie,
            object_id,
            server,
            persistent_outfit_id,
            outfit: None,
            desc,
            human_visual,
            container,
            worn_items,
            attached_items,
            death_time,
            reanimate_time,
            fall_on_front: flags & 1 != 0,
            killed_by_fall: flags & 2 != 0,
            was_skeleton,
            angle,
            zombie_rot_stage_at_death,
            animal_rot_stage_at_death,
            rotten_texture,
            skel_inv_icon,
            crawling,
            fake_dead,
            ragdoll_fall,
            died_bone_transforms,
            animal,
        })
    }
}
