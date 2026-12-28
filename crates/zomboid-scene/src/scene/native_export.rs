//! Explicit native interaction overlay, never an overwrite of the source save.
//! Overlay mode emits the inventory section separately; snapshot mode uses
//! a prevalidated player record with remapped positional references.
use super::{
    java, InventoryItemFactory, IsoChunk, RandAbstract, SaveFiles, SaveLoadContext, Scene,
};
use crate::world_inventory::{square_identity, NativeContainerEdit};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    io::Write,
    path::PathBuf,
};
use zomboid_engine::{java_nio::ByteBuffer, zombie::inventory::item_container::ItemContainer};

#[derive(Debug)]
pub struct NativeInteractionExport {
    pub destination: PathBuf,
    pub player_inventory: Option<Vec<u8>>,
    pub player_update: Option<super::NativePlayerUpdate>,
    pub containers: Vec<NativeContainerEdit>,
}

fn replace_container(
    chunk: &mut IsoChunk,
    edit: &NativeContainerEdit,
    sprites: &zomboid_engine::zombie::iso::sprite::iso_sprite_manager::IsoSpriteManager,
    factory: &InventoryItemFactory<'_>,
) -> Result<(), String> {
    let key = edit.source.key;
    let (x, y, z) = key.square;
    let sq = chunk
        .get_grid_square_mut(x.rem_euclid(8), y.rem_euclid(8), z)
        .ok_or("export container square absent")?;
    // An ordinal is not a permanent ID. Reject even unrelated changes in the
    // square's object order instead of replacing a different, identical crate.
    if square_identity(sq, sprites) != edit.source.square_identity {
        return Err("export container square identity changed".into());
    }
    let object = sq.objects.get_mut(key.object_ordinal);
    if object.as_ref().is_some_and(|o| {
        matches!(
            o.kind,
            zomboid_engine::zombie::iso::iso_object::ObjectKind::IsoMannequin
        )
    }) {
        // its worn items are saved as indices into the container's items
        return Err("a mannequin's container cannot be replaced yet".into());
    }
    let old = object
        .and_then(|o| o.save.as_mut())
        .and_then(|o| o.containers.get_mut(key.container_ordinal))
        .ok_or("export container absent")?;
    if old.raw != edit.source.raw
        || old.r#type != edit.source.type_name
        || old.capacity != edit.source.capacity
    {
        return Err("export container source changed".into());
    }
    let mut next = ItemContainer {
        id: old.id,
        ..Default::default()
    };
    let mut b = ByteBuffer::wrap(&edit.replacement);
    let saved = next.load(&mut b, 249, factory)?;
    if b.remaining() != 0
        || saved.iter().any(Option::is_none)
        || next.r#type != old.r#type
        || next.capacity != old.capacity
        || !next.explored
    {
        return Err("export replacement container not fully decoded".into());
    }
    *old = next;
    Ok(())
}

fn write_new(path: &std::path::Path, bytes: &[u8]) -> Result<(), String> {
    let mut f = fs::File::create_new(path).map_err(|e| format!("{}: {e}", path.display()))?;
    f.write_all(bytes)
        .and_then(|_| f.sync_all())
        .map_err(|e| format!("{}: {e}", path.display()))
}

impl Scene {
    /// Collect resident and parked edits in the authoritative scene. A clean
    /// container chunk evicted earlier is reread from the original save; its
    /// source fingerprint must still agree. All data is staged before creating
    /// a new output directory. No runtime object is replaced by the export.
    pub fn export_native_interactions(
        &mut self,
        request: NativeInteractionExport,
    ) -> Result<usize, String> {
        if request.destination.exists() {
            return Err("native export destination already exists".into());
        }
        if !request.containers.is_empty()
            && request.player_inventory.is_none()
            && request.player_update.is_none()
        {
            return Err(
                "container edits require a coordinated native player inventory section".into(),
            );
        }
        let st = self
            .state
            .as_mut()
            .ok_or("native export requires engine scene")?;
        let save: &SaveFiles = st
            .stream
            .as_ref()
            .and_then(|s| s.save.as_ref())
            .or(st.fixed_save.as_ref())
            .ok_or("native export requires original save dictionary")?;
        let parent = request
            .destination
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .unwrap_or(std::path::Path::new("."));
        if parent
            .canonicalize()
            .map_err(|e| e.to_string())?
            .starts_with(save.dir.canonicalize().map_err(|e| e.to_string())?)
        {
            return Err("native export cannot be inside source save".into());
        }
        let mut keys: BTreeSet<_> = self.interaction_dirty.iter().copied().collect();
        if let Some(stream) = &st.stream {
            keys.extend(stream.dirty.iter().copied());
        }
        let mut unique = BTreeSet::new();
        for edit in &request.containers {
            if !unique.insert(edit.source.key) {
                return Err("duplicate container edit".into());
            }
            let (x, y, _) = edit.source.key.square;
            keys.insert((x.div_euclid(8), y.div_euclid(8)));
        }
        let factory = InventoryItemFactory::new(
            &save.dictionary,
            &save.scripts,
            save.recorded_media.clone(),
            &save.recorded_media_lua,
        );
        let mut staged = BTreeMap::new();
        for (wx, wy) in keys {
            let key = (wx, wy);
            let path = save
                .dir
                .join("map")
                .join(wx.to_string())
                .join(format!("{wy}.bin"));
            let resident = st.chunk_index.get(&key).map(|&i| &st.chunks[i]);
            let parked = st.stream.as_ref().and_then(|s| s.parked.get(&key));
            let ch = if let Some(ch) = resident.or(parked) {
                // An old source version cannot be safely copied as native v249.
                if path.is_file() && ch.save.as_ref().is_none_or(|s| s.world_version != 249) {
                    return Err(format!(
                        "chunk {wx},{wy}: original version or provenance unsupported"
                    ));
                }
                ch.clone()
            } else {
                if st.stream.as_ref().is_some_and(|s| s.dirty.contains(&key))
                    || self.interaction_dirty.contains(&key)
                {
                    return Err(format!(
                        "dirty chunk {wx},{wy} missing from authoritative scene"
                    ));
                }
                let data = fs::read(&path).map_err(|e| format!("{}: {e}", path.display()))?;
                let has_lot_header = st
                    .world
                    .meta_grid
                    .get_header(wx.div_euclid(32), wy.div_euclid(32))
                    .is_some();
                let mut rand = RandAbstract::new(
                    st.stream
                        .as_ref()
                        .map_or_else(|| java::Random::new(1), |s| s.rand.rand.clone()),
                );
                let mut ctx = SaveLoadContext {
                    sprites: &mut st.world.sprites,
                    alias: &st.world.alias,
                    dictionary: &save.dictionary,
                    items: &factory,
                    meta_grid: &mut st.world.meta_grid,
                    rand: &mut rand,
                    has_lot_header,
                };
                let ch = IsoChunk::load_from_disk_or_buffer(&data, wx, wy, &mut ctx)?;
                if ch.save.as_ref().is_none_or(|s| s.world_version != 249) {
                    return Err("export container source is not v249".into());
                }
                ch
            };
            staged.insert(key, ch);
        }
        for edit in &request.containers {
            let (x, y, _) = edit.source.key.square;
            replace_container(
                staged
                    .get_mut(&(x.div_euclid(8), y.div_euclid(8)))
                    .ok_or("missing staged chunk")?,
                edit,
                &st.world.sprites,
                &factory,
            )?;
        }
        let mut bytes = Vec::new();
        for ((wx, wy), ch) in staged {
            bytes.push((
                wx,
                wy,
                ch.save_to_buffer(&st.world.sprites, Some(&save.dictionary))
                    .map_err(|e| format!("chunk {wx},{wy}: {e}"))?,
            ));
        }
        let zone_bytes = save
            .construction_zones
            .as_ref()
            .ok()
            .and_then(Option::as_ref)
            .and_then(|z| z.changed_bytes());
        if let Some(update) = request.player_update {
            super::native_transaction::commit_snapshot(
                &save.dir,
                &request.destination,
                &bytes,
                &update,
                save.native_baseline.as_ref().map_err(Clone::clone)?,
                zone_bytes,
            )?;
            return Ok(bytes.len());
        }
        // Preserve the original registries/metadata, not freshly invented IDs.
        let mut metadata = Vec::new();
        for name in [
            "WorldDictionary.bin",
            "map_meta.bin",
            "map_basements.bin",
            "recorded_media.bin",
            "map_worldgen.bin",
            "map_zone.bin",
        ] {
            let path = save.dir.join(name);
            if path.is_file() {
                metadata.push((
                    name,
                    if name == "map_zone.bin" {
                        if let Some(b) = zone_bytes {
                            b.to_vec()
                        } else {
                            fs::read(&path).map_err(|e| format!("{}: {e}", path.display()))?
                        }
                    } else {
                        fs::read(&path).map_err(|e| format!("{}: {e}", path.display()))?
                    },
                ));
            }
        }
        if !metadata.iter().any(|(n, _)| *n == "WorldDictionary.bin") {
            return Err("source dictionary absent".into());
        }
        fs::create_dir(&request.destination)
            .map_err(|e| format!("{}: {e}", request.destination.display()))?;
        for (name, data) in metadata {
            write_new(&request.destination.join(name), &data)?;
        }
        for (wx, wy, data) in &bytes {
            IsoChunk::save_bytes_to_disk(&request.destination, *wx, *wy, data)?;
        }
        if let Some(data) = request.player_inventory {
            write_new(&request.destination.join("player_inventory.bin"), &data)?;
        }
        // Completion marker is last. A disk error leaves an unmistakably incomplete
        // new export directory, never a partially overwritten personal save.
        write_new(&request.destination.join("COMPLETE.txt"),format!("Deadoxide native v249 interaction overlay\n{} chunks; {} container edits\nNot a complete playable save: player_inventory.bin is a section, not a players.db row.\n",bytes.len(),request.containers.len()).as_bytes())?;
        Ok(bytes.len())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    #[ignore = "requires installed original assets and headless player fixture"]
    fn real_native_door_overlay_reload() -> anyhow::Result<()> {
        use crate::scene::{load_streaming, DoorOutcome};
        use zomboid_engine::zombie::iso::{
            iso_directions::IsoDirections as D, iso_grid_square::GetSquare, iso_object::ObjectKind,
        };
        let root = PathBuf::from(std::env::var("DEADOXIDE_GAME_ROOT")?);
        let fixture = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../target/oracle/pz-oracle-saved-player-fixture/Saves/Multiplayer/oracle");
        let output =
            std::env::temp_dir().join(format!("deadoxide-native-overlay-{}", std::process::id()));
        let result = (|| -> anyhow::Result<()> {
            let original = fs::read(fixture.join("WorldDictionary.bin"))?;
            let mut scene = load_streaming(&root, Some(&fixture), 8139.5, 11664.5, 2, false)?;
            let start = (8136, 11669, 0);
            let door = scene
                .door_in_direction(start, D::S)
                .map_err(anyhow::Error::msg)?
                .unwrap();
            assert_eq!(door.outcome, DoorOutcome::Toggle);
            assert!(scene
                .toggle_door_target_unrebuilt(door)
                .map_err(anyhow::Error::msg)?);
            scene.stream_around(8200.5, 11664.5)?;
            assert!(!scene
                .stream_chunk_resident(door.square.0.div_euclid(8), door.square.1.div_euclid(8)));
            let n = scene
                .export_native_interactions(NativeInteractionExport {
                    destination: output.clone(),
                    player_inventory: None,
                    player_update: None,
                    containers: vec![],
                })
                .map_err(anyhow::Error::msg)?;
            assert!(n >= 1 && output.join("COMPLETE.txt").is_file());
            assert_eq!(fs::read(fixture.join("WorldDictionary.bin"))?, original);
            let mut loaded = load_streaming(&root, Some(&output), 8139.5, 11664.5, 2, false)?;
            let obj = &loaded
                .state
                .as_ref()
                .unwrap()
                .get_grid_square(door.square.0, door.square.1, 0)
                .unwrap()
                .objects[door.object_index];
            let ObjectKind::IsoDoor(d) = &obj.kind else {
                panic!("reloaded object is not a door")
            };
            assert!(d.open && !d.locked && !d.locked_by_key);
            assert!(!loaded.test_collide_adjacent(start, 0, 1, 0));
            assert!(loaded
                .export_native_interactions(NativeInteractionExport {
                    destination: output.clone(),
                    player_inventory: None,
                    player_update: None,
                    containers: vec![]
                })
                .is_err());
            Ok(())
        })();
        if output.exists() {
            fs::remove_dir_all(&output)?;
        }
        result
    }
}
