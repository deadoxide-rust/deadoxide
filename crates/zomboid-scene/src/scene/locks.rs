//! Original ISPadlockAction and ISPadlockByCodeAction completion primitives.
use std::collections::HashSet;
use zomboid_engine::se::krka::kahlua::j2se::kahlua_table_impl::LuaValue;
use zomboid_engine::zombie::inventory::runtime::{item::Kind, ContainerId, ItemId, World};
use zomboid_engine::zombie::iso::iso_object::{IsoObject, ObjectKind};

pub fn custom_lock(obj: &IsoObject) -> bool {
    obj.save
        .as_ref()
        .and_then(|s| s.mod_data.as_ref())
        .and_then(|t| t.rawget(&LuaValue::String("CustomLock".into())))
        == Some(&LuaValue::Boolean(true))
}

/// ItemContainer.haveThisKeyId, in inventory order, descending keyrings only.
pub fn matching_key(w: &World<'_>, root: ContainerId, key: i32) -> Option<ItemId> {
    if key == -1 {
        return None;
    }
    fn visit(
        w: &World<'_>,
        c: ContainerId,
        key: i32,
        seen: &mut HashSet<ContainerId>,
    ) -> Option<ItemId> {
        if !seen.insert(c) {
            return None;
        }
        for &i in &w.containers.get(c)?.items {
            let Some(item) = w.items.get(i) else {
                continue;
            };
            if item.container != Some(c) {
                continue;
            }
            match &item.kind {
                Kind::Key { key_id, .. } if *key_id == key => return Some(i),
                Kind::KeyRing {
                    container: Some(inner),
                    ..
                } => {
                    if let Some(k) = visit(w, *inner, key, seen) {
                        return Some(k);
                    }
                }
                _ => {}
            }
        }
        None
    }
    visit(w, root, key, &mut HashSet::new())
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LockAction {
    InstallPadlock(ItemId),
    RemovePadlock,
    InstallCode { item: ItemId, code: i32 },
    RemoveCode(i32),
}
fn owned(w: &World<'_>, root: ContainerId, i: ItemId, ty: &str) -> Result<(), String> {
    let item = w.items.get(i).ok_or("lock item missing")?;
    if item.full_type != ty
        || item.container != Some(root)
        || !w.containers.get(root).is_some_and(|c| c.items.contains(&i))
    {
        return Err("lock item not owned by player inventory".into());
    }
    Ok(())
}

/// Complete action in an isolated/staged inventory and object. Caller owns
/// adjacency, target identity, publication and persistence transaction.
/// No existing ownership or lock state changes until all outputs are created.
pub fn apply(
    obj: &mut IsoObject,
    w: &mut World<'_>,
    root: ContainerId,
    action: LockAction,
) -> Result<Vec<ItemId>, String> {
    let ObjectKind::IsoThumpable(t) = &mut obj.kind else {
        return Err("not a constructed container".into());
    };
    if !t.is_container || !t.can_be_lock_by_padlock {
        return Err("container cannot be padlocked".into());
    }
    if w.containers.get(root).is_none() {
        return Err("player inventory missing".into());
    }
    let (consume, outputs, next_padlock, next_code, next_key) = match action {
        LockAction::InstallPadlock(i) => {
            if t.locked_by_padlock || t.locked_by_code != 0 {
                return Err("container already locked".into());
            }
            owned(w, root, i, "Base.Padlock")?;
            let Kind::Key {
                key_id,
                number_of_key,
                padlock: true,
                ..
            } = &w.items[i].kind
            else {
                return Err("invalid padlock class".into());
            };
            if *key_id < 0 || *number_of_key < 0 {
                return Err("invalid padlock identity".into());
            }
            (
                Some(i),
                vec![("Base.KeyPadlock", Some(*key_id), None); *number_of_key as usize],
                true,
                0,
                *key_id,
            )
        }
        LockAction::RemovePadlock => {
            if !t.locked_by_padlock || t.locked_by_code != 0 {
                return Err("no keyed padlock".into());
            }
            let i = matching_key(w, root, t.key_id).ok_or("matching key required")?;
            (
                Some(i),
                vec![("Base.Padlock", Some(t.key_id), Some(1i8))],
                false,
                0,
                -1,
            )
        }
        LockAction::InstallCode { item, code } => {
            if !(1..=999).contains(&code) || t.locked_by_padlock || t.locked_by_code != 0 {
                return Err("invalid code or existing lock".into());
            }
            owned(w, root, item, "Base.CombinationPadlock")?;
            if !matches!(
                w.items[item].kind,
                Kind::Key {
                    digital_padlock: true,
                    ..
                }
            ) {
                return Err("invalid combination padlock class".into());
            }
            (Some(item), vec![], false, code, t.key_id)
        }
        LockAction::RemoveCode(code) => {
            if !(1..=999).contains(&code) || t.locked_by_code != code || t.locked_by_padlock {
                return Err("incorrect combination".into());
            }
            (
                None,
                vec![("Base.CombinationPadlock", None, None)],
                false,
                0,
                t.key_id,
            )
        }
    };
    let mut created = Vec::new();
    let initial_len = w.items.len();
    let staged = (|| -> Result<(), String> {
        for (ty, key, count) in outputs {
            let i = w
                .create_item(ty)?
                .ok_or_else(|| format!("missing replacement item {ty}"))?;
            let Kind::Key {
                key_id,
                number_of_key,
                ..
            } = &mut w.items[i].kind
            else {
                return Err(format!("invalid replacement item {ty}"));
            };
            if let Some(k) = key {
                *key_id = k;
            }
            if let Some(n) = count {
                *number_of_key = n;
            }
            if w.items[..i].iter().any(|j| j.id == w.items[i].id) {
                return Err("replacement item ID collision".into());
            }
            created.push(i);
        }
        Ok(())
    })();
    if let Err(e) = staged {
        w.items.truncate(initial_len);
        return Err(e);
    }
    if let Some(i) = consume {
        let owner = w.items[i].container.ok_or("consumed lock item detached")?;
        w.remove_item(owner, i)?;
    }
    for &i in &created {
        w.add_item(root, i)?;
    }
    t.locked_by_padlock = next_padlock;
    t.locked_by_code = next_code;
    t.key_id = next_key;
    if let Some(save) = obj.save.as_mut() {
        save.key_id = next_key;
    }
    Ok(created)
}

#[cfg(test)]
mod tests {
    use super::*;
    use zomboid_engine::se::krka::kahlua::j2se::kahlua_table_impl::KahluaTable;
    use zomboid_engine::zombie::iso::{chunk_save::ObjectSave, iso_object::IsoDoor};
    #[test]
    fn custom_lock_requires_boolean_true() {
        let mut o = IsoObject::new(
            ObjectKind::IsoDoor(IsoDoor {
                open: false,
                north: true,
                locked: false,
                locked_by_key: false,
                key_id: 1,
                closed_sprite: None,
                open_sprite: None,
            }),
            None,
        );
        assert!(!custom_lock(&o));
        let mut table = KahluaTable::default();
        table.rawset(LuaValue::String("CustomLock".into()), LuaValue::Number(1.0));
        o.save = Some(Box::new(ObjectSave {
            mod_data: Some(table),
            ..Default::default()
        }));
        assert!(!custom_lock(&o));
        o.save.as_mut().unwrap().mod_data.as_mut().unwrap().rawset(
            LuaValue::String("CustomLock".into()),
            LuaValue::Boolean(true),
        );
        assert!(custom_lock(&o));
    }
    #[test]
    #[ignore = "requires installed original item scripts"]
    fn real_padlock_and_code_actions() -> Result<(), String> {
        use zomboid_engine::zombie::inventory::runtime::Scripts;
        use zomboid_engine::zombie::iso::iso_object::IsoThumpable;
        use zomboid_engine::zombie::sandbox_options::SandboxOptions;
        use zomboid_engine::zombie::scripting::script_manager::ScriptManager;
        let root = std::path::PathBuf::from(
            std::env::var("DEADOXIDE_GAME_ROOT").map_err(|e| e.to_string())?,
        );
        let manager = ScriptManager::load(&root)?;
        let scripts = Scripts::new(&manager);
        let mut w = World::new(&scripts, SandboxOptions::default(), 1.0, 42);
        let inv = w.new_container("inventory", 50);
        let pad = w.add_item_type(inv, "Base.Padlock")?.unwrap();
        let Kind::Key { key_id, .. } = w.items[pad].kind else {
            panic!("padlock class")
        };
        let mut obj = IsoObject::new(
            ObjectKind::IsoThumpable(Box::new(IsoThumpable {
                is_container: true,
                can_be_lock_by_padlock: true,
                ..Default::default()
            })),
            None,
        );
        let unassigned = w.add_item_type(inv, "Base.Key1")?.unwrap();
        assert!(matches!(
            w.items[unassigned].kind,
            Kind::Key { key_id: -1, .. }
        ));
        assert_eq!(matching_key(&w, inv, -1), None);
        let invalid = w.add_item_type(inv, "Base.Padlock")?.unwrap();
        if let Kind::Key { key_id, .. } = &mut w.items[invalid].kind {
            *key_id = -1;
        }
        let before = w.containers[inv].items.clone();
        assert!(apply(&mut obj, &mut w, inv, LockAction::InstallPadlock(invalid)).is_err());
        assert_eq!(w.containers[inv].items, before);
        let keys = apply(&mut obj, &mut w, inv, LockAction::InstallPadlock(pad))?;
        assert_eq!(keys.len(), 2);
        assert!(w.items[pad].container.is_none());
        assert!(!w.containers[inv].items.contains(&pad));
        assert_eq!(matching_key(&w, inv, key_id), Some(keys[0]));
        let ring = w.add_item_type(inv, "Base.KeyRing")?.unwrap();
        let Kind::KeyRing {
            container: Some(inner),
            ..
        } = w.items[ring].kind
        else {
            panic!("keyring class")
        };
        w.add_item(inner, keys[0])?;
        w.add_item(inner, keys[1])?;
        assert_eq!(matching_key(&w, inv, key_id), Some(keys[0]));
        let returned = apply(&mut obj, &mut w, inv, LockAction::RemovePadlock)?;
        assert_eq!(returned.len(), 1);
        assert!(w.items[keys[0]].container.is_none());
        assert_eq!(w.containers[inner].items, vec![keys[1]]);
        assert_eq!(w.items[keys[1]].container, Some(inner));
        assert_eq!(w.items[returned[0]].container, Some(inv));
        assert!(
            matches!(w.items[returned[0]].kind,Kind::Key{key_id:k,number_of_key:1,padlock:true,..} if k==key_id)
        );
        let ObjectKind::IsoThumpable(t) = &obj.kind else {
            panic!()
        };
        assert!(!t.locked_by_padlock);
        assert_eq!(t.key_id, -1);
        let code = w.add_item_type(inv, "Base.CombinationPadlock")?.unwrap();
        for invalid_code in [-1, 0, 1000] {
            assert!(apply(
                &mut obj,
                &mut w,
                inv,
                LockAction::InstallCode {
                    item: code,
                    code: invalid_code
                }
            )
            .is_err());
            assert_eq!(w.items[code].container, Some(inv));
        }
        assert!(apply(
            &mut obj,
            &mut w,
            inv,
            LockAction::InstallCode {
                item: code,
                code: 999
            }
        )?
        .is_empty());
        assert!(w.items[code].container.is_none());
        let before = w.containers[inv].items.clone();
        assert!(apply(&mut obj, &mut w, inv, LockAction::RemoveCode(998)).is_err());
        assert_eq!(w.containers[inv].items, before);
        let ObjectKind::IsoThumpable(t) = &obj.kind else {
            panic!()
        };
        assert_eq!(t.locked_by_code, 999);
        let restored = apply(&mut obj, &mut w, inv, LockAction::RemoveCode(999))?;
        assert_eq!(restored.len(), 1);
        assert_eq!(w.items[restored[0]].full_type, "Base.CombinationPadlock");
        assert_eq!(w.items[restored[0]].container, Some(inv));
        let ObjectKind::IsoThumpable(t) = &obj.kind else {
            panic!()
        };
        assert_eq!(t.locked_by_code, 0);
        Ok(())
    }
}

/// Same-square/cardinal reach follows the admitted IsoGridSquare.canReachTo branch.
/// No distant walking, diagonal reach, or unresident targets.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LockTarget {
    pub square: (i32, i32, i32),
    pub approach: (i32, i32, i32),
    pub object_index: usize,
    identity: u64,
    pub key_id: i32,
    pub padlock: bool,
    pub code: i32,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LockMutation {
    before: LockTarget,
    after_key: i32,
    after_padlock: bool,
    after_code: i32,
}
impl super::Scene {
    /// IsoGridSquare.canReachTo, bounded to same-level cardinal neighbours.
    /// Open/broken window apertures are still excluded until all original
    /// blocked-window and barricade cases have an independent reach oracle.
    pub fn reachable_storage_squares(&self, approach: (i32, i32, i32)) -> Vec<(i32, i32, i32)> {
        use zomboid_engine::zombie::iso::{
            iso_grid_square::GetSquare, sprite_details::iso_flag_type::IsoFlagType as F,
        };
        let Some(st) = &self.state else {
            return vec![];
        };
        let Some(actor) = st.get_grid_square(approach.0, approach.1, approach.2) else {
            return vec![];
        };
        let mut out = vec![approach];
        for (dx, dy) in [(0, -1), (-1, 0), (0, 1), (1, 0)] {
            let p = (approach.0 + dx, approach.1 + dy, approach.2);
            let Some(other) = st.get_grid_square(p.0, p.1, p.2) else {
                continue;
            };
            if actor.is_blocked_to(other, st) || actor.is_window_to(other, st) {
                continue;
            }
            let owner = if dx < 0 || dy < 0 { actor } else { other };
            let north = dy != 0;
            let sm = &st.world.sprites;
            // getWallExcludingList: actual 42.21 shared Moveables Lua exclusions.
            if owner.objects.iter().any(|o| {
                o.sprite.is_some_and(|r| {
                    let sprite = sm.sprite(r);
                    !matches!(
                        sprite.name.as_deref(),
                        Some("constructedobjects_signs_01_11" | "constructedobjects_signs_01_27")
                    ) && !o.is_wall_se(sm)
                        && if north {
                            !o.has_property(sm, F::DoorWallN)
                                && (sprite.cut_n || o.has_property(sm, F::WallN))
                        } else {
                            !o.has_property(sm, F::DoorWallW)
                                && (sprite.cut_w || o.has_property(sm, F::WallW))
                        }
                })
            }) {
                continue;
            }
            out.push(p);
        }
        out
    }
    pub fn lock_targets(&self, approach: (i32, i32, i32)) -> Vec<LockTarget> {
        use std::hash::{Hash, Hasher};
        use zomboid_engine::zombie::iso::iso_grid_square::GetSquare;
        let Some(st) = &self.state else {
            return vec![];
        };
        let mut targets = Vec::new();
        for square in self.reachable_storage_squares(approach) {
            if !super::can_change_chunks(st, square, 0) {
                continue;
            }
            let Some(sq) = st.get_grid_square(square.0, square.1, square.2) else {
                continue;
            };
            let identity = crate::world_inventory::square_identity(sq, &st.world.sprites);
            targets.extend(sq.objects.iter().enumerate().filter_map(|(index, o)| {
                let ObjectKind::IsoThumpable(t) = &o.kind else {
                    return None;
                };
                let save = o.save.as_ref()?;
                if !o.special
                    || !t.is_container
                    || t.is_door
                    || !t.can_be_lock_by_padlock
                    || save.containers.is_empty()
                    || t.locked_by_code < 0
                    || t.locked_by_padlock && t.locked_by_code != 0
                {
                    return None;
                }
                let mut h = std::collections::hash_map::DefaultHasher::new();
                identity.hash(&mut h);
                index.hash(&mut h);
                save.key_id.hash(&mut h);
                for c in &save.containers {
                    c.raw.hash(&mut h);
                }
                Some(LockTarget {
                    square,
                    approach,
                    object_index: index,
                    identity: h.finish(),
                    key_id: t.key_id,
                    padlock: t.locked_by_padlock,
                    code: t.locked_by_code,
                })
            }));
        }
        targets
    }

    /// Stage inventory changes with the caller's private arena and RNG.
    pub fn prepare_lock(
        &self,
        target: LockTarget,
        w: &mut World<'_>,
        root: ContainerId,
        action: LockAction,
    ) -> Result<LockMutation, String> {
        use zomboid_engine::zombie::iso::iso_grid_square::GetSquare;
        if !self.lock_targets(target.approach).contains(&target) {
            return Err("lock target changed or not resident".into());
        }
        let mut o = self
            .state
            .as_ref()
            .unwrap()
            .get_grid_square(target.square.0, target.square.1, target.square.2)
            .unwrap()
            .objects[target.object_index]
            .clone();
        apply(&mut o, w, root, action)?;
        let ObjectKind::IsoThumpable(t) = o.kind else {
            unreachable!()
        };
        Ok(LockMutation {
            before: target,
            after_key: t.key_id,
            after_padlock: t.locked_by_padlock,
            after_code: t.locked_by_code,
        })
    }

    pub fn apply_lock_mutation_unrebuilt(&mut self, m: LockMutation) -> Result<(), String> {
        if !self.lock_targets(m.before.approach).contains(&m.before) {
            return Err("stale lock mutation".into());
        }
        let (x, y, z) = m.before.square;
        let st = self.state.as_mut().ok_or("no scene")?;
        let ci = st.chunk(x, y).ok_or("lock chunk absent")?;
        let sq = st.chunks[ci]
            .get_grid_square_mut(x.rem_euclid(8), y.rem_euclid(8), z)
            .ok_or("lock square absent")?;
        let o = &mut sq.objects[m.before.object_index];
        let ObjectKind::IsoThumpable(t) = &mut o.kind else {
            return Err("lock object replaced".into());
        };
        t.key_id = m.after_key;
        t.locked_by_padlock = m.after_padlock;
        t.locked_by_code = m.after_code;
        if let Some(save) = o.save.as_mut() {
            save.key_id = t.key_id;
        }
        let key = (x.div_euclid(8), y.div_euclid(8));
        if let Some(stream) = st.stream.as_mut() {
            stream.dirty.insert(key);
        }
        self.stream_touched.insert(key);
        self.interaction_dirty.insert(key);
        Ok(())
    }
    pub fn apply_lock_mutation(&mut self, m: LockMutation) -> Result<(), String> {
        self.apply_lock_mutation_unrebuilt(m)?;
        self.rebuild();
        Ok(())
    }
}

#[cfg(all(test, not(target_arch = "wasm32")))]
#[test]
#[ignore = "requires original ConstructedLockFixtureProbe chunks and installed assets"]
fn real_constructed_lock_native_roundtrip() -> anyhow::Result<()> {
    use std::{fs, path::PathBuf};
    use zomboid_engine::{
        java_nio::{ByteBuffer, ByteBufferWriter},
        zombie::{
            inventory::runtime::Scripts, iso::iso_grid_square::GetSquare,
            sandbox_options::SandboxOptions, scripting::script_manager::ScriptManager,
            world::dictionary_data::DictionaryData,
        },
    };
    let game = PathBuf::from(std::env::var("DEADOXIDE_GAME_ROOT")?);
    let fixture=PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../target/oracle/constructed-lock-probe/pz-oracle-constructed-lock/Saves/Multiplayer/oracle");
    let dict =
        DictionaryData::load_from_byte_buffer(&fs::read(fixture.join("WorldDictionary.bin"))?)
            .map_err(anyhow::Error::msg)?;
    let manager = ScriptManager::load(&game).map_err(anyhow::Error::msg)?;
    let scripts = Scripts::from_dictionary(&manager, &dict);
    let mut w = World::new(&scripts, SandboxOptions::default(), 1., 42);
    let root = w.new_container("none", 50);
    let item = |w: &mut World<'_>, name: &str| -> anyhow::Result<ItemId> {
        let raw = fs::read(fixture.join(format!("fixture_{name}.bin")))?;
        let mut framed = ByteBufferWriter::new();
        framed.put_int(raw.len() as i32);
        framed.put_bytes(&raw);
        let mut b = ByteBuffer::wrap(framed.bytes());
        let i = w
            .load_item(&mut b, 249)
            .map_err(anyhow::Error::msg)?
            .ok_or_else(|| anyhow::anyhow!("original {name} not decoded"))?;
        anyhow::ensure!(b.remaining() == 0);
        w.add_item(root, i).map_err(anyhow::Error::msg)?;
        Ok(i)
    };
    let pad = item(&mut w, "Padlock")?;
    let code = item(&mut w, "CombinationPadlock")?;
    let p = (8283, 11667, 0);
    let mut scene = super::load_streaming(&game, Some(&fixture), 8283.5, 11667.5, 1, false)?;
    let approach = (p.0 - 1, p.1, p.2);
    let target = scene
        .lock_targets(approach)
        .into_iter()
        .find(|t| t.square == p && t.object_index == 1)
        .ok_or_else(|| anyhow::anyhow!("original crate not admitted"))?;
    anyhow::ensure!(!target.padlock && target.code == 0);
    let mutation = scene
        .prepare_lock(target, &mut w, root, LockAction::InstallPadlock(pad))
        .map_err(anyhow::Error::msg)?;
    scene
        .apply_lock_mutation(mutation)
        .map_err(anyhow::Error::msg)?;
    anyhow::ensure!(scene.apply_lock_mutation(mutation).is_err());
    let locked = scene
        .lock_targets(approach)
        .into_iter()
        .find(|t| t.square == p)
        .unwrap();
    anyhow::ensure!(locked.padlock && locked.key_id == 7341);
    let current = &scene
        .state
        .as_ref()
        .unwrap()
        .get_grid_square(p.0, p.1, p.2)
        .unwrap()
        .objects[1];
    let ObjectKind::IsoThumpable(t) = &current.kind else {
        anyhow::bail!("crate replaced")
    };
    anyhow::ensure!(t.is_locked_to_character(&[]) && !t.is_locked_to_character(&[7341]));
    let remove = scene
        .prepare_lock(locked, &mut w, root, LockAction::RemovePadlock)
        .map_err(anyhow::Error::msg)?;
    scene
        .apply_lock_mutation(remove)
        .map_err(anyhow::Error::msg)?;
    let open = scene
        .lock_targets(approach)
        .into_iter()
        .find(|t| t.square == p)
        .unwrap();
    let install = scene
        .prepare_lock(
            open,
            &mut w,
            root,
            LockAction::InstallCode {
                item: code,
                code: 321,
            },
        )
        .map_err(anyhow::Error::msg)?;
    scene
        .apply_lock_mutation(install)
        .map_err(anyhow::Error::msg)?;
    let locked = scene
        .lock_targets(approach)
        .into_iter()
        .find(|t| t.square == p)
        .unwrap();
    anyhow::ensure!(locked.code == 321 && !locked.padlock);
    anyhow::ensure!(scene
        .prepare_lock(locked, &mut w, root, LockAction::RemoveCode(322))
        .is_err());
    let output =
        std::env::temp_dir().join(format!("deadoxide-lock-roundtrip-{}", std::process::id()));
    let result = (|| -> anyhow::Result<()> {
        scene
            .export_native_interactions(super::NativeInteractionExport {
                destination: output.clone(),
                player_inventory: None,
                player_update: None,
                containers: vec![],
            })
            .map_err(anyhow::Error::msg)?;
        drop(scene);
        let mut loaded = super::load_streaming(&game, Some(&output), 8283.5, 11667.5, 1, false)?;
        let t = loaded.lock_targets(p)[0];
        anyhow::ensure!(t.code == 321 && !t.padlock);
        let m = loaded
            .prepare_lock(t, &mut w, root, LockAction::RemoveCode(321))
            .map_err(anyhow::Error::msg)?;
        loaded.apply_lock_mutation(m).map_err(anyhow::Error::msg)?;
        anyhow::ensure!(loaded.lock_targets(p)[0].code == 0);
        Ok(())
    })();
    if output.exists() {
        fs::remove_dir_all(&output)?;
    }
    result
}
