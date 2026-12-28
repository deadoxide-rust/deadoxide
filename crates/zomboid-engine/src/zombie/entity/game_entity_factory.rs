//! zombie.entity.GameEntityFactory: the components of the map's entities, as the bytes `Component.save` writes (a map
//! object keeps its components so, see `chunk_save::ObjectSave::components`).
//!
//! NOT PORTED: the entities with a component outside `COMPONENTS` (the furnaces and the other CraftLogics), which stay
//! without any, and those of a `CustomItem` sprite.
use std::collections::HashMap;

use crate::java::JavaRandom;
use crate::java_nio::{write_string, ByteBufferWriter};
use crate::zombie::core::properties::iso_property_type::ENTITY_SCRIPT_NAME;
use crate::zombie::core::random::rand_abstract::RandAbstract;
use crate::zombie::core::tile_property_alias_map::TilePropertyAliasMap;
use crate::zombie::entity::components::component_save::{
    save_drying, save_overlay, save_resources, LogicSave, DRYING_ID, RESOURCES_ID,
    SPRITE_OVERLAY_ID,
};
use crate::zombie::inventory::runtime::components::fluid_container;
use crate::zombie::iso::iso_chunk::IsoChunk;
use crate::zombie::iso::sprite::iso_sprite_manager::{IsoSpriteManager, SpriteRef};
use crate::zombie::iso::sprite_details::iso_flag_type::IsoFlagType;
use crate::zombie::scripting::script_manager::{GameEntityScript, ScriptManager};
use crate::zombie::scripting::sprite_config::SpriteConfigScript;
use crate::zombie::world::dictionary_data::DictionaryData;

/// The component types an entity can have here, with their ComponentType ids.
pub const COMPONENTS: [(&str, i16); 10] = [
    ("FluidContainer", 2),
    ("SpriteConfig", 3),
    ("UiConfig", 11),
    ("CraftBench", 19),
    ("CraftRecipe", 20),
    ("ContextMenuConfig", 23),
    ("CraftBenchSounds", 25),
    ("Resources", RESOURCES_ID),
    ("DryingCraftLogic", DRYING_ID),
    ("SpriteOverlayConfig", SPRITE_OVERLAY_ID),
];
pub const SCRIPT_COMPONENT: i16 = 9;

/// GameEntity's components: (component id, what its `save` writes)
pub type Components = Vec<(i16, Vec<u8>)>;

/// SpriteConfig.isMultiSquareMaster of a new object with this sprite: the first tile of a face that is not empty space
/// is its master (`SpriteConfigManager.parseSpriteConfigScript`).
fn is_multi_square_master(config: &SpriteConfigScript, sprite: Option<&str>) -> bool {
    if !config.is_valid {
        return false;
    }
    config.faces.iter().flatten().any(|f| {
        let mut tiles = f.layers.iter().flatten().flatten();
        let master = tiles.find(|t| !t.is_empty_space);
        master.is_some_and(|t| t.tile_name.is_some() && t.tile_name.as_deref() == sprite)
    })
}

/// zombie.entity.GameEntityFactory.createEntity of an IsoObject with this sprite. `instanceComponents` puts
/// SpriteConfig first, then the script's others in its order, those only on the master tile (every ComponentScript but
/// SpriteConfig is isoMasterOnly); EntityScriptInfo is last.
pub fn create_entity<R: JavaRandom>(
    e: &GameEntityScript,
    dictionary: &DictionaryData,
    sprite: Option<&str>,
    rand: &mut RandAbstract<R>,
) -> Result<Components, String> {
    let full_type = format!("{}.{}", e.module, e.name);
    let mut out = Vec::new();
    let mut master = true;
    if let Some(config) = &e.sprite_config {
        master = is_multi_square_master(config, sprite);
        let mut w = ByteBufferWriter::new();
        w.put(1);
        // ScriptsDictionary.spriteConfigs.saveScript
        let registers = &dictionary.script_registers;
        let all = registers.iter().find(|r| r.name == "SpriteConfigs");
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
        w.put(i8::from(master));
        out.push((3, w.bytes().to_vec()));
    }
    for name in e.components.iter().filter(|_| master) {
        let mut w = ByteBufferWriter::new();
        match name.as_str() {
            "SpriteConfig" => continue,
            "UiConfig" => {
                let c = e.ui_config.as_ref().ok_or("UiConfig without its script")?;
                for v in [&c.xui_skin_name, &c.entity_style] {
                    w.put(i8::from(v.is_some()));
                    if v.is_some() {
                        write_string(&mut w, v.as_deref());
                    }
                }
                w.put(i8::from(c.ui_enabled));
            }
            "CraftBench" => {
                let c = e.craft_bench.as_ref();
                let c = c.ok_or("CraftBench without its script")?;
                write_string(&mut w, Some(&c.recipe_tag_query));
                w.put_int(c.fluid_input_channels);
                w.put_int(c.energy_input_channels);
            }
            "Resources" => {
                let c = e.resources.as_ref();
                let c = c.ok_or("Resources without its script")?;
                // CompressIdenticalItems.save of no items
                let empty = &mut |(): &(), w: &mut ByteBufferWriter| {
                    w.put_short(0);
                    Ok(())
                };
                w.put_bytes(&save_resources(&c.new_resources()?, empty)?);
            }
            "DryingCraftLogic" => {
                let c = e.craft_logic.as_ref();
                let c = c.ok_or("DryingCraftLogic without its script")?;
                if c.start_mode.as_deref().is_some_and(|m| m != "Manual") {
                    return Err(format!("the start mode of {full_type}"));
                }
                let l = LogicSave {
                    recipe_tag_query: c.recipe_tag_query.clone(),
                    inputs_group: c.inputs_group.clone(),
                    outputs_group: c.outputs_group.clone(),
                    action_anim: c.action_anim.clone(),
                };
                w.put_bytes(&save_drying(&l, &[])?);
            }
            "FluidContainer" => {
                let c = e.fluid.as_ref();
                let c = c.ok_or("FluidContainer without its script")?;
                if c.has_filter {
                    return Err(format!("the fluid filter of {full_type}"));
                }
                w.put_bytes(&fluid_container(c, rand)?.save()?);
            }
            "SpriteOverlayConfig" => w.put_bytes(&save_overlay(dictionary, &full_type, None)),
            _ => {}
        }
        let id = COMPONENTS.iter().find(|(n, _)| n == name);
        let id = id.ok_or_else(|| format!("the {name} component of {full_type}"))?;
        out.push((id.1, w.bytes().to_vec()));
    }
    let mut w = ByteBufferWriter::new();
    w.put(0);
    w.put(1);
    write_string(&mut w, Some(&full_type));
    out.push((SCRIPT_COMPONENT, w.bytes().to_vec()));
    Ok(out)
}

/// What `create_iso_entities` made for each sprite so far, and the entities it could not make
#[derive(Default)]
pub struct MadeEntities {
    by_sprite: HashMap<SpriteRef, Option<Components>>,
    pub not_ported: Vec<String>,
}

/// zombie.entity.GameEntityFactory.CreateIsoEntityFromCellLoading for the objects CellLoader made for a new chunk whose
/// sprite is an entity's. The original calls it before each object goes on its square; nothing looks at what it makes
/// while the chunk loads. NOT PORTED: the place of the draws for a well's, a dispenser's and a fuel pump's fluid among
/// the chunk's other draws (here they come after them).
pub fn create_iso_entities<R: JavaRandom>(
    chunk: &mut IsoChunk,
    sprites: &IsoSpriteManager,
    alias: &TilePropertyAliasMap,
    scripts: &ScriptManager,
    dictionary: &DictionaryData,
    made: &mut MadeEntities,
    rand: &mut RandAbstract<R>,
) {
    let mut of_sprite = |r: SpriteRef, not_ported: &mut Vec<String>| {
        let sprite = sprites.sprite(r);
        let name = sprite.properties.get(alias, ENTITY_SCRIPT_NAME)?;
        let e = scripts.entities.iter().find(|e| e.name == name)?;
        match create_entity(e, dictionary, sprite.name.as_deref(), rand) {
            Ok(v) => Some(v),
            Err(m) => {
                if !not_ported.contains(&m) {
                    not_ported.push(m);
                }
                None
            }
        }
    };
    let entity = |r: &SpriteRef| sprites.sprite(*r).properties.has(IsoFlagType::EntityScript);
    for z in chunk.get_min_level()..=chunk.get_max_level() {
        for i in 0..64 {
            // only the squares with an entity are taken out of what the chunks share
            let there = chunk.get_grid_square(i % 8, i / 8, z).is_some_and(|q| {
                let mut all = q.objects.iter().filter_map(|o| o.sprite.as_ref());
                all.any(entity)
            });
            let square = there.then(|| chunk.get_grid_square_mut(i % 8, i / 8, z));
            for o in square.flatten().into_iter().flat_map(|q| &mut q.objects) {
                let Some(r) = o.sprite.filter(entity) else {
                    continue;
                };
                let not_ported = &mut made.not_ported;
                let components = match made.by_sprite.get(&r) {
                    Some(v) => v.clone(),
                    None => {
                        let v = of_sprite(r, not_ported);
                        // a fluid's amount is drawn for each object
                        let own = |v: &Components| v.iter().any(|(id, _)| *id == 2);
                        if !v.as_ref().is_some_and(own) {
                            made.by_sprite.insert(r, v.clone());
                        }
                        v
                    }
                };
                if let Some(components) = components {
                    let save = o.save.get_or_insert_default();
                    if save.components.is_empty() {
                        save.components = components;
                    }
                }
            }
        }
    }
}
