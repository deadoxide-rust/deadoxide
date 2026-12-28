//! What a killed zombie leaves in its corpse: `IsoZombie.DoZombieInventory` (the worn items made from its item visuals)
//! and the container `IsoDeadBody` takes over.
//!
//! NOT PORTED: the items attached to the zombie (a knife in the back), `itemsToSpawnAtDeath`, the owner's name on an
//! item, and `WornItems.setItem`'s exclusive body locations and their group order (the items keep the outfit's order).
//! The original makes these items with the game's `Rand`; here they have a `World` of their own, whose seed is one draw.
use super::world::{Scripts, World};
use crate::java_nio::{ByteBuffer, ByteBufferWriter};
use crate::zombie::core::skinnedmodel::population::{
    clothing_decals::ClothingDecals, zombie_outfits::OutfitGarment,
};
use crate::zombie::inventory::inventory_item::ItemFactory;
use crate::zombie::inventory::item_container::ItemContainer;
use crate::zombie::iso::chunk_save::WORLD_VERSION;
use crate::zombie::iso::objects::iso_dead_body::IsoDeadBody;
use crate::zombie::lua::character_spawn::SelectedWorn;
use crate::zombie::sandbox_options::SandboxOptions;

/// Fills `body`'s container and worn items from the zombie's garments. Returns what could not be made (the rest is there).
pub fn dress_corpse(
    body: &mut IsoDeadBody,
    garments: &[OutfitGarment],
    scripts: &mut Scripts<'_>,
    factory: &dyn ItemFactory,
    decals: Option<ClothingDecals>,
    seed: i64,
) -> Result<Vec<String>, String> {
    // `Item.getClothingItemAsset()` of the garments alone: the zombie's outfit has them loaded
    scripts.clothing = vec![None; scripts.manager.items.len()];
    for g in garments {
        if let Some(i) = scripts.find_item(&g.visual.full_type) {
            scripts.clothing[i] = Some(g.asset.clone());
        }
    }
    scripts.decals = decals;
    let scripts = &*scripts;
    // the sandbox and the multiplier are read by weights only, which no container of a corpse asks for here
    let mut w = World::new(scripts, SandboxOptions::new(), 1.0, seed);
    // IsoDeadBody.setContainer: the type and the capacity; `explored` is false for a zombie
    let kind = if body.female {
        "inventoryfemale"
    } else {
        "inventorymale"
    };
    let root = w.new_container(kind, 12);
    let mut worn = Vec::new();
    let mut omitted = Vec::new();
    for (i, g) in garments.iter().enumerate() {
        // WornItems.setItem: a later item takes the place of one at the same location
        if garments[i + 1..].iter().any(|o| o.location == g.location) {
            continue;
        }
        let entry = SelectedWorn {
            full_type: g.visual.full_type.clone(),
            body_location: g.location.clone(),
            visual: g.visual.clone(),
        };
        let had = w.containers[root].items.len();
        let made = w.dress_up(root, &[entry]).and_then(|slots| {
            for (_, id) in &slots {
                w.save_item_with_size(*id, &mut ByteBufferWriter::new())?;
            }
            Ok(slots)
        });
        match made {
            Ok(slots) => worn.extend(slots),
            Err(e) => {
                w.containers[root].items.truncate(had);
                omitted.push(format!("{}: {e}", g.visual.full_type));
            }
        }
    }
    let mut bytes = ByteBufferWriter::new();
    let saved = w.container_save(root, &mut bytes)?;
    let mut container = ItemContainer {
        id: -1,
        ..ItemContainer::default()
    };
    container.load(&mut ByteBuffer::wrap(bytes.bytes()), WORLD_VERSION, factory)?;
    body.container = Some(container);
    body.worn_items = worn
        .iter()
        .map(|(location, id)| {
            let index = saved.iter().position(|s| s == id);
            (location.to_string(), index.map_or(-1, |i| i as i16))
        })
        .collect();
    Ok(omitted)
}
