//! zombie.iso.objects.IsoWorldInventoryObject made by `IsoGridSquare.AddWorldInventoryItem`: an item put on the ground.
//! The object holds the item as the bytes `InventoryItem.saveWithSize` writes (`WorldInventorySave::raw_item`), the form
//! a loaded chunk's ground items have; the live item stays in the caller's `World`.
//!
//! NOT PORTED: corpses (`tryAddCorpseToWorld`), generators, animals and items with a FluidContainer (the constructor moves
//! the component to the object): refused before anything is drawn from `Rand` beyond the item's own creation. The sprite is
//! the unnamed one of a dedicated server (`updateSprite` loads the icon only with a window).

use crate::java_nio::{ByteBuffer, ByteBufferWriter};
use crate::zombie::inventory::inventory_item::{InventoryItem, ItemFactory};
use crate::zombie::inventory::runtime::item::{ItemId, Kind};
use crate::zombie::inventory::runtime::world::World;
use crate::zombie::iso::chunk_save::{ClassSave, ObjectSave, WorldInventorySave, WORLD_VERSION};
use crate::zombie::iso::iso_grid_square::IsoGridSquare;
use crate::zombie::iso::sprite::iso_sprite_manager::IsoSpriteManager;

/// What an item needs to be put on the ground by this port, checked before the first draw.
fn droppable(w: &World<'_>, id: ItemId) -> Result<(), String> {
    let it = &w.items[id];
    let why = if it.full_type.contains(".Generator") || w.has_tag(id, "base:generator") {
        "an IsoGenerator"
    } else if ["CorpseMale", "CorpseFemale", "CorpseAnimal"]
        .iter()
        .any(|c| it.type_name.eq_ignore_ascii_case(c))
    {
        "a corpse"
    } else if it.fluid.is_some() {
        "an item with a FluidContainer"
    } else {
        return Ok(());
    };
    Err(format!(
        "not ported: {} on the ground is {why}",
        it.full_type
    ))
}

impl IsoGridSquare {
    /// zombie.iso.IsoGridSquare.AddWorldInventoryItem (String, float, float, float, boolean): a new item on the ground.
    /// `Ok(None)` is the original's null (no such item).
    #[allow(clippy::too_many_arguments)]
    pub fn add_world_inventory_item_type(
        &mut self,
        w: &mut World<'_>,
        sprites: &mut IsoSpriteManager,
        factory: &dyn ItemFactory,
        item_type: &str,
        offset: (f32, f32, f32),
        auto_age: bool,
    ) -> Result<Option<ItemId>, String> {
        let Some(id) = w.create_item(item_type)? else {
            return Ok(None);
        };
        droppable(w, id)?;
        let offset = new_world_inventory_object(w, id, offset);
        if auto_age && matches!(w.items[id].kind, Kind::Food(_)) {
            w.set_auto_age_on_ground(id)?;
        }
        self.push_world_object(w, sprites, factory, id, offset)?;
        Ok(Some(id))
    }

    /// zombie.iso.IsoGridSquare.AddWorldInventoryItem (InventoryItem, float, float, float, boolean): an item that exists.
    pub fn add_world_inventory_item(
        &mut self,
        w: &mut World<'_>,
        sprites: &mut IsoSpriteManager,
        factory: &dyn ItemFactory,
        id: ItemId,
        offset: (f32, f32, f32),
    ) -> Result<(), String> {
        droppable(w, id)?;
        let offset = new_world_inventory_object(w, id, offset);
        self.push_world_object(w, sprites, factory, id, offset)
    }

    /// `objects.add(obj)`, `worldObjects.add(obj)` with the object's saved form.
    fn push_world_object(
        &mut self,
        w: &World<'_>,
        sprites: &mut IsoSpriteManager,
        factory: &dyn ItemFactory,
        id: ItemId,
        (xoff, yoff, zoff): (f32, f32, f32),
    ) -> Result<(), String> {
        let mut bytes = ByteBufferWriter::new();
        w.save_item_with_size(id, &mut bytes)?;
        let raw_item = bytes.bytes().to_vec();
        let item =
            InventoryItem::load_item(&mut ByteBuffer::wrap(&raw_item), WORLD_VERSION, factory)?;
        let save = ObjectSave {
            key_id: w.items[id].key_id,
            class: ClassSave::WorldInventory(Box::new(WorldInventorySave {
                xoff,
                yoff,
                zoff,
                offset_x: 0.0,
                offset_y: 0.0,
                item,
                raw_item,
                drop_time: w.game_time.get_world_age_hours(),
                ignore_remove_sandbox: false,
                extended_placement: false,
            })),
            ..ObjectSave::default()
        };
        self.add_floor_object(sprites, Some(w.items[id].name.clone()), save);
        Ok(())
    }
}

/// zombie.iso.objects.IsoWorldInventoryObject.<init>(InventoryItem, IsoGridSquare, float, float, float): the item's random
/// turn and its place on the tile (an offset of 0 is drawn). Returns xoff, yoff, zoff.
fn new_world_inventory_object(
    w: &mut World<'_>,
    id: ItemId,
    (mut xoff, mut yoff, zoff): (f32, f32, f32),
) -> (f32, f32, f32) {
    w.items[id].world_x_rotation = 0.0;
    w.items[id].world_y_rotation = 0.0;
    if w.items[id].world_z_rotation < 0.0 {
        w.items[id].world_z_rotation = w.rand.next_range(0, 360) as f32;
    }
    w.items[id].container = None;
    if xoff == 0.0 {
        xoff = w.rand.next(1000) as f32 / 1000.0f32;
    }
    if yoff == 0.0 {
        yoff = w.rand.next(1000) as f32 / 1000.0f32;
    }
    (xoff, yoff, zoff)
}
