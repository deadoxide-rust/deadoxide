//! Authored IsoDoor garage portals, using the original sprite indices.
use super::{GetSquare, ObjectKind, SceneState};
use zomboid_engine::zombie::iso::sprite::iso_sprite_manager::SpriteRef;

type Square = (i32, i32, i32);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GaragePart {
    pub square: Square,
    pub object_index: usize,
    pub index: i32,
    pub closed_sprite: SpriteRef,
    pub open_sprite: SpriteRef,
    pub open: bool,
    pub locked: bool,
    pub locked_by_key: bool,
    pub key_id: i32,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GarageGroup {
    pub selected: GaragePart,
    pub north: bool,
    pub parts: Vec<GaragePart>,
}

/// zombie.iso.objects.IsoDoor.getGarageDoorIndex: open sprites 4..6
/// identify the same sections as closed sprites 1..3.
fn part(st: &SceneState, square: Square, index: usize) -> Result<(GaragePart, bool), String> {
    let sq = st
        .get_grid_square(square.0, square.1, square.2)
        .ok_or("garage square not resident")?;
    let obj = sq.objects.get(index).ok_or("garage object missing")?;
    let ObjectKind::IsoDoor(d) = &obj.kind else {
        return Err("not an IsoDoor".into());
    };
    if !obj.special {
        return Err("garage requires special IsoDoor".into());
    }
    if obj.save.as_ref().is_some_and(|s| {
        !matches!(
            s.class,
            zomboid_engine::zombie::iso::chunk_save::ClassSave::Door { .. }
                | zomboid_engine::zombie::iso::chunk_save::ClassSave::None
        )
    }) {
        return Err("garage saved class mismatch".into());
    }
    let (Some(closed), Some(open)) = (d.closed_sprite, d.open_sprite) else {
        return Err("garage sprite pair missing".into());
    };
    let sm = &st.world.sprites;
    let value = |s| {
        sm.sprite(s)
            .properties
            .get(&st.world.alias, "GarageDoor")
            .and_then(zomboid_engine::java::parse_int)
    };
    let n = value(closed)
        .filter(|n| (1..=3).contains(n))
        .ok_or("invalid closed garage index")?;
    if value(open) != Some(n + 3)
        || obj.sprite != Some(if d.open { open } else { closed })
        || sm.sprite(open).tile_sheet_index - sm.sprite(closed).tile_sheet_index != 8
    {
        return Err("inconsistent garage sprite pair".into());
    }
    Ok((
        GaragePart {
            square,
            object_index: index,
            index: n,
            closed_sprite: closed,
            open_sprite: open,
            open: d.open,
            locked: d.locked,
            locked_by_key: d.locked_by_key,
            key_id: d.key_id,
        },
        d.north,
    ))
}

/// zombie.iso.objects.IsoDoor.getGarageDoorPrev/Next: north sections run
/// west to east; west sections run south to north. Repeated middle indices
/// are legal. Each direction stops at the first missing square or section;
/// each resident part toggles its own state.
pub fn resolve_group(st: &SceneState, square: Square, index: usize) -> Result<GarageGroup, String> {
    let (selected, north) = part(st, square, index)?;
    let walk = |step: i32, terminal: i32| -> Result<Vec<GaragePart>, String> {
        let mut current = selected;
        let mut result = Vec::new();
        while current.index != terminal {
            let pos = (
                current
                    .square
                    .0
                    .checked_add(if north { step } else { 0 })
                    .ok_or("garage x overflow")?,
                current
                    .square
                    .1
                    .checked_sub(if north { 0 } else { step })
                    .ok_or("garage y overflow")?,
                square.2,
            );
            let Some(sq) = st.get_grid_square(pos.0, pos.1, pos.2) else {
                break;
            };
            let mut candidates = sq
                .objects
                .iter()
                .enumerate()
                .filter_map(|(i, _)| part(st, pos, i).ok())
                .filter(|(p, orientation)| {
                    *orientation == north
                        && if step < 0 {
                            p.index <= current.index
                        } else {
                            p.index >= current.index
                        }
                });
            let Some((p, _)) = candidates.next() else {
                break;
            };
            if candidates.next().is_some() {
                return Err("ambiguous garage section".into());
            }
            result.push(p);
            current = p;
        }
        Ok(result)
    };
    let mut parts = walk(-1, 1)?;
    parts.reverse();
    parts.push(selected);
    parts.extend(walk(1, 3)?);
    Ok(GarageGroup {
        selected,
        north,
        parts,
    })
}

/// zombie.iso.objects.IsoDoor.toggleGarageDoorObject / toggleGarageDoor:
/// mutate the selected part, preceding parts, then succeeding parts; clear
/// both lock flags via setLockedByKey(false,false), update sprite and properties.
/// Caller owns contextual key/barricade/vehicle admission and stream publication.
pub fn toggle_group(st: &mut SceneState, group: &GarageGroup) -> Result<Vec<(i32, i32)>, String> {
    if resolve_group(st, group.selected.square, group.selected.object_index)? != *group {
        return Err("stale garage group".into());
    }
    let selected = group
        .parts
        .iter()
        .position(|p| *p == group.selected)
        .ok_or("garage selection missing")?;
    let order = std::iter::once(selected)
        .chain((0..selected).rev())
        .chain(selected + 1..group.parts.len());
    let mut touched = Vec::new();
    for i in order {
        let p = group.parts[i];
        let (x, y, z) = p.square;
        let ci = st.chunk(x, y).ok_or("garage chunk not resident")?;
        let sq = st.chunks[ci]
            .get_grid_square_mut(x.rem_euclid(8), y.rem_euclid(8), z)
            .ok_or("garage square not resident")?;
        let obj = sq
            .objects
            .get_mut(p.object_index)
            .ok_or("garage part removed")?;
        let ObjectKind::IsoDoor(d) = &mut obj.kind else {
            return Err("garage part replaced".into());
        };
        d.open = !d.open;
        d.locked = false;
        d.locked_by_key = false;
        obj.sprite = Some(if d.open {
            p.open_sprite
        } else {
            p.closed_sprite
        });
        if let Some(save) = obj.save.as_mut() {
            save.sprite_id = st.world.sprites.sprite(obj.sprite.unwrap()).id;
        }
        sq.recalc_properties(&st.world.sprites);
        let key = (x.div_euclid(8), y.div_euclid(8));
        if !touched.contains(&key) {
            touched.push(key);
        }
    }
    Ok(touched)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Native chunk serialization of the actual authored sections, excluding
    /// unrelated entities which the current native writer cannot serialize.
    fn native_roundtrip(st: &mut SceneState, group: &GarageGroup) -> anyhow::Result<GarageGroup> {
        use zomboid_engine::zombie::core::random::rand_abstract::RandAbstract;
        use zomboid_engine::zombie::inventory::inventory_item::{ItemFactory, ItemTemplate};
        use zomboid_engine::zombie::iso::{
            chunk_save::SaveLoadContext, iso_chunk::IsoChunk, iso_grid_square::IsoGridSquare,
        };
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
        for p in &group.parts {
            let (x, y, z) = p.square;
            let key = (x.div_euclid(8), y.div_euclid(8));
            let ch = chunks
                .entry(key)
                .or_insert_with(|| IsoChunk::new(key.0, key.1));
            let mut sq = IsoGridSquare::new(x, y, z);
            sq.objects
                .push(st.get_grid_square(x, y, z).unwrap().objects[p.object_index].clone());
            ch.set_square(x.rem_euclid(8), y.rem_euclid(8), z, Some(sq));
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
                let actual = &loaded
                    .get_grid_square(x.rem_euclid(8), y.rem_euclid(8), z)
                    .unwrap()
                    .objects[0];
                let expected = &st.get_grid_square(x, y, z).unwrap().objects[p.object_index];
                assert!(actual.special);
                assert_eq!(actual.kind, expected.kind);
                assert_eq!(actual.sprite, expected.sprite);
                let metadata = actual.save.as_ref().unwrap();
                assert_eq!(metadata.key_id, p.key_id);
                assert_eq!(metadata.class, expected.save.as_ref().unwrap().class);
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
    fn real_four_part_garage() -> anyhow::Result<()> {
        let root = std::path::PathBuf::from(std::env::var("DEADOXIDE_GAME_ROOT")?);
        let mut scene = super::super::load_streaming(&root, None, 8293.5, 11714.5, 4, false)?;
        let st = scene
            .state
            .as_mut()
            .ok_or_else(|| anyhow::anyhow!("missing scene state"))?;
        let pos = (8293, 11714, 0);
        let sq = st.get_grid_square(pos.0, pos.1, pos.2).unwrap();
        let index = sq
            .objects
            .iter()
            .position(|o| {
                o.sprite.is_some_and(|s| {
                    st.world.sprites.sprite(s).name.as_deref() == Some("walls_garage_02_49")
                })
            })
            .unwrap();
        let group = resolve_group(st, pos, index).map_err(anyhow::Error::msg)?;
        assert!(!group.north);
        let expected = [
            (11716, 1, 48),
            (11715, 2, 49),
            (11714, 2, 49),
            (11713, 3, 50),
        ];
        assert_eq!(group.parts.len(), expected.len());
        for (p, (y, n, tile)) in group.parts.iter().zip(expected) {
            assert_eq!((p.square, p.index), ((8293, y, 0), n));
            assert!(!p.open);
            assert_eq!(
                st.world.sprites.sprite(p.closed_sprite).name.as_deref(),
                Some(format!("walls_garage_02_{tile}").as_str())
            );
            assert_eq!(
                st.world.sprites.sprite(p.open_sprite).name.as_deref(),
                Some(format!("walls_garage_02_{}", tile + 8).as_str())
            );
            assert_eq!(
                resolve_group(st, p.square, p.object_index)
                    .map_err(anyhow::Error::msg)?
                    .parts,
                group.parts
            );
        }
        // Original toggleGarageDoorObject retains the existing object and
        // key/health metadata. Assign distinct values to detect any recreation.
        use zomboid_engine::zombie::iso::chunk_save::{ClassSave, ObjectSave};
        for (i, p) in group.parts.iter().enumerate() {
            let sprite_id = st.world.sprites.sprite(p.closed_sprite).id;
            let o = &mut st
                .square_mut(p.square.0, p.square.1, p.square.2)
                .unwrap()
                .objects[p.object_index];
            let ObjectKind::IsoDoor(d) = &mut o.kind else {
                panic!("garage class")
            };
            let key_id = 700 + i as i32;
            d.key_id = key_id;
            d.locked = true;
            d.locked_by_key = true;
            o.save = Some(Box::new(ObjectSave {
                sprite_id,
                key_id,
                class: ClassSave::Door {
                    health: 80 + i as i32,
                    max_health: 500,
                    key_id,
                    has_curtain: false,
                    curtain_open: false,
                    curtain_inside: false,
                },
                ..Default::default()
            }));
        }
        let group = resolve_group(st, pos, index).map_err(anyhow::Error::msg)?;
        let group = native_roundtrip(st, &group)?;
        for p in &group.parts {
            let (x, y, z) = p.square;
            let a = st.get_grid_square(x, y, z).unwrap();
            let b = st.get_grid_square(x - 1, y, z).unwrap();
            assert!(a
                .test_collide_special_objects(&st.world.sprites, &st.world.alias, Some(b), st)
                .is_some());
        }
        let touched = toggle_group(st, &group).map_err(anyhow::Error::msg)?;
        assert_eq!(touched, vec![(8293 / 8, 11714 / 8)]);
        assert!(toggle_group(st, &group).is_err());
        let opened = resolve_group(st, pos, index).map_err(anyhow::Error::msg)?;
        for p in &opened.parts {
            assert!(p.open && !p.locked && !p.locked_by_key);
            assert_eq!(
                st.get_grid_square(p.square.0, p.square.1, p.square.2)
                    .unwrap()
                    .objects[p.object_index]
                    .sprite,
                Some(p.open_sprite)
            );
        }
        let opened = native_roundtrip(st, &opened)?;
        for (p, old) in opened.parts.iter().zip(&group.parts) {
            assert_eq!(p.key_id, old.key_id);
            let (x, y, z) = p.square;
            let a = st.get_grid_square(x, y, z).unwrap();
            let b = st.get_grid_square(x - 1, y, z).unwrap();
            assert!(a
                .test_collide_special_objects(&st.world.sprites, &st.world.alias, Some(b), st)
                .is_none());
        }
        toggle_group(st, &opened).map_err(anyhow::Error::msg)?;
        let closed = resolve_group(st, pos, index).map_err(anyhow::Error::msg)?;
        for p in &closed.parts {
            assert!(!p.open && !p.locked && !p.locked_by_key);
            assert_eq!(
                st.get_grid_square(p.square.0, p.square.1, p.square.2)
                    .unwrap()
                    .objects[p.object_index]
                    .sprite,
                Some(p.closed_sprite)
            );
        }
        let closed = native_roundtrip(st, &closed)?;
        for (i, p) in closed.parts.iter().enumerate() {
            assert_eq!(p.key_id, 700 + i as i32);
            let o = &st
                .get_grid_square(p.square.0, p.square.1, p.square.2)
                .unwrap()
                .objects[p.object_index];
            assert!(
                matches!(o.save.as_ref().unwrap().class,ClassSave::Door{health,max_health:500,key_id,..} if health==80+i as i32&&key_id==p.key_id)
            );
        }
        // Context path, not direct mutation: selected section has a real key
        // and all sections must be published in the stream's dirty chunk.
        use super::super::{DoorOutcome, IsoDirections as D};
        let selected = closed.selected;
        let key = (pos.0.div_euclid(8), pos.1.div_euclid(8));
        scene.rebuild();
        scene.stream_touched.clear();
        let target = scene
            .door_in_direction_with_keys(pos, D::W, &[selected.key_id])
            .map_err(anyhow::Error::msg)?
            .expect("garage context");
        assert_eq!(target.outcome, DoorOutcome::Toggle);
        assert!(scene
            .toggle_door_target_unrebuilt(target)
            .map_err(anyhow::Error::msg)?);
        assert!(scene.stream_touched.contains(&key));
        let st = scene.state.as_ref().unwrap();
        assert!(st.stream.as_ref().unwrap().dirty.contains(&key));
        let reopened = resolve_group(st, pos, index).map_err(anyhow::Error::msg)?;
        assert!(reopened
            .parts
            .iter()
            .all(|p| p.open && !p.locked && !p.locked_by_key));
        scene.rebuild();
        for p in reopened.parts {
            assert!(!scene.test_collide_adjacent(p.square, -1, 0, 0));
        }
        Ok(())
    }
    #[test]
    #[ignore = "requires installed Project Zomboid 42.21 assets"]
    fn real_garage_parked_edge() -> anyhow::Result<()> {
        let root = std::path::PathBuf::from(std::env::var("DEADOXIDE_GAME_ROOT")?);
        // Original bin-cell-map oracle: chunks (1024,1449), (1025,1449),
        // north garage sprites 3,4,4,5 at x8197..8200, y11598.
        let mut scene = super::super::load_streaming(&root, None, 8199.5, 11598.5, 4, false)?;
        let st = scene.state.as_mut().unwrap();
        let pos = (8199, 11598, 0);
        let index = st
            .get_grid_square(pos.0, pos.1, 0)
            .unwrap()
            .objects
            .iter()
            .position(|o| {
                o.sprite.is_some_and(|s| {
                    st.world.sprites.sprite(s).name.as_deref() == Some("walls_garage_02_4")
                })
            })
            .unwrap();
        let full = resolve_group(st, pos, index).map_err(anyhow::Error::msg)?;
        assert_eq!(full.parts.len(), 4);
        let last = *full.parts.last().unwrap();
        let key = (1025, 1449);
        let ch = st.chunks.remove(st.chunk_index[&key]);
        st.chunk_index = st
            .chunks
            .iter()
            .enumerate()
            .map(|(i, c)| ((c.wx, c.wy), i))
            .collect();
        st.stream.as_mut().unwrap().park(ch);
        assert!(toggle_group(st, &full).is_err());
        let partial = resolve_group(st, pos, index).map_err(anyhow::Error::msg)?;
        assert_eq!(partial.parts.len(), 3);
        let target =
            super::super::checked_door(st, pos, super::super::IsoDirections::N, pos, index, &[])
                .map_err(anyhow::Error::msg)?;
        assert_eq!(target.outcome, super::super::DoorOutcome::IncompleteGroup);
        assert!(!scene
            .toggle_door_target_unrebuilt(target)
            .map_err(anyhow::Error::msg)?);
        let st = scene.state.as_mut().unwrap();
        assert_eq!(
            resolve_group(st, pos, index).map_err(anyhow::Error::msg)?,
            partial
        );
        assert_eq!(
            toggle_group(st, &partial).map_err(anyhow::Error::msg)?,
            vec![(1024, 1449)]
        );
        let parked = st.stream.as_mut().unwrap().parked.remove(&key).unwrap();
        let obj = &parked.get_grid_square(0, 6, 0).unwrap().objects[last.object_index];
        assert_eq!(obj.sprite, Some(last.closed_sprite));
        st.chunks.push(parked);
        st.chunk_index = st
            .chunks
            .iter()
            .enumerate()
            .map(|(i, c)| ((c.wx, c.wy), i))
            .collect();
        let mixed = resolve_group(st, pos, index).map_err(anyhow::Error::msg)?;
        assert_eq!(
            mixed.parts.iter().map(|p| p.open).collect::<Vec<_>>(),
            vec![true, true, true, false]
        );
        toggle_group(st, &mixed).map_err(anyhow::Error::msg)?;
        assert_eq!(
            resolve_group(st, pos, index)
                .map_err(anyhow::Error::msg)?
                .parts
                .iter()
                .map(|p| p.open)
                .collect::<Vec<_>>(),
            vec![false, false, false, true]
        );
        Ok(())
    }
}
