//! pz-dump worlditem: pairs with WorldItemProbe.java (IsoGridSquare.AddWorldInventoryItem).

use super::inventory::equipped_multiplier;
use std::fmt::Write as _;
use std::path::Path;
use zomboid_engine::zombie::inventory::inventory_item_factory::InventoryItemFactory;
use zomboid_engine::zombie::inventory::runtime::world::{Scripts, World};
use zomboid_engine::zombie::iso::chunk_save_writer::native_world_item_record;
use zomboid_engine::zombie::iso::iso_grid_square::IsoGridSquare;
use zomboid_engine::zombie::iso::sprite::iso_sprite_manager::IsoSpriteManager;
use zomboid_engine::zombie::radio::media::recorded_media::RecordedMedia;
use zomboid_engine::zombie::sandbox_options::SandboxOptions;
use zomboid_engine::zombie::scripting::script_manager::ScriptManager;
use zomboid_engine::zombie::world::dictionary_data::DictionaryData;
use zomboid_engine::zombie::world::world_dictionary::register_vanilla_items;

fn worlditem(root: &Path, cases: &Path) -> Result<String, String> {
    let text = std::fs::read_to_string(cases).map_err(|e| format!("{}: {e}", cases.display()))?;
    let manager = ScriptManager::load(root)?;
    let scripts = Scripts::new_with_clothing(&manager, root)?;
    let mut dictionary = DictionaryData::new_empty();
    register_vanilla_items(&mut dictionary, &manager)?;
    let factory = InventoryItemFactory::new(&dictionary, &manager, RecordedMedia::default(), "");
    let multiplier = equipped_multiplier(root)?;
    let mut sprites = IsoSpriteManager::default();
    let mut sq = IsoGridSquare::new(0, 0, 0);
    let mut out = String::new();
    for l in text.lines().map(str::trim) {
        if l.is_empty() || l.starts_with('#') {
            continue;
        }
        let p: Vec<&str> = l.split_whitespace().collect();
        let num = |i: usize| p[i].parse::<f32>().map_err(|e| format!("{l}: {e}"));
        let seed = p[7].parse().map_err(|e| format!("{l}: {e}"))?;
        let mut w = World::new(&scripts, SandboxOptions::new(), multiplier, seed);
        w.game_time.time_of_day = 9.0;
        w.game_time.nights_survived = p[6].parse().map_err(|e| format!("{l}: {e}"))?;
        let at = (num(2)?, num(3)?, num(4)?);
        let objects = sq.objects.len();
        let listed = |sq: &IsoGridSquare| sq.save.as_ref().map_or(0, |s| s.world_objects.len());
        let world = listed(&sq);
        let item = if p[0] == "type" {
            sq.add_world_inventory_item_type(&mut w, &mut sprites, &factory, p[1], at, p[5] == "1")?
        } else {
            let id = w.create_item(p[1])?.ok_or("no such item")?;
            sq.add_world_inventory_item(&mut w, &mut sprites, &factory, id, at)?;
            Some(id)
        };
        let _ = write!(
            out,
            "{l} draws={} objects={} world={}",
            w.rand.id(),
            sq.objects.len() - objects,
            listed(&sq) - world
        );
        let Some(id) = item else {
            out.push_str(" null\n");
            continue;
        };
        let obj = sq.objects.last().ok_or("no object")?;
        let last = sq.save.as_ref().and_then(|s| s.world_objects.last());
        let it = &w.items[id];
        let _ = write!(
            out,
            " last={} age={:x} lastAged={:x} key={} name={} save=",
            last == Some(&(sq.objects.len() - 1)),
            it.age.to_bits(),
            it.last_aged.to_bits(),
            obj.save.as_ref().map_or(-1, |s| s.key_id),
            obj.name.as_ref() == Some(&it.name)
        );
        for b in native_world_item_record(obj, &sprites)? {
            let _ = write!(out, "{b:02x}");
        }
        out.push('\n');
    }
    Ok(out)
}

pub fn route(a: &[String]) -> Option<Result<String, String>> {
    Some(match a.get(1).map(String::as_str) {
        Some("worlditem") if a.len() == 4 => worlditem(Path::new(&a[2]), Path::new(&a[3])),
        _ => return None,
    })
}
