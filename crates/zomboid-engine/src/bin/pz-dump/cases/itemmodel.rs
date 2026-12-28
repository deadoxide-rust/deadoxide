//! pz-dump itemmodel: pairs with ItemModelProbe.java (ItemModelRenderer.renderMain of the items on the ground).

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::path::Path;

use super::inventory::equipped_multiplier;
use zomboid_engine::zombie::core::skinnedmodel::model::item_model_renderer::{choose, ItemModel};
use zomboid_engine::zombie::inventory::inventory_item::{InventoryItem, ItemKind, ItemType};
use zomboid_engine::zombie::inventory::inventory_item_factory::InventoryItemFactory;
use zomboid_engine::zombie::inventory::runtime::world::{Scripts, World};
use zomboid_engine::zombie::iso::chunk_save::ClassSave;
use zomboid_engine::zombie::iso::iso_grid_square::IsoGridSquare;
use zomboid_engine::zombie::iso::sprite::iso_sprite_manager::IsoSpriteManager;
use zomboid_engine::zombie::radio::media::recorded_media::RecordedMedia;
use zomboid_engine::zombie::sandbox_options::SandboxOptions;
use zomboid_engine::zombie::scripting::item::Value;
use zomboid_engine::zombie::scripting::script_manager::ScriptManager;
use zomboid_engine::zombie::world::dictionary_data::DictionaryData;
use zomboid_engine::zombie::world::world_dictionary::register_vanilla_items;

/// zombie.core.skinnedmodel.ModelManager.createModelKey
fn key(m: &ItemModel) -> String {
    let shader = match m.shader_name.trim() {
        "" => "basicEffect",
        s => s,
    };
    let lower = |s: &str| s.to_lowercase().trim().to_string();
    let mut k = format!("{}&shader={}", lower(&m.mesh_name), lower(shader));
    if !m.texture_name.trim().is_empty() {
        k.push_str(&format!(";tex={}", lower(&m.texture_name)));
    }
    if m.is_static {
        k.push_str(";isStatic=true");
    }
    k
}

fn floats(out: &mut String, values: &[f32]) {
    for v in values {
        // -0.0 is 0.0 on both sides
        let v = if *v == 0.0 { 0.0 } else { *v };
        let _ = write!(out, " {:x}", v.to_bits());
    }
}

fn itemmodel(root: &Path) -> Result<String, String> {
    let manager = ScriptManager::load(root)?;
    // a radio is made with no channel to tune: its model does not depend on it
    let channels = Default::default();
    let mut scripts = Scripts::new_with_clothing(&manager, root)?;
    scripts.radio_channels = Some(&channels);
    let mut dictionary = DictionaryData::new_empty();
    register_vanilla_items(&mut dictionary, &manager)?;
    let factory = InventoryItemFactory::new(&dictionary, &manager, RecordedMedia::default(), "");
    let multiplier = equipped_multiplier(root)?;
    let mut sprites = IsoSpriteManager::default();
    let mut out = String::new();
    let types: BTreeMap<String, usize> = manager
        .all_items()
        .into_iter()
        .map(|i| (manager.items[i].full_name(), i))
        .collect();
    for (full, index) in types {
        let script = &manager.items[index];
        if matches!(script.get("clothingItem"), Some(Value::Str(Some(_))))
            || script.contains_component("FluidContainer")
        {
            continue;
        }
        if full == "Base.Animal" || full.starts_with("Base.Corpse") {
            // AnimalInventoryItem and the items that lie as an IsoDeadBody, not ported: the scripts name no model, and
            // the original prints nothing for them
            continue;
        }
        let mut world = World::new(&scripts, SandboxOptions::new(), multiplier, 0);
        // every class of item, as the game's own session makes them
        world.session = true;
        let Some(id) = world.create_item_for_load(&full)? else {
            continue;
        };
        let mut square = IsoGridSquare::new(0, 0, 0);
        if let Err(e) =
            square.add_world_inventory_item(&mut world, &mut sprites, &factory, id, (0.5, 0.5, 0.0))
        {
            // its lines are missing from the comparison, which then fails; the others are still compared
            eprintln!("{full}: {e}");
            continue;
        }
        let made = square.objects.last().and_then(|o| o.save.as_ref());
        let Some(ClassSave::WorldInventory(w)) = made.map(|s| &s.class) else {
            // a WorldObjectSprite: an object, not an item on the ground
            continue;
        };
        let mut item = w.item.clone().ok_or("no item")?;
        if matches!(
            item.item_type,
            ItemType::Clothing | ItemType::AlarmClockClothing
        ) {
            continue;
        }
        if item.model_index != -1 {
            item.model_index = 0;
        }
        item.world_x_rotation = 10.0;
        item.world_y_rotation = 20.0;
        item.world_z_rotation = 30.0;
        let mut one = |state: &str, item: &InventoryItem| {
            let Some(m) = choose(&manager, item, script, None, None) else {
                return;
            };
            let _ = write!(out, "{full} {state} Ready {} angle", key(&m));
            floats(&mut out, &m.angle);
            let t = m.transform(0.0, None);
            let _ = write!(out, " tint");
            floats(&mut out, &m.tint);
            floats(&mut out, &[m.hue, m.blood_level, 0.0]);
            let _ = write!(out, " cull {} xfrm", m.cull_face);
            floats(
                &mut out,
                &[
                    t.m00, t.m01, t.m02, t.m03, t.m10, t.m11, t.m12, t.m13, t.m20, t.m21, t.m22,
                    t.m23, t.m30, t.m31, t.m32, t.m33,
                ],
            );
            out.push('\n');
        };
        one("new", &item);
        for state in ["cooked", "burnt", "rotten"] {
            let ItemKind::Food(f) = &mut item.kind else {
                break;
            };
            match state {
                "cooked" => f.cooked = true,
                "burnt" => f.burnt = true,
                _ => f.age = f.off_age_max as f32,
            }
            one(state, &item);
        }
    }
    Ok(out)
}

pub fn route(a: &[String]) -> Option<Result<String, String>> {
    match a {
        [_, case, root] if case == "itemmodel" => Some(itemmodel(Path::new(root))),
        _ => None,
    }
}
