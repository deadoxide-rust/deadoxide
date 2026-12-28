//! `InventoryItem.save`/`load`, `Food.save`/`load`, `Literature.save`/`load`, `InventoryContainer.save`/`load`,
//! `InventoryItem.loadItem`, `ItemContainer.save`/`load` and `CompressIdenticalItems.save`/`load` on the live items of a
//! `World`.
//!
//! Every byte goes through `ByteBufferWriter` (the original's `ByteBuffer.put*`) in the original's order. A save is
//! read back by the same code that reads a save file of the game (the `loadItem` framing, the flag headers); what an
//! item of a class this port does not model would need (a visual, a component, an animal track, a texture) is
//! `Err("not ported ...")`.
use super::clothing::ClothingPatch;
use super::container::Container;
use super::item::{ContainerId, ItemId, Kind};
use super::visual::Visual;
use super::world::World;
use crate::java_nio::{
    pack_float_unit_to_byte, read_string, unpack_byte_to_float_unit, write_string, BitHeaderRead,
    BitHeaderWrite, ByteBuffer, ByteBufferWriter, HeaderSize,
};
use crate::se::krka::kahlua::j2se::kahlua_table_impl::{KahluaTable, LuaValue};
use crate::zombie::core::immutable_color::ImmutableColor;
use crate::zombie::inventory::item_picker_roll::unported;

impl World<'_> {
    /// InventoryItem.getModData: the table is made when it is first asked for.
    pub fn mod_data(&mut self, id: ItemId) -> &mut KahluaTable {
        self.items[id]
            .mod_data
            .get_or_insert_with(KahluaTable::default)
    }

    /// InventoryItem.setCustomName(boolean): the flag, and modData `customName` is the item's name.
    pub fn set_custom_name(&mut self, id: ItemId, custom: bool) {
        self.items[id].custom_name = custom;
        let name = self.items[id].name.clone();
        self.mod_data(id).rawset(
            LuaValue::String("customName".into()),
            LuaValue::String(name),
        );
    }

    /// InventoryItem.save (ByteBuffer, boolean) with the class overrides of Food, Literature and InventoryContainer (each
    /// writes `super.save` first). `id_value` is what goes into the id field: the item's own, or 0 where
    /// `CompressIdenticalItems` compares two items.
    fn save_item_as(
        &self,
        id: ItemId,
        w: &mut ByteBufferWriter,
        id_value: i32,
    ) -> Result<(), String> {
        if super::item::is_detachable_magazine(&self.items[id].full_type) {
            crate::zombie::characters::player_firearm::magazine(self, id)?;
        }
        self.save_base(id, w, id_value)?;
        match &self.items[id].kind {
            Kind::Food(_) => self.save_food(id, w),
            Kind::Literature(_) => self.save_literature(id, w),
            Kind::Combo | Kind::Drainable(_) => Ok(()),
            Kind::Key {
                key_id,
                number_of_key,
                ..
            } => {
                w.put_int(*key_id);
                w.put(*number_of_key);
                Ok(())
            }
            Kind::KeyRing {
                container: Some(c),
                weight_reduction,
                ..
            }
            | Kind::Bag {
                container: Some(c),
                weight_reduction,
                ..
            } => {
                w.put_int(self.containers[*c].id);
                w.put_int(*weight_reduction);
                self.container_save(*c, w).map(|_| ())
            }
            Kind::KeyRing {
                container: None, ..
            }
            | Kind::Bag {
                container: None, ..
            } => Err("inventory container missing inventory".into()),
            Kind::WindowTool => self.save_stock_hand_weapon(id, w),
            Kind::BrokenGlass(v) => {
                write_string(w, Some(&format!("brokenglass_1_{v}")));
                w.put(0);
                Ok(())
            }
            Kind::Clothing(data) => Self::save_clean_clothing(data, w),
            Kind::HandWeapon(_) => self.save_hand_weapon(id, w),
            Kind::AlarmClock(ac) => {
                ac.save(w);
                Ok(())
            }
            Kind::AlarmClockClothing(_, ac) => {
                self.save_clothing(id, w)?;
                ac.save(w);
                Ok(())
            }
            Kind::GeneralClothing(_) => self.save_clothing(id, w),
            Kind::WeaponPart(_) => Ok(()),
            Kind::Map(m) => {
                m.save(w);
                Ok(())
            }
            Kind::RuntimeKeyRing => Ok(()),
            Kind::Moveable(m) => {
                m.save(w);
                Ok(())
            }
            Kind::Radio(m, dd) => {
                m.save(w);
                w.put(1);
                dd.save(w);
                Ok(())
            }
        }
    }

    /// InventoryItem.save (ByteBuffer, boolean) of the item itself.
    pub fn save_item(&self, id: ItemId, w: &mut ByteBufferWriter) -> Result<(), String> {
        self.save_item_as(id, w, self.items[id].id)
    }

    /// InventoryItem.saveWithSize: an int length, then `save`.
    pub fn save_item_with_size(&self, id: ItemId, w: &mut ByteBufferWriter) -> Result<(), String> {
        self.save_item_with_size_as(id, w, self.items[id].id)
    }

    fn save_item_with_size_as(
        &self,
        id: ItemId,
        w: &mut ByteBufferWriter,
        id_value: i32,
    ) -> Result<(), String> {
        let position1 = w.position();
        w.put_int(0);
        let position2 = w.position();
        self.save_item_as(id, w, id_value)?;
        let position3 = w.position();
        w.set_position(position1)?;
        w.put_int((position3 - position2) as i32);
        w.set_position(position3)
    }

    /// zombie.inventory.InventoryItem.save
    fn save_base(&self, id: ItemId, w: &mut ByteBufferWriter, id_value: i32) -> Result<(), String> {
        let it = &self.items[id];
        if it.fluid.is_some() {
            return Err(unported("InventoryItem.save entity components"));
        }
        w.put_short(it.registry_id);
        w.put(-1);
        w.put_int(id_value);
        let mut header = BitHeaderWrite::alloc_write(HeaderSize::Byte, w);
        let uses = self.current_uses(id);
        if it.custom_color {
            header.add_flags(2);
        }
        if uses != 1 {
            header.add_flags(1);
            w.put_int(uses);
        }
        if it.condition != it.condition_max {
            header.add_flags(4);
            w.put(it.condition as i8);
        }
        if let Kind::Clothing(data) = &it.kind {
            Self::validate_native_clothing_visual(data, &it.full_type)?;
            if it.custom_color && it.col != [1.0; 4] {
                return Err(unported("custom clothing color"));
            }
            header.add_flags(8);
            data.visual.save(w)?;
        }
        if !matches!(it.kind, Kind::Clothing(_)) {
            if let Some(v) = &it.visual {
                header.add_flags(8);
                v.save(w);
            }
        }
        if it.custom_color
            && (it.col[0] != 1.0 || it.col[1] != 1.0 || it.col[2] != 1.0 || it.col[3] != 1.0)
        {
            header.add_flags(16);
            for c in it.col {
                w.put(pack_float_unit_to_byte(c));
            }
        }
        if it.item_capacity != -1.0f32 {
            header.add_flags(32);
            w.put_float(it.item_capacity);
        }
        let mut bits = BitHeaderWrite::alloc_write(HeaderSize::Integer, w);
        if let Some(t) = it.mod_data.as_ref().filter(|t| !t.entries.is_empty()) {
            bits.add_flags(1);
            t.save(w);
        }
        if it.activated {
            bits.add_flags(2);
        }
        if it.have_been_repaired != 0 {
            bits.add_flags(4);
            w.put_short(it.have_been_repaired as i16);
        }
        if it.name != it.original_name {
            bits.add_flags(8);
            write_string(w, Some(&it.name));
        }
        if let Some(d) = &it.byte_data {
            bits.add_flags(16);
            w.put_int(d.len() as i32);
            w.put_bytes(d);
        }
        if !it.extra_items.is_empty() {
            bits.add_flags(32);
            w.put_int(it.extra_items.len() as i32);
            for t in &it.extra_items {
                w.put_short(self.scripts.registry_id(t));
            }
        }
        if it.custom_name {
            bits.add_flags(64);
        }
        if it.custom_weight {
            bits.add_flags(128);
            w.put_float(self.actual_weight(id));
        }
        if it.key_id != -1 {
            bits.add_flags(256);
            w.put_int(it.get_key_id());
        }
        if it.remote_control_id != -1 || it.remote_range != 0 {
            bits.add_flags(1024);
            w.put_int(it.remote_control_id);
            w.put_int(it.remote_range);
        }
        if it.color_red != 1.0 || it.color_green != 1.0 || it.color_blue != 1.0 {
            bits.add_flags(2048);
            w.put(pack_float_unit_to_byte(it.color_red));
            w.put(pack_float_unit_to_byte(it.color_green));
            w.put(pack_float_unit_to_byte(it.color_blue));
        }
        if let Some(s) = &it.worker {
            bits.add_flags(4096);
            write_string(w, Some(s));
        }
        if it.wet_cooldown != -1.0f32 {
            bits.add_flags(8192);
            w.put_float(it.wet_cooldown);
        }
        if it.favorite {
            bits.add_flags(16384);
        }
        if let Some(s) = &it.stash_map {
            bits.add_flags(32768);
            write_string(w, Some(s));
        }
        if it.zombie_infected {
            bits.add_flags(65536);
        }
        if it.current_ammo_count != 0 {
            bits.add_flags(131072);
            w.put_int(it.current_ammo_count);
        }
        if it.attached_slot != -1 {
            bits.add_flags(262144);
            w.put_int(it.attached_slot);
        }
        if let Some(s) = &it.attached_slot_type {
            bits.add_flags(524288);
            write_string(w, Some(s));
        }
        if let Some(s) = &it.attached_to_model {
            bits.add_flags(1048576);
            write_string(w, Some(s));
        }
        if it.max_capacity != -1 {
            bits.add_flags(2097152);
            w.put_int(it.max_capacity);
        }
        if it.recorded_media_index >= 0 {
            bits.add_flags(4194304);
            w.put_short(it.recorded_media_index);
        }
        if it.world_scale != 1.0f32 {
            bits.add_flags(16777216);
            w.put_float(it.world_scale);
        }
        if it.is_initialised {
            bits.add_flags(33554432);
        }
        // `requiresEntitySave()` (the item has components), `animalTracks` and a `texture` that differs from the
        // script's icon (flag 268435456): none exists for the classes modelled here (the booted server makes its items
        // without a texture; the loader refuses a save that carries one)
        if let Some(origin) = &it.key_origin {
            if !matches!(it.kind, Kind::Key { .. })
                || !matches!(it.full_type.as_str(), "Base.Key1" | "Base.CarKey")
            {
                return Err(unported("key Attributes component owner"));
            }
            if origin.len() > 3
                || origin.iter().enumerate().any(|(i, (id, _))| {
                    !(5..=7).contains(id) || origin[..i].iter().any(|(prev, _)| prev == id)
                })
            {
                return Err(unported("key Attributes component members"));
            }
            bits.add_flags(67108864);
            w.put(1 + if it.key_script_info.is_some() { 1 } else { 0 }); // GameEntity component count
            w.put_int(if origin.is_empty() {
                3
            } else {
                5 + 5 * origin.len() as i32
            });
            w.put_short(1); // ComponentType.Attributes
            if origin.is_empty() {
                w.put(0);
            } else {
                w.put(8); // AttributeContainer sparse byte IDs
                w.put_short(origin.len() as i16);
                for &(id, value) in origin {
                    w.put(id as i8);
                    w.put_int(value);
                }
            }
            if let Some(script) = &it.key_script_info {
                if script != &it.full_type {
                    return Err(unported("key original script mismatch"));
                }
                w.put_int(6 + script.len() as i32);
                w.put_short(9); // ComponentType.Script
                w.put(1); // originalIsItem
                w.put(1); // has originalScript
                write_string(w, Some(script));
            }
        } else if !it.components.is_empty() {
            bits.add_flags(67108864);
            w.put(it.components.len() as i8);
            for (id, bytes) in &it.components {
                w.put_int(bytes.len() as i32 + 2);
                w.put_short(*id);
                w.put_bytes(bytes);
            }
        } else if !it.weapon_attribute_order.is_empty() {
            bits.add_flags(67108864);
            self.save_weapon_attributes(id, w)?;
        } else if it.weapon_script_info || it.tool_head.is_some() || it.sharpness.is_some() {
            return Err(unported("weapon Attributes component missing members"));
        } else if it.key_script_info.is_some() {
            return Err(unported("key Script component without Attributes"));
        }
        if it.model_index > -1 {
            bits.add_flags(536870912);
            w.put_int(it.model_index);
        }
        if it.world_x_rotation != 0.0f32
            || it.world_y_rotation != 0.0f32
            || it.world_z_rotation != -1.0f32
        {
            bits.add_flags(1073741824);
            w.put_float(it.world_x_rotation);
            w.put_float(it.world_y_rotation);
            w.put_float(it.world_z_rotation);
        }
        if !bits.equals(0) {
            header.add_flags(64);
            bits.write(w)?;
        } else {
            w.set_position(bits.start_position())?;
        }
        header.write(w)
    }

    /// zombie.inventory.types.Food.save (after `super.save`)
    fn save_food(&self, id: ItemId, w: &mut ByteBufferWriter) -> Result<(), String> {
        let it = &self.items[id];
        let Kind::Food(f) = &it.kind else {
            return Ok(());
        };
        w.put_float(it.age);
        w.put_float(it.last_aged);
        let mut header = BitHeaderWrite::alloc_write(HeaderSize::Byte, w);
        if f.calories != 0.0 || f.proteins != 0.0 || f.lipids != 0.0 || f.carbohydrates != 0.0 {
            header.add_flags(1);
            w.put_float(f.calories);
            w.put_float(f.proteins);
            w.put_float(f.lipids);
            w.put_float(f.carbohydrates);
        }
        if f.hung_change != 0.0 {
            header.add_flags(2);
            w.put_float(f.hung_change);
        }
        if f.base_hunger != 0.0 {
            header.add_flags(4);
            w.put_float(f.base_hunger);
        }
        if it.unhappy_change != 0.0 {
            header.add_flags(8);
            w.put_float(it.unhappy_change);
        }
        if it.boredom_change != 0.0 {
            header.add_flags(16);
            w.put_float(it.boredom_change);
        }
        if f.thirst_change != 0.0 {
            header.add_flags(32);
            w.put_float(f.thirst_change);
        }
        let mut bits = BitHeaderWrite::alloc_write(HeaderSize::Integer, w);
        if f.heat != 1.0 {
            bits.add_flags(1);
            w.put_float(f.heat);
        }
        if f.last_cook_minute != 0 {
            bits.add_flags(2);
            w.put_int(f.last_cook_minute);
        }
        if it.cooking_time != 0.0 {
            bits.add_flags(4);
            w.put_float(it.cooking_time);
        }
        if it.cooked {
            bits.add_flags(8);
        }
        if it.burnt {
            bits.add_flags(16);
        }
        if it.is_cookable {
            bits.add_flags(32);
        }
        if f.dangerous_uncooked {
            bits.add_flags(64);
        }
        if f.poison_detection_level != -1 {
            bits.add_flags(128);
            w.put(f.poison_detection_level as i8);
        }
        if let Some(spices) = &f.spices {
            bits.add_flags(256);
            w.put(spices.len() as i8);
            for s in spices {
                write_string(w, Some(s));
            }
        }
        if f.poison_power != 0 {
            bits.add_flags(512);
            w.put(f.poison_power as i8);
        }
        if let Some(c) = &f.chef {
            bits.add_flags(1024);
            write_string(w, Some(c));
        }
        if f64::from(it.off_age) != 1.0e9 {
            bits.add_flags(2048);
            w.put_int(it.off_age);
        }
        if f64::from(it.off_age_max) != 1.0e9 {
            bits.add_flags(4096);
            w.put_int(it.off_age_max);
        }
        if f.pain_reduction != 0.0 {
            bits.add_flags(8192);
            w.put_float(f.pain_reduction);
        }
        if f.flu_reduction != 0 {
            bits.add_flags(16384);
            w.put_int(f.flu_reduction);
        }
        if f.food_sickness_change != 0 {
            bits.add_flags(32768);
            w.put_int(f.food_sickness_change);
        }
        if f.poison {
            bits.add_flags(65536);
        }
        if f.use_for_poison != 0 {
            bits.add_flags(131072);
            w.put_short(f.use_for_poison as i16);
        }
        if f.freezing_time != 0.0 {
            bits.add_flags(262144);
            w.put_float(f.freezing_time);
        }
        if f.frozen {
            bits.add_flags(524288);
        }
        if f.last_frozen_update != 0.0 {
            bits.add_flags(1048576);
            w.put_float(f.last_frozen_update);
        }
        if f.rotten_time != 0.0 {
            bits.add_flags(2097152);
            w.put_float(f.rotten_time);
        }
        if f.compost_time != 0.0 {
            bits.add_flags(4194304);
            w.put_float(f.compost_time);
        }
        if f.cooked_in_microwave {
            bits.add_flags(8388608);
        }
        if it.fatigue_change != 0.0 {
            bits.add_flags(16777216);
            w.put_float(it.fatigue_change);
        }
        if f.end_change != 0.0 {
            bits.add_flags(33554432);
            w.put_float(f.end_change);
        }
        if f.milk_qty > 0 {
            bits.add_flags(67108864);
            w.put_int(f.milk_qty);
            write_string(w, f.milk_type.as_deref());
        }
        // `isFertilized()` (flag 134217728): set only by an egg, not modelled
        if it.stress_change != 0.0 {
            bits.add_flags(268435456);
            w.put_float(it.stress_change);
        }
        if !bits.equals(0) {
            header.add_flags(64);
            bits.write(w)?;
        } else {
            w.set_position(bits.start_position())?;
        }
        header.write(w)
    }

    /// zombie.inventory.types.Literature.save (after `super.save`)
    fn save_literature(&self, id: ItemId, w: &mut ByteBufferWriter) -> Result<(), String> {
        let Kind::Literature(l) = &self.items[id].kind else {
            return Ok(());
        };
        let mut bits = BitHeaderWrite::alloc_write(HeaderSize::Short, w);
        let mut number_page_type = 0;
        if l.number_of_pages >= 127 && l.number_of_pages < 32767 {
            number_page_type = 1;
        } else if l.number_of_pages >= 32767 {
            number_page_type = 2;
        }
        if l.number_of_pages != -1 {
            bits.add_flags(1);
            if number_page_type == 1 {
                bits.add_flags(2);
                w.put_short(l.number_of_pages as i16);
            } else if number_page_type == 2 {
                bits.add_flags(4);
                w.put_int(l.number_of_pages);
            } else {
                w.put(l.number_of_pages as i8);
            }
        }
        if l.already_read_pages != 0 {
            bits.add_flags(8);
            if number_page_type == 1 {
                w.put_short(l.already_read_pages as i16);
            } else if number_page_type == 2 {
                w.put_int(l.already_read_pages);
            } else {
                w.put(l.already_read_pages as i8);
            }
        }
        if l.can_be_write {
            bits.add_flags(16);
        }
        if let Some(pages) = l.custom_pages.as_ref().filter(|p| !p.is_empty()) {
            bits.add_flags(32);
            w.put_int(pages.len() as i32);
            for p in pages {
                write_string(w, Some(p));
            }
        }
        if let Some(s) = &l.locked_by {
            bits.add_flags(64);
            write_string(w, Some(s));
        }
        if let Some(recipes) = &l.learned_recipes {
            bits.add_flags(128);
            w.put_short(recipes.len() as i16);
            for r in recipes {
                write_string(w, Some(r));
            }
        }
        bits.write(w)
    }

    /// zombie.inventory.CompressIdenticalItems.areItemsIdentical for items without attributes or component: a bag
    /// that holds anything is not identical to another, else the same `byteData` and the same bytes saved with the id 0.
    fn items_identical(&self, a: ItemId, b: ItemId, bytes_a: &[u8]) -> Result<bool, String> {
        if matches!(self.items[a].kind,Kind::KeyRing{container:Some(c),..}|Kind::Bag{container:Some(c),..} if !self.containers[c].items.is_empty())
            || matches!(self.items[b].kind,Kind::KeyRing{container:Some(c),..}|Kind::Bag{container:Some(c),..} if !self.containers[c].items.is_empty())
        {
            return Ok(false);
        }
        match (&self.items[a].key_origin, &self.items[b].key_origin) {
            (Some(a), Some(b)) if a.len() == b.len() && a.iter().all(|v| b.contains(v)) => {}
            (None, None) => {}
            _ => return Ok(false),
        }
        if self.items[a].byte_data != self.items[b].byte_data {
            return Ok(false);
        }
        let mut w = ByteBufferWriter::new();
        // `bb.putInt(0); item1.save(bb)` ... the second item is saved after the first, and only the bytes of
        // the item are compared (the length prefix of the first is not part of the comparison)
        self.save_item_as(b, &mut w, 0)?;
        Ok(w.bytes() == bytes_a)
    }

    /// zombie.inventory.CompressIdenticalItems.save: the items grouped by full type (in the order a type is first met),
    /// a run of identical neighbours saved once with its count and the other ids. Returns `savedItems`.
    pub fn compress_identical_items_save(
        &self,
        w: &mut ByteBufferWriter,
        items: &[ItemId],
    ) -> Result<Vec<ItemId>, String> {
        let mut types: Vec<&str> = Vec::new();
        let mut by_type: Vec<Vec<ItemId>> = Vec::new();
        for &i in items {
            let t = self.items[i].full_type.as_str();
            match types.iter().position(|x| *x == t) {
                Some(k) => by_type[k].push(i),
                None => {
                    types.push(t);
                    by_type.push(vec![i]);
                }
            }
        }
        let mut saved = Vec::new();
        let pos_size = w.position();
        w.put_short(0);
        let mut item_count: i32 = 0;
        for save_items in &by_type {
            let mut m = 0;
            while m < save_items.len() {
                let item = save_items[m];
                saved.push(item);
                let mut identical = 1;
                let start_m = m + 1;
                // setCompareItem: the item saved with the id 0
                let mut cw = ByteBufferWriter::new();
                self.save_item_as(item, &mut cw, 0)?;
                let bytes = cw.bytes().to_vec();
                while m + 1 < save_items.len()
                    && self.items_identical(item, save_items[m + 1], &bytes)?
                {
                    saved.push(save_items[m + 1]);
                    m += 1;
                    identical += 1;
                }
                w.put_int(identical);
                self.save_item_with_size(item, w)?;
                if identical > 1 {
                    for &other in &save_items[start_m..=m] {
                        w.put_int(self.items[other].id);
                    }
                }
                item_count += 1;
                m += 1;
            }
        }
        let pos_current = w.position();
        w.set_position(pos_size)?;
        w.put_short(item_count as i16);
        w.set_position(pos_current)?;
        Ok(saved)
    }

    /// zombie.inventory.ItemContainer.save (ByteBuffer): the type, the explored flag, the items, the looted flag and
    /// the capacity. Returns `savedItems`.
    pub fn container_save(
        &self,
        c: ContainerId,
        w: &mut ByteBufferWriter,
    ) -> Result<Vec<ItemId>, String> {
        let cont: &Container = &self.containers[c];
        write_string(w, Some(&cont.type_name));
        w.put(i8::from(cont.explored));
        let saved = self.compress_identical_items_save(w, &cont.items)?;
        w.put(i8::from(cont.has_been_looted));
        w.put_int(cont.capacity);
        Ok(saved)
    }

    /// zombie.inventory.InventoryItem.loadItem (ByteBuffer, int): the new item, `None` for the original's null (the
    /// script is not in the dictionary, or its `load` threw).
    pub fn load_item(
        &mut self,
        b: &mut ByteBuffer,
        world_version: i32,
    ) -> Result<Option<ItemId>, String> {
        self.load_item_depth(b, world_version, 0, false)
    }

    fn load_item_depth(
        &mut self,
        b: &mut ByteBuffer,
        world_version: i32,
        depth: usize,
        strict_keys: bool,
    ) -> Result<Option<ItemId>, String> {
        if depth > 32 {
            return Err(unported("inventory nesting exceeds supported depth"));
        }
        let data_len = b.get_int()?;
        if data_len < 3 || data_len as usize > b.remaining() {
            return Err("invalid item data length".into());
        }
        // Item frames are bounded even when the Java recovery path skips a
        // malformed item. Nested containers cannot consume another frame.
        let mut frame = ByteBuffer::wrap(b.get_bytes(data_len as usize)?);
        let registry_id = frame.get_short()?;
        let save_type = frame.get()?;
        if strict_keys && matches!(world_version, 249 | 253) && save_type != -1 {
            return Err("unexpected native inventory save type".into());
        }
        let created = match self.scripts.registry_type(registry_id).map(str::to_string) {
            Some(full_type) => {
                if let Some(si) = self.scripts.find_item(&full_type) {
                    let script = self.scripts.item(si);
                    if script.has_components()
                        && !super::item::is_native_stock_weapon(&full_type)
                        && super::world::key_origin_attributes(script)?.is_none()
                    {
                        return Err(unported("InventoryItem.load entity components"));
                    }
                }
                if strict_keys {
                    self.create_item(&full_type)?
                } else {
                    self.create_item_for_load(&full_type)?
                }
            }
            None => None,
        };
        let Some(id) = created else {
            return if strict_keys {
                Err("unknown saved key registry ID".into())
            } else {
                Ok(None)
            };
        };
        // InventoryItem.loadItem reads the complete subclass payload. The compact stock
        // representation is reserved for strict player restore, which validates its own format.
        if !strict_keys && matches!(self.items[id].kind, Kind::WindowTool) {
            let item = &mut self.items[id];
            let script = self.scripts.item(item.script);
            if let Some(data) = item.hand_weapon_data(script) {
                item.kind = Kind::HandWeapon(Box::new(data));
            }
        }
        let exact_frame = strict_keys
            || super::item::is_native_stock_weapon(&self.items[id].full_type)
            || super::item::is_detachable_magazine(&self.items[id].full_type);
        match self.load_item_fields(id, &mut frame, world_version, depth, strict_keys) {
            Ok(()) if !exact_frame || frame.remaining() == 0 => Ok(Some(id)),
            Ok(()) => Err("saved key frame length mismatch".into()),
            Err(e) if exact_frame || e.starts_with("not ported") => Err(e),
            Err(_) => Ok(None),
        }
    }

    /// The item's `load` (ByteBuffer, int): `InventoryItem.load` and then the class's own part.
    fn load_item_fields(
        &mut self,
        id: ItemId,
        b: &mut ByteBuffer,
        world_version: i32,
        depth: usize,
        strict_keys: bool,
    ) -> Result<(), String> {
        self.load_base(id, b, world_version)?;
        if super::item::is_detachable_magazine(&self.items[id].full_type) {
            crate::zombie::characters::player_firearm::magazine(self, id)?;
        }
        match self.items[id].kind {
            Kind::Food(_) => self.load_food(id, b, world_version),
            Kind::Literature(_) => self.load_literature(id, b, world_version),
            Kind::Combo | Kind::Drainable(_) => Ok(()),
            Kind::Key { .. } => {
                let mut key = b.get_int()?;
                if key == -1 {
                    if strict_keys {
                        return Err("saved key has unassigned subclass identity; original load RNG order unavailable".into());
                    }
                    key = self.rand.next(10_000_000);
                }
                let number = b.get()?;
                if let Kind::Key {
                    key_id,
                    number_of_key,
                    ..
                } = &mut self.items[id].kind
                {
                    *key_id = key;
                    *number_of_key = number;
                }
                Ok(())
            }
            Kind::KeyRing {
                container: Some(c), ..
            }
            | Kind::Bag {
                container: Some(c), ..
            } => {
                self.containers[c].id = b.get_int()?;
                let reduction = b.get_int()?.clamp(0, 100);
                if let Kind::KeyRing {
                    weight_reduction, ..
                }
                | Kind::Bag {
                    weight_reduction, ..
                } = &mut self.items[id].kind
                {
                    *weight_reduction = reduction;
                }
                self.containers[c].items.clear();
                self.containers[c].containing_item = Some(id);
                self.containers[c].capacity =
                    crate::zombie::inventory::item_picker_roll::script_weight_capacity(
                        self.scripts.item(self.items[id].script),
                    )
                    .1;
                let saved =
                    self.container_load_depth(c, b, world_version, depth + 1, strict_keys)?;
                if saved.iter().any(Option::is_none) {
                    return Err(unported(
                        "inventory container contains unsupported saved items",
                    ));
                }
                let script = self.scripts.item(self.items[id].script);
                let mut tmp = self.items[id].clone();
                self.synch_with_visual(&mut tmp, script)?;
                self.items[id] = tmp;
                Ok(())
            }
            Kind::KeyRing {
                container: None, ..
            }
            | Kind::Bag {
                container: None, ..
            } => Err("inventory container missing inventory".into()),
            Kind::WindowTool => self.load_stock_hand_weapon(id, b, world_version),
            Kind::BrokenGlass(_) => {
                let mut m = super::moveable::MoveableData::default();
                m.load(b)?;
                if let Some(v) = m
                    .world_sprite
                    .strip_prefix("brokenglass_1_")
                    .and_then(|s| s.parse::<u8>().ok())
                {
                    self.items[id].kind = Kind::BrokenGlass(v);
                }
                Ok(())
            }
            Kind::Clothing(_) => {
                self.load_clean_clothing(id, b, world_version)?;
                // Clothing.load sets the timestamp to the current world age. Strict player restore
                // preserves the saved timestamp until the player clock has been loaded.
                if !strict_keys {
                    if let Kind::Clothing(data) = &mut self.items[id].kind {
                        data.last_wetness_update = self.game_time.get_world_age_hours() as f32;
                    }
                }
                Ok(())
            }
            Kind::HandWeapon(_) => self.load_hand_weapon(id, b, world_version),
            Kind::AlarmClock(_) => self.load_alarm_clock(id, b, world_version),
            Kind::AlarmClockClothing(_, _) => {
                self.load_clothing(id, b)?;
                self.load_alarm_clock(id, b, world_version)
            }
            Kind::GeneralClothing(_) => self.load_clothing(id, b),
            Kind::WeaponPart(_) => Ok(()),
            Kind::Map(_) => {
                if let Kind::Map(m) = &mut self.items[id].kind {
                    m.load(b)?;
                }
                Ok(())
            }
            Kind::RuntimeKeyRing => Ok(()),
            Kind::Moveable(_) => {
                let item = &mut self.items[id];
                if let Kind::Moveable(m) = &mut item.kind {
                    m.load(b)?;
                    // Moveable.load uses the saved sprite as the type for non-custom furniture.
                    if m.custom_item.is_none()
                        && !m.world_sprite.trim().is_empty()
                        && !item.type_name.eq_ignore_ascii_case(&m.world_sprite)
                    {
                        item.type_name.clone_from(&m.world_sprite);
                        item.full_type = format!("{}.{}", item.module, item.type_name);
                    }
                }
                Ok(())
            }
            Kind::Radio(_, _) => {
                if let Kind::Radio(m, dd) = &mut self.items[id].kind {
                    m.load(b)?;
                    if b.get()? != 0 {
                        **dd = crate::zombie::radio::devices::device_data::DeviceData::load(b)?;
                    }
                }
                Ok(())
            }
        }
    }

    /// HandWeapon.save for admitted stock melee and attachment-free semiautomatic weapons.
    /// The three firearm booleans are stored in the original integer header.
    fn save_stock_hand_weapon(&self, id: ItemId, w: &mut ByteBufferWriter) -> Result<(), String> {
        use crate::zombie::inventory::item_picker_roll::{
            script_complex, script_float, script_int, script_str,
        };
        let it = &self.items[id];
        let script = self.scripts.item(it.script);
        let valid_model = match script_complex(script, "weaponspritesbyindex") {
            Some(list) => {
                (0..crate::java::split_char(list, ';').len() as i32).contains(&it.model_index)
            }
            None => it.model_index == -1,
        };
        let is_firearm = super::item::is_detachable_semiauto(&it.full_type);
        let fire_mode = script_str(script, "fireMode");
        if !super::item::is_native_stock_weapon(&it.full_type)
            || (!is_firearm && (it.current_ammo_count != 0 || fire_mode.is_some()))
            || !valid_model
            || !matches!(fire_mode, None | Some("Single"))
        {
            return Err(unported("modified or unsupported window tool weapon"));
        }
        let firearm = if is_firearm {
            Some(crate::zombie::characters::player_firearm::state(self, id)?)
        } else {
            None
        };
        let mut bits = BitHeaderWrite::alloc_write(HeaderSize::Integer, w);
        // a one-row table, kept in the shape of the (flag, key, default) rows that follow
        #[allow(clippy::single_element_loop)]
        for (flag, key, default) in [(1, "maxRange", 1.0)] {
            let value = script_float(script, key);
            if value != default {
                bits.add_flags(flag);
                w.put_float(value);
            }
        }
        let clip = script_int(script, "clipSize");
        if clip != 0 {
            bits.add_flags(4);
            w.put_int(clip);
        }
        for (flag, key, default) in [(8, "minDamage", 0.4), (16, "maxDamage", 1.5)] {
            let value = script_float(script, key);
            if value != default {
                bits.add_flags(flag);
                w.put_float(value);
            }
        }
        for (flag, key) in [
            (32, "recoilDelay"),
            (64, "aimingTime"),
            (128, "reloadTime"),
            (256, "hitChance"),
        ] {
            let value = script_int(script, key);
            if value != 0 {
                bits.add_flags(flag);
                w.put_int(value);
            }
        }
        let angle = script_float(script, "minAngle");
        if angle != 0.5 {
            bits.add_flags(512);
            w.put_float(angle);
        }
        if let Some(mode) = fire_mode {
            bits.add_flags(2048);
            write_string(w, Some(mode));
        }
        let cyclic = script_float(script, "cyclicRateMultiplier");
        if cyclic > 0.0 {
            bits.add_flags(4096);
            w.put_float(cyclic);
        }
        let explosion = script_int(script, "explosionTimer");
        if explosion != 0 {
            bits.add_flags(65536);
            w.put_int(explosion);
        }
        if let Some(gun) = firearm {
            if gun.contains_clip {
                bits.add_flags(524288);
            }
            if gun.round_chambered {
                bits.add_flags(1048576);
            }
            if gun.jammed {
                bits.add_flags(2097152);
            }
            // The original does not serialize spentRoundChambered.
        }
        for (flag, key, default) in [
            (8388608, "minSightRange", 2.0),
            (16777216, "maxSightRange", 6.0),
        ] {
            let value = script_float(script, key);
            if value != default {
                bits.add_flags(flag);
                w.put_float(value);
            }
        }
        bits.write(w)
    }
    /// HandWeapon.load: admit exact stock, attachment-free fields and native firearm flags.
    fn load_stock_hand_weapon(
        &mut self,
        id: ItemId,
        b: &mut ByteBuffer,
        version: i32,
    ) -> Result<(), String> {
        if !matches!(version, 249 | 253) {
            return Err(unported("HandWeapon world version"));
        }
        if let Some(gun) = &mut self.items[id].firearm {
            let start = b.position();
            let bits = BitHeaderRead::alloc_read(HeaderSize::Integer, b)?;
            gun.contains_clip = bits.has_flags(524288)?;
            gun.round_chambered = bits.has_flags(1048576)?;
            gun.jammed = bits.has_flags(2097152)?;
            gun.spent_round_chambered = false;
            b.set_position(start)?;
        }
        let mut expected = ByteBufferWriter::new();
        self.save_stock_hand_weapon(id, &mut expected)?;
        if b.get_bytes(expected.bytes().len())? != expected.bytes() {
            return Err(unported("modified stock HandWeapon fields"));
        }
        Ok(())
    }

    /// AttributeContainer.save and GameEntity.saveEntity, for original weapon
    /// attributes only. The sparse IDs preserve their serialized insertion order.
    fn save_weapon_attributes(&self, id: ItemId, w: &mut ByteBufferWriter) -> Result<(), String> {
        let it = &self.items[id];
        let order = &it.weapon_attribute_order;
        let blade = matches!(
            it.full_type.as_str(),
            "Base.HuntingKnife" | "Base.Machete" | "Base.MeatCleaver"
        );
        if blade {
            if order.as_slice() != [0]
                || it.tool_head.is_some()
                || !it
                    .sharpness
                    .is_some_and(|s| s.is_finite() && (0.0..=1.0).contains(&s))
            {
                return Err(unported("blade Attributes state"));
            }
        } else if it.full_type == "Base.Hammer" {
            let h = it
                .tool_head
                .as_ref()
                .ok_or_else(|| unported("Hammer missing HeadCondition"))?;
            if !(2..=3).contains(&order.len())
                || !order.contains(&1)
                || !order.contains(&4)
                || order
                    .iter()
                    .enumerate()
                    .any(|(i, a)| !matches!(*a, 1 | 2 | 4) || order[..i].contains(a))
                || it.sharpness.is_some()
                || !(0..=1000).contains(&h.max)
                || !(0..=h.max).contains(&h.condition)
                || !(0..=1000).contains(&h.times_repaired)
                || (!order.contains(&2) && h.max != it.condition_max)
            {
                return Err(unported("Hammer Attributes state"));
            }
        } else {
            return Err(unported("weapon Attributes owner"));
        }
        w.put(if it.weapon_script_info { 2 } else { 1 });
        w.put_int(5 + 5 * order.len() as i32);
        w.put_short(1);
        w.put(8);
        w.put_short(order.len() as i16);
        for &attr in order {
            w.put(attr as i8);
            match attr {
                0 => w.put_float(it.sharpness.ok_or("missing Sharpness")?),
                1 | 2 | 4 => {
                    let h = it.tool_head.as_ref().ok_or("missing HeadCondition")?;
                    w.put_int(match attr {
                        1 => h.condition,
                        2 => h.max,
                        _ => h.times_repaired,
                    });
                }
                _ => return Err(unported("weapon Attributes member")),
            }
        }
        if it.weapon_script_info {
            w.put_int(6 + it.full_type.len() as i32);
            w.put_short(9);
            w.put(1);
            w.put(1);
            write_string(w, Some(&it.full_type));
        }
        Ok(())
    }

    /// GameEntity.loadEntity: reject unknown components and malformed lengths.
    fn load_weapon_attributes(&mut self, id: ItemId, b: &mut ByteBuffer) -> Result<(), String> {
        let count = b.get()?;
        if !(1..=2).contains(&count) {
            return Err(unported("weapon entity component count"));
        }
        let len = b.get_int()?;
        if len < 5 || len as usize > b.remaining() {
            return Err("invalid weapon component length".into());
        }
        let mut block = ByteBuffer::wrap(b.get_bytes(len as usize)?);
        if block.get_short()? != 1 || block.get()? != 8 {
            return Err(unported("weapon Attributes storage"));
        }
        let n = block.get_short()?;
        if !(1..=3).contains(&n) {
            return Err(unported("weapon Attributes count"));
        }
        let it = &mut self.items[id];
        let mut order = Vec::with_capacity(n as usize);
        for _ in 0..n {
            let attr = block.get()? as u8;
            if order.contains(&attr) {
                return Err(unported("duplicate weapon attribute"));
            }
            order.push(attr);
            match attr {
                0 if it.sharpness.is_some() => it.sharpness = Some(block.get_float()?),
                1 | 2 | 4 if it.tool_head.is_some() => {
                    let h = it.tool_head.as_mut().ok_or("missing HeadCondition")?;
                    let value = block.get_int()?;
                    match attr {
                        1 => h.condition = value,
                        2 => h.max = value,
                        _ => h.times_repaired = value,
                    };
                }
                _ => return Err(unported("weapon Attributes member")),
            }
        }
        if block.remaining() != 0 {
            return Err("weapon component length mismatch".into());
        }
        it.weapon_attribute_order = order;
        it.weapon_script_info = count == 2;
        if count == 2 {
            let len = b.get_int()?;
            if len < 6 || len as usize > b.remaining() {
                return Err("invalid weapon script component length".into());
            }
            let mut block = ByteBuffer::wrap(b.get_bytes(len as usize)?);
            if block.get_short()? != 9 || block.get()? != 1 || block.get()? != 1 {
                return Err(unported("weapon Script component flags"));
            }
            if read_string(&mut block)? != it.full_type || block.remaining() != 0 {
                return Err(unported("weapon Script component original"));
            }
        }
        // Enforce the exact supported member set before a decoded item can escape.
        self.save_weapon_attributes(id, &mut ByteBufferWriter::new())
    }

    /// Original Clothing.save/load with the static clean accessory
    /// admission used by the existing model/equipment factory. Reject
    /// dirty, wet, patched, custom-colored and unresolved visual states.
    fn validate_native_clothing_visual(
        data: &super::item::ClothingData,
        full: &str,
    ) -> Result<(), String> {
        let v = &data.visual;
        let valid_index = |i: i32, n: usize| {
            if n == 0 {
                i == -1
            } else {
                (0..n as i32).contains(&i)
            }
        };
        if !super::item::is_clean_clothing(full)
            || v.full_type != full
            || data.asset.mame.as_deref() != Some(v.clothing_item_name.as_str())
            || !v.alternate_model_name.is_empty()
            || v.tint.is_some_and(|t| t != [255; 3])
            || !(v.hue == 0.0 || v.hue == f32::INFINITY)
            || v.decal.as_deref().is_some_and(|d| !d.trim().is_empty())
            || !valid_index(v.base_texture, data.asset.base_textures.len())
            || !valid_index(v.texture_choice, data.asset.texture_choices.len())
            || [
                v.blood,
                v.dirt,
                v.holes,
                v.basic_patches,
                v.denim_patches,
                v.leather_patches,
            ]
            .iter()
            .flatten()
            .any(|a| a.iter().any(|&x| x != 0))
        {
            return Err(unported("unsupported native clothing visual"));
        }
        Ok(())
    }
    fn save_clean_clothing(
        data: &super::item::ClothingData,
        w: &mut ByteBufferWriter,
    ) -> Result<(), String> {
        if data.dirtiness != 0.
            || data.blood_level != 0.
            || data.wetness != 0.
            || !data.last_wetness_update.is_finite()
        {
            return Err(unported("dirty/wet native clothing"));
        }
        let mut flags = BitHeaderWrite::alloc_write(HeaderSize::Byte, w);
        if let Some(name) = &data.sprite_name {
            flags.add_flags(1);
            write_string(w, Some(name));
        }
        if data.last_wetness_update != 0.0 {
            flags.add_flags(16);
            w.put_float(data.last_wetness_update);
        }
        flags.write(w)?;
        Ok(())
    }
    fn load_clean_clothing(
        &mut self,
        id: ItemId,
        b: &mut ByteBuffer,
        version: i32,
    ) -> Result<(), String> {
        if !matches!(version, 249 | 253) {
            return Err(unported("clothing world version"));
        }
        let flags = BitHeaderRead::alloc_read(HeaderSize::Byte, b)?;
        let Kind::Clothing(data) = &mut self.items[id].kind else {
            return Err("missing Clothing runtime".into());
        };
        let sprite = if flags.has_flags(1)? {
            Some(read_string(b)?)
        } else {
            None
        };
        // The supported original accessory scripts have no mutable sprite
        // replacement. Keep exact original serialized state only.
        if sprite != data.sprite_name
            || flags.has_flags(2)?
            || flags.has_flags(4)?
            || flags.has_flags(8)?
            || flags.has_flags(32)?
        {
            return Err(unported("unsupported saved Clothing subtype state"));
        }
        let wet = if flags.has_flags(16)? {
            b.get_float()?
        } else {
            0.0
        };
        if !wet.is_finite() || wet < 0.0 {
            return Err("invalid clothing wetness timestamp".into());
        }
        // Java updates lastWetnessUpdate on load; these admitted static,
        // never-wet accessories have no wetness simulation. Preserve the
        // original timestamp until that lifecycle is implemented.
        data.last_wetness_update = wet;
        Ok(())
    }

    /// zombie.inventory.InventoryItem.load: flag 16 uses the RGBA payload directly. Flag 2048
    /// updates both the RGB fields and the colour. The tint follows the most recent colour.
    fn set_visual_tint_from_item_colors(&mut self, id: ItemId) -> Result<(), String> {
        let mut tmp = self.items[id].clone();
        if self.get_visual(&mut tmp)? {
            let tint = ImmutableColor::new_rgb(tmp.col[0], tmp.col[1], tmp.col[2]);
            if let Some(v) = tmp.visual.as_mut() {
                v.tint = Some(tint);
            }
        }
        self.items[id] = tmp;
        Ok(())
    }

    /// zombie.inventory.types.Clothing.save (after `super.save`).
    fn save_clothing(&self, id: ItemId, w: &mut ByteBufferWriter) -> Result<(), String> {
        let Some(c) = self.items[id].clothing_data() else {
            return Ok(());
        };
        let mut bits = BitHeaderWrite::alloc_write(HeaderSize::Byte, w);
        if let Some(s) = &c.sprite_name {
            bits.add_flags(1);
            write_string(w, Some(s));
        }
        if c.dirtyness != 0.0 {
            bits.add_flags(2);
            w.put_float(c.dirtyness);
        }
        if c.blood_level != 0.0 {
            bits.add_flags(4);
            w.put_float(c.blood_level);
        }
        if c.wetness != 0.0 {
            bits.add_flags(8);
            w.put_float(c.wetness);
        }
        if c.last_wetness_update != 0.0 {
            bits.add_flags(16);
            w.put_float(c.last_wetness_update);
        }
        if let Some(patches) = &c.patches {
            bits.add_flags(32);
            w.put(patches.len() as i8);
            // java.util.HashMap<Integer, ClothingPatch> iteration order (capacity starts at 16, doubles past 12)
            let cap = if patches.len() > 12 { 32 } else { 16 };
            for bucket in 0..cap {
                for (part, patch) in patches {
                    let h = (*part as u32) ^ ((*part as u32) >> 16);
                    if (h as usize & (cap - 1)) == bucket {
                        w.put(*part as i8);
                        patch.save(w);
                    }
                }
            }
        }
        bits.write(w)
    }

    /// zombie.inventory.types.Clothing.load (after `super.load`): flags, then `synchWithVisual` and `lastWetnessUpdate`.
    fn load_clothing(&mut self, id: ItemId, b: &mut ByteBuffer) -> Result<(), String> {
        let bits = BitHeaderRead::alloc_read(HeaderSize::Byte, b)?;
        if !bits.equals(0) {
            let mut sprite = None;
            let mut dirtyness = None;
            let mut blood = None;
            let mut wetness = None;
            let mut last_wet = None;
            let mut patches = None;
            if bits.has_flags(1)? {
                sprite = Some(read_string(b)?);
            }
            if bits.has_flags(2)? {
                dirtyness = Some(b.get_float()?);
            }
            if bits.has_flags(4)? {
                blood = Some(b.get_float()?);
            }
            if bits.has_flags(8)? {
                wetness = Some(b.get_float()?);
            }
            if bits.has_flags(16)? {
                last_wet = Some(b.get_float()?);
            }
            if bits.has_flags(32)? {
                let n = i32::from(b.get()?);
                let mut list: Vec<(i32, ClothingPatch)> = Vec::new();
                for _ in 0..n {
                    let part = i32::from(b.get()?);
                    let patch = ClothingPatch::load(b)?;
                    if let Some(slot) = list.iter_mut().find(|(k, _)| *k == part) {
                        slot.1 = patch;
                    } else {
                        list.push((part, patch));
                    }
                }
                patches = Some(list);
            }
            if let Some(c) = self.items[id].clothing_data_mut() {
                if let Some(s) = sprite {
                    c.sprite_name = Some(s);
                }
                if let Some(v) = dirtyness {
                    c.dirtyness = v;
                }
                if let Some(v) = blood {
                    c.blood_level = v;
                }
                if let Some(v) = wetness {
                    c.wetness = v;
                }
                if let Some(v) = last_wet {
                    c.last_wetness_update = v;
                }
                if let Some(p) = patches {
                    c.patches = Some(p);
                }
            }
        }
        let script = self.scripts.item(self.items[id].script);
        let mut tmp = self.items[id].clone();
        self.synch_with_visual(&mut tmp, script)?;
        if let Some(c) = tmp.clothing_data_mut() {
            c.last_wetness_update = self.game_time.get_world_age_hours() as f32;
        }
        self.items[id] = tmp;
        Ok(())
    }

    /// zombie.inventory.types.AlarmClock.load / AlarmClockClothing.load (after `super.load`).
    fn load_alarm_clock(
        &mut self,
        id: ItemId,
        b: &mut ByteBuffer,
        world_version: i32,
    ) -> Result<(), String> {
        let Some(ac) = self.items[id].alarm_data_mut() else {
            return Ok(());
        };
        ac.load(b, world_version)
    }

    /// zombie.inventory.types.HandWeapon.save (after `super.save`).
    fn save_hand_weapon(&self, id: ItemId, w: &mut ByteBufferWriter) -> Result<(), String> {
        let it = &self.items[id];
        let Kind::HandWeapon(hw) = &it.kind else {
            return Ok(());
        };
        // the magazine and chamber of a gun the player handles are in `firearm`
        let (contains_clip, round_chambered, is_jammed) = match &it.firearm {
            Some(gun) => (gun.contains_clip, gun.round_chambered, gun.jammed),
            None => (hw.contains_clip, hw.round_chambered, hw.is_jammed),
        };
        let script = self.scripts.item(it.script);
        let script_sprite =
            crate::zombie::inventory::item_picker_roll::script_str(script, "weaponSprite");
        let mut bits = BitHeaderWrite::alloc_write(HeaderSize::Integer, w);
        if hw.max_range != 1.0f32 {
            bits.add_flags(1);
            w.put_float(hw.max_range);
        }
        if hw.min_range_ranged != 0.0f32 {
            bits.add_flags(2);
            w.put_float(hw.min_range_ranged);
        }
        if hw.clip_size != 0 {
            bits.add_flags(4);
            w.put_int(hw.clip_size);
        }
        if hw.min_damage != 0.4f32 {
            bits.add_flags(8);
            w.put_float(hw.min_damage);
        }
        if hw.max_damage != 1.5f32 {
            bits.add_flags(16);
            w.put_float(hw.max_damage);
        }
        if hw.recoil_delay != 0 {
            bits.add_flags(32);
            w.put_int(hw.recoil_delay);
        }
        if hw.aiming_time != 0 {
            bits.add_flags(64);
            w.put_int(hw.aiming_time);
        }
        if hw.reload_time != 0 {
            bits.add_flags(128);
            w.put_int(hw.reload_time);
        }
        if hw.hit_chance != 0 {
            bits.add_flags(256);
            w.put_int(hw.hit_chance);
        }
        if hw.min_angle != 0.5f32 {
            bits.add_flags(512);
            w.put_float(hw.min_angle);
        }
        if !hw.attachments.is_empty() {
            bits.add_flags(1024);
            w.put(hw.attachments.len() as i8);
            for &part_id in &hw.attachments {
                self.save_item(part_id, w)?;
            }
        }
        if let Some(fm) = hw.fire_mode.as_deref() {
            bits.add_flags(2048);
            write_string(w, Some(fm));
        }
        if hw.cyclic_rate_multiplier > 0.0f32 {
            bits.add_flags(4096);
            w.put_float(hw.cyclic_rate_multiplier);
        }
        if hw.explosion_timer != 0 {
            bits.add_flags(65536);
            w.put_int(hw.explosion_timer);
        }
        if hw.max_angle != 1.0f32 {
            bits.add_flags(131072);
            w.put_float(hw.max_angle);
        }
        if hw.blood_level != 0.0f32 {
            bits.add_flags(262144);
            w.put_float(hw.blood_level);
        }
        if contains_clip {
            bits.add_flags(524288);
        }
        if round_chambered {
            bits.add_flags(1048576);
        }
        if is_jammed {
            bits.add_flags(2097152);
        }
        if hw.weapon_sprite.as_deref() != script_sprite {
            bits.add_flags(4194304);
            write_string(w, hw.weapon_sprite.as_deref());
        }
        if hw.min_sight_range != 2.0f32 {
            bits.add_flags(8388608);
            w.put_float(hw.min_sight_range);
        }
        if hw.max_sight_range != 6.0f32 {
            bits.add_flags(16777216);
            w.put_float(hw.max_sight_range);
        }
        bits.write(w)
    }

    /// zombie.inventory.types.HandWeapon.load (after `super.load`).
    fn load_hand_weapon(
        &mut self,
        id: ItemId,
        b: &mut ByteBuffer,
        world_version: i32,
    ) -> Result<(), String> {
        let script_sprite = crate::zombie::inventory::item_picker_roll::script_str(
            self.scripts.item(self.items[id].script),
            "weaponSprite",
        )
        .map(str::to_string);
        if let Kind::HandWeapon(hw) = &mut self.items[id].kind {
            hw.attachments.clear();
            hw.max_range = 1.0;
            hw.min_range_ranged = 0.0;
            hw.clip_size = 0;
            hw.min_damage = 0.4;
            hw.max_damage = 1.5;
            hw.recoil_delay = 0;
            hw.aiming_time = 0;
            hw.reload_time = 0;
            hw.hit_chance = 0;
            hw.min_angle = 0.5;
            hw.explosion_timer = 0;
            hw.max_angle = 1.0;
            hw.blood_level = 0.0;
            hw.contains_clip = false;
            hw.round_chambered = false;
            hw.is_jammed = false;
            hw.weapon_sprite = script_sprite;
        }
        let bits = BitHeaderRead::alloc_read(HeaderSize::Integer, b)?;
        if !bits.equals(0) {
            let max_range = if bits.has_flags(1)? {
                Some(b.get_float()?)
            } else {
                None
            };
            let min_range_ranged = if bits.has_flags(2)? {
                Some(b.get_float()?)
            } else {
                None
            };
            let clip_size = if bits.has_flags(4)? {
                Some(b.get_int()?)
            } else {
                None
            };
            let min_damage = if bits.has_flags(8)? {
                Some(b.get_float()?)
            } else {
                None
            };
            let max_damage = if bits.has_flags(16)? {
                Some(b.get_float()?)
            } else {
                None
            };
            let recoil_delay = if bits.has_flags(32)? {
                Some(b.get_int()?)
            } else {
                None
            };
            let aiming_time = if bits.has_flags(64)? {
                Some(b.get_int()?)
            } else {
                None
            };
            let reload_time = if bits.has_flags(128)? {
                Some(b.get_int()?)
            } else {
                None
            };
            let hit_chance = if bits.has_flags(256)? {
                Some(b.get_int()?)
            } else {
                None
            };
            let min_angle = if bits.has_flags(512)? {
                Some(b.get_float()?)
            } else {
                None
            };
            if bits.has_flags(1024)? {
                let count = b.get()?;
                for _ in 0..count {
                    let reg_id = b.get_short()?;
                    let _ = b.get()?;
                    let Some(full_type) = self.scripts.registry_type(reg_id).map(str::to_string)
                    else {
                        return Err(unported(format!(
                            "HandWeapon attachment registryId {reg_id}"
                        )));
                    };
                    let Some(part_id) = self.create_item(&full_type)? else {
                        return Err(unported(format!(
                            "HandWeapon attachment missing script {full_type}"
                        )));
                    };
                    self.load_item_fields(part_id, b, world_version, 0, false)?;
                    if matches!(self.items[part_id].kind, Kind::WeaponPart(_)) {
                        self.attach_weapon_part(id, part_id);
                    }
                }
            }
            let fire_mode = if bits.has_flags(2048)? {
                Some(read_string(b)?)
            } else {
                None
            };
            let cyclic_rate = if bits.has_flags(4096)? {
                Some(b.get_float()?)
            } else {
                None
            };
            let explosion_timer = if bits.has_flags(65536)? {
                Some(b.get_int()?)
            } else {
                None
            };
            let max_angle = if bits.has_flags(131072)? {
                Some(b.get_float()?)
            } else {
                None
            };
            let blood_level = if bits.has_flags(262144)? {
                Some(b.get_float()?)
            } else {
                None
            };
            let contains_clip = bits.has_flags(524288)?;
            let round_chambered = bits.has_flags(1048576)?;
            let is_jammed = bits.has_flags(2097152)?;
            let weapon_sprite = if bits.has_flags(4194304)? {
                Some(read_string(b)?)
            } else {
                None
            };
            let min_sight_range = if bits.has_flags(8388608)? {
                Some(b.get_float()?)
            } else {
                None
            };
            let max_sight_range = if bits.has_flags(16777216)? {
                Some(b.get_float()?)
            } else {
                None
            };
            if bits.has_flags(33554432)? {
                let count = b.get()?;
                for _ in 0..count {
                    let reg_id = b.get_short()?;
                    if let Some(full_type) = self.scripts.registry_type(reg_id).map(str::to_string)
                    {
                        if let Some(part_id) = self.create_item(&full_type)? {
                            if matches!(self.items[part_id].kind, Kind::WeaponPart(_)) {
                                self.attach_weapon_part(id, part_id);
                            }
                        }
                    }
                }
            }
            if let Kind::HandWeapon(hw) = &mut self.items[id].kind {
                if let Some(v) = max_range {
                    hw.max_range = v;
                }
                if let Some(v) = min_range_ranged {
                    hw.min_range_ranged = v;
                }
                if let Some(v) = clip_size {
                    hw.clip_size = v;
                }
                if let Some(v) = min_damage {
                    hw.min_damage = v;
                }
                if let Some(v) = max_damage {
                    hw.max_damage = v;
                }
                if let Some(v) = recoil_delay {
                    hw.recoil_delay = v;
                }
                if let Some(v) = aiming_time {
                    hw.aiming_time = v;
                }
                if let Some(v) = reload_time {
                    hw.reload_time = v;
                }
                if let Some(v) = hit_chance {
                    hw.hit_chance = v;
                }
                if let Some(v) = min_angle {
                    hw.min_angle = v;
                }
                if let Some(v) = fire_mode {
                    hw.fire_mode = Some(v);
                }
                if let Some(v) = cyclic_rate {
                    hw.cyclic_rate_multiplier = v;
                }
                if let Some(v) = explosion_timer {
                    hw.explosion_timer = v;
                }
                if let Some(v) = max_angle {
                    hw.max_angle = v;
                }
                if let Some(v) = blood_level {
                    hw.set_blood_level(v);
                }
                hw.contains_clip = contains_clip
                    && !crate::zombie::util::string_utils::is_null_or_whitespace(
                        hw.magazine_type.as_deref(),
                    );
                hw.round_chambered = round_chambered;
                hw.is_jammed = is_jammed;
                if let Some(v) = weapon_sprite {
                    hw.weapon_sprite = Some(v);
                }
                if let Some(v) = min_sight_range {
                    hw.min_sight_range = v;
                }
                if let Some(v) = max_sight_range {
                    hw.max_sight_range = v;
                }
                let flags = (hw.contains_clip, hw.round_chambered, hw.is_jammed);
                if let Some(gun) = &mut self.items[id].firearm {
                    (gun.contains_clip, gun.round_chambered, gun.jammed) = flags;
                    gun.spent_round_chambered = false;
                }
            }
        }
        Ok(())
    }

    /// zombie.inventory.InventoryItem.load (ByteBuffer, int)
    fn load_base(
        &mut self,
        id: ItemId,
        b: &mut ByteBuffer,
        world_version: i32,
    ) -> Result<(), String> {
        self.items[id].id = b.get_int()?;
        let header = BitHeaderRead::alloc_read(HeaderSize::Byte, b)?;
        self.set_current_uses_virtual(id, 1);
        {
            let it = &mut self.items[id];
            it.name = it.original_name.clone();
            it.condition = it.condition_max;
            it.custom_color = false;
            it.col = [1.0; 4];
            it.item_capacity = -1.0;
            it.mod_data = None;
            it.activated = false;
            it.have_been_repaired = 0;
            it.custom_name = false;
            it.custom_weight = false;
            it.key_id = -1;
            it.remote_control_id = -1;
            it.remote_range = 0;
            it.color_red = 1.0;
            it.color_green = 1.0;
            it.color_blue = 1.0;
            it.worker = None;
            it.wet_cooldown = -1.0;
            it.favorite = false;
            it.stash_map = None;
            it.zombie_infected = false;
            it.current_ammo_count = 0;
            it.attached_slot = -1;
            it.attached_slot_type = None;
            it.attached_to_model = None;
            it.max_capacity = -1;
            it.recorded_media_index = -1;
            it.world_z_rotation = -1.0;
            it.world_scale = 1.0;
            it.is_initialised = false;
        }
        if matches!(self.items[id].kind, Kind::Clothing(_)) && !header.has_flags(8)? {
            return Err(unported("saved clothing without initialized visual"));
        }
        if !header.equals(0) {
            if world_version >= 220 {
                if header.has_flags(1)? {
                    let uses = b.get_int()?;
                    self.set_current_uses_virtual(id, uses);
                }
            } else {
                if header.has_flags(1)? {
                    let uses = i32::from(b.get_short()?);
                    self.set_current_uses_virtual(id, uses);
                }
                if header.has_flags(2)? {
                    b.get()?;
                }
            }
            if world_version >= 252 {
                self.items[id].custom_color = header.has_flags(2)?;
            }
            if header.has_flags(4)? {
                // setConditionWhileLoading
                let it = &mut self.items[id];
                it.condition = i32::from(b.get()?).clamp(0, it.condition_max);
                it.broken = it.condition <= 0;
            }
            if header.has_flags(8)? {
                let at = b.position();
                let visual =
                    crate::zombie::core::skinnedmodel::visual::item_visual::ItemVisual::load(b)?;
                let mut check = ByteBufferWriter::new();
                visual.save(&mut check)?;
                if b.array().get(at..b.position()) != Some(check.bytes()) {
                    return Err(unported("noncanonical item visual"));
                }
                let it = &mut self.items[id];
                if let Kind::Clothing(data) = &mut it.kind {
                    data.visual = visual;
                    Self::validate_native_clothing_visual(data, &it.full_type)?;
                } else {
                    it.visual = Some(Visual::from_loaded(&visual));
                }
            } else if matches!(self.items[id].kind, Kind::Clothing(_)) {
                return Err(unported("saved clothing without initialized visual"));
            }
            if header.has_flags(16)? {
                if matches!(self.items[id].kind, Kind::Clothing(_)) {
                    return Err(unported("custom saved clothing color"));
                }
                let mut c = [0.0f32; 4];
                for v in &mut c {
                    // new Color(r, g, b, a) clamps to [0, 1]; the unpacked bytes already are
                    *v = unpack_byte_to_float_unit(b.get()?).clamp(0.0, 1.0);
                }
                let it = &mut self.items[id];
                it.col = c;
                it.custom_color = true;
                self.set_visual_tint_from_item_colors(id)?;
            }
            if header.has_flags(32)? {
                self.items[id].item_capacity = b.get_float()?;
            }
            if header.has_flags(64)? {
                self.load_bits(id, b, world_version)?;
            }
        }
        // synchWithVisual
        let script = self.scripts.item(self.items[id].script);
        let mut tmp = self.items[id].clone();
        self.synch_with_visual(&mut tmp, script)?;
        self.items[id] = tmp;
        Ok(())
    }

    /// The part of `InventoryItem.load` under flag 64 of the byte header.
    fn load_bits(
        &mut self,
        id: ItemId,
        b: &mut ByteBuffer,
        world_version: i32,
    ) -> Result<(), String> {
        let bits = BitHeaderRead::alloc_read(HeaderSize::Integer, b)?;
        if bits.has_flags(1)? {
            // `table.load(input, worldVersion)` into the table that is there or a new one
            let t = self.mod_data(id);
            t.load_into(b, world_version)?;
        }
        self.items[id].activated = bits.has_flags(2)?;
        if bits.has_flags(4)? {
            self.items[id].have_been_repaired = i32::from(b.get_short()?);
        }
        if bits.has_flags(8)? {
            self.items[id].name = read_string(b)?;
        }
        if bits.has_flags(16)? {
            let size = b.get_int()?;
            // ByteBuffer.allocate(size): a negative size throws
            if size < 0 {
                return Err(format!(
                    "java.lang.IllegalArgumentException: capacity < 0: ({size})"
                ));
            }
            self.items[id].byte_data = Some(b.get_bytes(size as usize)?.to_vec());
        }
        if bits.has_flags(32)? {
            let n = b.get_int()?;
            if n > 0 {
                let mut list = Vec::new();
                for _ in 0..n {
                    let rid = b.get_short()?;
                    // WorldDictionary.getItemTypeFromID: null for an unknown id
                    list.push(self.scripts.registry_type(rid).map(str::to_string));
                }
                self.items[id].extra_items = list
                    .into_iter()
                    .map(|t| t.ok_or_else(|| unported("extraItems with an unknown registry id")))
                    .collect::<Result<Vec<_>, _>>()?;
            }
        }
        let custom = bits.has_flags(64)?;
        self.set_custom_name(id, custom);
        if bits.has_flags(128)? {
            let weight = b.get_float()?;
            if weight >= 0.0 {
                let it = &mut self.items[id];
                it.set_actual_weight(weight);
                it.set_weight(weight);
                it.custom_weight = true;
            }
        }
        if bits.has_flags(256)? {
            let value = b.get_int()?;
            let is_key = matches!(self.items[id].kind, Kind::Key { .. });
            if is_key {
                let value = if value == -1 {
                    self.rand.next(10_000_000)
                } else {
                    value
                };
                if let Kind::Key { key_id, .. } = &mut self.items[id].kind {
                    *key_id = value;
                }
            } else {
                self.items[id].key_id = value;
            }
        }
        if bits.has_flags(1024)? {
            self.items[id].remote_control_id = b.get_int()?;
            self.items[id].remote_range = b.get_int()?;
        }
        if bits.has_flags(2048)? {
            let r = unpack_byte_to_float_unit(b.get()?);
            let g = unpack_byte_to_float_unit(b.get()?);
            let bl = unpack_byte_to_float_unit(b.get()?);
            let it = &mut self.items[id];
            it.color_red = r;
            it.color_green = g;
            it.color_blue = bl;
            // new Color(r, g, b): alpha 1, no clamping
            it.col = [r, g, bl, 1.0];
            it.custom_color = true;
            self.set_visual_tint_from_item_colors(id)?;
        }
        if bits.has_flags(4096)? {
            self.items[id].worker = Some(read_string(b)?);
        }
        if bits.has_flags(8192)? {
            self.items[id].wet_cooldown = b.get_float()?;
        }
        self.items[id].favorite = bits.has_flags(16384)?;
        if bits.has_flags(32768)? {
            self.items[id].stash_map = Some(read_string(b)?);
        }
        self.items[id].zombie_infected = bits.has_flags(65536)?;
        if bits.has_flags(131072)? {
            self.items[id].current_ammo_count = b.get_int()?;
        }
        if bits.has_flags(262144)? {
            self.items[id].attached_slot = b.get_int()?;
        }
        if bits.has_flags(524288)? {
            self.items[id].attached_slot_type = Some(read_string(b)?);
        }
        if bits.has_flags(1048576)? {
            self.items[id].attached_to_model = Some(read_string(b)?);
        }
        if bits.has_flags(2097152)? {
            self.items[id].max_capacity = b.get_int()?;
        }
        if bits.has_flags(4194304)? {
            return Err(unported("InventoryItem.load recorded media"));
        }
        if world_version < 232 && bits.has_flags(8388608)? {
            self.items[id].world_z_rotation = b.get_int()? as f32;
        }
        if bits.has_flags(16777216)? {
            self.items[id].world_scale = b.get_float()?;
        }
        self.items[id].is_initialised = bits.has_flags(33554432)?;
        if bits.has_flags(67108864)?
            && (self.items[id].tool_head.is_some() || self.items[id].sharpness.is_some())
        {
            self.load_weapon_attributes(id, b)?;
        } else if bits.has_flags(67108864)? {
            if self.items[id].key_origin.is_none() {
                return Err(unported("InventoryItem.load entity components"));
            }
            let count = b.get()?;
            if count == 0 {
                self.items[id].key_origin = None;
                self.items[id].key_script_info = None;
            } else {
                if !(1..=2).contains(&count) {
                    return Err(unported("key entity component count"));
                }
                let len = b.get_int()?;
                if len < 3 || len as usize > b.remaining() {
                    return Err("invalid key component length".into());
                }
                let mut block = ByteBuffer::wrap(b.get_bytes(len as usize)?);
                if block.get_short() != Ok(1) {
                    return Err(unported("key entity component type"));
                }
                let mode = block.get()?;
                let mut values = Vec::new();
                match mode {
                    0 => {}
                    8 | 16 => {
                        let count = block.get_short()?;
                        if !(0..=3).contains(&count) {
                            return Err(unported("key Attributes count"));
                        }
                        for _ in 0..count {
                            let attr = if mode == 8 {
                                i16::from(block.get()?)
                            } else {
                                block.get_short()?
                            };
                            if !(5..=7).contains(&attr)
                                || values.iter().any(|(prev, _)| *prev == attr as u8)
                            {
                                return Err(unported("key Attributes member"));
                            }
                            values.push((attr as u8, block.get_int()?));
                        }
                    }
                    1 => {
                        if block.get()? != 1 {
                            return Err(unported("key Attributes bit storage"));
                        }
                        let mask = block.get_long()?;
                        if mask & !0xe0 != 0 {
                            return Err(unported("key Attributes bit mask"));
                        }
                        for attr in 5..=7 {
                            if mask & (1i64 << attr) != 0 {
                                values.push((attr, block.get_int()?));
                            }
                        }
                    }
                    _ => return Err(unported("key Attributes mode")),
                }
                if block.remaining() != 0 {
                    return Err("key component length mismatch".into());
                }
                self.items[id].key_origin = Some(values);
                self.items[id].key_script_info = None;
                if count == 2 {
                    let len = b.get_int()?;
                    if len < 6 || len as usize > b.remaining() {
                        return Err("invalid key script component length".into());
                    }
                    let mut block = ByteBuffer::wrap(b.get_bytes(len as usize)?);
                    if block.get_short()? != 9 || block.get()? != 1 || block.get()? != 1 {
                        return Err(unported("key Script component flags"));
                    }
                    let original = read_string(&mut block)?;
                    if original != self.items[id].full_type || block.remaining() != 0 {
                        return Err(unported("key Script component original"));
                    }
                    self.items[id].key_script_info = Some(original);
                }
            }
        }
        if bits.has_flags(134217728)? {
            return Err(unported("AnimalTracks.load"));
        }
        if bits.has_flags(268435456)? {
            return Err(unported("InventoryItem.load texture"));
        }
        if bits.has_flags(536870912)? {
            self.items[id].model_index = b.get_int()?;
        }
        if bits.has_flags(1073741824)? {
            let it = &mut self.items[id];
            if world_version >= 232 {
                it.world_x_rotation = b.get_float()?;
                it.world_y_rotation = b.get_float()?;
                it.world_z_rotation = b.get_float()?;
            } else {
                it.world_y_rotation = b.get_int()? as f32;
                it.world_x_rotation = b.get_int()? as f32;
            }
        }
        Ok(())
    }

    /// zombie.inventory.types.Food.load (after `super.load`)
    fn load_food(
        &mut self,
        id: ItemId,
        b: &mut ByteBuffer,
        _world_version: i32,
    ) -> Result<(), String> {
        {
            let it = &mut self.items[id];
            it.unhappy_change = 0.0;
            it.boredom_change = 0.0;
            it.cooking_time = 0.0;
            it.cooked = false;
            it.burnt = false;
            it.is_cookable = false;
            it.off_age = 1_000_000_000;
            it.off_age_max = 1_000_000_000;
            it.fatigue_change = 0.0;
            it.stress_change = 0.0;
            let Kind::Food(f) = &mut it.kind else {
                return Ok(());
            };
            f.calories = 0.0;
            f.proteins = 0.0;
            f.lipids = 0.0;
            f.carbohydrates = 0.0;
            f.hung_change = 0.0;
            f.base_hunger = 0.0;
            f.thirst_change = 0.0;
            f.heat = 1.0;
            f.last_cook_minute = 0;
            f.dangerous_uncooked = false;
            f.poison_detection_level = -1;
            f.spices = None;
            f.poison_power = 0;
            f.chef = None;
            f.pain_reduction = 0.0;
            f.flu_reduction = 0;
            f.food_sickness_change = 0;
            f.poison = false;
            f.use_for_poison = 0;
            f.freezing_time = 0.0;
            f.frozen = false;
            f.last_frozen_update = 0.0;
            f.rotten_time = 0.0;
            f.compost_time = 0.0;
            f.cooked_in_microwave = false;
            f.end_change = 0.0;
        }
        self.items[id].age = b.get_float()?;
        self.items[id].last_aged = b.get_float()?;
        let header = BitHeaderRead::alloc_read(HeaderSize::Byte, b)?;
        if !header.equals(0) {
            if header.has_flags(1)? {
                let (cal, pro, lip, carb) = (
                    b.get_float()?,
                    b.get_float()?,
                    b.get_float()?,
                    b.get_float()?,
                );
                let f = self.food_mut(id);
                f.calories = cal;
                f.proteins = pro;
                f.lipids = lip;
                f.carbohydrates = carb;
            }
            if header.has_flags(2)? {
                let v = b.get_float()?;
                self.food_mut(id).hung_change = v;
            }
            if header.has_flags(4)? {
                let v = b.get_float()?;
                self.food_mut(id).base_hunger = v;
            }
            if header.has_flags(8)? {
                self.items[id].unhappy_change = b.get_float()?;
            }
            if header.has_flags(16)? {
                self.items[id].boredom_change = b.get_float()?;
            }
            if header.has_flags(32)? {
                let v = b.get_float()?;
                self.food_mut(id).thirst_change = v;
            }
            if header.has_flags(64)? {
                let bits = BitHeaderRead::alloc_read(HeaderSize::Integer, b)?;
                if bits.has_flags(1)? {
                    let v = b.get_float()?;
                    self.food_mut(id).heat = v;
                }
                if bits.has_flags(2)? {
                    let v = b.get_int()?;
                    self.food_mut(id).last_cook_minute = v;
                }
                if bits.has_flags(4)? {
                    self.items[id].cooking_time = b.get_float()?;
                }
                self.items[id].cooked = bits.has_flags(8)?;
                self.items[id].burnt = bits.has_flags(16)?;
                self.items[id].is_cookable = bits.has_flags(32)?;
                let v = bits.has_flags(64)?;
                self.food_mut(id).dangerous_uncooked = v;
                if bits.has_flags(128)? {
                    let v = i32::from(b.get()?);
                    self.food_mut(id).poison_detection_level = v;
                }
                if bits.has_flags(256)? {
                    let size = b.get()?;
                    let mut spices = Vec::new();
                    for _ in 0..size {
                        spices.push(read_string(b)?);
                    }
                    self.food_mut(id).spices = Some(spices);
                }
                if bits.has_flags(512)? {
                    let v = i32::from(b.get()?);
                    self.food_mut(id).poison_power = v;
                }
                if bits.has_flags(1024)? {
                    let v = read_string(b)?;
                    self.food_mut(id).chef = Some(v);
                }
                if bits.has_flags(2048)? {
                    self.items[id].off_age = b.get_int()?;
                }
                if bits.has_flags(4096)? {
                    self.items[id].off_age_max = b.get_int()?;
                }
                if bits.has_flags(8192)? {
                    let v = b.get_float()?;
                    self.food_mut(id).pain_reduction = v;
                }
                if bits.has_flags(16384)? {
                    let v = b.get_int()?;
                    self.food_mut(id).flu_reduction = v;
                }
                if bits.has_flags(32768)? {
                    let v = b.get_int()?;
                    self.food_mut(id).food_sickness_change = v;
                }
                let v = bits.has_flags(65536)?;
                self.food_mut(id).poison = v;
                if bits.has_flags(131072)? {
                    let v = i32::from(b.get_short()?);
                    self.food_mut(id).use_for_poison = v;
                }
                if bits.has_flags(262144)? {
                    let v = b.get_float()?;
                    self.food_mut(id).freezing_time = v;
                }
                // setFrozen(boolean): `this.frozen = frozen` (the sound and the cooked state are not touched)
                let v = bits.has_flags(524288)?;
                self.food_mut(id).frozen = v;
                if bits.has_flags(1048576)? {
                    let v = b.get_float()?;
                    self.food_mut(id).last_frozen_update = v;
                }
                if bits.has_flags(2097152)? {
                    let v = b.get_float()?;
                    self.food_mut(id).rotten_time = v;
                }
                if bits.has_flags(4194304)? {
                    let v = b.get_float()?;
                    self.food_mut(id).compost_time = v;
                }
                let v = bits.has_flags(8388608)?;
                self.food_mut(id).cooked_in_microwave = v;
                if bits.has_flags(16777216)? {
                    self.items[id].fatigue_change = b.get_float()?;
                }
                if bits.has_flags(33554432)? {
                    let v = b.get_float()?;
                    self.food_mut(id).end_change = v;
                }
                if bits.has_flags(67108864)? {
                    let q = b.get_int()?;
                    let t = read_string(b)?;
                    let f = self.food_mut(id);
                    f.milk_qty = q;
                    f.milk_type = Some(t);
                }
                if bits.has_flags(134217728)? {
                    return Err(unported("Food.load fertilized egg"));
                }
                if bits.has_flags(268435456)? {
                    self.items[id].stress_change = b.get_float()?;
                }
            }
        }
        // `GameServer.server && lastAged == -1`: the probe clears the server flag; a real server sets lastAged here
        if self.items[id].full_type == "Base.CorpseAnimal" {
            return Err(unported("Food.initAnimalIcons"));
        }
        Ok(())
    }

    /// zombie.inventory.types.Literature.load (after `super.load`)
    fn load_literature(
        &mut self,
        id: ItemId,
        b: &mut ByteBuffer,
        world_version: i32,
    ) -> Result<(), String> {
        let bits = {
            let Kind::Literature(l) = &mut self.items[id].kind else {
                return Ok(());
            };
            l.number_of_pages = -1;
            l.already_read_pages = 0;
            l.can_be_write = false;
            l.custom_pages = None;
            l.locked_by = None;
            l.learned_recipes = None;
            if world_version >= 226 {
                BitHeaderRead::alloc_read(HeaderSize::Short, b)?
            } else {
                BitHeaderRead::alloc_read(HeaderSize::Byte, b)?
            }
        };
        if !bits.equals(0) {
            let mut number_page_type = 0;
            let mut pages = None;
            let mut read_pages = None;
            if bits.has_flags(1)? {
                if bits.has_flags(2)? {
                    number_page_type = 1;
                    pages = Some(i32::from(b.get_short()?));
                } else if bits.has_flags(4)? {
                    number_page_type = 2;
                    pages = Some(b.get_int()?);
                } else {
                    pages = Some(i32::from(b.get()?));
                }
            }
            if bits.has_flags(8)? {
                read_pages = Some(if number_page_type == 1 {
                    i32::from(b.get_short()?)
                } else if number_page_type == 2 {
                    b.get_int()?
                } else {
                    i32::from(b.get()?)
                });
            }
            let can_write = bits.has_flags(16)?;
            let mut custom_pages = None;
            if bits.has_flags(32)? {
                let size = b.get_int()?;
                if size > 0 {
                    let mut v = Vec::new();
                    for _ in 0..size {
                        v.push(read_string(b)?);
                    }
                    custom_pages = Some(v);
                }
            }
            let mut locked_by = None;
            if bits.has_flags(64)? {
                locked_by = Some(read_string(b)?);
            }
            let mut recipes = None;
            if world_version >= 226 && bits.has_flags(128)? {
                let n = b.get_short()?;
                let mut v = Vec::new();
                for _ in 0..n {
                    v.push(read_string(b)?);
                }
                recipes = Some(v);
            }
            let Kind::Literature(l) = &mut self.items[id].kind else {
                return Ok(());
            };
            if let Some(p) = pages {
                l.number_of_pages = p;
            }
            if let Some(p) = read_pages {
                l.already_read_pages = p;
            }
            l.can_be_write = can_write;
            l.custom_pages = custom_pages;
            l.locked_by = locked_by;
            l.learned_recipes = recipes;
        }
        Ok(())
    }

    /// zombie.inventory.CompressIdenticalItems.load into a container's item list (the container's `items` are replaced)
    /// and zombie.inventory.ItemContainer.load: returns `savedItems` (`None` for an item the original could not make).
    pub fn container_load(
        &mut self,
        c: ContainerId,
        b: &mut ByteBuffer,
        world_version: i32,
    ) -> Result<Vec<Option<ItemId>>, String> {
        self.container_load_depth(c, b, world_version, 0, false)
    }

    /// Scoped partial player restore cannot reconstruct the original game's
    /// RNG stream, so it only accepts keys with assigned subclass IDs and
    /// exact native frame consumption. Call on a staging world.
    pub fn container_load_strict_keys(
        &mut self,
        c: ContainerId,
        b: &mut ByteBuffer,
        world_version: i32,
    ) -> Result<Vec<Option<ItemId>>, String> {
        self.container_load_depth(c, b, world_version, 0, true)
    }

    fn container_load_depth(
        &mut self,
        c: ContainerId,
        b: &mut ByteBuffer,
        world_version: i32,
        depth: usize,
        strict_keys: bool,
    ) -> Result<Vec<Option<ItemId>>, String> {
        self.containers[c].type_name = read_string(b)?;
        self.containers[c].explored = b.get()? != 0;
        let mut items: Vec<ItemId> = Vec::new();
        let mut saved: Vec<Option<ItemId>> = Vec::new();
        let count = b.get_short()?;
        if count < 0 {
            return Err("negative compressed group count".into());
        }
        for _ in 0..count {
            let identical = b.get_int()?;
            if identical <= 0 || (identical as usize - 1) > b.remaining() / 4 {
                return Err("invalid compressed repetition count".into());
            }
            let item_start = b.position();
            let first = self.load_item_depth(b, world_version, depth, strict_keys)?;
            match first {
                None => {
                    let id_list_bytes = if identical > 1 {
                        (identical - 1) as usize * 4
                    } else {
                        0
                    };
                    b.set_position(b.position() + id_list_bytes)?;
                    for _ in 0..identical {
                        saved.push(None);
                    }
                }
                Some(first) => {
                    let mut item = Some(first);
                    for i in 0..identical {
                        if i > 0 {
                            b.set_position(item_start)?;
                            item = self.load_item_depth(b, world_version, depth, strict_keys)?;
                        }
                        if let Some(it) = item {
                            items.push(it);
                        }
                        saved.push(item);
                    }
                    for i in 1..identical {
                        let id = b.get_int()?;
                        let n = saved.len() - identical as usize + i as usize;
                        if let Some(it) = saved[n] {
                            self.items[it].id = id;
                        }
                    }
                }
            }
        }
        for &i in &items {
            self.items[i].container = Some(c);
        }
        self.containers[c].items = items;
        self.containers[c].has_been_looted = b.get()? != 0;
        self.containers[c].capacity = b.get_int()?;
        Ok(saved)
    }
}

#[cfg(test)]
mod combat_wear_fixture {
    use super::*;
    use crate::zombie::inventory::runtime::Scripts;
    use crate::zombie::sandbox_options::SandboxOptions;
    use crate::zombie::scripting::script_manager::ScriptManager;
    use crate::zombie::world::dictionary_data::DictionaryData;

    #[test]
    #[ignore = "requires PZ_ROOT and original SemiautoFrameFixtureProbe output"]
    fn original_detachable_semiauto_item_frames() {
        let game = std::path::PathBuf::from(std::env::var_os("PZ_ROOT").expect("PZ_ROOT"));
        let fixture = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../target/oracle/pz-oracle-semiauto-frames/Saves/Multiplayer/oracle");
        let dictionary = DictionaryData::load_from_byte_buffer(
            &std::fs::read(fixture.join("WorldDictionary.bin")).unwrap(),
        )
        .unwrap();
        let manager = ScriptManager::load(&game).unwrap();
        let scripts = Scripts::from_dictionary(&manager, &dictionary);
        let mut world = World::new(&scripts, SandboxOptions::default(), 1., 7);
        let guns = [
            ("Pistol", 15, false),
            ("Pistol2", 7, false),
            ("Pistol3", 8, false),
            ("AssaultRifle2", 20, true),
            ("JS14_Rifle", 20, true),
            ("TrapperCarbine", 7, true),
        ];
        let clips = [
            ("9mmClip", 15),
            ("45Clip", 7),
            ("44Clip", 8),
            ("M14Clip", 20),
            ("JS14_Clip", 20),
        ];
        for (ty, capacity, weapon, single, id_value) in guns
            .into_iter()
            .enumerate()
            .map(|(i, (ty, cap, single))| (ty, cap, true, single, 9400 + i as i32))
            .chain(
                clips
                    .into_iter()
                    .enumerate()
                    .map(|(i, (ty, cap))| (ty, cap, false, false, 9500 + i as i32)),
            )
        {
            let raw = std::fs::read(fixture.join(format!("semiauto_{ty}.bin"))).unwrap();
            let canonical =
                std::fs::read(fixture.join(format!("semiauto_{ty}_resaved.bin"))).unwrap();
            if weapon {
                let bits = u32::from_be_bytes(raw[25..29].try_into().unwrap());
                assert_eq!(
                    bits & 0x380000,
                    0x380000,
                    "{ty} native clip/chamber/jam flags"
                );
                assert_eq!(bits & 2048 != 0, single, "{ty} native Single flag");
            }
            let mut input = ByteBuffer::wrap(&raw);
            let id = world
                .load_item_depth(&mut input, 249, 0, true)
                .unwrap()
                .unwrap();
            assert_eq!(input.remaining(), 0, "{ty} complete original frame");
            let it = &world.items[id];
            assert_eq!(it.id, id_value);
            assert_eq!(it.max_ammo, capacity);
            assert_eq!(it.current_ammo_count, if weapon { 4 } else { 5 });
            if weapon {
                assert_eq!(it.condition, 6);
                let gun = it.firearm.as_ref().unwrap();
                assert!(gun.contains_clip && gun.round_chambered && gun.jammed);
            } else {
                assert!(it.firearm.is_none());
            }
            let mut output = ByteBufferWriter::new();
            world.save_item_with_size(id, &mut output).unwrap();
            assert_eq!(output.bytes(), canonical, "{ty} Java load/save bytes");
            let fresh = world.create_item(&format!("Base.{ty}")).unwrap().unwrap();
            let item = &mut world.items[fresh];
            item.id = id_value;
            item.current_ammo_count = if weapon { 4 } else { 5 };
            if weapon {
                item.set_condition_no_sound(6);
                let gun = item.firearm.as_mut().unwrap();
                gun.contains_clip = true;
                gun.round_chambered = true;
                gun.jammed = true;
            }
            let mut output = ByteBufferWriter::new();
            world.save_item_with_size(fresh, &mut output).unwrap();
            assert_eq!(output.bytes(), raw, "{ty} fresh Java bytes");
        }
    }

    #[test]
    #[ignore = "requires PZ_ROOT and original CombatWearFixtureProbe output"]
    fn original_combat_wear_frames() {
        let game = std::path::PathBuf::from(std::env::var_os("PZ_ROOT").expect("PZ_ROOT"));
        let fixture = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../target/oracle/pz-oracle-combat-wear/Saves/Multiplayer/oracle");
        let dictionary = DictionaryData::load_from_byte_buffer(
            &std::fs::read(fixture.join("WorldDictionary.bin")).unwrap(),
        )
        .unwrap();
        let manager = ScriptManager::load(&game).unwrap();
        let scripts = Scripts::from_dictionary(&manager, &dictionary);
        let mut world = World::new(&scripts, SandboxOptions::default(), 1., 7);
        for (n, ty) in [
            "Pistol",
            "9mmClip",
            "Hammer",
            "HuntingKnife",
            "Machete",
            "MeatCleaver",
            "Crowbar",
            "Plank",
        ]
        .into_iter()
        .enumerate()
        {
            let raw = std::fs::read(fixture.join(format!("combat_{ty}.bin"))).unwrap();
            let canonical =
                std::fs::read(fixture.join(format!("combat_{ty}_resaved.bin"))).unwrap();
            let mut input = ByteBuffer::wrap(&raw);
            let id = world
                .load_item_depth(&mut input, 249, 0, true)
                .unwrap()
                .unwrap();
            assert_eq!(input.remaining(), 0, "{ty} frame length");
            let it = &world.items[id];
            assert_eq!(it.id, 8100 + n as i32);
            match ty {
                "Pistol" => {
                    assert_eq!(it.condition, 6);
                    assert_eq!(it.current_ammo_count, 7);
                    let gun = it.firearm.as_ref().unwrap();
                    assert!(gun.contains_clip && gun.round_chambered && gun.jammed);
                }
                "9mmClip" => assert_eq!(it.current_ammo_count, 11),
                "Hammer" => {
                    let head = it.tool_head.as_ref().unwrap();
                    assert_eq!(
                        (it.condition, head.condition, head.max, head.times_repaired),
                        (5, 3, 10, 2)
                    );
                }
                "HuntingKnife" | "Machete" | "MeatCleaver" => {
                    assert_eq!((it.condition, it.sharpness), (5, Some(0.25)))
                }
                _ => assert_eq!(it.condition, 5),
            }
            let mut output = ByteBufferWriter::new();
            world.save_item_with_size(id, &mut output).unwrap();
            assert_eq!(output.bytes(), canonical, "{ty} Java load/save bytes");
            // Make the same native state from a fresh script, without importing a frame.
            let fresh = world.create_item(&format!("Base.{ty}")).unwrap().unwrap();
            let model = world.items[id].model_index;
            let item = &mut world.items[fresh];
            item.id = 8100 + n as i32;
            item.model_index = model;
            if ty == "Pistol" {
                item.set_condition_no_sound(6);
                item.current_ammo_count = 7;
                let gun = item.firearm.as_mut().unwrap();
                gun.contains_clip = true;
                gun.round_chambered = true;
                gun.jammed = true;
            } else if ty == "9mmClip" {
                item.current_ammo_count = 11;
            } else {
                item.set_condition_no_sound(5);
                if let Some(head) = &mut item.tool_head {
                    head.condition = 3;
                    head.times_repaired = 2;
                }
                if item.sharpness.is_some() {
                    item.sharpness = Some(0.25);
                }
            }
            let mut output = ByteBufferWriter::new();
            world.save_item_with_size(fresh, &mut output).unwrap();
            assert_eq!(output.bytes(), raw, "{ty} fresh Java bytes");
        }
    }
}
