//! Scoped restore of the saved local player's key inventory.
use std::collections::HashSet;
#[cfg(test)]
use std::path::Path;
#[cfg(test)]
use zomboid_engine::zombie::characters::iso_player::player_db;
use zomboid_engine::{
    java_nio::{read_string, ByteBuffer, ByteBufferWriter},
    zombie::{
        characters::{iso_player::PlayerData, survivor_desc::SurvivorDesc},
        core::{
            random::rand_abstract::RandAbstract, skinnedmodel::visual::human_visual::HumanVisual,
        },
        inventory::{
            inventory_item::ItemType,
            runtime::{
                item::{is_key_ring_script, is_material_bag, is_native_stock_weapon, Kind},
                ContainerId, World,
            },
        },
        iso::iso_moving_object::IsoMovingObject,
    },
};

/// PlayerDB.SQLPlayerStore.load: select the same explicit local player row as the caller.
#[cfg(test)]
pub fn load_saved_player_keys(
    w: &mut World<'_>,
    root: ContainerId,
    db: &Path,
    sql_id: i32,
) -> Result<usize, String> {
    let row = player_db::load_local_players(db)?
        .into_iter()
        .find(|p| p.sql_id == sql_id)
        .ok_or_else(|| format!("missing saved local player {sql_id}"))?;
    import_saved_player_keys(w, root, &row)
}

/// IsoGameCharacter.load and CompressIdenticalItems.load: select complete native
/// key/ring groups without decoding unrelated clothing or weapon subclasses.
/// Scripts must use the saved World's dictionary, not newly assigned registry IDs.
fn selected_container(w: &World<'_>, player: &PlayerData) -> Result<Vec<u8>, String> {
    inventory_section(w, player, false).map(|(selected, _)| selected)
}

/// Return the selected strict-codec groups and the exact original inventory
/// section, including opaque unrelated groups. Neither operation writes a save.
fn inventory_section(
    w: &World<'_>,
    player: &PlayerData,
    expanded: bool,
) -> Result<(Vec<u8>, Vec<u8>), String> {
    if player.world_version != 249 {
        return Err(format!(
            "unsupported saved key world version {}",
            player.world_version
        ));
    }
    let mut b = ByteBuffer::wrap(&player.data);
    if b.get()? == 0 {
        return Err("player is not serialized".into());
    }
    if b.get()? != 1 {
        return Err("not an IsoPlayer record".into());
    }
    IsoMovingObject::load(&mut b, player.world_version)?;
    if b.get()? != 0 {
        SurvivorDesc::load(&mut b, player.world_version)?;
    }
    HumanVisual::load(&mut b)?;
    let start = b.position();
    read_string(&mut b)?;
    b.get()?; // explored
    let groups_at = b.position();
    let groups = b.get_short()?;
    if groups < 0 {
        return Err("negative player inventory group count".into());
    }
    let mut selected = Vec::new();
    for _ in 0..groups {
        let group_start = b.position();
        let repeat = b.get_int()?;
        let size = b.get_int()?;
        if repeat <= 0 || size < 7 {
            return Err("invalid player inventory framing".into());
        }
        let payload = b.get_bytes(size as usize)?;
        let mut item = ByteBuffer::wrap(payload);
        let registry = item.get_short()?;
        let tail = (repeat as usize - 1)
            .checked_mul(4)
            .ok_or("compressed player ID overflow")?;
        b.get_bytes(tail)?;
        // InventoryItem.loadItem returns null for a missing registry/script;
        // CompressIdenticalItems then skips the remaining repetition IDs.
        // Both boundaries have already been checked above. Selected ring
        // contents still go through the strict recursive runtime loader.
        let Some(full) = w.scripts.registry_type(registry) else {
            continue;
        };
        let Some(script) = w.scripts.find_item(full) else {
            continue;
        };
        // Only ask the runtime to classify actual keys/rings. Other item
        // classes can legitimately be outside its supported factory subset.
        let ring = is_key_ring_script(w.scripts.item(script));
        let key = matches!(w.script_class(script), Ok(ItemType::Key));
        // Includes only the bounded stock melee and detachable-magazine
        // semiautomatic classes. Exact codec validation below rejects opaque
        // attachments, changed stat fields and non-stock fire modes.
        let stock_weapon = expanded
            && is_native_stock_weapon(full)
            && matches!(w.script_class(script), Ok(ItemType::Weapon));
        let ordinary = expanded
            && (matches!(
                w.script_class(script),
                Ok(ItemType::Normal | ItemType::Literature | ItemType::Food)
            ) || (full == "Base.BlowTorch"
                && matches!(w.script_class(script), Ok(ItemType::Drainable)))
                || (zomboid_engine::zombie::inventory::runtime::item::is_clean_clothing(full)
                    && matches!(w.script_class(script), Ok(ItemType::Clothing))))
            && !w.scripts.item(script).has_components();
        if ring
            || key
            || ordinary
            || stock_weapon
            || (expanded
                && is_material_bag(full)
                && matches!(w.script_class(script), Ok(ItemType::Container)))
        {
            if w.scripts.registry_id(full) != registry || w.scripts.is_obsolete(script) {
                return Err(format!("invalid saved key registry mapping {full}"));
            }
            selected.push(&player.data[group_start..b.position()]);
        }
    }
    let tail_start = b.position();
    b.get()?; // hasBeenLooted
    b.get_int()?; // capacity
    let mut out = ByteBufferWriter::new();
    out.put_bytes(&player.data[start..groups_at]);
    out.put_short(i16::try_from(selected.len()).map_err(|_| "too many selected key groups")?);
    for group in selected {
        out.put_bytes(group);
    }
    out.put_bytes(&player.data[tail_start..b.position()]);
    Ok((
        out.bytes().to_vec(),
        player.data[start..b.position()].to_vec(),
    ))
}

/// Exact native inventory section export, retaining unsupported groups verbatim.
/// This exports the original record, not a rewritten live inventory or player blob.
pub fn export_original_inventory_section(
    w: &World<'_>,
    player: &PlayerData,
) -> Result<Vec<u8>, String> {
    inventory_section(w, player, true).map(|(_, original)| original)
}

/// Split checked native container framing without interpreting item subclasses.
type RawGroups<'a> = (&'a [u8], Vec<(&'a [u8], Vec<i32>)>, &'a [u8]);

fn raw_groups(bytes: &[u8]) -> Result<RawGroups<'_>, String> {
    let mut b = ByteBuffer::wrap(bytes);
    read_string(&mut b)?;
    b.get()?;
    let head = b.position();
    let n = b.get_short()?;
    if n < 0 {
        return Err("negative group count".into());
    }
    let mut groups = Vec::new();
    for _ in 0..n {
        let start = b.position();
        let repeat = b.get_int()?;
        let size = b.get_int()?;
        if repeat <= 0 || size < 7 {
            return Err("invalid native group".into());
        }
        let payload = b.get_bytes(size as usize)?;
        let mut item = ByteBuffer::wrap(payload);
        item.get_short()?;
        item.get()?;
        let mut ids = vec![item.get_int()?];
        for _ in 1..repeat {
            ids.push(b.get_int()?);
        }
        groups.push((&bytes[start..b.position()], ids));
    }
    let tail = b.position();
    b.get()?;
    b.get_int()?;
    if b.remaining() != 0 {
        return Err("unexpected container tail".into());
    }
    Ok((&bytes[..head], groups, &bytes[tail..]))
}

/// Java InventoryItem.load calls setCustomName even when its flag is false.
/// Prove the only byte changes are the original modData update, recursively
/// adjusting sized ring frames. Never accept an arbitrary second serialization.
fn canonical_name_bytes(stage: &World<'_>, bytes: &[u8], depth: usize) -> Result<Vec<u8>, String> {
    use zomboid_engine::se::krka::kahlua::j2se::kahlua_table_impl::{KahluaTable, LuaValue};
    if depth > 32 {
        return Err("normalization nesting".into());
    }
    let (head, groups, tail) = raw_groups(bytes)?;
    let mut out = ByteBufferWriter::new();
    out.put_bytes(head);
    out.put_short(groups.len() as i16);
    for (group, ids) in groups {
        let mut g = ByteBuffer::wrap(group);
        let repeat = g.get_int()?;
        let size = g.get_int()?;
        let payload = g.get_bytes(size as usize)?;
        let id = stage
            .items
            .iter()
            .position(|i| i.id == ids[0])
            .ok_or("missing normalization item")?;
        let item = &stage.items[id];
        let mut b = ByteBuffer::wrap(payload);
        b.get_short()?;
        b.get()?;
        b.get_int()?;
        let flags = b.get()? as u8;
        if flags & 130 != 0 {
            return Err("unsupported normalization header".into());
        }
        if flags & 1 != 0 {
            b.get_int()?;
        }
        if flags & 4 != 0 {
            b.get()?;
        }
        if flags & 8 != 0 {
            if !matches!(item.kind, Kind::Clothing(_)) {
                return Err("unsupported visual normalization class".into());
            }
            zomboid_engine::zombie::core::skinnedmodel::visual::item_visual::ItemVisual::load(
                &mut b,
            )?;
        }
        if flags & 16 != 0 {
            b.get_bytes(4)?;
        }
        if flags & 32 != 0 {
            b.get_float()?;
        }
        let bits_at = b.position();
        let mut prefix = ByteBufferWriter::new();
        prefix.put_bytes(&payload[..bits_at]);
        if flags & 64 != 0 {
            let bits = b.get_int()?;
            let table_at = b.position();
            let mut table = if bits & 1 != 0 {
                KahluaTable::load(&mut b, 249)?
            } else {
                KahluaTable::default()
            };
            // Reject normalization of unrelated table bytes, including duplicate
            // keys, noncanonical encodings and malformed counts.
            if bits & 1 != 0 {
                let mut check = ByteBufferWriter::new();
                table.save(&mut check);
                if check.bytes() != &payload[table_at..b.position()] {
                    return Err("noncanonical original modData".into());
                }
            }
            let key = LuaValue::String("customName".into());
            let name = item
                .mod_data
                .as_ref()
                .and_then(|t| t.rawget(&key))
                .ok_or("missing loaded customName")?;
            if !matches!(name, LuaValue::String(_)) {
                return Err("invalid loaded customName".into());
            }
            table.rawset(key, name.clone());
            prefix.put_int(bits | 1);
            table.save(&mut prefix);
        }
        let rest = b.position();
        if let Kind::KeyRing {
            container: Some(inner),
            ..
        }
        | Kind::Bag {
            container: Some(inner),
            ..
        } = item.kind
        {
            // The actual subclass ends in its native container. Its canonical
            // length identifies the exact base+ring header boundary.
            let mut saved = ByteBufferWriter::new();
            stage.save_item(id, &mut saved)?;
            let mut nested = ByteBufferWriter::new();
            stage.container_save(inner, &mut nested)?;
            let boundary = saved
                .bytes()
                .len()
                .checked_sub(nested.bytes().len())
                .ok_or("ring boundary")?;
            let untouched = boundary
                .checked_sub(prefix.bytes().len())
                .ok_or("ring prefix")?;
            let at = rest
                .checked_add(untouched)
                .filter(|&n| n <= payload.len())
                .ok_or("ring payload boundary")?;
            prefix.put_bytes(&payload[rest..at]);
            prefix.put_bytes(&canonical_name_bytes(stage, &payload[at..], depth + 1)?);
        } else {
            prefix.put_bytes(&payload[rest..]);
        }
        out.put_int(repeat);
        out.put_int(i32::try_from(prefix.bytes().len()).map_err(|_| "normalized item size")?);
        out.put_bytes(prefix.bytes());
        out.put_bytes(g.get_bytes(g.remaining())?);
    }
    out.put_bytes(tail);
    Ok(out.bytes().to_vec())
}

/// Export only the inventory section, not the complete player blob (equipment
/// indices after this section would otherwise become stale). Requires the
/// original expanded subset to pass the same exact admission as import.
/// Opaque groups remain byte-identical, with original top-level IDs reserved.
pub fn export_mutated_inventory_section(
    w: &World<'_>,
    root: ContainerId,
    player: &PlayerData,
) -> Result<Vec<u8>, String> {
    let (selected, original) = inventory_section(w, player, true)?;
    let mut admitted = World::new(
        w.scripts,
        w.sandbox.clone(),
        f64::from(w.equipped_multiplier),
        0,
    );
    admitted.game_time = w.game_time.clone();
    let ar = admitted.new_container("none", 50);
    import_selected(&mut admitted, ar, player, &selected, true)?;
    let (_, selected_groups, _) = raw_groups(&selected)?;
    let (head, original_groups, tail) = raw_groups(&original)?;
    let selected_ids: HashSet<_> = selected_groups
        .iter()
        .flat_map(|(_, ids)| ids.iter().copied())
        .collect();
    let mut opaque = Vec::new();
    let mut reserved = HashSet::new();
    for (group, ids) in original_groups {
        if ids.iter().all(|id| selected_ids.contains(id)) {
            continue;
        }
        if ids.iter().any(|id| selected_ids.contains(id)) {
            return Err("mixed original group identity".into());
        }
        for id in ids {
            if !reserved.insert(id) {
                return Err("duplicate opaque ID".into());
            }
        }
        opaque.push(group);
    }
    // Unknown nested IDs cannot be enumerated safely. Reserve all IDs from
    // the exact restored subset and allow only those in the exported tree.
    let known: HashSet<_> = admitted.items.iter().map(|i| i.id).collect();
    let mut seen = HashSet::new();
    let mut containers = HashSet::new();
    let mut todo = vec![root];
    while let Some(c) = todo.pop() {
        if !containers.insert(c) {
            return Err("cyclic or shared inventory".into());
        }
        for &id in &w.containers.get(c).ok_or("missing export container")?.items {
            let item = w.items.get(id).ok_or("missing export item")?;
            if item.container != Some(c) || !seen.insert(item.id) || reserved.contains(&item.id) {
                return Err("invalid or conflicting export identity".into());
            }
            if !opaque.is_empty() && !known.contains(&item.id) {
                return Err("new ID cannot be checked against opaque descendants".into());
            }
            if let Kind::KeyRing {
                container: Some(inner),
                ..
            }
            | Kind::Bag {
                container: Some(inner),
                ..
            } = item.kind
            {
                todo.push(inner);
            }
        }
    }
    let mut native = ByteBufferWriter::new();
    w.container_save(root, &mut native)?;
    let mut checked = World::new(
        w.scripts,
        w.sandbox.clone(),
        f64::from(w.equipped_multiplier),
        0,
    );
    checked.game_time = w.game_time.clone();
    let cr = checked.new_container("none", 50);
    import_selected(&mut checked, cr, player, native.bytes(), true)?;
    let (_, live_groups, _) = raw_groups(native.bytes())?;
    let mut out = ByteBufferWriter::new();
    out.put_bytes(head);
    out.put_short(
        i16::try_from(live_groups.len() + opaque.len()).map_err(|_| "too many export groups")?,
    );
    for (g, _) in live_groups {
        out.put_bytes(g);
    }
    for g in opaque {
        out.put_bytes(g);
    }
    out.put_bytes(tail);
    Ok(out.bytes().to_vec())
}

/// Native positional references: 32-bit base character hands, then 16-bit
/// worn locations and hands. Both load arrays include obsolete slots.
struct PlayerTail {
    stats_at: usize,
    xp_at: usize,
    xp_end: usize,
    xp: zomboid_engine::zombie::characters::iso_game_character::Xp,
    traits: zomboid_engine::zombie::characters::traits::character_traits::CharacterTraits,
    stats: zomboid_engine::zombie::characters::stats::Stats,
    refs: Vec<(usize, bool, i32)>,
    worn_at: usize,
    worn_end: usize,
    worn_locations: Vec<String>,
}
fn parse_player_tail(w: &World<'_>, tail: &[u8]) -> Result<PlayerTail, String> {
    use zomboid_engine::zombie::characters::{
        body_damage::{
            body_damage::BodyDamage, body_part::BodySandbox, fitness::Fitness, nutrition::Nutrition,
        },
        iso_game_character::Xp,
        iso_player::load_rand,
        player_cheats::PlayerCheats,
        player_craft_history::PlayerCraftHistory,
        stats::Stats,
        traits::character_traits::CharacterTraits,
    };
    fn strings(b: &mut ByteBuffer, with_int: bool) -> Result<(), String> {
        let n = b.get_int()?;
        if n < 0 || n as usize > b.remaining() / 2 {
            return Err("invalid player tail list count".into());
        }
        for _ in 0..n {
            read_string(b)?;
            if with_int {
                b.get_int()?;
            }
        }
        Ok(())
    }
    let mut b = ByteBuffer::wrap(tail);
    if b.get()? != 0 {
        return Err("sleeping player state not admitted for native rewrite".into());
    }
    b.get_float()?;
    let stats_at = b.position();
    let stats = Stats::load(&mut b)?;
    if stats.values.iter().any(|v| !v.is_finite()) {
        return Err("nonfinite saved stats".into());
    }
    let opt = |name: &str| {
        w.sandbox
            .get_int(name)
            .ok_or_else(|| format!("missing sandbox option {name}"))
    };
    let sb = BodySandbox {
        transmission: opt("ZombieLore.Transmission")?,
        mortality: opt("ZombieLore.Mortality")?,
        injury_severity: opt("InjurySeverity")?,
    };
    BodyDamage::load(&mut b, 249, &sb, &mut load_rand(), 0)?;
    let traits = CharacterTraits::load(&mut b)?;
    let xp_at = b.position();
    let xp = Xp::load(&mut b)?;
    let xp_end = b.position();
    let mut refs = Vec::new();
    for _ in 0..2 {
        let at = b.position();
        refs.push((at, false, b.get_int()?));
    }
    if b.get()? != 0 {
        return Err("burning player state not admitted".into());
    }
    b.get_bytes(8 * 4)?;
    strings(&mut b, true)?;
    b.get_float()?;
    strings(&mut b, false)?;
    b.get_bytes(4 * 4 + 15)?; // last sleep, smoke, beard, hair, 13 cheat flags, sneak, death drag
    strings(&mut b, true)?;
    strings(&mut b, false)?;
    b.get_long()?;
    PlayerCheats::default().load(&mut b)?;
    b.get_double()?;
    b.get_int()?;
    let worn_at = b.position();
    let worn = b.get()?;
    if worn < 0 {
        return Err("negative worn count".into());
    }
    let mut worn_locations = Vec::new();
    for _ in 0..worn {
        worn_locations.push(read_string(&mut b)?);
        let at = b.position();
        refs.push((at, true, i32::from(b.get_short()?)));
    }
    let worn_end = b.position();
    for _ in 0..2 {
        let at = b.position();
        refs.push((at, true, i32::from(b.get_short()?)));
    }
    b.get_int()?;
    Nutrition::load(&mut b)?;
    b.get()?;
    read_string(&mut b)?;
    b.get_bytes(12)?;
    read_string(&mut b)?;
    b.get_bytes(4)?;
    if b.get()? != 0 {
        return Err("saved vehicle occupancy not admitted for native rewrite".into());
    }
    let mechanics = b.get_int()?;
    if mechanics < 0 {
        return Err("negative mechanics count".into());
    }
    b.get_bytes(
        (mechanics as usize)
            .checked_mul(16)
            .ok_or("mechanics count overflow")?,
    )?;
    Fitness::load(&mut b)?;
    let books = b.get_short()?;
    if books < 0 {
        return Err("negative read book count".into());
    }
    b.get_bytes(books as usize * 2)?;
    let media = b.get_short()?;
    if media < 0 {
        return Err("negative media count".into());
    }
    for _ in 0..media {
        read_string(&mut b)?;
    }
    b.get()?;
    PlayerCraftHistory::load(&mut b)?;
    if b.remaining() != 0 {
        return Err("unrecognized player tail bytes".into());
    }
    Ok(PlayerTail {
        stats_at,
        stats,
        xp_at,
        xp_end,
        xp,
        traits,
        refs,
        worn_at,
        worn_end,
        worn_locations,
    })
}

fn inventory_bounds(w: &World<'_>, origin: &PlayerData) -> Result<(usize, usize, Vec<u8>), String> {
    let original = export_original_inventory_section(w, origin)?;
    let mut b = ByteBuffer::wrap(&origin.data);
    if b.get()? != 1 || b.get()? != 1 {
        return Err("invalid IsoPlayer prefix".into());
    }
    IsoMovingObject::load(&mut b, 249)?;
    if b.get()? == 0 {
        return Err("missing player descriptor".into());
    }
    SurvivorDesc::load(&mut b, 249)?;
    HumanVisual::load(&mut b)?;
    let start = b.position();
    let end = start
        .checked_add(original.len())
        .ok_or("player inventory end overflow")?;
    if origin.data.get(start..end) != Some(original.as_slice()) || end >= origin.data.len() {
        return Err("invalid original player tail boundary".into());
    }
    Ok((start, end, original))
}

/// Restore the parsed original progression fields; the exporter only
/// changes MetalWelding and preserves the raw records for all other perks.
pub fn saved_player_progress(
    w: &World<'_>,
    origin: &PlayerData,
) -> Result<
    (
        zomboid_engine::zombie::characters::iso_game_character::Xp,
        zomboid_engine::zombie::characters::traits::character_traits::CharacterTraits,
    ),
    String,
> {
    let (_, end, _) = inventory_bounds(w, origin)?;
    let fields = parse_player_tail(w, &origin.data[end..])?;
    Ok((fields.xp, fields.traits))
}

/// XP.save has three counted lists. Splice only the known MetalWelding
/// entry in each, retaining unknown IDs, order and exact bytes of all
/// other records. Do not roundtrip the rest through the decoded BTreeMaps.
fn rewrite_welding_xp(
    raw: &[u8],
    xp: &zomboid_engine::zombie::characters::iso_game_character::Xp,
) -> Result<Vec<u8>, String> {
    use zomboid_engine::java_nio::write_string;
    let mut b = ByteBuffer::wrap(raw);
    let mut out = ByteBufferWriter::new();
    out.put_bytes(b.get_bytes(12)?);
    for (section, size) in [(0, 4usize), (1, 4), (2, 6)] {
        let n = b.get_int()?;
        if n < 0 || n as usize > b.remaining() / (size + 2) {
            return Err("invalid native XP list".into());
        }
        let mut records = Vec::new();
        let mut found = false;
        let mut replacement = ByteBufferWriter::new();
        write_string(&mut replacement, Some("MetalWelding"));
        let has = match section {
            0 => xp
                .xp_map
                .get("MetalWelding")
                .map(|v| replacement.put_float(*v))
                .is_some(),
            1 => {
                let mut entries = xp.perk_list.iter().filter(|(p, _)| p == "MetalWelding");
                let has = entries
                    .next()
                    .map(|(_, v)| replacement.put_int(*v))
                    .is_some();
                if entries.next().is_some() {
                    return Err("duplicate live welding perk".into());
                }
                has
            }
            _ => {
                if let Some(m) = xp.xp_map_multiplier.get("MetalWelding") {
                    replacement.put_float(m.multiplier);
                    replacement
                        .put(i8::try_from(m.min_level).map_err(|_| "XP multiplier min level")?);
                    replacement
                        .put(i8::try_from(m.max_level).map_err(|_| "XP multiplier max level")?);
                    true
                } else {
                    false
                }
            }
        };
        for _ in 0..n {
            let at = b.position();
            let name = read_string(&mut b)?;
            b.get_bytes(size)?;
            if name == "MetalWelding" {
                if found {
                    return Err("duplicate native welding XP record".into());
                }
                found = true;
                if has {
                    records.push(replacement.bytes().to_vec());
                }
            } else {
                records.push(raw[at..b.position()].to_vec());
            }
        }
        if has && !found {
            records.push(replacement.bytes().to_vec());
        }
        out.put_int(i32::try_from(records.len()).map_err(|_| "XP count overflow")?);
        for r in records {
            out.put_bytes(&r);
        }
    }
    if b.remaining() != 0 {
        return Err("unexpected XP trailing bytes".into());
    }
    Ok(out.bytes().to_vec())
}

fn indexed_identities(bytes: &[u8]) -> Result<Vec<(i16, i32)>, String> {
    let (_, groups, _) = raw_groups(bytes)?;
    let mut seen = HashSet::new();
    let mut result = Vec::new();
    for (group, ids) in groups {
        let mut b = ByteBuffer::wrap(group);
        b.get_int()?;
        b.get_int()?;
        let registry = b.get_short()?;
        for id in ids {
            if !seen.insert(id) {
                return Err("duplicate indexed inventory identity".into());
            }
            result.push((registry, id));
        }
    }
    Ok(result)
}

pub fn saved_player_stats(
    w: &World<'_>,
    origin: &PlayerData,
) -> Result<zomboid_engine::zombie::characters::stats::Stats, String> {
    let (_, end, _) = inventory_bounds(w, origin)?;
    Ok(parse_player_tail(w, &origin.data[end..])?.stats)
}

/// The original base hands are loaded before the final player hands. A final
/// -1 does not clear a previously loaded hand. Conflicting pairs are not
/// editable in this bounded codec; preserve them rather than guessing.
fn hand_pairs(fields: &PlayerTail) -> Result<[[i32; 2]; 2], String> {
    let n = fields.refs.len();
    if n < 4 {
        return Err("missing hand pairs".into());
    }
    Ok([
        [fields.refs[0].2, fields.refs[n - 2].2],
        [fields.refs[1].2, fields.refs[n - 1].2],
    ])
}

/// Resolve admitted hands atomically; true is an immutable protection bit
/// for the corresponding original slot (including mismatched pairs).
pub fn restore_saved_player_equipment(
    w: &World<'_>,
    root: ContainerId,
    origin: &PlayerData,
    e: &mut zomboid_engine::zombie::characters::player_equipment::PlayerEquipment,
) -> Result<[bool; 2], String> {
    use zomboid_engine::zombie::characters::player_equipment::{validate_hand_item, HandSlot};
    let (_, end, section) = inventory_bounds(w, origin)?;
    let ids = indexed_identities(&section)?;
    let fields = parse_player_tail(w, &origin.data[end..])?;
    let pairs = hand_pairs(&fields)?;
    let mut staged = e.clone();
    let mut protected = [false; 2];
    for (i, slot) in [HandSlot::Primary, HandSlot::Secondary]
        .into_iter()
        .enumerate()
    {
        let [base, final_index] = pairs[i];
        for index in [base, final_index] {
            if index != -1 && (index < 0 || index as usize >= ids.len()) {
                return Err("invalid saved hand index".into());
            }
        }
        let live = if base != final_index {
            protected[i] = true;
            None
        } else if base == -1 {
            None
        } else {
            let (registry, id) = ids[base as usize];
            let live = w
                .containers
                .get(root)
                .ok_or("missing player root")?
                .items
                .iter()
                .copied()
                .find(|&h| {
                    w.items
                        .get(h)
                        .is_some_and(|it| it.id == id && it.registry_id == registry)
                })
                .filter(|&h| validate_hand_item(w, root, h).is_ok());
            protected[i] = live.is_none();
            live
        };
        staged.set_hand(w, root, slot, live)?;
    }
    *e = staged;
    Ok(protected)
}

/// Restore only verified native static accessory records. Return true if
/// any worn entry is opaque. Unknown records remain in the original bytes;
/// their presence protects all live worn mutations until exclusions and
/// ordering for the complete original group can be represented.
pub fn restore_saved_player_worn(
    w: &World<'_>,
    root: ContainerId,
    origin: &PlayerData,
    e: &mut zomboid_engine::zombie::characters::player_equipment::PlayerEquipment,
) -> Result<bool, String> {
    use zomboid_engine::zombie::scripting::objects::resource_location::ResourceLocation;
    let (_, end, section) = inventory_bounds(w, origin)?;
    let ids = indexed_identities(&section)?;
    let fields = parse_player_tail(w, &origin.data[end..])?;
    let mut staged = e.clone();
    let mut seen = HashSet::new();
    let mut protected = false;
    for (i, location) in fields.worn_locations.iter().enumerate() {
        let loc = ResourceLocation::of(location)?;
        if !seen.insert(loc.clone()) {
            return Err("duplicate native worn location".into());
        }
        let index = fields.refs[2 + i].2;
        let Some(&(registry, id)) = usize::try_from(index).ok().and_then(|i| ids.get(i)) else {
            return Err("invalid native worn reference".into());
        };
        let handle = w
            .containers
            .get(root)
            .ok_or("missing player root")?
            .items
            .iter()
            .copied()
            .find(|&h| {
                w.items
                    .get(h)
                    .is_some_and(|it| it.id == id && it.registry_id == registry)
            });
        if let Some(h) = handle {
            if staged.restore_clean_worn(w, root, loc, h).is_ok() {
                continue;
            }
        }
        protected = true;
    }
    *e = staged;
    Ok(protected)
}

/// Rewrite admitted hands and clean worn accessories. Opaque worn entries
/// keep their original records and remapped inventory references.
pub fn export_mutated_player_record_with_equipment(
    w: &World<'_>,
    root: ContainerId,
    origin: &PlayerData,
    position: [f32; 3],
    stats: Option<&zomboid_engine::zombie::characters::stats::Stats>,
    e: &zomboid_engine::zombie::characters::player_equipment::PlayerEquipment,
    protected: [bool; 2],
) -> Result<PlayerData, String> {
    export_player_impl(w, root, origin, position, stats, Some((e, protected)), None)
}

#[allow(clippy::too_many_arguments)] // the state is passed explicitly (no globals)
pub fn export_player_with_welding_xp(
    w: &World<'_>,
    root: ContainerId,
    origin: &PlayerData,
    position: [f32; 3],
    stats: &zomboid_engine::zombie::characters::stats::Stats,
    e: &zomboid_engine::zombie::characters::player_equipment::PlayerEquipment,
    protected: [bool; 2],
    xp: &zomboid_engine::zombie::characters::iso_game_character::Xp,
) -> Result<PlayerData, String> {
    export_player_impl(
        w,
        root,
        origin,
        position,
        Some(stats),
        Some((e, protected)),
        Some(xp),
    )
}

/// Native rewrite with remapped original equipment references. Unparsed or
/// removed referenced items reject the operation. Other character fields
/// remain byte-identical; only explicitly supplied live stats are updated.
#[cfg(test)]
pub fn export_mutated_player_record(
    w: &World<'_>,
    root: ContainerId,
    origin: &PlayerData,
    position: [f32; 3],
) -> Result<PlayerData, String> {
    export_mutated_player_record_with_stats(w, root, origin, position, None)
}
pub fn export_mutated_player_record_with_stats(
    w: &World<'_>,
    root: ContainerId,
    origin: &PlayerData,
    position: [f32; 3],
    stats: Option<&zomboid_engine::zombie::characters::stats::Stats>,
) -> Result<PlayerData, String> {
    export_player_impl(w, root, origin, position, stats, None, None)
}
fn export_player_impl(
    w: &World<'_>,
    root: ContainerId,
    origin: &PlayerData,
    position: [f32; 3],
    stats: Option<&zomboid_engine::zombie::characters::stats::Stats>,
    equipment: Option<(
        &zomboid_engine::zombie::characters::player_equipment::PlayerEquipment,
        [bool; 2],
    )>,
    xp: Option<&zomboid_engine::zombie::characters::iso_game_character::Xp>,
) -> Result<PlayerData, String> {
    use zomboid_engine::zombie::characters::player_equipment::validate_hand_item;
    if origin.is_dead || origin.world_version != 249 || position.iter().any(|v| !v.is_finite()) {
        return Err("invalid player record or position".into());
    }
    let (start, end, original) = inventory_bounds(w, origin)?;
    let rewritten = export_mutated_inventory_section(w, root, origin)?;
    let old = indexed_identities(&original)?;
    let new = indexed_identities(&rewritten)?;
    let mut tail = origin.data[end..].to_vec();
    let fields = parse_player_tail(w, &tail)?;
    let nrefs = fields.refs.len();
    let pairs = hand_pairs(&fields)?;
    // Recheck the original admitted objects independently of the mutable
    // live root: a caller cannot bypass an opaque hand with a false mask.
    let mut original_protection = [false; 2];
    let mut editable_worn = false;
    if let Some(current) = &equipment {
        let mut stage = World::new(
            w.scripts,
            w.sandbox.clone(),
            f64::from(w.equipped_multiplier),
            0,
        );
        stage.game_time = w.game_time.clone();
        let sr = stage.new_container("none", 50);
        import_saved_player_inventory(&mut stage, sr, origin)?;
        let mut original_equipment = Default::default();
        original_protection =
            restore_saved_player_equipment(&stage, sr, origin, &mut original_equipment)?;
        let opaque = restore_saved_player_worn(&stage, sr, origin, &mut original_equipment)?;
        editable_worn = !opaque;
        if opaque {
            let identities=|world:&World<'_>,e:&zomboid_engine::zombie::characters::player_equipment::PlayerEquipment|
                e.worn().iter().map(|r| {
                    let it=world.items.get(r.item).ok_or("missing worn handle")?;
                    Ok((r.location.clone(),it.registry_id,it.id))
                }).collect::<Result<Vec<_>,String>>();
            if identities(&stage, &original_equipment)? != identities(w, current.0)? {
                return Err("cannot change native worn records alongside opaque clothing".into());
            }
        }
    }
    for (ri, (at, short, index)) in fields.refs.into_iter().enumerate() {
        let slot = if ri < 2 {
            Some(ri)
        } else if ri >= nrefs - 2 {
            Some(ri - (nrefs - 2))
        } else {
            None
        };
        if editable_worn && slot.is_none() {
            continue;
        }
        if let (Some((e, protected)), Some(slot)) = (equipment, slot) {
            let desired = [e.primary(), e.secondary()][slot];
            let opaque =
                protected[slot] || original_protection[slot] || pairs[slot][0] != pairs[slot][1];
            // A protected original slot can share a reference with another
            // protected slot; neither may be overwritten by a live action.
            if opaque && desired.is_some() {
                return Err("cannot replace opaque saved hand slot".into());
            }
            if !opaque {
                let next = if let Some(id) = desired {
                    validate_hand_item(w, root, id)?;
                    let it = &w.items[id];
                    i32::try_from(
                        new.iter()
                            .position(|i| *i == (it.registry_id, it.id))
                            .ok_or("live held item absent from native inventory")?,
                    )
                    .map_err(|_| "hand index overflow")?
                } else {
                    -1
                };
                if short {
                    tail[at..at + 2].copy_from_slice(
                        &i16::try_from(next)
                            .map_err(|_| "hand short overflow")?
                            .to_be_bytes(),
                    );
                } else {
                    tail[at..at + 4].copy_from_slice(&next.to_be_bytes());
                }
                continue;
            }
        }
        if index == -1 {
            continue;
        }
        let identity = old
            .get(usize::try_from(index).map_err(|_| "invalid negative equipment reference")?)
            .ok_or("equipment reference out of range")?;
        let next = new
            .iter()
            .position(|i| i == identity)
            .ok_or("cannot remove referenced equipped item from native player inventory")?;
        if short {
            let n = i16::try_from(next).map_err(|_| "worn reference overflow")?;
            tail[at..at + 2].copy_from_slice(&n.to_be_bytes());
        } else {
            let n = i32::try_from(next).map_err(|_| "hand reference overflow")?;
            tail[at..at + 4].copy_from_slice(&n.to_be_bytes());
        }
    }
    if let Some(stats) = stats {
        use zomboid_engine::zombie::characters::stats::ORDERED_STATS;
        for (i, (&v, (_, min, max, _))) in stats.values.iter().zip(ORDERED_STATS).enumerate() {
            if !v.is_finite() || v < min || v > max {
                return Err("live stat outside native range".into());
            }
            let at = fields.stats_at + i * 4;
            tail[at..at + 4].copy_from_slice(&v.to_be_bytes());
        }
    }
    if editable_worn {
        use zomboid_engine::{
            java_nio::write_string, zombie::characters::player_equipment::validate_wearable,
        };
        let e = equipment.ok_or("missing live equipment")?.0;
        let mut worn = ByteBufferWriter::new();
        if e.worn().len() > 2 {
            return Err("only original Eyes and Nose accessory slots admitted".into());
        }
        let mut locations = HashSet::new();
        let mut handles = HashSet::new();
        worn.put(e.worn().len() as i8);
        for r in e.worn() {
            validate_wearable(w, root, r.item, &r.location)?;
            let it = &w.items[r.item];
            if !matches!(r.location.to_string().as_str(), "base:eyes" | "base:nose")
                || !locations.insert(r.location.clone())
                || !handles.insert(r.item)
                || !zomboid_engine::zombie::inventory::runtime::item::is_clean_clothing(
                    &it.full_type,
                )
            {
                return Err("unsupported native worn mutation".into());
            }
            let i = new
                .iter()
                .position(|v| *v == (it.registry_id, it.id))
                .ok_or("live worn item missing from export")?;
            write_string(&mut worn, Some(&r.location.to_string()));
            worn.put_short(i16::try_from(i).map_err(|_| "native worn index overflow")?);
        }
        tail.splice(
            fields.worn_at..fields.worn_end,
            worn.bytes().iter().copied(),
        );
    }
    if let Some(xp) = xp {
        let original = &fields.xp;
        if original.xp_map.get("MetalWelding") != xp.xp_map.get("MetalWelding")
            || original.perk_list.iter().find(|(p, _)| p == "MetalWelding")
                != xp.perk_list.iter().find(|(p, _)| p == "MetalWelding")
            || original.xp_map_multiplier.get("MetalWelding")
                != xp.xp_map_multiplier.get("MetalWelding")
        {
            let new_xp = rewrite_welding_xp(&tail[fields.xp_at..fields.xp_end], xp)?;
            tail.splice(fields.xp_at..fields.xp_end, new_xp);
        }
    }
    let mut result = origin.clone();
    let mut data = origin.data[..start].to_vec();
    for (i, value) in position.iter().enumerate() {
        let at = 10 + i * 4;
        data.get_mut(at..at + 4)
            .ok_or("missing native position")?
            .copy_from_slice(&value.to_be_bytes());
    }
    data.extend_from_slice(&rewritten);
    data.extend_from_slice(&tail);
    result.data = data;
    result.x = position[0];
    result.y = position[1];
    result.z = position[2];
    Ok(result)
}

#[cfg(test)]
pub fn load_saved_player_inventory(
    w: &mut World<'_>,
    root: ContainerId,
    db: &Path,
    sql_id: i32,
) -> Result<usize, String> {
    let row = player_db::load_local_players(db)?
        .into_iter()
        .find(|p| p.sql_id == sql_id)
        .ok_or_else(|| format!("missing saved local player {sql_id}"))?;
    import_saved_player_inventory(w, root, &row)
}

pub fn import_saved_player_inventory(
    w: &mut World<'_>,
    root: ContainerId,
    player: &PlayerData,
) -> Result<usize, String> {
    let (bytes, _) = inventory_section(w, player, true)?;
    import_selected(w, root, player, &bytes, true)
}

/// Read-only full E67 inventory restore (`World::container_load`) for display/session play.
/// Loads all E67-supported item classes (`GeneralClothing`, `Normal`, `KeyRing`, `Key`, `Food`,
/// `Literature`, `Drainable`, `HandWeapon`, `AlarmClock`, `MapItem`, `Moveable`, etc.) without
/// enabling transactional native export on the player record.
pub fn import_saved_player_readonly_e67(
    w: &mut World<'_>,
    root: ContainerId,
    player: &PlayerData,
) -> Result<usize, String> {
    if player.is_dead {
        return Err("cannot restore inventory of dead player".into());
    }
    if root >= w.containers.len() {
        return Err("missing player inventory root".into());
    }
    let (_, original) = inventory_section(w, player, true)?;
    let (head, groups, tail) = raw_groups(&original)?;
    let mut stage = World::new(
        w.scripts,
        w.sandbox.clone(),
        f64::from(w.equipped_multiplier),
        0,
    );
    stage.rand = RandAbstract::new(w.rand.rand.clone());
    stage.game_time = w.game_time.clone();
    let src = stage.new_container("none", 50);
    // Probe each compressed group independently so one unported script hook (e.g. Base.IDcard OnCreate)
    // does not drop all other E67-supported items, then load all accepted groups in one container_load.
    let mut accepted: Vec<&[u8]> = Vec::new();
    for (group_bytes, _) in groups {
        let mut single = ByteBufferWriter::new();
        single.put_bytes(head);
        single.put_short(1);
        single.put_bytes(group_bytes);
        single.put_bytes(tail);
        let buf_bytes = single.bytes().to_vec();
        let mut probe = World::new(
            w.scripts,
            w.sandbox.clone(),
            f64::from(w.equipped_multiplier),
            0,
        );
        probe.rand = RandAbstract::new(stage.rand.rand.clone());
        probe.game_time = stage.game_time.clone();
        let psrc = probe.new_container("none", 50);
        let mut pb = ByteBuffer::wrap(&buf_bytes);
        if probe
            .container_load(psrc, &mut pb, player.world_version)
            .is_ok()
        {
            accepted.push(group_bytes);
        }
    }
    if !accepted.is_empty() {
        let mut combined = ByteBufferWriter::new();
        combined.put_bytes(head);
        combined.put_short(accepted.len() as i16);
        for g in accepted {
            combined.put_bytes(g);
        }
        combined.put_bytes(tail);
        let mut b = ByteBuffer::wrap(combined.bytes());
        stage.container_load(src, &mut b, player.world_version)?;
    }
    let item_offset = w.items.len();
    let container_offset = w.containers.len();
    let remap = |c: ContainerId| {
        if c == src {
            root
        } else {
            container_offset + c - usize::from(c > src)
        }
    };
    let top = stage.containers[src].items.clone();
    let count = stage.items.len();
    for mut item in stage.items {
        item.container = item.container.map(remap);
        if let Kind::KeyRing {
            ref mut container, ..
        }
        | Kind::Bag {
            ref mut container, ..
        } = item.kind
        {
            *container = container.map(remap);
        }
        w.items.push(item);
    }
    for (c, mut container) in stage.containers.into_iter().enumerate() {
        if c == src {
            continue;
        }
        for id in &mut container.items {
            *id += item_offset;
        }
        w.containers.push(container);
    }
    w.containers[root]
        .items
        .extend(top.into_iter().map(|id| item_offset + id));
    for id in item_offset..w.items.len() {
        w.add_to_process_items(id);
    }
    Ok(count)
}

/// Restore selected objects atomically, preserving arena ownership and Java
/// item IDs (including compressed additional IDs). No new keys are fabricated.
pub fn import_saved_player_keys(
    w: &mut World<'_>,
    root: ContainerId,
    player: &PlayerData,
) -> Result<usize, String> {
    let bytes = selected_container(w, player)?;
    import_selected(w, root, player, &bytes, false)
}

fn import_selected(
    w: &mut World<'_>,
    root: ContainerId,
    player: &PlayerData,
    bytes: &[u8],
    expanded: bool,
) -> Result<usize, String> {
    if player.is_dead {
        return Err("cannot restore keys of dead player".into());
    }
    if root >= w.containers.len() {
        return Err("missing player inventory root".into());
    }
    let mut stage = World::new(
        w.scripts,
        w.sandbox.clone(),
        f64::from(w.equipped_multiplier),
        0,
    );
    stage.rand = RandAbstract::new(w.rand.rand.clone());
    stage.game_time = w.game_time.clone();
    let src = stage.new_container("none", 50);
    let mut b = ByteBuffer::wrap(bytes);
    let loaded = stage.container_load_strict_keys(src, &mut b, player.world_version)?;
    if b.remaining() != 0 || loaded.iter().any(Option::is_none) {
        return Err("incomplete saved key load".into());
    }
    let mut ids: HashSet<i32> = w.items.iter().map(|i| i.id).collect();
    let mut seen_items = HashSet::new();
    let mut seen_containers = HashSet::new();
    let mut todo = vec![src];
    while let Some(c) = todo.pop() {
        if !seen_containers.insert(c) {
            return Err("shared or cyclic key ring".into());
        }
        for &id in &stage
            .containers
            .get(c)
            .ok_or("missing saved ring container")?
            .items
        {
            let item = stage.items.get(id).ok_or("missing saved ring item")?;
            let in_bag = stage.items.iter().any(
                |parent| matches!(parent.kind,Kind::Bag{container:Some(inner),..} if inner==c),
            );
            if !seen_items.insert(id) || item.container != Some(c) || !ids.insert(item.id) {
                return Err(format!("duplicate or invalid saved item ID {}", item.id));
            }
            match item.kind {
                Kind::Key { key_id, .. } if key_id >= 0 => {}
                Kind::Key {
                    key_id: -1,
                    digital_padlock: true,
                    ..
                } if expanded => {}
                Kind::KeyRing {
                    container: Some(inner),
                    ..
                } => todo.push(inner),
                Kind::Bag {
                    container: Some(inner),
                    ..
                } if expanded && (c == src || in_bag) => todo.push(inner),
                // Real normal keychain accessories (e.g. Base.P38) are
                // complete runtime objects and keep their native item IDs.
                Kind::Combo if c != src && stage.has_tag(id, "base:fitskeyring") => {}
                Kind::Combo | Kind::Literature(_) | Kind::Food(_)
                    if expanded && (c == src || in_bag) => {}
                Kind::Drainable(_)
                    if expanded && (c == src || in_bag) && item.full_type == "Base.BlowTorch" => {}
                Kind::WindowTool
                    if expanded
                        && (c == src || in_bag)
                        && is_native_stock_weapon(&item.full_type) => {}
                Kind::Clothing(_)
                    if expanded
                        && c == src
                        && zomboid_engine::zombie::inventory::runtime::item::is_clean_clothing(
                            &item.full_type,
                        ) => {}
                _ => return Err(format!("unsupported saved ring content {}", item.full_type)),
            }
        }
    }
    if seen_items.len() != stage.items.len() || seen_containers.len() != stage.containers.len() {
        return Err("orphan saved ring state".into());
    }
    // Exact native roundtrip is the admission boundary for the expanded
    // path; reject any codec that consumed bytes but normalized/lost state.
    if expanded {
        let mut native = ByteBufferWriter::new();
        stage.container_save(src, &mut native)?;
        if native.bytes() != bytes
            && native.bytes() != canonical_name_bytes(&stage, bytes, 0)?.as_slice()
        {
            return Err("selected native inventory does not roundtrip except original customName normalization".into());
        }
    }
    let count = stage.items.len();
    let item_offset = w.items.len();
    let container_offset = w.containers.len();
    // The staged root is index zero; its children are restored into the live
    // root, while every inner ring gets a fresh arena handle.
    let remap = |c: usize| {
        if c == src {
            root
        } else {
            container_offset + c - 1
        }
    };
    let top = stage.containers[src].items.clone();
    for mut item in stage.items {
        item.container = item.container.map(remap);
        if let Kind::KeyRing {
            ref mut container, ..
        }
        | Kind::Bag {
            ref mut container, ..
        } = item.kind
        {
            *container = container.map(remap);
        }
        w.items.push(item);
    }
    for (c, mut container) in stage.containers.into_iter().enumerate() {
        if c == src {
            continue;
        }
        for id in &mut container.items {
            *id += item_offset;
        }
        w.containers.push(container);
    }
    w.containers[root]
        .items
        .extend(top.into_iter().map(|id| item_offset + id));
    for id in item_offset..w.items.len() {
        w.add_to_process_items(id);
    }
    Ok(count)
}

#[cfg(test)]
mod tests {
    use super::*;
    use zomboid_engine::{
        java_nio::write_string,
        zombie::{
            inventory::runtime::Scripts, sandbox_options::SandboxOptions,
            scripting::script_manager::ScriptManager,
        },
    };

    #[test]
    #[ignore = "requires original CombatWearFixtureProbe player output and PZ_ROOT"]
    fn original_combat_player_wear_and_opaque_worn() {
        use zomboid_engine::zombie::{
            characters::player_equipment::PlayerEquipment, world::dictionary_data::DictionaryData,
        };
        let game = std::path::PathBuf::from(std::env::var_os("PZ_ROOT").expect("PZ_ROOT"));
        let save = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../target/oracle/pz-oracle-combat-wear-player/Saves/Multiplayer/oracle");
        let dictionary = DictionaryData::load_from_byte_buffer(
            &std::fs::read(save.join("WorldDictionary.bin")).unwrap(),
        )
        .unwrap();
        let manager = ScriptManager::load(&game).unwrap();
        let scripts = Scripts::from_dictionary(&manager, &dictionary);
        let player = PlayerData {
            sql_id: 1,
            name: None,
            x: 8280.,
            y: 11670.,
            z: 0.,
            world_version: 249,
            is_dead: false,
            data: std::fs::read(save.join("combat_player.bin")).unwrap(),
        };
        let mut w = World::new(&scripts, SandboxOptions::default(), 1., 99);
        let root = w.new_container("none", 50);
        assert_eq!(
            import_saved_player_inventory(&mut w, root, &player).unwrap(),
            8
        );
        let pistol = w.items.iter().position(|i| i.id == 8100).unwrap();
        let hammer = w.items.iter().position(|i| i.id == 8102).unwrap();
        let knife = w.items.iter().position(|i| i.id == 8103).unwrap();
        let mut equipment = PlayerEquipment::default();
        assert_eq!(
            restore_saved_player_equipment(&w, root, &player, &mut equipment).unwrap(),
            [false; 2]
        );
        assert_eq!(
            (equipment.primary(), equipment.secondary()),
            (Some(pistol), Some(hammer))
        );
        assert!(restore_saved_player_worn(&w, root, &player, &mut equipment).unwrap());
        w.items[pistol].current_ammo_count = 6;
        w.items[pistol].firearm.as_mut().unwrap().jammed = false;
        w.items[hammer].tool_head.as_mut().unwrap().condition = 2;
        w.items[knife].sharpness = Some(0.125);
        let rewritten = export_mutated_player_record_with_equipment(
            &w,
            root,
            &player,
            [8280., 11670., 0.],
            None,
            &equipment,
            [false; 2],
        )
        .unwrap();
        let old = export_original_inventory_section(&w, &player).unwrap();
        let new = export_original_inventory_section(&w, &rewritten).unwrap();
        let (_, old_groups, _) = raw_groups(&old).unwrap();
        let (_, new_groups, _) = raw_groups(&new).unwrap();
        let shirt = |groups: Vec<(&[u8], Vec<i32>)>| {
            groups
                .into_iter()
                .find(|(_, ids)| ids.contains(&8099))
                .unwrap()
                .0
                .to_vec()
        };
        assert_eq!(shirt(old_groups), shirt(new_groups));
        let mut reopened = World::new(&scripts, SandboxOptions::default(), 1., 99);
        let rr = reopened.new_container("none", 50);
        assert_eq!(
            import_saved_player_inventory(&mut reopened, rr, &rewritten).unwrap(),
            8
        );
        assert_eq!(
            reopened
                .items
                .iter()
                .find(|i| i.id == 8100)
                .unwrap()
                .current_ammo_count,
            6
        );
        assert_eq!(
            reopened
                .items
                .iter()
                .find(|i| i.id == 8102)
                .unwrap()
                .tool_head
                .as_ref()
                .unwrap()
                .condition,
            2
        );
        assert_eq!(
            reopened
                .items
                .iter()
                .find(|i| i.id == 8103)
                .unwrap()
                .sharpness,
            Some(0.125)
        );
        std::fs::write(save.join("combat_rust_player.bin"), &rewritten.data).unwrap();
    }

    #[test]
    #[ignore = "requires original mixed SavedPlayerFixtureProbe output and PZ_ROOT"]
    fn original_mixed_player_inventory_export() {
        use zomboid_engine::zombie::world::dictionary_data::DictionaryData;
        let game = std::path::PathBuf::from(std::env::var_os("PZ_ROOT").expect("PZ_ROOT"));
        let save = Path::new(env!("CARGO_MANIFEST_DIR")).join(
            "../../target/oracle/pz-oracle-saved-player-fixture-mixed/Saves/Multiplayer/oracle",
        );
        let dictionary = DictionaryData::load_from_byte_buffer(
            &std::fs::read(save.join("WorldDictionary.bin")).unwrap(),
        )
        .unwrap();
        let manager = ScriptManager::load(&game).unwrap();
        let scripts = Scripts::from_dictionary(&manager, &dictionary);
        let db = save.join("fixture_players.db");
        let before = std::fs::read(&db).unwrap();
        let player = player_db::load_local_players(&db)
            .unwrap()
            .into_iter()
            .find(|p| p.sql_id == 1)
            .unwrap();
        assert_eq!(
            player.data,
            std::fs::read(save.join("fixture_player.bin")).unwrap()
        );
        let mut w = World::new(&scripts, SandboxOptions::default(), 1., 99);
        let root = w.new_container("none", 50);
        assert_eq!(
            load_saved_player_inventory(&mut w, root, &db, 1).unwrap(),
            6
        );
        assert_eq!(
            w.items.iter().map(|i| i.id).collect::<HashSet<_>>(),
            HashSet::from([1111, 2222, 3333, 4444, 4445, 4446])
        );
        let ring = w.items.iter().find(|i| i.id == 2222).unwrap();
        let Kind::KeyRing {
            container: Some(inner),
            ..
        } = ring.kind
        else {
            panic!("missing ring");
        };
        assert!(w.containers[inner]
            .items
            .iter()
            .any(|&i| w.items[i].id == 3333 && w.items[i].container == Some(inner)));
        let original = export_original_inventory_section(&w, &player).unwrap();
        assert_eq!(
            original,
            std::fs::read(save.join("fixture_inventory.bin")).unwrap()
        );
        let canonical = std::fs::read(save.join("fixture_inventory_resaved.bin")).unwrap();
        assert_eq!(
            export_mutated_inventory_section(&w, root, &player).unwrap(),
            canonical
        );
        // Actual original mixed record, with a new ordinary live held item.
        use zomboid_engine::zombie::characters::player_equipment::{HandSlot, PlayerEquipment};
        let mut equipment = PlayerEquipment::default();
        assert_eq!(
            restore_saved_player_equipment(&w, root, &player, &mut equipment).unwrap(),
            [false; 2]
        );
        assert_eq!(equipment.primary(), None);
        let nails = w.items.iter().position(|i| i.id == 4444).unwrap();
        equipment
            .set_hand(&w, root, HandSlot::Primary, Some(nails))
            .unwrap();
        let held = export_mutated_player_record_with_equipment(
            &w,
            root,
            &player,
            [8280., 11670., 0.],
            None,
            &equipment,
            [false; 2],
        )
        .unwrap();
        let mut restored_equipment = PlayerEquipment::default();
        restore_saved_player_equipment(&w, root, &held, &mut restored_equipment).unwrap();
        assert_eq!(restored_equipment.primary(), Some(nails));
        std::fs::write(save.join("fixture_rust_held.bin"), &held.data).unwrap();
        let (_, held_end, held_section) = inventory_bounds(&w, &held).unwrap();
        let held_ids = indexed_identities(&held_section).unwrap();
        let held_refs = parse_player_tail(&w, &held.data[held_end..]).unwrap().refs;
        assert_eq!(held_ids[held_refs[0].2 as usize].1, 4444);
        assert_eq!(held_ids[held_refs[held_refs.len() - 2].2 as usize].1, 4444);
        let mut conflict = held.clone();
        let final_at = held_refs[held_refs.len() - 2].0;
        conflict.data[held_end + final_at..held_end + final_at + 2]
            .copy_from_slice(&(-1i16).to_be_bytes());
        assert_eq!(
            restore_saved_player_equipment(&w, root, &conflict, &mut restored_equipment).unwrap(),
            [true, false]
        );
        assert!(export_mutated_player_record_with_equipment(
            &w,
            root,
            &conflict,
            [8280., 11670., 0.],
            None,
            &equipment,
            [false; 2]
        )
        .is_err());
        equipment
            .set_hand(&w, root, HandSlot::Primary, None)
            .unwrap();
        let cleared = export_mutated_player_record_with_equipment(
            &w,
            root,
            &held,
            [8280., 11670., 0.],
            None,
            &equipment,
            [false; 2],
        )
        .unwrap();
        std::fs::write(save.join("fixture_rust_cleared.bin"), &cleared.data).unwrap();
        restore_saved_player_equipment(&w, root, &cleared, &mut restored_equipment).unwrap();
        assert_eq!(restored_equipment.primary(), None);
        let k = w.items.iter_mut().find(|i| i.id == 1111).unwrap();
        let Kind::Key { ref mut key_id, .. } = k.kind else {
            panic!("missing key");
        };
        *key_id = 7349;
        let changed = export_mutated_inventory_section(&w, root, &player).unwrap();
        assert_ne!(changed, original);
        let mut restored = World::new(&scripts, SandboxOptions::default(), 1., 99);
        let r = restored.new_container("none", 50);
        import_selected(&mut restored, r, &player, &changed, true).unwrap();
        assert!(restored
            .items
            .iter()
            .any(|i| i.id == 1111 && matches!(i.kind, Kind::Key { key_id: 7349, .. })));
        let key = w.items.iter().position(|i| i.id == 1111).unwrap();
        w.remove_item(root, key).unwrap();
        w.add_item(inner, key).unwrap();
        let stats = saved_player_stats(&w, &player).unwrap();
        let rewritten = export_mutated_player_record_with_stats(
            &w,
            root,
            &player,
            [8283.5, 11667.5, 0.],
            Some(&stats),
        )
        .unwrap();
        let mut restarted = World::new(&scripts, SandboxOptions::default(), 1., 99);
        let rr = restarted.new_container("none", 50);
        assert_eq!(
            import_saved_player_inventory(&mut restarted, rr, &rewritten).unwrap(),
            6
        );
        let k = restarted.items.iter().find(|i| i.id == 1111).unwrap();
        assert_ne!(k.container, Some(rr));
        assert_eq!(
            saved_player_stats(&restarted, &rewritten).unwrap().values,
            stats.values
        );
        assert_eq!(rewritten.x, 8283.5);
        std::fs::write(save.join("fixture_rust_rewritten.bin"), &rewritten.data).unwrap();
        assert_eq!(std::fs::read(&db).unwrap(), before);
    }

    #[test]
    #[ignore = "requires original reference-bearing SavedPlayerFixtureProbe and PZ_ROOT"]
    fn original_player_equipment_references_preserved() {
        use zomboid_engine::zombie::world::dictionary_data::DictionaryData;
        let game = std::path::PathBuf::from(std::env::var_os("PZ_ROOT").expect("PZ_ROOT"));
        let save=Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/oracle/pz-oracle-saved-player-fixture-refs-remap/Saves/Multiplayer/oracle");
        let dictionary = DictionaryData::load_from_byte_buffer(
            &std::fs::read(save.join("WorldDictionary.bin")).unwrap(),
        )
        .unwrap();
        let manager = ScriptManager::load(&game).unwrap();
        let scripts = Scripts::from_dictionary(&manager, &dictionary);
        let mut player = player_db::load_local_players(&save.join("fixture_players.db"))
            .unwrap()
            .remove(0);
        player.data = std::fs::read(save.join("fixture_player_refs.bin")).unwrap();
        let mut w = World::new(&scripts, SandboxOptions::default(), 1., 99);
        let root = w.new_container("none", 50);
        assert_eq!(
            import_saved_player_inventory(&mut w, root, &player).unwrap(),
            1
        );
        let (_, end, original) = inventory_bounds(&w, &player).unwrap();
        let identities = indexed_identities(&original).unwrap();
        let old = parse_player_tail(&w, &player.data[end..]).unwrap();
        let old_ids: Vec<_> = old
            .refs
            .iter()
            .filter(|(_, _, i)| *i >= 0)
            .map(|(_, _, i)| identities[*i as usize].1)
            .collect();
        let mut equipment = Default::default();
        assert_eq!(
            restore_saved_player_equipment(&w, root, &player, &mut equipment).unwrap(),
            [true, false]
        );
        let protected = export_mutated_player_record_with_equipment(
            &w,
            root,
            &player,
            [8280., 11670., 0.],
            None,
            &equipment,
            [true, false],
        )
        .unwrap();
        let (_, pe, ps) = inventory_bounds(&w, &protected).unwrap();
        let pi = indexed_identities(&ps).unwrap();
        assert_eq!(
            parse_player_tail(&w, &protected.data[pe..])
                .unwrap()
                .refs
                .iter()
                .filter(|(_, _, i)| *i >= 0)
                .map(|(_, _, i)| pi[*i as usize].1)
                .collect::<Vec<_>>(),
            old_ids
        );
        assert!(old_ids.contains(&1111) && old_ids.contains(&7777));
        assert_eq!(
            identities.iter().map(|x| x.1).collect::<Vec<_>>(),
            vec![7777, 1111]
        );
        let rewritten =
            export_mutated_player_record(&w, root, &player, [8280., 11670., 0.]).unwrap();
        let (_, end, section) = inventory_bounds(&w, &rewritten).unwrap();
        let ids = indexed_identities(&section).unwrap();
        let new = parse_player_tail(&w, &rewritten.data[end..]).unwrap();
        assert_eq!(
            ids.iter().map(|x| x.1).collect::<Vec<_>>(),
            vec![1111, 7777]
        );
        std::fs::write(
            save.join("fixture_rust_rewritten_refs.bin"),
            &rewritten.data,
        )
        .unwrap();
        assert_eq!(
            new.refs
                .iter()
                .filter(|(_, _, i)| *i >= 0)
                .map(|(_, _, i)| ids[*i as usize].1)
                .collect::<Vec<_>>(),
            old_ids
        );
        let key = w.items.iter().position(|i| i.id == 1111).unwrap();
        w.remove_item(root, key).unwrap();
        assert!(
            export_mutated_player_record(&w, root, &player, [8280., 11670., 0.])
                .unwrap_err()
                .contains("referenced equipped item")
        );
    }

    #[test]
    #[ignore = "requires original SavedPlayerFixtureProbe output and PZ_ROOT"]
    fn original_headless_player_record() {
        use zomboid_engine::zombie::world::dictionary_data::DictionaryData;
        let game = std::path::PathBuf::from(std::env::var_os("PZ_ROOT").expect("PZ_ROOT"));
        let save = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../target/oracle/pz-oracle-saved-player-fixture/Saves/Multiplayer/oracle");
        let dictionary = DictionaryData::load_from_byte_buffer(
            &std::fs::read(save.join("WorldDictionary.bin")).unwrap(),
        )
        .unwrap();
        let manager = ScriptManager::load(&game).unwrap();
        let scripts = Scripts::from_dictionary(&manager, &dictionary);
        let mut w = World::new(&scripts, SandboxOptions::default(), 1., 99);
        let root = w.new_container("none", 50);
        let raw = std::fs::read(save.join("fixture_inventory.bin")).unwrap();
        let mut b = ByteBuffer::wrap(&raw);
        w.container_load_strict_keys(root, &mut b, 249).unwrap();
        assert_eq!(b.remaining(), 0);
        assert!(w
            .items
            .iter()
            .any(|i| i.id == 1111 && matches!(i.kind, Kind::Key { key_id: 7341, .. })));
        let mut out = ByteBufferWriter::new();
        w.container_save(root, &mut out).unwrap();
        assert_eq!(
            out.bytes(),
            canonical_name_bytes(&w, &raw, 0).unwrap().as_slice(),
            "original native inventory canonical roundtrip"
        );
        let player = PlayerData {
            sql_id: 1,
            name: None,
            x: 8280.,
            y: 11670.,
            z: 0.,
            world_version: 249,
            is_dead: false,
            data: std::fs::read(save.join("fixture_player.bin")).unwrap(),
        };
        assert_eq!(export_original_inventory_section(&w, &player).unwrap(), raw);
        let mut restored = World::new(&scripts, SandboxOptions::default(), 1., 99);
        let root = restored.new_container("none", 50);
        assert_eq!(
            import_saved_player_keys(&mut restored, root, &player).unwrap(),
            1
        );
        assert!(restored
            .items
            .iter()
            .any(|i| i.id == 1111 && matches!(i.kind, Kind::Key { key_id: 7341, .. })));
        let mut expanded = World::new(&scripts, SandboxOptions::default(), 1., 99);
        let root = expanded.new_container("none", 50);
        assert_eq!(
            import_saved_player_inventory(&mut expanded, root, &player).unwrap(),
            1
        );
        assert_eq!(expanded.items[0].id, 1111);
    }

    // Native prefix from IsoMovingObject.save, SurvivorDesc.save and
    // HumanVisual.save. Only the inventory prefix is consumed by this module.
    fn player_prefix() -> ByteBufferWriter {
        let mut b = ByteBufferWriter::new();
        b.put(1);
        b.put(1); // serialized, Player class id
        for v in [0., 0., 100., 200., 0.] {
            b.put_float(v);
        }
        b.put_int(0);
        b.put(0); // facing, no moving object modData
        b.put(1);
        b.put_int(7); // descriptor present, id
        for s in ["Test", "Player", "Base_Torso"] {
            write_string(&mut b, Some(s));
        }
        b.put_int(0);
        write_string(&mut b, Some("base:unemployed"));
        b.put_int(0);
        b.put_int(0); // no extras / perk boosts
        write_string(&mut b, Some("VoiceMale"));
        b.put_float(1.);
        b.put_int(0);
        b.put(0);
        b.put(-1);
        b.put(-1);
        b.put(-1); // visual flags, body hair, texture, rot
        for _ in 0..4 {
            b.put(0);
        } // blood, dirt, holes, body visuals
        write_string(&mut b, None);
        b.put(0); // nonattached hair, second flags
        b
    }

    fn row(w: &World<'_>, root: ContainerId) -> PlayerData {
        let mut b = player_prefix();
        w.container_save(root, &mut b).expect("native inventory");
        PlayerData {
            sql_id: 1,
            name: Some("Test Player".into()),
            x: 100.,
            y: 200.,
            z: 0.,
            world_version: 249,
            is_dead: false,
            data: b.bytes().to_vec(),
        }
    }

    #[test]
    #[ignore = "requires installed Project Zomboid 42.21 scripts"]
    fn installed_detachable_semiauto_saved_player_inventory() {
        use zomboid_engine::zombie::{
            characters::player_firearm, inventory::runtime::item::DETACHABLE_SEMIAUTO_TYPES,
        };
        let path = std::path::PathBuf::from(std::env::var_os("PZ_ROOT").expect("PZ_ROOT"));
        let manager = ScriptManager::load(&path).unwrap();
        let scripts = Scripts::new(&manager);
        let mut original = World::new(&scripts, SandboxOptions::default(), 1., 17);
        let src = original.new_container("none", 50);
        let mut expected = Vec::new();
        for (i, ty) in DETACHABLE_SEMIAUTO_TYPES.iter().enumerate() {
            let gun = original.add_item_type(src, ty).unwrap().unwrap();
            original.items[gun].id = 9200 + i as i32;
            let state = original.items[gun].firearm.as_mut().unwrap();
            state.contains_clip = true;
            state.round_chambered = true;
            state.jammed = i % 2 == 0;
            original.items[gun].current_ammo_count = 2;
            let magazine = player_firearm::state(&original, gun).unwrap().magazine_type;
            let mag = original.add_item_type(src, &magazine).unwrap().unwrap();
            original.items[mag].id = 9300 + i as i32;
            original.items[mag].current_ammo_count = 3;
            expected.push((
                original.items[gun].id,
                player_firearm::state(&original, gun).unwrap(),
                original.items[mag].id,
                magazine,
            ));
        }
        let player = row(&original, src);
        let mut live = World::new(&scripts, SandboxOptions::default(), 1., 99);
        let root = live.new_container("none", 50);
        assert_eq!(
            import_saved_player_inventory(&mut live, root, &player).unwrap(),
            12
        );
        for (id, state, mag_id, mag_type) in &expected {
            let gun = live.items.iter().position(|i| i.id == *id).unwrap();
            assert_eq!(&player_firearm::state(&live, gun).unwrap(), state);
            assert_eq!(live.items[gun].current_ammo_count, 2);
            live.items[gun].current_ammo_count = 1;
            let mag = live.items.iter().find(|i| i.id == *mag_id).unwrap();
            assert_eq!(&mag.full_type, mag_type);
            assert_eq!(mag.current_ammo_count, 3);
        }
        let rewritten = export_mutated_inventory_section(&live, root, &player).unwrap();
        let mut reloaded = World::new(&scripts, SandboxOptions::default(), 1., 99);
        let dst = reloaded.new_container("none", 50);
        assert_eq!(
            import_selected(&mut reloaded, dst, &player, &rewritten, true).unwrap(),
            12
        );
        for (id, state, _, _) in expected {
            let gun = reloaded.items.iter().position(|i| i.id == id).unwrap();
            assert_eq!(player_firearm::state(&reloaded, gun).unwrap(), state);
            assert_eq!(reloaded.items[gun].current_ammo_count, 1);
        }
    }

    // Measured by the original 42.21 KeyInventoryProbe with Rand seed 17.
    #[test]
    #[ignore = "requires installed original item scripts"]
    fn installed_key_native_bytes_match_original() {
        let path = std::path::PathBuf::from(std::env::var_os("PZ_ROOT").expect("PZ_ROOT"));
        let manager = ScriptManager::load(&path).unwrap();
        let scripts = Scripts::new(&manager);
        let mut w = World::new(&scripts, SandboxOptions::default(), 1., 17);
        let k = w.create_item("Base.Key1").unwrap().unwrap();
        w.items[k].id = 1111;
        let Kind::Key { ref mut key_id, .. } = w.items[k].kind else {
            panic!("key")
        };
        *key_id = 7341;
        fn check(w: &World<'_>, k: usize, expected: &str) {
            let mut b = ByteBufferWriter::new();
            w.save_item(k, &mut b).unwrap();
            let actual: String = b.bytes().iter().map(|v| format!("{v:02x}")).collect();
            assert_eq!(actual, expected);
        }
        check(&w,k,"0449ff00000457402600200000000000020000001400010800030700000000050000000006000000000000000f000901010009426173652e4b6579310000000000001cad00");
        for (id, v) in w.items[k].key_origin.as_mut().unwrap() {
            *v = match id {
                5 => 8287,
                6 => 11660,
                7 => -1,
                _ => panic!("attribute"),
            };
        }
        check(&w,k,"0449ff000004574026002000000000000200000014000108000307ffffffff050000205f0600002d8c0000000f000901010009426173652e4b6579310000000000001cad00");
        let mut b = ByteBufferWriter::new();
        w.save_item_with_size(k, &mut b).unwrap();
        let restored = w
            .load_item(&mut ByteBuffer::wrap(b.bytes()), 253)
            .unwrap()
            .unwrap();
        check(&w,restored,"0449ff0000045740260020010000000100000a637573746f6d4e616d650000034b6579000000000200000014000108000307ffffffff050000205f0600002d8c0000000f000901010009426173652e4b6579310000000000001cad00");
    }

    #[test]
    #[ignore = "requires installed game and isolated original save (PZ_ROOT)"]
    fn isolated_saved_player_keys_read_only() {
        use zomboid_engine::zombie::world::dictionary_data::DictionaryData;
        let path = std::path::PathBuf::from(std::env::var_os("PZ_ROOT").expect("PZ_ROOT"));
        let save = std::env::var_os("DEADOXIDE_SAVE_FIXTURE")
            .map(std::path::PathBuf::from)
            .unwrap_or_else(|| path.join("zomboid-rs/profile/Saves/Sandbox/2026-11-07_22-34-13"));
        let db = save.join("players.db");
        let before = std::fs::read(&db).expect("isolated players.db");
        let dictionary = DictionaryData::load_from_byte_buffer(
            &std::fs::read(save.join("WorldDictionary.bin")).expect("isolated dictionary"),
        )
        .unwrap();
        let manager = ScriptManager::load(&path).expect("installed scripts");
        let scripts = Scripts::from_dictionary(&manager, &dictionary);
        let rows = player_db::load_local_players(&db).unwrap();
        let row = rows
            .iter()
            .filter(|p| !p.is_dead)
            .min_by_key(|p| p.sql_id)
            .expect("living local player fixture");
        let mut w = World::new(&scripts, SandboxOptions::default(), 1., 99);
        let root = w.new_container("none", 50);
        let count = load_saved_player_keys(&mut w, root, &db, row.sql_id)
            .expect("native saved player key restore");
        assert_eq!(count, w.items.len());
        assert_eq!(
            w.items.iter().map(|i| i.id).collect::<HashSet<_>>().len(),
            count
        );
        assert!(w.items.iter().enumerate().all(
            |(id, i)| matches!(i.kind,Kind::Key{key_id,..} if key_id>=0)
                || matches!(
                    i.kind,
                    Kind::KeyRing {
                        container: Some(_),
                        ..
                    }
                )
                || (matches!(i.kind, Kind::Combo) && w.has_tag(id, "base:fitskeyring"))
        ));
        assert_eq!(std::fs::read(&db).unwrap(), before);
        eprintln!(
            "ISOLATED SAVED PLAYER KEYS id={} restored={count}",
            row.sql_id
        );
    }

    #[test]
    #[ignore = "requires installed Project Zomboid 42.21 scripts (PZ_ROOT)"]
    fn installed_saved_player_key_prefix_compression_and_strict_rejection() {
        let path = std::path::PathBuf::from(std::env::var_os("PZ_ROOT").expect("PZ_ROOT"));
        let manager = ScriptManager::load(&path).expect("installed scripts");
        let scripts = Scripts::new(&manager);
        let mut saved = World::new(&scripts, SandboxOptions::default(), 1., 17);
        let src = saved.new_container("none", 50);
        let ring = saved.create_item("Base.KeyRing").unwrap().unwrap();
        let Kind::KeyRing {
            container: Some(inner),
            ..
        } = saved.items[ring].kind
        else {
            panic!("ring");
        };
        let mut keys = Vec::new();
        for id in [1111, 2222] {
            let k = saved.create_item("Base.Key1").unwrap().unwrap();
            let Kind::Key { ref mut key_id, .. } = saved.items[k].kind else {
                panic!("key");
            };
            *key_id = 7341;
            saved.items[k].id = id;
            saved.add_item(inner, k).unwrap();
            keys.push(k);
        }
        saved.items[ring].id = 3333;
        saved.add_item(src, ring).unwrap();
        // Original compression compares attributes as well as serialized
        // bytes; separately constructed keys need not be identical.
        // Clone the first complete runtime state, changing only its item ID.
        let mut identical = saved.items[keys[0]].clone();
        identical.id = 2222;
        saved.items[keys[1]] = identical;
        let mut compressed = ByteBufferWriter::new();
        saved.container_save(inner, &mut compressed).unwrap();
        let mut b = ByteBuffer::wrap(compressed.bytes());
        read_string(&mut b).unwrap();
        b.get().unwrap();
        assert_eq!(b.get_short().unwrap(), 1);
        assert_eq!(b.get_int().unwrap(), 2);
        let accessory = saved.create_item("Base.P38").unwrap().unwrap();
        saved.items[accessory].id = 4444;
        assert!(saved.has_tag(accessory, "base:fitskeyring"));
        saved.add_item(inner, accessory).unwrap();
        let good = row(&saved, src);
        let mut live = World::new(&scripts, SandboxOptions::default(), 1., 99);
        let root = live.new_container("none", 50);
        assert_eq!(import_saved_player_keys(&mut live, root, &good).unwrap(), 4);
        let ids: HashSet<_> = live.items.iter().map(|i| i.id).collect();
        assert_eq!(ids, HashSet::from([1111, 2222, 3333, 4444]));
        let before = (
            live.items.len(),
            live.containers.len(),
            live.rand.id(),
            live.rand.rand.clone(),
        );
        assert!(import_saved_player_keys(&mut live, root, &good).is_err());
        assert_eq!(
            (
                live.items.len(),
                live.containers.len(),
                live.rand.id(),
                live.rand.rand.clone()
            ),
            before
        );
        // Fresh destination proves rejection is not just duplicate-ID detection.
        let Kind::Key { ref mut key_id, .. } = saved.items[keys[0]].kind else {
            panic!("key");
        };
        *key_id = -1;
        let bad = row(&saved, src);
        let mut fresh = World::new(&scripts, SandboxOptions::default(), 1., 99);
        let root = fresh.new_container("none", 50);
        assert!(import_saved_player_keys(&mut fresh, root, &bad).is_err());
        assert!(fresh.items.is_empty());
        assert_eq!(fresh.containers.len(), 1);
        assert_eq!(fresh.rand.id(), 0);
    }
}
