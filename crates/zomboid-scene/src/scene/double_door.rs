//! Authored four-section double doors.
use super::{GetSquare, ObjectKind, SceneState};
use zomboid_engine::zombie::iso::iso_world::IsoWorld;
use zomboid_engine::zombie::iso::{
    chunk_save::{ClassSave, ObjectSave},
    iso_object::{IsoDoor, IsoObject, IsoThumpable},
    sprite::{iso_sprite::get_sprite_offset, iso_sprite_manager::SpriteRef},
};
use zomboid_engine::zombie::iso::{
    iso_directions::IsoDirections as D, iso_grid_square::IsoGridSquare,
    sprite_details::iso_flag_type::IsoFlagType as F,
};

type Square = (i32, i32, i32);
const NORTH_CLOSED: [(i32, i32); 4] = [(0, 0), (1, 0), (2, 0), (3, 0)];
const NORTH_OPEN: [(i32, i32); 4] = [(0, 0), (0, 1), (3, 1), (3, 0)];
const WEST_CLOSED: [(i32, i32); 4] = [(0, 0), (0, -1), (0, -2), (0, -3)];
const WEST_OPEN: [(i32, i32); 4] = [(0, 0), (1, 0), (1, -3), (0, -3)];
const NORTH_SPRITE: [i32; 4] = [5, 3, 4, 4];
const WEST_SPRITE: [i32; 4] = [4, 4, 5, 3];

fn offsets(north: bool, open: bool) -> [(i32, i32); 4] {
    match (north, open) {
        (true, false) => NORTH_CLOSED,
        (true, true) => NORTH_OPEN,
        (false, false) => WEST_CLOSED,
        (false, true) => WEST_OPEN,
    }
}

/// Atlas prefetch for a single double-door section, independent of group
/// residency and lock state. The displayed sprite is authoritative, not
/// the constructor's generic closedSprite/openSprite references.
pub(super) fn counterpart_sprite(world: &IsoWorld, obj: &IsoObject) -> Option<SpriteRef> {
    let (north, open) = match &obj.kind {
        ObjectKind::IsoDoor(d) => (d.north, d.open),
        ObjectKind::IsoThumpable(t) => (t.north, t.open),
        _ => return None,
    };
    let sprite = obj.sprite?;
    let sm = &world.sprites;
    let value = |s| {
        sm.sprite(s)
            .properties
            .get(&world.alias, "DoubleDoor")
            .and_then(zomboid_engine::java::parse_int)
    };
    let raw = value(sprite)?;
    let n = if open { raw.checked_sub(4)? } else { raw };
    if !(1..=4).contains(&n) {
        return None;
    }
    let offset = if north {
        NORTH_SPRITE[(n - 1) as usize]
    } else {
        WEST_SPRITE[(n - 1) as usize]
    };
    let other = get_sprite_offset(sm, sprite, if open { -offset } else { offset }).ok()??;
    (value(other) == Some(if open { n } else { n + 4 })).then_some(other)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DoubleDoorPart {
    pub square: Square,
    pub destination: Square,
    pub destination_resident: bool,
    pub object_index: usize,
    pub index: usize,
    pub open: bool,
    pub closed_sprite: SpriteRef,
    pub open_sprite: SpriteRef,
    pub locked: bool,
    pub locked_by_key: bool,
    pub key_id: i32,
    pub thumpable: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DoubleDoorGroup {
    pub selected: DoubleDoorPart,
    pub anchor: Square,
    pub north: bool,
    pub parts: Vec<DoubleDoorPart>,
}

/// zombie.iso.objects.IsoDoor.getDoubleDoorIndex and toggleDoubleDoorObject:
/// derive pair from displayed sprite, not the generic constructor's offset.
fn part(
    st: &SceneState,
    square: Square,
    object_index: usize,
) -> Result<(DoubleDoorPart, bool, Square), String> {
    let sq = st
        .get_grid_square(square.0, square.1, square.2)
        .ok_or("double door square not resident")?;
    let obj = sq
        .objects
        .get(object_index)
        .ok_or("double door object missing")?;
    let converted;
    let (d, thumpable) = match &obj.kind {
        ObjectKind::IsoDoor(d) => (d, false),
        ObjectKind::IsoThumpable(t) if t.is_door => {
            converted = IsoDoor {
                open: t.open,
                north: t.north,
                locked: t.locked,
                locked_by_key: t.locked_by_key,
                key_id: t.key_id,
                closed_sprite: t.closed_sprite,
                open_sprite: t.open_sprite,
            };
            (&converted, true)
        }
        _ => return Err("unsupported double door class or lock".into()),
    };
    if !obj.special {
        return Err("requires special double door".into());
    }
    if let Some(save) = &obj.save {
        if !matches!(
            (&save.class, thumpable),
            (ClassSave::Door { .. }, false) | (ClassSave::None, true) | (ClassSave::None, false)
        ) {
            return Err("incompatible saved door class".into());
        }
    }
    let sprite = obj.sprite.ok_or("double door sprite missing")?;
    let sm = &st.world.sprites;
    let value = |s| {
        sm.sprite(s)
            .properties
            .get(&st.world.alias, "DoubleDoor")
            .and_then(zomboid_engine::java::parse_int)
    };
    let raw = value(sprite).ok_or("missing DoubleDoor index")?;
    let n = if d.open { raw - 4 } else { raw };
    if !(1..=4).contains(&n) {
        return Err("invalid DoubleDoor index".into());
    }
    let i = (n - 1) as usize;
    let offset = if d.north {
        NORTH_SPRITE[i]
    } else {
        WEST_SPRITE[i]
    };
    let other = get_sprite_offset(sm, sprite, if d.open { -offset } else { offset })?
        .ok_or("missing double door counterpart")?;
    let (closed, open) = if d.open {
        (other, sprite)
    } else {
        (sprite, other)
    };
    if value(closed) != Some(n) || value(open) != Some(n + 4) {
        return Err("inconsistent double door sprite pair".into());
    }
    let cur = offsets(d.north, d.open)[i];
    let dest = offsets(d.north, !d.open)[i];
    let anchor = (
        square.0.checked_sub(cur.0).ok_or("anchor overflow")?,
        square.1.checked_sub(cur.1).ok_or("anchor overflow")?,
        square.2,
    );
    let destination = (
        anchor.0.checked_add(dest.0).ok_or("destination overflow")?,
        anchor.1.checked_add(dest.1).ok_or("destination overflow")?,
        anchor.2,
    );
    Ok((
        DoubleDoorPart {
            square,
            destination,
            destination_resident: st
                .get_grid_square(destination.0, destination.1, destination.2)
                .is_some(),
            object_index,
            index: n as usize,
            open: d.open,
            closed_sprite: closed,
            open_sprite: open,
            locked: d.locked,
            locked_by_key: d.locked_by_key,
            key_id: d.key_id,
            thumpable,
        },
        d.north,
        anchor,
    ))
}

/// zombie.iso.objects.IsoDoor.getDoubleDoorObject: resolve all four indices
/// relative to the selected section's current state. Missing squares and
/// missing sections independently return null in Java; retain only present parts.
pub fn resolve_group(
    st: &SceneState,
    square: Square,
    index: usize,
) -> Result<DoubleDoorGroup, String> {
    let (selected, north, anchor) = part(st, square, index)?;
    let mut parts = Vec::with_capacity(4);
    for (i, (dx, dy)) in offsets(north, selected.open).into_iter().enumerate() {
        let pos = (
            anchor.0.checked_add(dx).ok_or("group overflow")?,
            anchor.1.checked_add(dy).ok_or("group overflow")?,
            anchor.2,
        );
        let Some(sq) = st.get_grid_square(pos.0, pos.1, pos.2) else {
            continue;
        };
        let mut candidates = sq
            .objects
            .iter()
            .enumerate()
            .filter_map(|(j, _)| part(st, pos, j).ok())
            .filter(|(p, n, _)| {
                p.index == i + 1 && *n == north && p.thumpable == selected.thumpable
            });
        let Some((p, _, _)) = candidates.next() else {
            continue;
        };
        if candidates.next().is_some() {
            return Err("ambiguous double door section".into());
        }
        parts.push(p);
    }
    Ok(DoubleDoorGroup {
        selected,
        anchor,
        north,
        parts,
    })
}

/// zombie.iso.objects.IsoDoor.isDoubleDoorObstructed / hasSomething4x4:
/// both leaf sweep rectangles, excluding vehicle checks (not resident here).
pub fn static_obstructed(st: &SceneState, group: &DoubleDoorGroup) -> bool {
    let (x, y, z) = group.anchor;
    // IsoGridSquare.hasDoorOnEdge also accepts IsoThumpable windows,
    // unlike the contextual ordinary-door selector.
    let has_edge = |sq: &IsoGridSquare, dir: D| {
        sq.objects.iter().any(|o| {
            if !o.special {
                return false;
            }
            if let ObjectKind::IsoThumpable(t) = &o.kind {
                let props = o.sprite.map(|s| &st.world.sprites.sprite(s).properties);
                if !t.is_door && !props.is_some_and(|p| p.has(F::WindowN) || p.has(F::WindowW)) {
                    return false;
                }
                let edge = if t.open {
                    if props.is_some_and(|p| p.has(F::attachedE)) {
                        D::E
                    } else if props.is_some_and(|p| p.has(F::attachedS)) {
                        D::S
                    } else if t.north {
                        D::W
                    } else {
                        D::N
                    }
                } else if t.north {
                    D::N
                } else {
                    D::W
                };
                return edge == dir;
            }
            super::door_context_edge(st, o, false) == Some(dir)
        })
    };
    let rectangle = |x1, y1, x2, y2| {
        let corners = [(x1, y1), (x2, y1), (x2, y2), (x1, y2)];
        let squares = corners.map(|(x, y)| st.get_grid_square(x, y, z));
        if squares
            .iter()
            .flatten()
            .any(|s| s.has(F::solid) || s.has(F::solidtrans) || s.has_tree)
        {
            return true;
        }
        let Some(a) = squares[0] else {
            return false;
        };
        for (i, b) in squares.into_iter().enumerate().skip(1) {
            let Some(b) = b else {
                continue;
            };
            let east = has_edge(a, D::E) || has_edge(b, D::W) || b.has(F::DoorWallW);
            let south = has_edge(a, D::S) || has_edge(b, D::N) || b.has(F::DoorWallN);
            if (i == 1 && east)
                || (i == 2 && (east || south))
                || (i == 3 && south)
                || a.is_wall_to(b, st)
                || a.is_window_to(b, st)
            {
                return true;
            }
        }
        false
    };
    let left = group.parts.iter().any(|p| p.index == 1);
    let right = group.parts.iter().any(|p| p.index == 4);
    if group.north {
        left && rectangle(x, y, x + 1, y + 1) || right && rectangle(x + 2, y, x + 3, y + 1)
    } else {
        left && rectangle(x, y - 1, x + 1, y) || right && rectangle(x, y - 3, x + 1, y - 2)
    }
}

/// zombie.iso.objects.IsoDoor.checkKeyId: performed after unlocking but
/// before changing the sprite or removing the old square association.
fn resolved_key(st: &SceneState, p: DoubleDoorPart, north: bool) -> i32 {
    if p.thumpable || p.key_id != -1 {
        return p.key_id;
    }
    let (x, y, z) = p.square;
    let Some(a) = st.get_grid_square(x, y, z) else {
        return -1;
    };
    let Some(b) = st.get_grid_square(
        x - if north { 0 } else { 1 },
        y - if north { 1 } else { 0 },
        z,
    ) else {
        return -1;
    };
    let key = |sq: &IsoGridSquare| {
        let grid = &st.world.meta_grid;
        let room = grid.iso_rooms.get(sq.room?)?;
        let building = grid.iso_buildings.get(room.building)?;
        Some(grid.building(building.def).key_id)
    };
    let current = if p.open {
        p.open_sprite
    } else {
        p.closed_sprite
    };
    let forced = st
        .world
        .sprites
        .sprite(current)
        .properties
        .has_str(&st.world.alias, "forceLocked");
    match (key(a), key(b)) {
        (Some(k), None) | (None, Some(k)) => k,
        (Some(k), Some(_)) if forced => k,
        _ => -1,
    }
}

/// zombie.iso.objects.IsoDoor.toggleDoubleDoorObject: toggle in index order;
/// recreate inner sections at the state-dependent destination, append to the
/// object list, and update source and destination properties. The caller owns
/// lock admission, key resolution and publication of returned dirty chunks.
pub fn toggle_group(
    st: &mut SceneState,
    group: &DoubleDoorGroup,
) -> Result<Vec<(i32, i32)>, String> {
    if resolve_group(st, group.selected.square, group.selected.object_index)? != *group {
        return Err("stale double door group".into());
    }
    // Resolve the Java String constructor's metadata before removing any
    // section. A malformed sprite suffix must not leave half a gate moved.
    let mut constructor_pairs = [(None, None); 4];
    for &p in &group.parts {
        if p.square != p.destination && p.destination_resident && !p.thumpable {
            let sprite = if p.open {
                p.closed_sprite
            } else {
                p.open_sprite
            };
            constructor_pairs[p.index - 1] = if p.open {
                (
                    Some(sprite),
                    get_sprite_offset(&st.world.sprites, sprite, 2)?,
                )
            } else {
                (
                    get_sprite_offset(&st.world.sprites, sprite, -2)?,
                    Some(sprite),
                )
            };
        }
    }
    let mut touched = Vec::new();
    for &p in &group.parts {
        let key_id = resolved_key(st, p, group.north);
        let (x, y, z) = p.square;
        let ci = st.chunk(x, y).ok_or("source chunk missing")?;
        let sq = st.chunks[ci]
            .get_grid_square_mut(x.rem_euclid(8), y.rem_euclid(8), z)
            .ok_or("source square missing")?;
        let sprite = if p.open {
            p.closed_sprite
        } else {
            p.open_sprite
        };
        let moved = if p.square == p.destination {
            let obj = &mut sq.objects[p.object_index];
            match &mut obj.kind {
                ObjectKind::IsoDoor(d) => {
                    d.open = !p.open;
                    d.locked = false;
                    d.locked_by_key = false;
                    d.key_id = key_id;
                }
                ObjectKind::IsoThumpable(t) => {
                    t.open = !p.open;
                    t.locked = false;
                    t.locked_by_key = false;
                    t.key_id = key_id;
                }
                _ => return Err("door replaced".into()),
            }
            obj.sprite = Some(sprite);
            if let Some(save) = obj.save.as_mut() {
                save.sprite_id = st.world.sprites.sprite(sprite).id;
                save.key_id = key_id;
                if let ClassSave::Door { key_id: k, .. } = &mut save.class {
                    *k = key_id;
                }
            }
            None
        } else {
            Some(sq.remove_object(p.object_index))
        };
        sq.recalc_properties(&st.world.sprites);
        // Java removes an inner section before looking up the destination.
        // A null destination means no recreated object; never access parked chunks.
        if let Some(old) = moved.filter(|_| p.destination_resident) {
            let (x, y, z) = p.destination;
            let ci = st.chunk(x, y).ok_or("destination chunk missing")?;
            let sq = st.chunks[ci]
                .get_grid_square_mut(x.rem_euclid(8), y.rem_euclid(8), z)
                .ok_or("destination square missing")?;
            let mut obj = match old.kind {
                ObjectKind::IsoDoor(_) => {
                    // String constructor uses +/-2, even for DoubleDoor.
                    let (closed_sprite, open_sprite) = constructor_pairs[p.index - 1];
                    let mut obj = IsoObject::new(
                        ObjectKind::IsoDoor(IsoDoor {
                            open: !p.open,
                            north: group.north,
                            locked: false,
                            locked_by_key: false,
                            key_id,
                            closed_sprite,
                            open_sprite,
                        }),
                        Some(sprite),
                    );
                    // Original String constructor resets health, including the fence special case.
                    let health = if st
                        .world
                        .sprites
                        .sprite(sprite)
                        .name
                        .as_deref()
                        .is_some_and(|n| n.contains("fences"))
                    {
                        100
                    } else {
                        500
                    };
                    obj.save = Some(Box::new(ObjectSave {
                        sprite_id: st.world.sprites.sprite(sprite).id,
                        key_id,
                        class: ClassSave::Door {
                            health,
                            max_health: health,
                            key_id,
                            has_curtain: false,
                            curtain_open: false,
                            curtain_inside: false,
                        },
                        ..Default::default()
                    }));
                    obj
                }
                ObjectKind::IsoThumpable(t) => {
                    // Java toggleDoubleDoorObject explicitly copies only these fields;
                    // the single-sprite constructor sets closedSprite to the displayed
                    // sprite and leaves openSprite null, even while open.
                    let mut obj = IsoObject::new(
                        ObjectKind::IsoThumpable(Box::new(IsoThumpable {
                            open: !p.open,
                            north: group.north,
                            closed_sprite: Some(sprite),
                            open_sprite: None,
                            table: t.table.clone(),
                            mod_data: t.mod_data.clone(),
                            can_be_lock_by_padlock: t.can_be_lock_by_padlock,
                            can_be_plastered: t.can_be_plastered,
                            is_hoppable: t.is_hoppable,
                            dismantable: t.dismantable,
                            is_door: true,
                            is_thumpable: t.is_thumpable,
                            thump_dmg: t.thump_dmg,
                            thump_sound: t.thump_sound.clone(),
                            key_id,
                            ..Default::default()
                        })),
                        Some(sprite),
                    );
                    obj.name = old.name.clone();
                    obj.save = Some(Box::new(ObjectSave {
                        sprite_id: st.world.sprites.sprite(sprite).id,
                        key_id,
                        name: old.name,
                        ..Default::default()
                    }));
                    obj
                }
                _ => return Err("door replaced".into()),
            };
            obj.special = true;
            obj.outline_on_mouseover = true;
            sq.objects.push(obj);
            sq.recalc_properties(&st.world.sprites);
        }
        for (x, y, _) in
            std::iter::once(p.square).chain(p.destination_resident.then_some(p.destination))
        {
            let key = (x.div_euclid(8), y.div_euclid(8));
            if !touched.contains(&key) {
                touched.push(key);
            }
        }
    }
    Ok(touched)
}

#[cfg(test)]
mod tests {
    use super::*;
    // Exercise the complete native chunk writer/reader in memory. Restrict
    // the fixture to the actual gate squares and their actual door objects:
    // unrelated world entities/containers are not eligible for the writer.
    fn native_roundtrip(
        st: &mut SceneState,
        group: &DoubleDoorGroup,
    ) -> anyhow::Result<DoubleDoorGroup> {
        use zomboid_engine::zombie::core::random::rand_abstract::RandAbstract;
        use zomboid_engine::zombie::inventory::inventory_item::{ItemFactory, ItemTemplate};
        use zomboid_engine::zombie::iso::{chunk_save::SaveLoadContext, iso_chunk::IsoChunk};
        use zomboid_engine::zombie::world::dictionary_data::DictionaryData;
        struct NoItems;
        impl ItemFactory for NoItems {
            fn create_item(&self, _: i16) -> Option<ItemTemplate> {
                None
            }
            fn is_obsolete(&self, _: &str) -> bool {
                false
            }
            fn media_data_from_index(&self, _: i16) -> Option<String> {
                None
            }
        }
        let dictionary = DictionaryData {
            version: 249,
            next_info_id: 0,
            next_object_name_id: 0,
            next_sprite_name_id: 0,
            mod_ids: vec![],
            modules: vec![],
            items: Default::default(),
            item_types: Default::default(),
            entities: Default::default(),
            entity_types: Default::default(),
            object_names: Default::default(),
            object_ids: Default::default(),
            sprite_names: Default::default(),
            sprite_ids: Default::default(),
            string_registers: vec![],
            script_registers: vec![],
        };
        let mut chunks = std::collections::BTreeMap::new();
        for &p in &group.parts {
            for pos in [p.square, p.destination] {
                let (x, y, z) = pos;
                let key = (x.div_euclid(8), y.div_euclid(8));
                let ch = chunks
                    .entry(key)
                    .or_insert_with(|| IsoChunk::new(key.0, key.1));
                let mut sq = IsoGridSquare::new(x, y, z);
                if let Some(part) = group.parts.iter().find(|p| p.square == pos) {
                    let src = st.get_grid_square(x, y, z).unwrap();
                    let obj = src.objects[part.object_index].clone();
                    assert_eq!(
                        counterpart_sprite(&st.world, &obj),
                        Some(if part.open {
                            part.closed_sprite
                        } else {
                            part.open_sprite
                        })
                    );
                    sq.objects.push(obj);
                }
                ch.set_square(x.rem_euclid(8), y.rem_euclid(8), z, Some(sq));
            }
        }
        let mut rng = RandAbstract::new(zomboid_engine::java::Random::new(0));
        for ((wx, wy), ch) in chunks {
            let bytes = ch
                .save_to_buffer(&st.world.sprites, Some(&dictionary))
                .map_err(anyhow::Error::msg)?;
            let mut ctx = SaveLoadContext {
                sprites: &mut st.world.sprites,
                alias: &st.world.alias,
                dictionary: &dictionary,
                items: &NoItems,
                meta_grid: &mut st.world.meta_grid,
                rand: &mut rng,
                has_lot_header: false,
            };
            let loaded =
                IsoChunk::load_from_buffer(&bytes, wx, wy, &mut ctx).map_err(anyhow::Error::msg)?;
            let save = loaded.save.as_ref().unwrap();
            assert!(!save.length_mismatch && !save.crc_mismatch);
            for p in group
                .parts
                .iter()
                .filter(|p| p.square.0.div_euclid(8) == wx && p.square.1.div_euclid(8) == wy)
            {
                let (x, y, z) = p.square;
                let sq = loaded
                    .get_grid_square(x.rem_euclid(8), y.rem_euclid(8), z)
                    .unwrap();
                let actual = &sq.objects[0];
                let expected = &st.get_grid_square(x, y, z).unwrap().objects[p.object_index];
                assert!(actual.special);
                assert_eq!(actual.kind, expected.kind);
                assert_eq!(actual.sprite, expected.sprite);
                assert_eq!(actual.save.as_ref().unwrap().key_id, p.key_id);
                assert_eq!(
                    counterpart_sprite(&st.world, actual),
                    Some(if p.open {
                        p.closed_sprite
                    } else {
                        p.open_sprite
                    })
                );
                if let Some(meta) = &expected.save {
                    assert_eq!(actual.save.as_ref().unwrap().class, meta.class);
                }
                // Restore the native-loaded object into the real scene,
                // keeping unrelated map objects and square identity intact.
                let obj = actual.clone();
                let ci = st.chunk(x, y).unwrap();
                let dest = st.chunks[ci]
                    .get_grid_square_mut(x.rem_euclid(8), y.rem_euclid(8), z)
                    .unwrap();
                dest.objects[p.object_index] = obj;
                dest.recalc_properties(&st.world.sprites);
            }
        }
        let restored = resolve_group(st, group.selected.square, group.selected.object_index)
            .map_err(anyhow::Error::msg)?;
        assert_eq!(&restored, group);
        Ok(restored)
    }

    #[test]
    #[ignore = "requires installed Project Zomboid 42.21 assets"]
    fn real_double_door_cross_chunk() -> anyhow::Result<()> {
        let root = std::path::PathBuf::from(std::env::var("DEADOXIDE_GAME_ROOT")?);
        let mut scene = super::super::load_streaming(&root, None, 8336.5, 11551.5, 4, false)?;
        let st = scene
            .state
            .as_mut()
            .ok_or_else(|| anyhow::anyhow!("missing scene state"))?;
        let anchor = (8335, 11551, 0);
        let sq = st.get_grid_square(anchor.0, anchor.1, anchor.2).unwrap();
        let index = sq
            .objects
            .iter()
            .position(|o| {
                o.sprite.is_some_and(|s| {
                    st.world.sprites.sprite(s).name.as_deref()
                        == Some("fixtures_doors_fences_01_66")
                })
            })
            .unwrap();
        let initial = resolve_group(st, anchor, index).map_err(anyhow::Error::msg)?;
        assert!(initial.north && !initial.selected.open);
        assert_eq!(
            initial.parts.iter().map(|p| p.square).collect::<Vec<_>>(),
            [
                (8335, 11551, 0),
                (8336, 11551, 0),
                (8337, 11551, 0),
                (8338, 11551, 0)
            ]
        );
        assert_eq!(
            initial
                .parts
                .iter()
                .map(|p| p.destination)
                .collect::<Vec<_>>(),
            [
                (8335, 11551, 0),
                (8335, 11552, 0),
                (8338, 11552, 0),
                (8338, 11551, 0)
            ]
        );
        for (p, (closed, open)) in
            initial
                .parts
                .iter()
                .zip([(66, 71), (67, 70), (74, 78), (75, 79)])
        {
            assert_eq!(
                st.world.sprites.sprite(p.closed_sprite).name.as_deref(),
                Some(format!("fixtures_doors_fences_01_{closed}").as_str())
            );
            assert_eq!(
                st.world.sprites.sprite(p.open_sprite).name.as_deref(),
                Some(format!("fixtures_doors_fences_01_{open}").as_str())
            );
        }
        // Actual authored gate is outdoors; explicitly set distinct keys to
        // verify the recreation copies the old section's key, not the anchor's.
        for &p in &initial.parts {
            let sq = st.square_mut(p.square.0, p.square.1, p.square.2).unwrap();
            if let ObjectKind::IsoDoor(d) = &mut sq.objects[p.object_index].kind {
                d.key_id = 100 + p.index as i32;
                d.locked = true;
                d.locked_by_key = true;
            }
        }
        let closed = resolve_group(st, anchor, index).map_err(anyhow::Error::msg)?;
        assert!(!static_obstructed(st, &closed));
        let touched = toggle_group(st, &closed).map_err(anyhow::Error::msg)?;
        assert_eq!(touched.len(), 4);
        assert!(toggle_group(st, &closed).is_err());
        let opened = resolve_group(st, anchor, index).map_err(anyhow::Error::msg)?;
        for (p, old) in opened.parts.iter().zip(&closed.parts) {
            assert_eq!(p.square, old.destination);
            assert!(p.open && !p.locked && !p.locked_by_key);
            assert_eq!(p.key_id, old.key_id);
            assert_eq!(
                st.get_grid_square(p.square.0, p.square.1, p.square.2)
                    .unwrap()
                    .objects[p.object_index]
                    .sprite,
                Some(p.open_sprite)
            );
        }
        assert!(!static_obstructed(st, &opened));
        toggle_group(st, &opened).map_err(anyhow::Error::msg)?;
        let again = resolve_group(st, anchor, index).map_err(anyhow::Error::msg)?;
        for (p, old) in again.parts.iter().zip(&closed.parts) {
            assert_eq!(p.square, old.square);
            assert!(!p.open && !p.locked && !p.locked_by_key);
            assert_eq!(p.key_id, old.key_id);
        }
        // Verify actual moved-section String constructor metadata, rather
        // than the true group sprite pair used by toggleDoubleDoorObject.
        for p in &again.parts[1..3] {
            let o = &st
                .get_grid_square(p.square.0, p.square.1, p.square.2)
                .unwrap()
                .objects[p.object_index];
            let ObjectKind::IsoDoor(d) = &o.kind else {
                panic!("missing moved door")
            };
            assert_eq!(d.closed_sprite, Some(p.closed_sprite));
            assert_eq!(
                d.open_sprite,
                get_sprite_offset(&st.world.sprites, p.closed_sprite, 2)
                    .map_err(anyhow::Error::msg)?
            );
        }
        // The real gate's sweep is initially clear; a solid on the actual
        // interior destination obstructs contextual ToggleDoorActual.
        let blocked = (8335, 11552, 0);
        st.square_mut(blocked.0, blocked.1, blocked.2)
            .unwrap()
            .properties
            .set(F::solid);
        assert!(static_obstructed(st, &again));
        let target = scene
            .door_in_direction(anchor, D::N)
            .map_err(anyhow::Error::msg)?
            .expect("contextual double door");
        assert_eq!(target.outcome, super::super::DoorOutcome::Obstructed);
        assert!(!scene
            .toggle_door_target_unrebuilt(target)
            .map_err(anyhow::Error::msg)?);
        let st = scene.state.as_mut().unwrap();
        st.square_mut(blocked.0, blocked.1, blocked.2)
            .unwrap()
            .properties
            .unset(F::solid);
        let target = scene
            .door_in_direction(anchor, D::N)
            .map_err(anyhow::Error::msg)?
            .expect("contextual double door");
        assert_eq!(target.outcome, super::super::DoorOutcome::Toggle);
        assert!(scene
            .toggle_door_target_unrebuilt(target)
            .map_err(anyhow::Error::msg)?);
        assert!(
            resolve_group(scene.state.as_ref().unwrap(), anchor, index)
                .map_err(anyhow::Error::msg)?
                .selected
                .open
        );
        // Reuse this loaded real fixture rather than loading a second world.
        let st = scene.state.as_mut().unwrap();
        let opened = resolve_group(st, anchor, index).map_err(anyhow::Error::msg)?;
        for &p in &opened.parts {
            let sq = st.square_mut(p.square.0, p.square.1, p.square.2).unwrap();
            let o = &mut sq.objects[p.object_index];
            o.save = Some(Box::new(ObjectSave {
                key_id: p.key_id,
                class: ClassSave::Door {
                    health: 37,
                    max_health: 100,
                    key_id: p.key_id,
                    has_curtain: false,
                    curtain_open: false,
                    curtain_inside: false,
                },
                ..Default::default()
            }));
        }
        let saved = resolve_group(st, anchor, index).map_err(anyhow::Error::msg)?;
        toggle_group(st, &saved).map_err(anyhow::Error::msg)?;
        let closed = resolve_group(st, anchor, index).map_err(anyhow::Error::msg)?;
        for &p in &closed.parts {
            let o = &st
                .get_grid_square(p.square.0, p.square.1, p.square.2)
                .unwrap()
                .objects[p.object_index];
            let meta = o.save.as_ref().unwrap();
            assert_eq!(meta.key_id, p.key_id);
            let ClassSave::Door {
                health,
                max_health,
                key_id,
                ..
            } = meta.class
            else {
                panic!("door save class")
            };
            assert_eq!(key_id, p.key_id);
            assert_eq!(max_health, 100);
            assert_eq!(
                health,
                if p.index == 1 || p.index == 4 {
                    37
                } else {
                    100
                }
            );
        }
        let closed = native_roundtrip(st, &closed)?;
        for &p in &closed.parts {
            let (x, y, z) = p.square;
            let a = st.get_grid_square(x, y, z).unwrap();
            let b = st.get_grid_square(x, y - 1, z).unwrap();
            assert!(a
                .test_collide_special_objects(&st.world.sprites, &st.world.alias, Some(b), st)
                .is_some());
        }
        let _ = toggle_group(st, &closed).map_err(anyhow::Error::msg)?;
        let opened = resolve_group(st, anchor, index).map_err(anyhow::Error::msg)?;
        let opened = native_roundtrip(st, &opened)?;
        for &p in &closed.parts {
            let (x, y, z) = p.square;
            let a = st.get_grid_square(x, y, z).unwrap();
            let b = st.get_grid_square(x, y - 1, z).unwrap();
            assert!(a
                .test_collide_special_objects(&st.world.sprites, &st.world.alias, Some(b), st)
                .is_none());
        }
        toggle_group(st, &opened).map_err(anyhow::Error::msg)?;
        let closed = resolve_group(st, anchor, index).map_err(anyhow::Error::msg)?;
        // Actual Lua ISDoubleDoor builds IsoThumpable using the same
        // DoubleDoor sprite property. Convert real gate fixture sections to
        // that class; test preserved outer and recreated inner metadata.
        for &p in &closed.parts {
            let o = &mut st
                .square_mut(p.square.0, p.square.1, p.square.2)
                .unwrap()
                .objects[p.object_index];
            o.kind = ObjectKind::IsoThumpable(Box::new(IsoThumpable {
                north: true,
                is_door: true,
                closed_sprite: Some(p.closed_sprite),
                open_sprite: None,
                key_id: p.key_id,
                locked: true,
                locked_by_key: true,
                max_health: 800,
                health: 650,
                can_be_lock_by_padlock: true,
                can_be_plastered: true,
                is_hoppable: true,
                dismantable: true,
                thump_dmg: 13,
                thump_sound: "ZombieThumpChainlinkFence".into(),
                ..Default::default()
            }));
            o.name = Some("Metal Gate".into());
            o.save = Some(Box::new(ObjectSave {
                key_id: p.key_id,
                name: o.name.clone(),
                ..Default::default()
            }));
        }
        let built = resolve_group(st, anchor, index).map_err(anyhow::Error::msg)?;
        assert!(built.parts.iter().all(|p| p.thumpable));
        toggle_group(st, &built).map_err(anyhow::Error::msg)?;
        let built_open = resolve_group(st, anchor, index).map_err(anyhow::Error::msg)?;
        for &p in &built_open.parts {
            let o = &st
                .get_grid_square(p.square.0, p.square.1, p.square.2)
                .unwrap()
                .objects[p.object_index];
            let ObjectKind::IsoThumpable(t) = &o.kind else {
                panic!("constructed class lost")
            };
            assert!(t.open && !t.locked && !t.locked_by_key && t.is_door);
            assert!(
                t.can_be_lock_by_padlock && t.can_be_plastered && t.is_hoppable && t.dismantable
            );
            assert_eq!(t.thump_dmg, 13);
            assert_eq!(t.key_id, p.key_id);
            assert_eq!(o.name.as_deref(), Some("Metal Gate"));
            assert_eq!(
                t.health,
                if p.index == 1 || p.index == 4 {
                    650
                } else {
                    500
                }
            );
            if p.index == 2 || p.index == 3 {
                assert_eq!(t.closed_sprite, Some(p.open_sprite));
                assert_eq!(t.open_sprite, None);
            }
        }
        let built_open = native_roundtrip(st, &built_open)?;
        toggle_group(st, &built_open).map_err(anyhow::Error::msg)?;
        assert!(
            !resolve_group(st, anchor, index)
                .map_err(anyhow::Error::msg)?
                .selected
                .open
        );
        Ok(())
    }
    #[test]
    #[ignore = "requires installed Project Zomboid 42.21 assets"]
    fn real_double_door_parked_sections() -> anyhow::Result<()> {
        let root = std::path::PathBuf::from(std::env::var("DEADOXIDE_GAME_ROOT")?);
        let mut scene = super::super::load_streaming(&root, None, 8336.5, 11551.5, 4, false)?;
        let st = scene.state.as_mut().unwrap();
        let anchor = (8335, 11551, 0);
        let index = st
            .get_grid_square(anchor.0, anchor.1, 0)
            .unwrap()
            .objects
            .iter()
            .position(|o| {
                o.sprite.is_some_and(|s| {
                    st.world.sprites.sprite(s).name.as_deref()
                        == Some("fixtures_doors_fences_01_66")
                })
            })
            .unwrap();
        let full = resolve_group(st, anchor, index).map_err(anyhow::Error::msg)?;
        assert_eq!(full.parts.len(), 4);
        // Remove the real left destination chunk, not just a door object.
        // Also park the right source chunk. The left inner source survives.
        let parked_keys = [(1041, 1444), (1042, 1443)];
        for key in parked_keys {
            let ci = st.chunk_index[&key];
            let ch = st.chunks.remove(ci);
            st.chunk_index = st
                .chunks
                .iter()
                .enumerate()
                .map(|(i, c)| ((c.wx, c.wy), i))
                .collect();
            st.stream.as_mut().unwrap().park(ch);
        }
        assert!(toggle_group(st, &full).is_err(), "stale full snapshot");
        let partial = resolve_group(st, anchor, index).map_err(anyhow::Error::msg)?;
        // Section 2 shares the parked right source chunk; only section 1
        // remains in this orientation. Restore the right source to exercise
        // removal at the absent left destination independently.
        assert_eq!(
            partial.parts.iter().map(|p| p.index).collect::<Vec<_>>(),
            vec![1]
        );
        let parked = st
            .stream
            .as_mut()
            .unwrap()
            .parked
            .remove(&(1042, 1443))
            .unwrap();
        st.chunks.push(parked);
        st.chunk_index = st
            .chunks
            .iter()
            .enumerate()
            .map(|(i, c)| ((c.wx, c.wy), i))
            .collect();
        let partial = resolve_group(st, anchor, index).map_err(anyhow::Error::msg)?;
        assert!(!partial.parts[1].destination_resident);
        let target = super::super::checked_door(st, anchor, D::N, anchor, index, &[])
            .map_err(anyhow::Error::msg)?;
        assert_eq!(target.outcome, super::super::DoorOutcome::IncompleteGroup);
        assert!(!scene
            .toggle_door_target_unrebuilt(target)
            .map_err(anyhow::Error::msg)?);
        let st = scene.state.as_mut().unwrap();
        assert_eq!(
            resolve_group(st, anchor, index).map_err(anyhow::Error::msg)?,
            partial
        );
        let touched = toggle_group(st, &partial).map_err(anyhow::Error::msg)?;
        assert!(!touched.contains(&(1041, 1444)));
        assert!(st
            .get_grid_square(8336, 11551, 0)
            .unwrap()
            .objects
            .iter()
            .all(|o| o.sprite != Some(full.parts[1].closed_sprite)));
        let opened = resolve_group(st, anchor, index).map_err(anyhow::Error::msg)?;
        assert_eq!(
            opened.parts.iter().map(|p| p.index).collect::<Vec<_>>(),
            vec![1, 3, 4]
        );
        assert!(st
            .stream
            .as_ref()
            .unwrap()
            .parked
            .contains_key(&(1041, 1444)));
        Ok(())
    }
}
