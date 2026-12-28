//! What `Component.save` writes for the components of a drying rack: zombie.entity.components.resources.Resources,
//! zombie.entity.components.crafting.DryingCraftLogic and zombie.entity.components.spriteconfig.SpriteOverlayConfig.
//! The items and the crafts under way are written and read by who has them.
use crate::java_nio::{
    read_string, write_string, BitHeaderRead, BitHeaderWrite, ByteBuffer, ByteBufferWriter,
    HeaderSize,
};
use crate::zombie::world::dictionary_data::DictionaryData;

pub const RESOURCES_ID: i16 = 18;
pub const DRYING_ID: i16 = 22;
pub const SPRITE_OVERLAY_ID: i16 = 24;

/// zombie.entity.components.resources.ResourceIO
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ResourceIo {
    Input = 1,
    Output = 2,
    Any = 3,
}

impl ResourceIo {
    pub fn name(self) -> &'static str {
        match self {
            ResourceIo::Input => "Input",
            ResourceIo::Output => "Output",
            ResourceIo::Any => "Any",
        }
    }
    /// ResourceIO.valueOf
    pub fn from_name(name: &str) -> Option<ResourceIo> {
        [ResourceIo::Input, ResourceIo::Output, ResourceIo::Any]
            .into_iter()
            .find(|v| v.name() == name)
    }
}

/// zombie.entity.components.resources.ResourceItem as it is saved. NOT PORTED: the fluid and energy resources, the
/// filter (not saved), the channels and the flags, which no entity script of the game gives.
#[derive(Clone, Debug, PartialEq)]
pub struct ResourceSave<T> {
    pub id: String,
    pub io: ResourceIo,
    pub locked: bool,
    pub progress: f64,
    pub capacity: f32,
    pub stack_any: bool,
    pub items: T,
}

/// Resources.namedGroups
pub type Groups<T> = Vec<(String, Vec<ResourceSave<T>>)>;

/// Resources.save; `items` writes what `CompressIdenticalItems.save` does of a resource's.
pub fn save_resources<T>(
    groups: &Groups<T>,
    items: &mut dyn FnMut(&T, &mut ByteBufferWriter) -> Result<(), String>,
) -> Result<Vec<u8>, String> {
    let mut w = ByteBufferWriter::new();
    w.put_int(groups.len() as i32);
    for (name, resources) in groups {
        write_string(&mut w, Some(name));
        w.put_int(resources.len() as i32);
        for r in resources {
            w.put(1); // ResourceType.Item
            let mut header = BitHeaderWrite::alloc_write(HeaderSize::Byte, &mut w);
            write_string(&mut w, Some(&r.id));
            w.put(1);
            w.put(r.io as i8);
            if r.locked {
                header.add_flags(1);
            }
            if r.progress > 0.0 {
                header.add_flags(2);
                w.put_double(r.progress);
            }
            header.write(&mut w)?;
            w.put_float(r.capacity);
            w.put(i8::from(r.stack_any));
            items(&r.items, &mut w)?;
        }
    }
    Ok(w.bytes().to_vec())
}

/// Resources.load
pub fn load_resources<T>(
    b: &mut ByteBuffer,
    items: &mut dyn FnMut(&mut ByteBuffer) -> Result<T, String>,
) -> Result<Groups<T>, String> {
    let mut groups = Vec::new();
    for _ in 0..b.get_int()? {
        let name = read_string(b)?;
        let mut resources = Vec::new();
        for _ in 0..b.get_int()? {
            if b.get()? != 1 {
                return Err("a fluid or energy resource".into());
            }
            let header = BitHeaderRead::alloc_read(HeaderSize::Byte, b)?;
            let id = read_string(b)?;
            b.get()?;
            let io = match b.get()? {
                1 => ResourceIo::Input,
                2 => ResourceIo::Output,
                _ => ResourceIo::Any,
            };
            let locked = header.has_flags(1)?;
            let progress = if header.has_flags(2)? {
                b.get_double()?
            } else {
                0.0
            };
            if header.has_flags(4)? || header.has_flags(8)? {
                return Err("a resource with a channel or flags".into());
            }
            let capacity = b.get_float()?;
            let stack_any = b.get()? != 0;
            let items = items(b)?;
            resources.push(ResourceSave {
                id,
                io,
                locked,
                progress,
                capacity,
                stack_any,
                items,
            });
        }
        groups.push((name, resources));
    }
    Ok(groups)
}

/// What a CraftLogic saves besides its crafts. NOT PORTED: a start mode other than `Manual` (no script of the game).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct LogicSave {
    pub recipe_tag_query: Option<String>,
    pub inputs_group: Option<String>,
    pub outputs_group: Option<String>,
    pub action_anim: Option<String>,
}

/// CraftLogic.save, then DryingCraftLogic.save: `crafts` are the bytes of each `CraftRecipeData.save`, block length
/// included, with the wetness of each.
pub fn save_drying(l: &LogicSave, crafts: &[(Vec<u8>, f64)]) -> Result<Vec<u8>, String> {
    let mut w = ByteBufferWriter::new();
    let mut header = BitHeaderWrite::alloc_write(HeaderSize::Byte, &mut w);
    for (flag, v) in [
        (1, &l.recipe_tag_query),
        (4, &l.inputs_group),
        (8, &l.outputs_group),
    ] {
        if v.is_some() {
            header.add_flags(flag);
            write_string(&mut w, v.as_deref());
        }
    }
    if !crafts.is_empty() {
        header.add_flags(16);
        w.put_int(crafts.len() as i32);
        crafts.iter().for_each(|(c, _)| w.put_bytes(c));
    }
    if l.action_anim.is_some() {
        header.add_flags(32);
        write_string(&mut w, l.action_anim.as_deref());
    }
    header.write(&mut w)?;
    w.put_int(crafts.len() as i32);
    crafts
        .iter()
        .for_each(|(_, wetness)| w.put_double(*wetness));
    Ok(w.bytes().to_vec())
}

/// CraftLogic.load, then DryingCraftLogic.load: each craft's bytes without the block length, and its wetness (all 0.0
/// when the two counts differ)
#[allow(clippy::type_complexity)]
pub fn load_drying(b: &mut ByteBuffer) -> Result<(LogicSave, Vec<(Vec<u8>, f64)>), String> {
    let header = BitHeaderRead::alloc_read(HeaderSize::Byte, b)?;
    let string = |b: &mut ByteBuffer, flag: i64| -> Result<Option<String>, String> {
        Ok(if header.has_flags(flag)? {
            Some(read_string(b)?)
        } else {
            None
        })
    };
    let recipe_tag_query = string(b, 1)?;
    if header.has_flags(2)? {
        return Err("a CraftLogic with a start mode".into());
    }
    let inputs_group = string(b, 4)?;
    let outputs_group = string(b, 8)?;
    let mut crafts = Vec::new();
    if header.has_flags(16)? {
        for _ in 0..b.get_int()? {
            let length = usize::try_from(b.get_int()?).map_err(|e| e.to_string())?;
            crafts.push((b.get_bytes(length)?.to_vec(), 0.0));
        }
    }
    let action_anim = string(b, 32)?;
    if b.get_int()? == crafts.len() as i32 {
        for c in &mut crafts {
            c.1 = b.get_double()?;
        }
    }
    let l = LogicSave {
        recipe_tag_query,
        inputs_group,
        outputs_group,
        action_anim,
    };
    Ok((l, crafts))
}

/// SpriteOverlayConfig.save of the entity script `full_type`
pub fn save_overlay(dictionary: &DictionaryData, full_type: &str, style: Option<&str>) -> Vec<u8> {
    let mut w = ByteBufferWriter::new();
    w.put(1);
    // ScriptsDictionary.spriteOverlayConfigs.saveScript
    let registers = &dictionary.script_registers;
    let all = registers.iter().find(|r| r.name == "SpriteOverlayConfigs");
    let mut all = all.into_iter().flat_map(|r| r.by_id.values());
    match all.find(|i| i.name == full_type) {
        Some(info) => {
            w.put(1);
            w.put_short(info.registry_id);
            w.put_long(info.version);
        }
        None => {
            w.put(0);
            w.put_long(-1);
        }
    }
    w.put(i8::from(style.is_some()));
    if style.is_some() {
        write_string(&mut w, style);
    }
    w.bytes().to_vec()
}

/// SpriteOverlayConfig.load: `appliedStyle`
pub fn load_overlay(b: &mut ByteBuffer) -> Result<Option<String>, String> {
    if b.get()? == 0 {
        return Ok(None);
    }
    if b.get()? != 0 {
        b.get_short()?;
    }
    b.get_long()?;
    Ok(if b.get()? != 0 {
        Some(read_string(b)?)
    } else {
        None
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_racks_components_read_back_what_was_written() {
        let r = |id: &str, io, items: i8| ResourceSave {
            id: id.into(),
            io,
            locked: items == 2,
            progress: f64::from(items) * 0.25,
            capacity: 20.0,
            stack_any: io == ResourceIo::Output,
            items,
        };
        let groups = vec![
            ("in".to_string(), vec![r("in_0", ResourceIo::Input, 0)]),
            ("resources".to_string(), vec![]),
            ("out".to_string(), vec![r("out_0", ResourceIo::Output, 2)]),
        ];
        let saved = save_resources(&groups, &mut |i, w| {
            w.put(*i);
            Ok(())
        })
        .unwrap();
        let mut b = ByteBuffer::wrap(&saved);
        assert_eq!(load_resources(&mut b, &mut |b| b.get()).unwrap(), groups);
        assert_eq!(b.remaining(), 0);

        let l = LogicSave {
            recipe_tag_query: Some("dryingrackgrain".into()),
            action_anim: Some("Untie_High".into()),
            ..LogicSave::default()
        };
        // the block length before each craft, as ByteBlock writes it
        let saved = save_drying(&l, &[(vec![0, 0, 0, 2, 7, 8], 0.5)]).unwrap();
        let mut b = ByteBuffer::wrap(&saved);
        assert_eq!(load_drying(&mut b).unwrap(), (l, vec![(vec![7, 8], 0.5)]));
        assert_eq!(b.remaining(), 0);
    }
}
