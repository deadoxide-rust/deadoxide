//! Read-only discovery of previously explored, saved furniture containers.
//! ISInventoryPage.refreshBackpacks:1667-1681,1729-1756 (42.21).
//! Adjacent squares are intentionally excluded until IsoGridSquare.canReachTo
//! (Java:939-962) is fully ported; collision/LOS is not an equivalent test.
use crate::scene::Scene;
use zomboid_engine::zombie::iso::chunk_save::ClassSave;
use zomboid_engine::zombie::iso::iso_grid_square::{GetSquare, IsoGridSquare};
use zomboid_engine::zombie::iso::iso_object::{IsoObject, ObjectKind};

/// Stable across chunk vector reordering, eviction/reload and stream snapshots
/// with unchanged square objects. Not an identity across object insertion,
/// deletion or replacement on this square.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct WorldContainerKey {
    pub square: (i32, i32, i32),
    pub object_ordinal: usize,
    pub container_ordinal: usize,
}

/// Exact saved container bytes (ItemContainer.load: type through capacity).
/// A later importer must validate item classes and registry IDs from these
/// bytes, not assume that the save DTO contains every serialized item.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SavedWorldContainer {
    pub key: WorldContainerKey,
    pub type_name: String,
    pub capacity: i32,
    pub raw: Vec<u8>,
    /// Number and order of objects must still match when the container is exported.
    pub square_identity: Vec<(String, Option<i32>)>,
}

#[derive(Clone, Debug)]
pub struct NativeContainerEdit {
    pub source: SavedWorldContainer,
    pub replacement: Vec<u8>,
}

/// Saved `IsoWorldInventoryObject` item lying on the ground within reach.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SavedWorldFloorItem {
    pub key: WorldContainerKey,
    pub raw_item: Vec<u8>,
}

/// Deliberately allowlist ordinary non-temperature storage types observed in
/// media/tile_definitions/newtiledefinitions.tiles.txt. Unknown/modded types and appliances,
/// special racks, ground, corpses, vending etc. are excluded for native export.
fn ordinary_storage_type(name: &str) -> bool {
    matches!(
        name,
        "counter"
            | "shelves"
            | "overhead"
            | "desk"
            | "wardrobe"
            | "dresser"
            | "locker"
            | "metal_shelves"
            | "medicine"
            | "crate"
            | "sidetable"
            | "toolcabinet"
            | "militarycrate"
            | "militarylocker"
            | "filingcabinet"
            | "dishescabinet"
            | "cardboardbox"
            | "smallbox"
            | "smallcrate"
    )
}

/// Extended furniture/appliance storage types permitted only for read-only
/// inspection (never used when `--native-export` is active).
fn readonly_storage_type(name: &str) -> bool {
    ordinary_storage_type(name)
        || matches!(
            name,
            "fridge"
                | "freezer"
                | "bin"
                | "stove"
                | "microwave"
                | "clothingdryer"
                | "clothingwasher"
                | "barbecue"
                | "fireplace"
                | "officedrawers"
                | "postbox"
                | "cashregister"
                | "displaycase"
                | "icecream"
                | "mannequin"
                | "logs"
                | "vendingsnack"
                | "vendingpop"
                | "vendingGt"
                | "shelvesmag"
                | "bookshelf"
                | "garagestorage"
                | "all"
                | "inventoryfemale"
                | "inventorymale"
                | "TruckBed"
                | "TruckBedOpen"
                | "GloveBox"
                | "SeatFrontLeft"
                | "SeatFrontRight"
                | "SeatRearLeft"
                | "SeatRearRight"
                | "SeatMiddleLeft"
                | "SeatMiddleRight"
                | "TrailerTrunk"
                | "TrailerAnimalFood"
                | "TrailerAnimalEggs"
        )
}

pub(crate) fn square_identity(
    square: &IsoGridSquare,
    sprites: &zomboid_engine::zombie::iso::sprite::iso_sprite_manager::IsoSpriteManager,
) -> Vec<(String, Option<i32>)> {
    square
        .objects
        .iter()
        .map(|o| {
            (
                o.kind.class_name().to_owned(),
                o.sprite.map(|r| sprites.sprite(r).id),
            )
        })
        .collect()
}

fn discover_square(
    square: &IsoGridSquare,
    keys: &[i32],
    sprites: &zomboid_engine::zombie::iso::sprite::iso_sprite_manager::IsoSpriteManager,
    parent_allowed: impl Fn(&IsoObject) -> bool,
) -> Vec<SavedWorldContainer> {
    let mut result = Vec::new();
    for (object_ordinal, object) in square.objects.iter().enumerate() {
        // IsoObject.save is None for map-generated objects. Generic class only;
        // reject special entity/lock/water/mod state instead of guessing.
        let Some(save) = object.save.as_deref() else {
            continue;
        };
        let supported_parent = match &object.kind {
            ObjectKind::IsoObject => !object.special && save.key_id == -1,
            ObjectKind::IsoThumpable(t) => {
                t.is_container && !t.is_door && !t.is_locked_to_character(keys)
            }
            _ => false,
        };
        if !supported_parent
            || !matches!(&save.class, ClassSave::None)
            || save.uses_external_water_source
            || save.moved_thumpable
            || !save.components.is_empty()
            || save.mod_data.is_some()
            || !parent_allowed(object)
        {
            continue;
        }
        for (container_ordinal, c) in save.containers.iter().enumerate() {
            if !c.explored
                || c.raw.is_empty()
                || c.capacity < 0
                || !ordinary_storage_type(&c.r#type)
            {
                continue;
            }
            result.push(SavedWorldContainer {
                key: WorldContainerKey {
                    square: (square.x, square.y, square.z),
                    object_ordinal,
                    container_ordinal,
                },
                type_name: c.r#type.clone(),
                capacity: c.capacity,
                raw: c.raw.clone(),
                square_identity: square_identity(square, sprites),
            });
        }
    }
    result
}

impl Scene {
    /// Only the player's actual current square, not an arbitrary selected
    /// neighbour. No exploration, loot generation, raw save mutation, or
    /// off-window/parked-chunk access. Caller supplies current resolved square.
    pub fn explored_world_containers(&self, square: (i32, i32, i32)) -> Vec<SavedWorldContainer> {
        self.explored_world_containers_with_keys(square, &[])
    }
    pub fn explored_world_containers_with_keys(
        &self,
        square: (i32, i32, i32),
        keys: &[i32],
    ) -> Vec<SavedWorldContainer> {
        let Some(state) = self.state.as_ref() else {
            return Vec::new();
        };
        let Some(sq) = state.get_grid_square(square.0, square.1, square.2) else {
            return Vec::new();
        };
        discover_square(sq, keys, &state.world.sprites, |object| {
            let Some(sprite) = object.sprite else {
                return false;
            };
            let p = &state.world.sprites.sprite(sprite).properties;
            let alias = &state.world.alias;
            // Require actual furniture container definition and reject
            // ItemContainer.isItemAllowed special parent restrictions:
            // Toaster, Coffee/Espresso groups, custom filters, temperature.
            (matches!(&object.kind,ObjectKind::IsoThumpable(t) if t.is_container)
                || p.get(alias, "container").is_some_and(ordinary_storage_type))
                && !matches!(p.get(alias, "CustomName"), Some("Toaster"))
                && !matches!(p.get(alias, "GroupName"), Some("Coffee" | "Espresso"))
                && ![
                    "OnlyAcceptCategory",
                    "AcceptItemFunction",
                    "CustomTemperature",
                ]
                .iter()
                .any(|name| p.has_str(alias, name))
        })
    }

    /// Exact `IsoGridSquare.canReachTo` reachability between two squares on the scene.
    pub fn can_reach_square(&self, from: (i32, i32, i32), to: (i32, i32, i32)) -> bool {
        let Some(state) = self.state.as_ref() else {
            return false;
        };
        let (Some(a), Some(b)) = (
            state.get_grid_square(from.0, from.1, from.2),
            state.get_grid_square(to.0, to.1, to.2),
        ) else {
            return false;
        };
        a.can_reach_to(b, &state.world.sprites, state)
    }

    /// Discover explored saved containers on `square` and all reachable 3×3
    /// neighbors (`IsoGridSquare.canReachTo`, Java `ISInventoryPage.refreshBackpacks`).
    /// When `include_readonly_appliances` is true (non-export sessions), appliances
    /// like `fridge`/`freezer`/`bin`/`stove` are also discovered for read-only display.
    pub fn reachable_world_containers_with_keys(
        &self,
        square: (i32, i32, i32),
        keys: &[i32],
        include_readonly_appliances: bool,
    ) -> Vec<SavedWorldContainer> {
        const NEIGHBORS: [(i32, i32); 9] = [
            (0, 0),
            (-1, 0),
            (1, 0),
            (0, -1),
            (0, 1),
            (-1, -1),
            (1, -1),
            (-1, 1),
            (1, 1),
        ];
        let Some(state) = self.state.as_ref() else {
            return Vec::new();
        };
        let mut out = Vec::new();
        for (dx, dy) in NEIGHBORS {
            let sq_pos = (square.0 + dx, square.1 + dy, square.2);
            if !self.can_reach_square(square, sq_pos) {
                continue;
            }
            if !include_readonly_appliances {
                out.extend(self.explored_world_containers_with_keys(sq_pos, keys));
                continue;
            }
            let Some(sq) = state.get_grid_square(sq_pos.0, sq_pos.1, sq_pos.2) else {
                continue;
            };
            for (object_ordinal, object) in sq.objects.iter().enumerate() {
                let Some(save) = object.save.as_deref() else {
                    continue;
                };
                let supported_parent = match &object.kind {
                    ObjectKind::IsoObject
                    | ObjectKind::IsoStove
                    | ObjectKind::IsoBarbecue { .. }
                    | ObjectKind::IsoFireplace => save.key_id == -1,
                    ObjectKind::IsoThumpable(t) => {
                        t.is_container && !t.is_door && !t.is_locked_to_character(keys)
                    }
                    _ => false,
                };
                if !supported_parent {
                    continue;
                }
                for (container_ordinal, c) in save.containers.iter().enumerate() {
                    if !c.explored
                        || c.raw.is_empty()
                        || c.capacity < 0
                        || !readonly_storage_type(&c.r#type)
                    {
                        continue;
                    }
                    out.push(SavedWorldContainer {
                        key: WorldContainerKey {
                            square: (sq.x, sq.y, sq.z),
                            object_ordinal,
                            container_ordinal,
                        },
                        type_name: c.r#type.clone(),
                        capacity: c.capacity,
                        raw: c.raw.clone(),
                        square_identity: square_identity(sq, &state.world.sprites),
                    });
                }
            }
            if let Some(sq_save) = sq.save.as_deref() {
                for (body_idx, body) in sq_save.static_moving_objects.iter().enumerate() {
                    let Some(c) = body.container.as_ref() else {
                        continue;
                    };
                    if c.raw.is_empty() || c.capacity < 0 || !readonly_storage_type(&c.r#type) {
                        continue;
                    }
                    out.push(SavedWorldContainer {
                        key: WorldContainerKey {
                            square: (sq.x, sq.y, sq.z),
                            object_ordinal: usize::MAX - body_idx,
                            container_ordinal: 0,
                        },
                        type_name: c.r#type.clone(),
                        capacity: c.capacity,
                        raw: c.raw.clone(),
                        square_identity: square_identity(sq, &state.world.sprites),
                    });
                }
            }
        }
        if include_readonly_appliances {
            for (veh_idx, (_veh_id, veh)) in state.vehicles.iter().enumerate() {
                let vx = veh.moving.x;
                let vy = veh.moving.y;
                let vz = veh.moving.z.floor() as i32;
                if vz != square.2
                    || (vx - square.0 as f32).abs() > 3.5
                    || (vy - square.1 as f32).abs() > 3.5
                {
                    continue;
                }
                for (part_idx, part) in veh.parts.parts.iter().enumerate() {
                    let Some(c) = part.container.as_ref() else {
                        continue;
                    };
                    if c.raw.is_empty() || c.capacity < 0 {
                        continue;
                    }
                    out.push(SavedWorldContainer {
                        key: WorldContainerKey {
                            square: (vx.floor() as i32, vy.floor() as i32, vz),
                            object_ordinal: usize::MAX.saturating_sub(10_000 + veh_idx),
                            container_ordinal: part_idx,
                        },
                        type_name: c.r#type.clone(),
                        capacity: c.capacity,
                        raw: c.raw.clone(),
                        square_identity: Vec::new(),
                    });
                }
            }
        }
        out
    }

    /// Discover saved `IsoWorldInventoryObject` items lying on the floor on `square`
    /// and its reachable 3×3 neighbors (`IsoGridSquare.canReachTo`).
    pub fn reachable_floor_items(&self, square: (i32, i32, i32)) -> Vec<SavedWorldFloorItem> {
        const NEIGHBORS: [(i32, i32); 9] = [
            (0, 0),
            (-1, 0),
            (1, 0),
            (0, -1),
            (0, 1),
            (-1, -1),
            (1, -1),
            (-1, 1),
            (1, 1),
        ];
        let Some(state) = self.state.as_ref() else {
            return Vec::new();
        };
        let mut out = Vec::new();
        for (dx, dy) in NEIGHBORS {
            let sq_pos = (square.0 + dx, square.1 + dy, square.2);
            if !self.can_reach_square(square, sq_pos) {
                continue;
            }
            let Some(sq) = state.get_grid_square(sq_pos.0, sq_pos.1, sq_pos.2) else {
                continue;
            };
            for (object_ordinal, object) in sq.objects.iter().enumerate() {
                if !matches!(object.kind, ObjectKind::IsoWorldInventoryObject) {
                    continue;
                }
                let Some(save) = object.save.as_deref() else {
                    continue;
                };
                if let ClassSave::WorldInventory(w) = &save.class {
                    if !w.raw_item.is_empty() {
                        out.push(SavedWorldFloorItem {
                            key: WorldContainerKey {
                                square: (sq.x, sq.y, sq.z),
                                object_ordinal,
                                container_ordinal: 0,
                            },
                            raw_item: w.raw_item.clone(),
                        });
                    }
                }
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use zomboid_engine::zombie::inventory::item_container::ItemContainer;
    use zomboid_engine::zombie::iso::chunk_save::ObjectSave;

    fn container(kind: &str, explored: bool, raw: Vec<u8>) -> ItemContainer {
        ItemContainer {
            r#type: kind.into(),
            explored,
            raw,
            capacity: 20,
            ..Default::default()
        }
    }
    fn object(containers: Vec<ItemContainer>) -> IsoObject {
        let mut o = IsoObject::new(ObjectKind::IsoObject, None);
        o.save = Some(Box::new(ObjectSave {
            containers,
            ..Default::default()
        }));
        o
    }

    #[test]
    fn saved_constructed_container_lock_admission() {
        use zomboid_engine::zombie::iso::iso_object::IsoThumpable;
        let mut square = IsoGridSquare::new(1, 2, 0);
        let mut o = object(vec![container("crate", true, vec![1, 2])]);
        o.special = true;
        o.kind = ObjectKind::IsoThumpable(Box::new(IsoThumpable {
            is_container: true,
            locked_by_padlock: true,
            key_id: 37,
            ..Default::default()
        }));
        square.objects.push(o);
        assert!(discover_square(&square, &[], &Default::default(), |_| true).is_empty());
        assert!(discover_square(&square, &[38], &Default::default(), |_| true).is_empty());
        assert_eq!(
            discover_square(&square, &[37], &Default::default(), |_| true).len(),
            1
        );
        let ObjectKind::IsoThumpable(t) = &mut square.objects[0].kind else {
            unreachable!()
        };
        t.locked_by_code = 1234;
        assert!(discover_square(&square, &[37], &Default::default(), |_| true).is_empty());
    }

    #[test]
    fn saved_explored_ordinary_storage_only_and_stable_unfiltered_ordinals() {
        let mut square = IsoGridSquare::new(-9, 23, 2);
        square
            .objects
            .push(IsoObject::new(ObjectKind::IsoObject, None));
        square.objects.push(object(vec![
            container("crate", false, vec![1]),
            container("fridge", true, vec![2]),
            container("counter", true, vec![]),
            container("dresser", true, vec![3, 4]),
        ]));
        let mut locked = object(vec![container("crate", true, vec![5])]);
        locked.save.as_mut().unwrap().key_id = 7;
        square.objects.push(locked);
        let mut appliance = object(vec![container("crate", true, vec![6])]);
        appliance.kind = ObjectKind::IsoStove;
        square.objects.push(appliance);
        let before = square.clone();
        let found = discover_square(&square, &[], &Default::default(), |_| true);
        assert_eq!(
            found,
            vec![SavedWorldContainer {
                key: WorldContainerKey {
                    square: (-9, 23, 2),
                    object_ordinal: 1,
                    container_ordinal: 3
                },
                type_name: "dresser".into(),
                capacity: 20,
                raw: vec![3, 4],
                square_identity: square_identity(&square, &Default::default()),
            }]
        );
        assert_eq!(
            discover_square(&square.clone(), &[], &Default::default(), |_| true),
            found
        );
        assert_eq!(square, before);
        assert!(discover_square(&square, &[], &Default::default(), |_| false).is_empty());
    }

    #[test]
    fn corpse_container_type_admitted_only_in_readonly_mode() {
        assert!(!ordinary_storage_type("inventoryfemale"));
        assert!(!ordinary_storage_type("inventorymale"));
        assert!(readonly_storage_type("inventoryfemale"));
        assert!(readonly_storage_type("inventorymale"));
        assert!(!ordinary_storage_type("TruckBed"));
        assert!(!ordinary_storage_type("GloveBox"));
        assert!(readonly_storage_type("TruckBed"));
        assert!(readonly_storage_type("GloveBox"));
        assert!(readonly_storage_type("SeatFrontLeft"));
    }
}
