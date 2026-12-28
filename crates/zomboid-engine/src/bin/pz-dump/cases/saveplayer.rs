//! Loaded player appearance and inventory, in SavePlayerProbe's field order.
use std::fmt::Write as _;
use std::path::Path;
use zomboid_engine::zombie::{
    characters::iso_player::player_db::load_saved_player,
    core::skinnedmodel::visual::item_visual::ItemVisual,
    inventory::{inventory_item::ItemKind, item_container::ItemContainer},
    lua::character_spawn::SelectedCharacter,
    scripting::script_manager::ScriptManager,
};

fn color(rgb: Option<[i32; 3]>) -> String {
    rgb.map_or_else(
        || "null".into(),
        |[r, g, b]| format!("{r:02x}{g:02x}{b:02x}"),
    )
}

fn bytes(parts: Option<&[i8; 18]>) -> String {
    let Some(parts) = parts else {
        return "null".into();
    };
    let mut hex = String::with_capacity(parts.len() * 2);
    for &b in parts {
        let _ = write!(hex, "{:02x}", b as u8);
    }
    hex
}

fn string(field: &Option<String>) -> &str {
    field.as_deref().unwrap_or("null")
}

fn item_visual(out: &mut String, prefix: &str, v: &ItemVisual) {
    let _ = writeln!(
        out,
        "{prefix}\t{}\t{}\t{}\t{}\t{}\t{}\t{:x}\t{}\t{}\t{}\t{}\t{}\t{}\t{}",
        v.full_type,
        v.clothing_item_name,
        if v.alternate_model_name.is_empty() {
            "null"
        } else {
            &v.alternate_model_name
        },
        color(v.tint),
        v.base_texture,
        v.texture_choice,
        v.hue.to_bits(),
        string(&v.decal),
        bytes(v.blood.as_ref()),
        bytes(v.dirt.as_ref()),
        bytes(v.holes.as_ref()),
        bytes(v.basic_patches.as_ref()),
        bytes(v.denim_patches.as_ref()),
        bytes(v.leather_patches.as_ref())
    );
}

fn inventory(out: &mut String, path: &str, container: &ItemContainer) {
    let _ = writeln!(out, "count\t{path}\t{}", container.items.len());
    for (i, item) in container.items.iter().enumerate() {
        let index = format!("{path}.{i}");
        let _ = writeln!(out, "item\t{index}\t{}\t{}", item.full_type, item.id);
        if let ItemKind::Container(bag) = &item.kind {
            inventory(out, &index, &bag.container);
        }
    }
}

fn dump(game: &Path, save: &Path) -> Result<String, String> {
    let scripts = ScriptManager::load(game)?;
    let player = load_saved_player(game, &save.join("players.db"), 1, &scripts)?;
    let c = &player.character;
    let d = c.descriptor.as_ref().ok_or("missing descriptor")?;
    let mut out = String::new();
    let _ = writeln!(
        out,
        "desc\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{:x}\t{}",
        d.id,
        d.forename,
        d.surname,
        d.torso,
        d.female,
        d.profession,
        d.voice_prefix,
        d.voice_pitch.to_bits(),
        d.voice_type
    );
    out.push_str("stats");
    for stat in [
        d.bravery,
        d.aggressiveness,
        d.compassion,
        d.loner,
        d.temper,
        d.friendliness,
        d.favourindoors,
        d.loyalty,
    ] {
        let _ = write!(out, "\t{:x}", stat.to_bits());
    }
    out.push('\n');
    for extra in &d.extra {
        let _ = writeln!(out, "extra\t{extra}");
    }
    let mut boosts = d.xp_boosts.clone();
    boosts.sort();
    for (perk, level) in boosts {
        let _ = writeln!(out, "boost\t{perk}\t{level}");
    }
    let h = &c.visual;
    let _ = writeln!(
        out,
        "human\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}",
        color(h.skin_color.or(Some([255; 3]))),
        h.skin_texture,
        string(&h.skin_texture_name),
        h.body_hair,
        h.zombie_rot_stage,
        string(&h.hair_model),
        string(&h.beard_model),
        color(h.hair_color),
        color(h.beard_color),
        color(h.natural_hair_color),
        color(h.natural_beard_color),
        string(&h.non_attached_hair),
        bytes(Some(&h.blood)),
        bytes(Some(&h.dirt)),
        bytes(Some(&h.holes))
    );
    let _ = writeln!(out, "body\t{}", h.body_visuals.len());
    for v in &h.body_visuals {
        item_visual(&mut out, "bodyVisual", v);
    }
    let _ = writeln!(out, "worn\t{}", player.worn_items.len());
    for (loc, index) in &player.worn_items {
        let item = c
            .saved_items
            .get(*index)
            .and_then(Option::as_ref)
            .ok_or("missing worn item")?;
        let _ = writeln!(out, "wear\t{loc}\t{}\t{}", item.full_type, item.id);
    }
    let (appearance, visuals) = SelectedCharacter::from_saved_player(game, &player, &scripts)?;
    let _ = writeln!(out, "skin\t{}", appearance.skin_texture);
    let _ = writeln!(out, "visuals\t{}", visuals.len());
    for visual in &visuals {
        item_visual(&mut out, "itemVisual", visual);
    }
    inventory(&mut out, "root", &c.inventory);
    Ok(out)
}

pub fn route(args: &[String]) -> Option<Result<String, String>> {
    match args {
        [_, case, game, _, save] if case == "saveplayer" => {
            Some(dump(Path::new(game), Path::new(save)))
        }
        _ => None,
    }
}
