//! `IsoGameCharacter.Dressup(SurvivorDesc)` on the live items of a `World`: the menu descriptor's worn items become
//! the new player's inventory (`WornItems.setFromItemVisuals`, then `WornItems.addItemsToItemContainer`), and the
//! bytes `IsoPlayer.save` writes for such an inventory (`ItemContainer.save`, the worn and hand indexes).
use super::item::{ContainerId, ItemId, Kind};
use super::world::World;
use crate::java_nio::{write_string, ByteBufferWriter};
use crate::zombie::inventory::item_picker_roll::script_complex;
use crate::zombie::lua::character_spawn::SelectedWorn;
use crate::zombie::scripting::objects::resource_location::ResourceLocation;

/// One section of `IsoPlayer.save`'s inventory: the groups `CompressIdenticalItems.save` wrote for a list of items.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SavedGroups {
    /// The number of groups (the `short` that precedes them in the container).
    pub count: i16,
    /// The groups' bytes, without the count.
    pub bytes: Vec<u8>,
    /// `savedItems`: the items in the order the groups saved them.
    pub saved: Vec<ItemId>,
    /// The full types of the groups, which `CompressIdenticalItems` keeps apart by type.
    pub types: Vec<String>,
}

impl World<'_> {
    /// zombie.characters.IsoGameCharacter.Dressup: `desc.getItemVisuals` (the descriptor's worn items in order),
    /// `WornItems.setFromItemVisuals` (a new item per visual, `item.getVisual().copyFrom(visual)`,
    /// `synchWithVisual`, worn at its body location) and `addItemsToItemContainer` (the condition lowered by three
    /// per hole, then `container.AddItem`). Returns the worn slots in `WornItems` order.
    ///
    /// The descriptor's worn items already have one item per location in the group's order, so no item is
    /// replaced or excluded here (an `Err` if one would be: `WornItems.setItem`'s exclusion rules are not applied).
    pub fn dress_up(
        &mut self,
        root: ContainerId,
        worn: &[SelectedWorn],
    ) -> Result<Vec<(ResourceLocation, ItemId)>, String> {
        let mut slots: Vec<(ResourceLocation, ItemId)> = Vec::new();
        for entry in worn {
            let full_type = if entry.visual.full_type.is_empty() {
                entry.full_type.as_str()
            } else {
                entry.visual.full_type.as_str()
            };
            // InventoryItemFactory.CreateItem(itemType); a null item is skipped
            let Some(id) = self.create_item(full_type)? else {
                continue;
            };
            let mut item = self.items[id].clone();
            // `item.getVisual() != null`
            if self.get_visual(&mut item)? {
                let scripts = self.scripts;
                let asset = scripts
                    .clothing_item(item.script)
                    .ok_or("missing clothing asset")?;
                // ItemVisual.copyFrom: `other.pickUninitializedValues(clothingItem)`, then every field
                let mut source = super::visual::Visual::from_loaded(&entry.visual);
                source.pick_uninitialized_values(
                    asset,
                    &mut self.outfit_rng,
                    scripts.decals.as_ref(),
                    false,
                )?;
                item.visual = Some(source);
                // InventoryItem.synchWithVisual (after getVisual has set the clothing item name again)
                self.get_visual(&mut item)?;
                let script = scripts.item(item.script);
                self.synch_with_visual(&mut item, script)?;
            }
            let location = match &item.kind {
                Kind::Clothing(_) | Kind::GeneralClothing(_) => {
                    let script = self.scripts.item(item.script);
                    let raw =
                        script_complex(script, "bodylocation").ok_or("missing body location")?;
                    ResourceLocation::of(crate::java::trim(raw))?
                }
                // AlarmClockClothing is a Clothing; else `setItem(item.canBeEquipped(), item)`
                _ => match script_complex(
                    self.scripts.item(item.script),
                    if matches!(&item.kind, Kind::AlarmClockClothing(..)) {
                        "bodylocation"
                    } else {
                        "canbeequipped"
                    },
                ) {
                    Some(raw) => ResourceLocation::of(crate::java::trim(raw))?,
                    None => {
                        return Err(format!(
                            "not ported: Dressup of {full_type} (not worn anywhere)"
                        ))
                    }
                },
            };
            self.items[id] = item;
            if slots.iter().any(|(l, _)| *l == location) {
                return Err(format!(
                    "not ported: WornItems.setItem replacing {location} while dressing"
                ));
            }
            slots.push((location, id));
        }
        // WornItems.addItemsToItemContainer
        for (_, id) in &slots {
            let holes = self.items[*id].visual.as_ref().map_or(0, |v| {
                v.holes
                    .as_ref()
                    .map_or(0, |h| h.iter().filter(|b| **b != 0).count() as i32)
            });
            let max = self.items[*id].condition_max;
            self.items[*id].set_condition_no_sound(max - holes * 3);
            self.add_item(root, *id)?;
        }
        Ok(slots)
    }

    /// zombie.inventory.CompressIdenticalItems.save of `items` alone: the groups, without the container around them.
    pub fn saved_groups(&self, items: &[ItemId]) -> Result<SavedGroups, String> {
        let mut w = ByteBufferWriter::new();
        let saved = self.compress_identical_items_save(&mut w, items)?;
        let bytes = w.bytes();
        if bytes.len() < 2 {
            return Err("CompressIdenticalItems.save wrote no count".into());
        }
        let mut types: Vec<String> = Vec::new();
        for id in &saved {
            let t = &self.items[*id].full_type;
            if !types.contains(t) {
                types.push(t.clone());
            }
        }
        Ok(SavedGroups {
            count: i16::from_be_bytes([bytes[0], bytes[1]]),
            bytes: bytes[2..].to_vec(),
            saved,
            types,
        })
    }
}

/// What `IsoPlayer.save` stores of the inventory: `ItemContainer.save`'s bytes and the indexes that refer to its items.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PlayerInventoryBlob {
    /// `ItemContainer.save`: type, explored, the groups, looted, capacity.
    pub container: Vec<u8>,
    /// `IsoGameCharacter.save`: `inventory.getItems().indexOf(leftHandItem)` and the right hand's (-1: none).
    pub left_hand: i32,
    pub right_hand: i32,
    /// `IsoPlayer.save`: each worn item's body location and `savedInventoryItems.indexOf(item)`.
    pub worn: Vec<(String, i16)>,
    /// `savedInventoryItems.indexOf(primary/secondary hand item)`
    pub primary: i16,
    pub secondary: i16,
}

/// The outer fields of `ItemContainer.save` of the character's inventory around its parts' groups, concatenated: the
/// outfit `Dressup` added first, then everything added later. `CompressIdenticalItems` groups by type in first-seen
/// order, so two lists with no type in common save exactly as the joined list would; a shared type is an `Err`.
pub fn join_container(
    type_name: &str,
    explored: bool,
    has_been_looted: bool,
    capacity: i32,
    parts: &[&SavedGroups],
) -> Result<Vec<u8>, String> {
    let mut seen: Vec<&String> = Vec::new();
    for part in parts {
        for t in &part.types {
            if seen.contains(&t) {
                return Err(format!(
                    "not ported: the outfit and the inventory both hold {t} (CompressIdenticalItems would merge them)"
                ));
            }
            seen.push(t);
        }
    }
    let count = parts
        .iter()
        .try_fold(0_i16, |n, p| n.checked_add(p.count))
        .ok_or("too many item groups")?;
    let mut w = ByteBufferWriter::new();
    write_string(&mut w, Some(type_name));
    w.put(i8::from(explored));
    w.put_short(count);
    for part in parts {
        w.put_bytes(&part.bytes);
    }
    w.put(i8::from(has_been_looted));
    w.put_int(capacity);
    Ok(w.bytes().to_vec())
}

/// zombie.inventory.ItemContainer.save and the indexes `IsoGameCharacter.save` / `IsoPlayer.save` write, for a
/// character whose outfit lives in its own arena (`outfit`: the items `Dressup` made and their worn slots) beside the
/// live inventory (`live`, with its equipment). The outfit's items come first in the container, as `Dressup` adds
/// them before anything else. PLACEHOLDER: a worn slot of the live equipment together with outfit slots (the group
/// order that merges them is not available here), and a type shared by both arenas, are an `Err`.
pub fn player_inventory_blob<'a>(
    scripts: &'a super::Scripts<'a>,
    sandbox: &crate::zombie::sandbox_options::SandboxOptions,
    game_time: &crate::zombie::game_time::GameTime,
    equipped_multiplier: f64,
    outfit: Option<(
        &mut crate::zombie::characters::player_inventory::PlayerInventory,
        &[(ResourceLocation, ItemId)],
    )>,
    live: &mut crate::zombie::characters::player_inventory::PlayerInventory,
) -> Result<PlayerInventoryBlob, String> {
    // the outfit: its groups, and its worn slots as saved indexes
    let mut outfit_groups = SavedGroups::default();
    let mut outfit_items = 0_usize;
    let mut worn: Vec<(String, i16)> = Vec::new();
    if let Some((arena, slots)) = outfit {
        let root = arena.root;
        arena.with_world(scripts, sandbox, game_time, equipped_multiplier, |w| {
            w.use_registry_ids();
            let items = w.containers[root].items.clone();
            outfit_items = items.len();
            outfit_groups = w.saved_groups(&items)?;
            for (location, id) in slots {
                let index = outfit_groups
                    .saved
                    .iter()
                    .position(|s| s == id)
                    .map_or(-1, |i| i as i16);
                worn.push((location.to_string(), index));
            }
            Ok(())
        })?;
    }
    let root = live.root;
    let mut live_groups = SavedGroups::default();
    let mut container = (String::new(), false, false, 0_i32);
    let (mut left, mut right) = (-1_i32, -1_i32);
    let (mut primary, mut secondary) = (-1_i16, -1_i16);
    let saved_offset = outfit_groups.saved.len();
    live.with_equipment_world(
        scripts,
        sandbox,
        game_time,
        equipped_multiplier,
        |w, equipment| {
            w.use_registry_ids();
            let items = w.containers[root].items.clone();
            live_groups = w.saved_groups(&items)?;
            let c = &w.containers[root];
            container = (
                c.type_name.clone(),
                c.explored,
                c.has_been_looted,
                c.capacity,
            );
            let item_index = |id: Option<ItemId>| {
                id.and_then(|id| items.iter().position(|i| *i == id))
                    .map_or(-1, |i| (outfit_items + i) as i32)
            };
            let saved_index = |id: Option<ItemId>| {
                id.and_then(|id| live_groups.saved.iter().position(|i| *i == id))
                    .map_or(-1, |i| (saved_offset + i) as i16)
            };
            left = item_index(equipment.primary());
            right = item_index(equipment.secondary());
            primary = saved_index(equipment.primary());
            secondary = saved_index(equipment.secondary());
            if !equipment.worn().is_empty() && !worn.is_empty() {
                return Err(
                    "not ported: live worn items beside the new character's outfit (group order)"
                        .into(),
                );
            }
            for entry in equipment.worn() {
                worn.push((entry.location.to_string(), saved_index(Some(entry.item))));
            }
            Ok(())
        },
    )?;
    let bytes = join_container(
        &container.0,
        container.1,
        container.2,
        container.3,
        &[&outfit_groups, &live_groups],
    )?;
    Ok(PlayerInventoryBlob {
        container: bytes,
        left_hand: left,
        right_hand: right,
        worn,
        primary,
        secondary,
    })
}
