//! zombie.inventory.ItemContainer: a container of an object, corpse or bag, as a save stores it.
use super::compress_identical_items;
use super::inventory_item::{InventoryItem, ItemFactory, ItemKind};
use crate::java_nio::{read_string, write_string, ByteBuffer, ByteBufferWriter};
use crate::zombie::iso::chunk_save::WORLD_VERSION;

/// zombie.inventory.ItemContainer, the loaded part.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ItemContainer {
    pub id: i32,
    pub r#type: String,
    pub explored: bool,
    /// zombie.inventory.ItemContainer.items: the items that could be created, in save order.
    pub items: Vec<InventoryItem>,
    pub has_been_looted: bool,
    pub capacity: i32,
    /// `containerPosition`: the sprite's ContainerPosition of a container made from the map; not saved
    pub container_position: Option<String>,
    /// `!drawDirty`: the field starts true (so this false) and setDrawDirty(false) is the only writer the port has;
    /// the original's add/remove paths that set it again are not ported.
    pub draw_clean: bool,
    /// The bytes `load` read (the type through the capacity), kept so that a writer can be compared with the save the
    /// game wrote. Empty for a container that was not loaded.
    pub raw: Vec<u8>,
}

impl ItemContainer {
    /// zombie.inventory.ItemContainer.save(ByteBuffer, IsoGameCharacter): write the container and the
    /// CompressIdenticalItems.save groups for plain inventory items in first-seen type order.
    pub fn save_plain_items(&self, output: &mut ByteBufferWriter) -> Result<(), String> {
        write_string(output, Some(&self.r#type));
        output.put(i8::from(self.explored));
        let count_at = output.position();
        output.put_short(0);
        let mut types: Vec<&str> = Vec::new();
        for item in &self.items {
            if !types.contains(&item.full_type.as_str()) {
                types.push(&item.full_type);
            }
        }
        let mut count = 0_i16;
        for item_type in types {
            let same_type: Vec<_> = self
                .items
                .iter()
                .filter(|item| item.full_type == item_type)
                .collect();
            let mut index = 0;
            while index < same_type.len() {
                let first = same_type[index];
                let mut compare = ByteBufferWriter::new();
                first.save_item(&mut compare, 0)?;
                let mut identical = 1;
                while index + identical < same_type.len() {
                    let mut next = ByteBufferWriter::new();
                    same_type[index + identical].save_item(&mut next, 0)?;
                    if compare.bytes() != next.bytes()
                        || first.byte_data != same_type[index + identical].byte_data
                    {
                        break;
                    }
                    identical += 1;
                }
                output.put_int(identical as i32);
                first.save_item_with_size(output)?;
                for item in &same_type[index + 1..index + identical] {
                    output.put_int(item.id);
                }
                index += identical;
                count = count.checked_add(1).ok_or("too many item groups")?;
            }
        }
        let end = output.position();
        output.set_position(count_at)?;
        output.put_short(count);
        output.set_position(end)?;
        output.put(i8::from(self.has_been_looted));
        output.put_int(self.capacity);
        Ok(())
    }

    /// zombie.inventory.ItemContainer.save: write a container before starting items exist. The nonempty path uses
    /// CompressIdenticalItems.save and requires the live inventory arena, which is not represented by this loaded view.
    pub fn save_empty(&self, output: &mut ByteBufferWriter) -> Result<(), String> {
        if !self.items.is_empty() {
            return Err("not ported: ItemContainer.save items in loaded inventory view".into());
        }
        write_string(output, Some(&self.r#type));
        output.put(i8::from(self.explored));
        output.put_short(0);
        output.put(i8::from(self.has_been_looted));
        output.put_int(self.capacity);
        Ok(())
    }

    /// zombie.inventory.ItemContainer.save (CompressIdenticalItems.save inside) of any items, each by
    /// `InventoryItem::save_changed`: also returns `savedItems` as indexes into `items`. An item whose changes have no
    /// writer yet keeps the bytes it was loaded from; one that has none is left out. Both are named in `not_written`.
    pub fn save_items(
        &self,
        factory: &dyn ItemFactory,
        not_written: &mut Vec<String>,
    ) -> Result<(Vec<u8>, Vec<usize>), String> {
        let (groups, saved) = self.save_identical_items(factory, not_written)?;
        let mut output = ByteBufferWriter::new();
        write_string(&mut output, Some(&self.r#type));
        output.put(i8::from(self.explored));
        output.put_bytes(&groups);
        output.put(i8::from(self.has_been_looted));
        output.put_int(self.capacity);
        Ok((output.bytes().to_vec(), saved))
    }

    /// zombie.inventory.CompressIdenticalItems.save of the container's items, the middle of `save_items`
    pub fn save_identical_items(
        &self,
        factory: &dyn ItemFactory,
        not_written: &mut Vec<String>,
    ) -> Result<(Vec<u8>, Vec<usize>), String> {
        let mut types: Vec<&str> = Vec::new();
        let mut by_type: Vec<Vec<(usize, Vec<u8>)>> = Vec::new();
        for (i, item) in self.items.iter().enumerate() {
            let bytes = match item.save_changed_into(factory, not_written) {
                Ok(bytes) => bytes,
                Err(e) => {
                    not_written.push(e);
                    if item.raw.len() < 11 {
                        continue;
                    }
                    let mut raw = item.raw.clone();
                    raw[7..11].copy_from_slice(&item.id.to_be_bytes());
                    raw
                }
            };
            match types.iter().position(|t| *t == item.full_type) {
                Some(k) => by_type[k].push((i, bytes)),
                None => {
                    types.push(&item.full_type);
                    by_type.push(vec![(i, bytes)]);
                }
            }
        }
        // areItemsIdentical: two empty bags or no bag, the same byteData, the same bytes but for the id
        let identical = |(a, x): &(usize, Vec<u8>), (b, y): &(usize, Vec<u8>)| {
            let (a, b) = (&self.items[*a], &self.items[*b]);
            let holds = |i: &InventoryItem| matches!(&i.kind, ItemKind::Container(c) if !c.container.items.is_empty());
            !holds(a)
                && !holds(b)
                && a.byte_data == b.byte_data
                && x[..7] == y[..7]
                && x[11..] == y[11..]
        };
        let mut output = ByteBufferWriter::new();
        let mut saved = Vec::new();
        let mut groups = ByteBufferWriter::new();
        let mut count = 0_i16;
        for same_type in &by_type {
            let mut m = 0;
            while m < same_type.len() {
                let first = &same_type[m];
                let run = 1 + same_type[m + 1..]
                    .iter()
                    .take_while(|next| identical(first, next))
                    .count();
                groups.put_int(run as i32);
                groups.put_bytes(&first.1);
                for (i, _) in &same_type[m + 1..m + run] {
                    groups.put_int(self.items[*i].id);
                }
                saved.extend(same_type[m..m + run].iter().map(|(i, _)| *i));
                m += run;
                count = count.checked_add(1).ok_or("too many item groups")?;
            }
        }
        output.put_short(count);
        output.put_bytes(groups.bytes());
        Ok((output.bytes().to_vec(), saved))
    }

    /// A container from the bytes `save` wrote, with nothing left over.
    pub fn from_saved_bytes(raw: &[u8], factory: &dyn ItemFactory) -> Result<Self, String> {
        let mut c = ItemContainer::default();
        let mut b = ByteBuffer::wrap(raw);
        c.load(&mut b, WORLD_VERSION, factory)?;
        if b.remaining() != 0 {
            return Err("bytes after the container".into());
        }
        Ok(c)
    }

    /// zombie.inventory.ItemContainer.load: also returns `savedItems` (with the uncreatable ones as `None`), which
    /// worn and attached item indexes refer to.
    pub fn load(
        &mut self,
        b: &mut ByteBuffer,
        world_version: i32,
        factory: &dyn ItemFactory,
    ) -> Result<Vec<Option<InventoryItem>>, String> {
        let raw_start = b.position();
        self.r#type = read_string(b)?;
        self.explored = b.get()? != 0;
        let saved = compress_identical_items::load(b, world_version, factory)?;
        self.items = saved.iter().flatten().cloned().collect();
        self.has_been_looted = b.get()? != 0;
        self.capacity = b.get_int()?;
        self.raw = b.array()[raw_start..b.position()].to_vec();
        Ok(saved)
    }
}
