//! Bounded local IsoGameCharacter hand and WornItems ownership.
//! References are live arena handles, not duplicate item instances.
//! The caller owns action timing, Lua events, model resets, entity
//! registration, and unsupported ground drops.
use super::player_inventory::{effective_capacity, supported_item, TransferOutcome};
use super::traits::character_traits::CharacterTraits;
use super::worn_items::body_locations::{BodyLocation, BodyLocationGroup};
use crate::zombie::inventory::inventory_item::ItemType;
use crate::zombie::inventory::item_picker_roll::{
    floating_point_correction, script_bool, script_complex, script_float, script_str,
};
use crate::zombie::inventory::runtime::{ContainerId, ItemId, LiveItem, World};
use crate::zombie::scripting::{item::Item, objects::resource_location::ResourceLocation};
use std::rc::Rc;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HandSlot {
    Primary,
    Secondary,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HandEquip {
    Primary,
    Secondary,
    Both,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HandChange {
    pub slot: HandSlot,
    pub item: Option<ItemId>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WornEntry {
    pub location: ResourceLocation,
    pub item: ItemId,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct EquipmentChange {
    pub primary_changed: bool,
    pub secondary_changed: bool,
    pub worn_changed: bool,
    /// OnEquipPrimary/Secondary dispatch order. Includes nil-before-item
    /// transitions of ISEquipWeaponAction.complete.
    pub hand_events: Vec<HandChange>,
    /// Items no longer worn after the WornItems replacement/exclusion pass.
    /// They are still in the inventory.
    pub displaced: Vec<ItemId>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct EquipmentMovement {
    pub run_speed_modifier: f32,
    pub walk_speed_modifier: f32,
    pub combat_speed_modifier: f32,
    pub clothing_discomfort_modifier: f32,
    pub shoes_present: bool,
    pub shoes_condition: i32,
    pub wearing_gloves: bool,
    pub awkward_gloves: bool,
    pub clothing_can_ragdoll: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct EquipmentWeaponType {
    pub weapon: &'static str,
    pub ranged_weapon: bool,
}

#[derive(Clone, Debug, Default)]
pub struct PlayerEquipment {
    primary: Option<ItemId>,
    secondary: Option<ItemId>,
    worn: Vec<WornEntry>,
    // InventoryItem.setEquipParent is not simply isHandItem: clearing one
    // slot of a shared two-hand item clears its equipParent even if the
    // other hand still refers to it. Track the original setter order.
    equip_parents: Vec<ItemId>,
}

impl PlayerEquipment {
    pub fn primary(&self) -> Option<ItemId> {
        self.primary
    }
    pub fn secondary(&self) -> Option<ItemId> {
        self.secondary
    }
    /// Tests only: the hands without `validate_hand_item` (items the client cannot equip yet).
    #[cfg(test)]
    pub(crate) fn set_hands_unchecked(
        &mut self,
        primary: Option<ItemId>,
        secondary: Option<ItemId>,
    ) {
        self.primary = primary;
        self.secondary = secondary;
    }
    pub fn worn(&self) -> &[WornEntry] {
        &self.worn
    }
    pub fn worn_item(&self, location: &ResourceLocation) -> Option<ItemId> {
        self.worn
            .iter()
            .find(|w| &w.location == location)
            .map(|w| w.item)
    }
    pub fn is_hand_item(&self, item: ItemId) -> bool {
        self.primary == Some(item) || self.secondary == Some(item)
    }
    pub fn is_worn(&self, item: ItemId) -> bool {
        self.worn.iter().any(|w| w.item == item)
    }
    pub fn is_equipped(&self, item: ItemId) -> bool {
        self.is_hand_item(item) || self.is_worn(item)
    }
    pub fn has_equip_parent(&self, item: ItemId) -> bool {
        self.is_hand_item(item) && self.equip_parents.contains(&item)
    }

    /// IsoPlayer.load: distinct original Eyes and Nose locations for
    /// admitted clean static accessories. Other locations remain opaque.
    pub fn restore_clean_worn(
        &mut self,
        world: &World<'_>,
        root: ContainerId,
        location: ResourceLocation,
        item: ItemId,
    ) -> Result<(), String> {
        if !matches!(location.to_string().as_str(), "base:eyes" | "base:nose")
            || self
                .worn
                .iter()
                .any(|r| r.location == location || r.item == item)
            || !world.items.get(item).is_some_and(|i| {
                crate::zombie::inventory::runtime::item::is_clean_clothing(&i.full_type)
            })
        {
            return Err("unsupported or duplicate native worn slot".into());
        }
        validate_wearable(world, root, item, &location)?;
        self.worn.push(WornEntry { location, item });
        Ok(())
    }

    /// IsoGameCharacter.setPrimaryHandItem / setSecondaryHandItem.
    /// For ordinary non-activating items the caller applies OnEquip and
    /// model/animation events after observing the changed slot. A shared
    /// handle in both hands is legal and contributes weight only once.
    pub fn set_hand(
        &mut self,
        world: &World<'_>,
        root: ContainerId,
        slot: HandSlot,
        item: Option<ItemId>,
    ) -> Result<EquipmentChange, String> {
        if let Some(id) = item {
            validate_hand_item(world, root, id)?;
        }
        let target = match slot {
            HandSlot::Primary => &mut self.primary,
            HandSlot::Secondary => &mut self.secondary,
        };
        if *target == item {
            return Ok(EquipmentChange::default());
        }
        if let Some(old) = *target {
            self.equip_parents.retain(|&id| id != old);
        }
        if let Some(id) = item {
            if !self.equip_parents.contains(&id) {
                self.equip_parents.push(id);
            }
        }
        *target = item;
        Ok(EquipmentChange {
            primary_changed: slot == HandSlot::Primary,
            secondary_changed: slot == HandSlot::Secondary,
            hand_events: vec![HandChange { slot, item }],
            ..Default::default()
        })
    }

    /// ISEquipWeaponAction.complete, ordinary item subset. The original
    /// clears/reassigns the selected slots separately. Returns the ordered
    /// setter events so the adapter need not synthesize event ordering.
    pub fn equip_action(
        &mut self,
        world: &mut World<'_>,
        root: ContainerId,
        group: &BodyLocationGroup,
        item: ItemId,
        mode: HandEquip,
    ) -> Result<EquipmentChange, String> {
        validate_hand_item(world, root, item)?;
        let already = match mode {
            HandEquip::Primary => self.primary == Some(item) && self.secondary != Some(item),
            HandEquip::Secondary => self.secondary == Some(item) && self.primary != Some(item),
            HandEquip::Both => self.primary == Some(item) && self.secondary == Some(item),
        };
        if already {
            return Ok(EquipmentChange::default());
        }
        // All held items in this slice already exclude force-drop/activation.
        for id in [self.primary, self.secondary].into_iter().flatten() {
            validate_hand_item(world, root, id)?;
        }
        let mut change = self.remove_worn(world, root, group, item, true)?;
        let requires_both = |id: Option<ItemId>| {
            id.is_some_and(|i| {
                script_bool(
                    world.scripts.item(world.items[i].script),
                    "requiresEquippedBothHands",
                )
            })
        };
        let is_weapon =
            |id: Option<ItemId>| id.is_some_and(|i| world.items[i].item_type == ItemType::Weapon);
        let is_handgun = |id: Option<ItemId>| {
            is_weapon(id)
                && id.is_some_and(|i| {
                    script_str(world.scripts.item(world.items[i].script), "swingAnim")
                        == Some("Handgun")
                })
        };
        let mut set = |state: &mut Self, slot, id| -> Result<(), String> {
            let c = state.set_hand(world, root, slot, id)?;
            change.primary_changed |= c.primary_changed;
            change.secondary_changed |= c.secondary_changed;
            change.hand_events.extend(c.hand_events);
            Ok(())
        };
        match mode {
            HandEquip::Primary => {
                if requires_both(self.secondary) {
                    set(self, HandSlot::Secondary, None)?;
                }
                if self.secondary == Some(item) || self.secondary == self.primary {
                    set(self, HandSlot::Secondary, None)?;
                }
                if is_handgun(Some(item)) && is_weapon(self.secondary) {
                    set(self, HandSlot::Secondary, None)?;
                }
                if self.primary != Some(item) {
                    set(self, HandSlot::Primary, None)?;
                    set(self, HandSlot::Primary, Some(item))?;
                }
            }
            HandEquip::Secondary => {
                if requires_both(self.primary) {
                    set(self, HandSlot::Primary, None)?;
                }
                if self.primary == Some(item) || self.secondary == self.primary {
                    set(self, HandSlot::Primary, None)?;
                }
                if is_weapon(Some(item)) && is_handgun(self.primary) {
                    set(self, HandSlot::Primary, None)?;
                }
                if self.secondary != Some(item) {
                    set(self, HandSlot::Secondary, None)?;
                    set(self, HandSlot::Secondary, Some(item))?;
                }
            }
            HandEquip::Both => {
                set(self, HandSlot::Primary, None)?;
                set(self, HandSlot::Secondary, None)?;
                set(self, HandSlot::Primary, Some(item))?;
                set(self, HandSlot::Secondary, Some(item))?;
            }
        }
        Ok(change)
    }

    /// ISUnequipAction.complete, ordinary local items. Unlike
    /// removeFromHands, a shared two-hand weapon clears secondary first.
    pub fn unequip_action(
        &mut self,
        world: &mut World<'_>,
        root: ContainerId,
        group: &BodyLocationGroup,
        item: ItemId,
    ) -> Result<EquipmentChange, String> {
        if !self.is_equipped(item) {
            return Err("unequip action requires a currently equipped item".into());
        }
        let live = owned_item(world, root, item)?;
        let script = world.scripts.item(live.script);
        let both_weapon = script_bool(script, "twoHandWeapon")
            || script_bool(script, "requiresEquippedBothHands");
        let mut change = self.remove_worn(world, root, group, item, true)?;
        let mut set = |state: &mut Self, slot| -> Result<(), String> {
            let c = state.set_hand(world, root, slot, None)?;
            change.primary_changed |= c.primary_changed;
            change.secondary_changed |= c.secondary_changed;
            change.hand_events.extend(c.hand_events);
            Ok(())
        };
        if self.primary == Some(item) {
            if both_weapon && self.secondary == Some(item) {
                set(self, HandSlot::Secondary)?;
            }
            set(self, HandSlot::Primary)?;
        }
        if self.secondary == Some(item) {
            if both_weapon && self.primary == Some(item) {
                set(self, HandSlot::Primary)?;
            }
            set(self, HandSlot::Secondary)?;
        }
        Ok(change)
    }

    /// WeaponType.getWeaponType(IsoGameCharacter, primary, secondary),
    /// not the HandWeapon-only overload (two hands must actually hold it).
    pub fn weapon_type(&self, world: &World<'_>) -> Result<EquipmentWeaponType, String> {
        self.weapon_type_for_items(&world.scripts.manager.items, &world.items)
    }

    /// Read-only frame query: arena handles already refer to the installed
    /// script index. No WorldDictionary or item-name index is required.
    pub fn weapon_type_for_items(
        &self,
        scripts: &[Item],
        items: &[LiveItem],
    ) -> Result<EquipmentWeaponType, String> {
        let Some(id) = self.primary else {
            return Ok(EquipmentWeaponType {
                weapon: "",
                ranged_weapon: false,
            });
        };
        let item = items.get(id).ok_or("unknown primary handle")?;
        if item.item_type != ItemType::Weapon {
            return Ok(EquipmentWeaponType {
                weapon: "",
                ranged_weapon: false,
            });
        }
        let script = scripts.get(item.script).ok_or("unknown primary script")?;
        let swing = script_str(script, "swingAnim").ok_or("missing HandWeapon swing animation")?;
        let both = self.secondary == Some(id) && script_bool(script, "twoHandWeapon");
        let (weapon, ranged_weapon) = if swing.eq_ignore_ascii_case("Stab") {
            ("knife", false)
        } else if swing.eq_ignore_ascii_case("Heavy") {
            ("heavy", false)
        } else if swing.eq_ignore_ascii_case("Throw") {
            ("throwing", true)
        } else if script_bool(script, "ranged") {
            (if both { "firearm" } else { "handgun" }, true)
        } else if both {
            (
                if swing.eq_ignore_ascii_case("Spear") {
                    "spear"
                } else if item.type_name == "Chainsaw" {
                    "chainsaw"
                } else {
                    "2handed"
                },
                false,
            )
        } else {
            ("1handed", false)
        };
        Ok(EquipmentWeaponType {
            weapon,
            ranged_weapon,
        })
    }

    /// IsoGameCharacter.removeFromHands, primary before secondary.
    pub fn remove_from_hands(
        &mut self,
        world: &World<'_>,
        root: ContainerId,
        item: ItemId,
    ) -> Result<EquipmentChange, String> {
        let mut change = EquipmentChange::default();
        if self.primary == Some(item) {
            let c = self.set_hand(world, root, HandSlot::Primary, None)?;
            change.primary_changed = c.primary_changed;
            change.hand_events.extend(c.hand_events);
        }
        if self.secondary == Some(item) {
            let c = self.set_hand(world, root, HandSlot::Secondary, None)?;
            change.secondary_changed = c.secondary_changed;
            change.hand_events.extend(c.hand_events);
        }
        Ok(change)
    }

    /// WornItems.setItem: remove previous same-location item (single slots),
    /// then exclusive locations, then an existing reference to this item,
    /// then insert in the original BodyLocationGroup order.
    /// IsoGameCharacter.setWornItem calls process-item hooks for the old
    /// same-slot item and new item only, not all excluded items.
    ///
    /// The original forceDropTooHeavy branch can spawn a world item with RNG.
    /// Reject that branch before mutation until the caller supports it.
    pub fn set_worn(
        &mut self,
        world: &mut World<'_>,
        root: ContainerId,
        group: &BodyLocationGroup,
        location: &ResourceLocation,
        item: Option<ItemId>,
        force_drop_too_heavy: bool,
    ) -> Result<EquipmentChange, String> {
        find_location(group, location)?;
        let current = self.worn_item(location);
        if current == item {
            return Ok(EquipmentChange::default());
        }
        if let Some(id) = item {
            validate_wearable(world, root, id, location)?;
            // Ordinary ISWearClothing.complete does not remove hands for
            // Clothing (unlike wearable containers). The same live item
            // may therefore still be held; weight is discounted once.
        }
        // Work on a trial copy to check unsupported ground drop first.
        let mut trial = self.clone();
        set_worn_entry(&mut trial.worn, group, location, item)?;
        if force_drop_too_heavy {
            if let Some(old) = current {
                // ItemContainer.hasRoomFor(character, old): the root's
                // capacity weight is measured AFTER WornItems.setItem,
                // then unequipped incoming weight is added (even though
                // this old item is already in the inventory).
                let weight = trial.carry_weight(world, root)?;
                if !world.is_item_allowed(root, old)
                    || floating_point_correction(weight) + world.unequipped_weight(old)
                        > world.container_capacity(root) as f32
                {
                    return Err("not ported: worn item removal requires forced ground drop".into());
                }
            }
        }
        let displaced = self
            .worn
            .iter()
            .filter(|w| !trial.is_worn(w.item))
            .map(|w| w.item)
            .collect();
        self.worn = trial.worn;
        if let Some(old) = current {
            world.add_to_process_items_remove(old);
        }
        if let Some(new) = item {
            world.add_to_process_items(new);
        }
        Ok(EquipmentChange {
            worn_changed: true,
            displaced,
            ..Default::default()
        })
    }

    /// IsoGameCharacter.removeWornItem. The ordinary supported locations
    /// are single slots; the original location-based removal for multi
    /// slots does not remove the selected item, so reject it explicitly.
    pub fn remove_worn(
        &mut self,
        world: &mut World<'_>,
        root: ContainerId,
        group: &BodyLocationGroup,
        item: ItemId,
        force_drop_too_heavy: bool,
    ) -> Result<EquipmentChange, String> {
        let Some(location) = self
            .worn
            .iter()
            .find(|w| w.item == item)
            .map(|w| w.location.clone())
        else {
            return Ok(EquipmentChange::default());
        };
        if find_location(group, &location)?.multi_item.get() {
            return Err("not ported: multi-item worn slot removal".into());
        }
        self.set_worn(world, root, group, &location, None, force_drop_too_heavy)
    }

    /// Reconcile raw arena mutation (consumption/removal/transfer). No
    /// reference may outlive its inventory membership. Equipped transfers
    /// should use the explicit helper, which requires unequip first.
    pub(super) fn reconcile(
        &mut self,
        world: &mut World<'_>,
        root: ContainerId,
    ) -> EquipmentChange {
        let owned = |id| owned_item(world, root, id).is_ok();
        let primary_changed = self.primary.is_some_and(|id| !owned(id));
        let secondary_changed = self.secondary.is_some_and(|id| !owned(id));
        if primary_changed {
            self.primary = None;
        }
        if secondary_changed {
            self.secondary = None;
        }
        self.equip_parents.retain(|&id| owned(id));
        let displaced: Vec<_> = self
            .worn
            .iter()
            .filter(|w| !owned(w.item))
            .map(|w| w.item)
            .collect();
        self.worn.retain(|w| owned(w.item));
        for &id in &displaced {
            world.add_to_process_items_remove(id);
        }
        EquipmentChange {
            primary_changed,
            secondary_changed,
            worn_changed: !displaced.is_empty(),
            displaced,
            ..Default::default()
        }
    }

    /// IsoGameCharacter.getInventoryWeight, root's getCapacityWeight.
    /// ItemContainer.getContentsWeight remains the unequipped sum.
    /// Attached and fake-equipped special cases are not admitted here.
    pub fn carry_weight(&self, world: &World<'_>, root: ContainerId) -> Result<f32, String> {
        let container = world.containers.get(root).ok_or("unknown inventory root")?;
        let mut total = 0.0_f32;
        let mut seen = std::collections::HashSet::with_capacity(container.items.len());
        for &id in &container.items {
            if supported_item(world, id)?.container != Some(root) || !seen.insert(id) {
                return Err("inconsistent item ownership".into());
            }
            total += if self.is_equipped(id) {
                world.equipped_weight(id)
            } else {
                world.unequipped_weight(id)
            };
        }
        if !total.is_finite() {
            return Err("non-finite inventory weight".into());
        }
        Ok(total)
    }

    /// ItemContainer.getCapacityWeight: non-character containers have no
    /// equipped discount, unlike the player's root.
    pub fn capacity_weight(
        &self,
        world: &World<'_>,
        root: ContainerId,
        container: ContainerId,
    ) -> Result<f32, String> {
        if root == container {
            self.carry_weight(world, root)
        } else {
            super::player_inventory::carry_weight(world, container)
        }
    }

    pub fn free_capacity(
        &self,
        world: &World<'_>,
        root: ContainerId,
        container: ContainerId,
        traits: &CharacterTraits,
    ) -> Result<f32, String> {
        Ok((effective_capacity(world, root, container, traits)? as f32
            - floating_point_correction(self.capacity_weight(world, root, container)?))
        .max(0.0))
    }

    pub fn has_room_for_item(
        &self,
        world: &World<'_>,
        root: ContainerId,
        container: ContainerId,
        item: ItemId,
        traits: &CharacterTraits,
    ) -> Result<bool, String> {
        supported_item(world, item)?;
        effective_capacity(world, root, container, traits)?;
        if !world.is_item_allowed(container, item) {
            return Ok(false);
        }
        self.has_room_for_weight(
            world,
            root,
            container,
            world.unequipped_weight(item),
            traits,
        )
    }

    pub fn has_room_for_weight(
        &self,
        world: &World<'_>,
        root: ContainerId,
        container: ContainerId,
        incoming: f32,
        traits: &CharacterTraits,
    ) -> Result<bool, String> {
        if !incoming.is_finite() {
            return Err("non-finite incoming weight".into());
        }
        let capacity = effective_capacity(world, root, container, traits)?;
        Ok(
            floating_point_correction(self.capacity_weight(world, root, container)?) + incoming
                <= capacity as f32,
        )
    }

    /// The ordinary transfer completion is valid only after unequipping.
    /// Retains the existing stable arena handle and original favorite check.
    pub fn transfer_item(
        &self,
        world: &mut World<'_>,
        root: ContainerId,
        src: ContainerId,
        dest: ContainerId,
        item: ItemId,
        traits: &CharacterTraits,
    ) -> Result<TransferOutcome, String> {
        if self.is_equipped(item) && src != dest {
            return Err("equipped item must be unequipped before transfer".into());
        }
        super::player_inventory::transfer_item_with_equipment(
            world,
            root,
            src,
            dest,
            item,
            traits,
            Some(self),
        )
    }

    /// Session-only transfer permitting `"floor"` (`Ground`) as source or destination.
    pub fn transfer_item_with_floor(
        &self,
        world: &mut World<'_>,
        root: ContainerId,
        src: ContainerId,
        dest: ContainerId,
        item: ItemId,
        traits: &CharacterTraits,
    ) -> Result<TransferOutcome, String> {
        if self.is_equipped(item) && src != dest {
            return Err("equipped item must be unequipped before transfer".into());
        }
        super::player_inventory::transfer_item_with_equipment_and_floor(
            world,
            root,
            src,
            dest,
            item,
            traits,
            Some(self),
        )
    }

    /// IsoGameCharacter.updateSpeedModifiers / updateDiscomfortModifiers,
    /// ordinary Clothing only. The separate calcRunSpeedModByClothing
    /// method is not used by updateSpeedModifiers in this version.
    pub fn movement_modifiers(
        &self,
        world: &World<'_>,
        traits: &CharacterTraits,
    ) -> Result<EquipmentMovement, String> {
        self.movement_modifiers_for_items(&world.scripts.manager.items, &world.items, traits)
    }

    pub fn movement_modifiers_for_items(
        &self,
        scripts: &[Item],
        items: &[LiveItem],
        traits: &CharacterTraits,
    ) -> Result<EquipmentMovement, String> {
        let has_tag = |item: &LiveItem, tag: &str| -> Result<bool, String> {
            let script = scripts.get(item.script).ok_or("unknown worn item script")?;
            Ok(script.tags.contains(&ResourceLocation::of(tag)?))
        };
        let shoe = self.worn_item(&ResourceLocation::of("Shoes")?);
        let gloves = self.worn_item(&ResourceLocation::of("Hands")?);
        let mut result = EquipmentMovement {
            run_speed_modifier: 1.0,
            walk_speed_modifier: 1.0,
            combat_speed_modifier: 1.0,
            clothing_discomfort_modifier: 0.0,
            shoes_present: shoe.is_some(),
            shoes_condition: 0,
            wearing_gloves: gloves.is_some(),
            awkward_gloves: false,
            clothing_can_ragdoll: true,
        };
        let desensitized = traits.get(&ResourceLocation::of("Desensitized")?);
        for worn in &self.worn {
            let item = items.get(worn.item).ok_or("unknown worn handle")?;
            if item.item_type != ItemType::Clothing {
                return Err("not ported: non-clothing wearable modifiers".into());
            }
            let script = scripts.get(item.script).ok_or("unknown worn script")?;
            result.combat_speed_modifier += script_float(script, "combatSpeedModifier") - 1.0;
            if !desensitized {
                result.clothing_discomfort_modifier += script_float(script, "discomfortModifier");
            }
            if has_tag(item, "base:noragdoll")? {
                result.clothing_can_ragdoll = false;
            }
        }
        result.clothing_discomfort_modifier = result.clothing_discomfort_modifier.max(0.0);
        if let Some(id) = shoe {
            result.shoes_condition = items.get(id).ok_or("unknown shoe handle")?.condition;
        }
        if !result.shoes_present || result.shoes_condition == 0 {
            result.run_speed_modifier *= 0.85;
            result.walk_speed_modifier *= 0.85;
        }
        if let Some(id) = gloves {
            result.awkward_gloves = has_tag(
                items.get(id).ok_or("unknown glove handle")?,
                "base:awkwardgloves",
            )?;
        }
        Ok(result)
    }
}

/// zombie.characters.WornItems.WornItems.setItem: remove the previous single-slot item,
/// exclusive slots and a previous reference to this item, then insert in group order.
pub(super) fn set_worn_entry(
    worn: &mut Vec<WornEntry>,
    group: &BodyLocationGroup,
    location: &ResourceLocation,
    item: Option<ItemId>,
) -> Result<(), String> {
    let loc = find_location(group, location)?;
    let index = group.index_of(&loc.id);
    let mut ordered = Vec::with_capacity(worn.len() + 1);
    let mut insert_at = None;
    for entry in worn.iter() {
        let old_loc = find_location(group, &entry.location)?;
        if (!loc.multi_item.get() && &entry.location == location)
            || loc.is_exclusive(&old_loc.id)
            || item == Some(entry.item)
        {
            continue;
        }
        if insert_at.is_none() && group.index_of(&old_loc.id) > index {
            insert_at = Some(ordered.len());
        }
        ordered.push(entry.clone());
    }
    if let Some(id) = item {
        ordered.insert(
            insert_at.unwrap_or(ordered.len()),
            WornEntry {
                location: location.clone(),
                item: id,
            },
        );
    }
    *worn = ordered;
    Ok(())
}

fn find_location(
    group: &BodyLocationGroup,
    id: &ResourceLocation,
) -> Result<Rc<BodyLocation>, String> {
    let locations = group.locations.borrow();
    let mut matches = locations
        .iter()
        .filter(|l| ResourceLocation::of(&l.id.java_to_string()).is_ok_and(|s| &s == id));
    let found = matches
        .next()
        .cloned()
        .ok_or_else(|| format!("unknown body location {id}"))?;
    if matches.next().is_some() {
        return Err(format!("duplicate body location {id}"));
    }
    Ok(found)
}

pub(super) fn owned_item<'w>(
    world: &'w World<'_>,
    root: ContainerId,
    id: ItemId,
) -> Result<&'w LiveItem, String> {
    let it = world.items.get(id).ok_or("unknown equipment item handle")?;
    let c = world.containers.get(root).ok_or("unknown inventory root")?;
    if it.container != Some(root) || c.items.iter().filter(|&&x| x == id).count() != 1 {
        return Err("equipment item must belong to the player's root inventory".into());
    }
    Ok(it)
}

fn reject_special_equipment(world: &World<'_>, id: ItemId, item: &LiveItem) -> Result<(), String> {
    let script = world.scripts.item(item.script);
    if item.attached_slot >= 0
        || item.activated
        || item.can_be_activated
        || (script.has_components()
            && !(item.full_type == "Base.Hammer" && item.tool_head.is_some())
            && !crate::zombie::inventory::runtime::world::fresh_cutting_attributes(script)?)
        || item.fluid.is_some()
        || world.has_tag(id, "base:heavyitem")
        || world.has_tag(id, "base:replaceprimary")
        || world.has_tag(id, "base:keyring")
        || [
            "CorpseFemale",
            "CorpseMale",
            "Generator",
            "Animal",
            "CorpseAnimal",
        ]
        .iter()
        .any(|name| item.type_name.eq_ignore_ascii_case(name))
    {
        return Err("not ported: special, attached, activating, or component equipment".into());
    }
    Ok(())
}

pub fn validate_hand_item(world: &World<'_>, root: ContainerId, id: ItemId) -> Result<(), String> {
    let item = owned_item(world, root, id)?;
    if item.mirror.is_some() {
        return Ok(());
    }
    supported_item(world, id)?;
    // The new E67 HandWeapon oracle class is not yet wired into the native
    // player controller, combat or hand-save lifecycle. Only the existing
    // stock WindowTool representation has those validated integrations.
    if item.item_type == ItemType::Weapon
        && (!matches!(
            item.kind,
            crate::zombie::inventory::runtime::item::Kind::WindowTool
        ) || !crate::zombie::inventory::runtime::item::is_native_stock_weapon(&item.full_type))
    {
        return Err("not ported: general HandWeapon player equipment".into());
    }
    if !matches!(
        item.item_type,
        ItemType::Normal | ItemType::Literature | ItemType::Clothing | ItemType::Weapon
    ) && !(item.full_type == "Base.BlowTorch"
        && item.item_type == ItemType::Drainable
        && matches!(
            item.kind,
            crate::zombie::inventory::runtime::item::Kind::Drainable(_)
        ))
    {
        return Err("not ported: hand item class".into());
    }
    reject_special_equipment(world, id, item)
}

/// Original Clothing.getBodyLocation delegates the script's bodyLocation.
/// Runtime factory must have made a real Clothing item, not a ComboItem.
pub fn wearable_location(world: &World<'_>, id: ItemId) -> Result<ResourceLocation, String> {
    let item = world.items.get(id).ok_or("unknown wearable handle")?;
    if item.item_type != ItemType::Clothing
        || item.clothing().is_none()
        || !crate::zombie::inventory::runtime::item::is_clean_clothing(&item.full_type)
    {
        return Err("not ported: non-clothing wearable".into());
    }
    let script = world.scripts.item(item.script);
    let raw = script_complex(script, "bodylocation").ok_or("missing clothing body location")?;
    ResourceLocation::of(crate::java::trim(raw))
}

pub fn validate_wearable(
    world: &World<'_>,
    root: ContainerId,
    id: ItemId,
    location: &ResourceLocation,
) -> Result<(), String> {
    let item = owned_item(world, root, id)?;
    if item.broken || item.condition <= 0 {
        return Err("cannot wear broken clothing".into());
    }
    if wearable_location(world, id)? != *location {
        return Err("wearable body location mismatch".into());
    }
    reject_special_equipment(world, id, item)
}

#[cfg(test)]
mod tests {
    use super::super::player_inventory::{add_normal_item_type, PlayerInventory};
    use super::*;
    use crate::se::krka::kahlua::vm::object::Object;
    use crate::zombie::game_time::GameTime;
    use crate::zombie::inventory::runtime::Scripts;
    use crate::zombie::sandbox_options::SandboxOptions;
    use crate::zombie::scripting::item::{Item, Value};
    use crate::zombie::scripting::script_manager::{ScriptManager, ScriptModule};

    fn manager() -> ScriptManager {
        let mut manager = ScriptManager::default();
        manager.module_list.push(ScriptModule {
            name: "Base".into(),
            ..Default::default()
        });
        for (name, weight) in [("First", "2.0"), ("Second", "4.0"), ("Third", "1.0")] {
            let mut item = Item::new("Base", name);
            item.set("displayName", Value::Str(Some(name.into())));
            item.unported.push(("weight".into(), weight.into()));
            manager.item_parse_order.push(item.full_name());
            manager.items.push(item);
        }
        manager
    }

    fn group() -> BodyLocationGroup {
        BodyLocationGroup::new("Human").unwrap()
    }

    #[test]
    fn both_hands_share_one_handle_and_equipped_weight() {
        let manager = manager();
        let scripts = Scripts::new(&manager);
        let mut inv = PlayerInventory::new(1);
        let root = inv.root;
        let sandbox = SandboxOptions::default();
        let time = GameTime::default();
        let (a, b) = inv
            .with_equipment_world(&scripts, &sandbox, &time, 0.3, |w, e| {
                let a = add_normal_item_type(w, root, "Base.First")?.unwrap();
                let b = add_normal_item_type(w, root, "Base.Second")?.unwrap();
                assert_eq!(e.carry_weight(w, root)?, 6.0);
                let c = e.equip_action(w, root, &group(), a, HandEquip::Both)?;
                assert_eq!(
                    c.hand_events,
                    [
                        HandChange {
                            slot: HandSlot::Primary,
                            item: Some(a)
                        },
                        HandChange {
                            slot: HandSlot::Secondary,
                            item: Some(a)
                        },
                    ]
                );
                assert_eq!(e.primary(), Some(a));
                assert_eq!(e.secondary(), Some(a));
                assert!(e.has_equip_parent(a));
                assert_eq!(e.carry_weight(w, root)?, 4.6);
                assert_eq!(w.container_contents_weight(root), 6.0);
                // Exact Java behavior: clearing primary leaves secondary
                // equipped, but clears the raw equipParent field.
                e.set_hand(w, root, HandSlot::Primary, None)?;
                assert!(e.is_equipped(a));
                assert!(!e.has_equip_parent(a));
                assert_eq!(e.carry_weight(w, root)?, 4.6);
                Ok((a, b))
            })
            .unwrap();
        assert_eq!(inv.current_carry_weight().unwrap(), 4.6);
        assert_eq!(inv.equipment().secondary(), Some(a));
        inv.with_equipment_world(&scripts, &sandbox, &time, 0.3, |w, e| {
            e.equip_action(w, root, &group(), b, HandEquip::Primary)?;
            assert_eq!(e.carry_weight(w, root)?, 2.0_f32 * 0.3 + 4.0_f32 * 0.3);
            let c = e.equip_action(w, root, &group(), a, HandEquip::Primary)?;
            assert_eq!(
                c.hand_events,
                [
                    HandChange {
                        slot: HandSlot::Secondary,
                        item: None
                    },
                    HandChange {
                        slot: HandSlot::Primary,
                        item: None
                    },
                    HandChange {
                        slot: HandSlot::Primary,
                        item: Some(a)
                    },
                ]
            );
            assert_eq!(e.primary(), Some(a));
            assert_eq!(e.secondary(), None);
            assert_eq!(e.carry_weight(w, root)?, 4.6);
            Ok(())
        })
        .unwrap();
    }

    #[test]
    fn equipped_capacity_and_transfer_guard_preserve_ownership() {
        let manager = manager();
        let scripts = Scripts::new(&manager);
        let mut inv = PlayerInventory::new(1);
        let root = inv.root;
        let sandbox = SandboxOptions::default();
        let time = GameTime::default();
        let traits = CharacterTraits::default();
        inv.with_equipment_world(&scripts, &sandbox, &time, 0.3, |w, e| {
            w.containers[root].capacity = 5;
            let chest = w.new_container("crate", 20);
            let a = add_normal_item_type(w, root, "Base.Second")?.unwrap();
            let b = add_normal_item_type(w, chest, "Base.First")?.unwrap();
            assert!(e.set_hand(w, root, HandSlot::Primary, Some(b)).is_err());
            assert!(!e.has_room_for_item(w, root, root, b, &traits)?);
            e.set_hand(w, root, HandSlot::Primary, Some(a))?;
            assert!(e.has_room_for_item(w, root, root, b, &traits)?);
            assert!(e.transfer_item(w, root, root, chest, a, &traits).is_err());
            assert_eq!(
                e.transfer_item(w, root, chest, root, b, &traits)?,
                TransferOutcome::Moved
            );
            assert_eq!(w.items[b].container, Some(root));
            assert_eq!(e.carry_weight(w, root)?, 4.0_f32 * 0.3 + 2.0);
            // Removal by an existing raw inventory consumer must never
            // leave a dangling equipped arena handle.
            w.remove_item(root, a)?;
            Ok(())
        })
        .unwrap();
        assert_eq!(inv.equipment().primary(), None);
        assert_eq!(inv.current_carry_weight().unwrap(), 2.0);
    }

    #[test]
    fn naked_movement_and_stable_group_resolution() {
        let manager = manager();
        let scripts = Scripts::new(&manager);
        let world = World::new(&scripts, SandboxOptions::default(), 0.3, 1);
        let group = group();
        let eyes = Object::str("base:eyes");
        let hat = Object::str("base:hat");
        group.get_or_create_location(&eyes);
        group.get_or_create_location(&hat);
        group.set_exclusive(&eyes, &hat).unwrap();
        let e = PlayerEquipment::default();
        let movement = e
            .movement_modifiers(&world, &CharacterTraits::default())
            .unwrap();
        assert_eq!(
            (movement.run_speed_modifier, movement.walk_speed_modifier),
            (0.85, 0.85)
        );
        assert_eq!(movement.combat_speed_modifier, 1.0);
        assert!(!movement.shoes_present && !movement.wearing_gloves);
        let canonical_eyes = find_location(&group, &ResourceLocation::of("Eyes").unwrap()).unwrap();
        let canonical_hat = find_location(&group, &ResourceLocation::of("Hat").unwrap()).unwrap();
        assert!(canonical_eyes.is_exclusive(&canonical_hat.id));
    }

    #[test]
    #[ignore = "requires installed Project Zomboid 42.21 scripts and live Clothing factory"]
    fn installed_wearables_and_window_tools() {
        let path = std::path::PathBuf::from(std::env::var_os("PZ_ROOT").expect("PZ_ROOT"));
        let manager = ScriptManager::load(&path).unwrap();
        let scripts = Scripts::new(&manager);
        let mut inv = PlayerInventory::new(1);
        let root = inv.root;
        let sandbox = SandboxOptions::default();
        let time = GameTime::default();
        let group = group();
        let eyes = Object::str("base:eyes");
        group.get_or_create_location(&eyes);
        let location = ResourceLocation::of("Eyes").unwrap();
        inv.with_equipment_world(&scripts, &sandbox, &time, 0.3, |w, e| {
            let a =
                super::super::player_inventory::add_clothing_item_type(w, root, "Base.Glasses")?
                    .unwrap();
            let b = super::super::player_inventory::add_clothing_item_type(
                w,
                root,
                "Base.Glasses_Aviators",
            )?
            .unwrap();
            e.set_worn(w, root, &group, &location, Some(a), true)?;
            assert_eq!(e.worn_item(&location), Some(a));
            let c = e.set_worn(w, root, &group, &location, Some(b), true)?;
            assert_eq!(c.displaced, vec![a]);
            assert_eq!(e.worn_item(&location), Some(b));
            assert_eq!(w.items[a].container, Some(root));
            assert!(w.process_items_remove.contains(&a));
            assert!((e.carry_weight(w, root)? - 0.13).abs() < 1e-6);
            for (name, both_type) in [
                ("Base.Hammer", "1handed"),
                ("Base.Crowbar", "2handed"),
                ("Base.Plank", "2handed"),
            ] {
                let item = w.add_item_type(root, name)?.unwrap();
                e.equip_action(w, root, &group, item, HandEquip::Primary)?;
                assert_eq!(e.weapon_type(w)?.weapon, "1handed");
                e.equip_action(w, root, &group, item, HandEquip::Both)?;
                assert_eq!(e.weapon_type(w)?.weapon, both_type);
            }
            let gun = w.add_item_type(root, "Base.Pistol")?.unwrap();
            e.equip_action(w, root, &group, gun, HandEquip::Primary)?;
            assert_eq!(
                e.weapon_type(w)?,
                EquipmentWeaponType {
                    weapon: "handgun",
                    ranged_weapon: true
                }
            );
            Ok(())
        })
        .unwrap();
    }
}
