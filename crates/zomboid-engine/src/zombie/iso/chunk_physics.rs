//! What the physics library is told of a chunk: zombie.iso.IsoChunk.updatePhysicsForLevel and calcPhysics.
use std::collections::HashMap;

use super::iso_chunk::IsoChunk;
use super::iso_grid_square::IsoGridSquare;
use super::iso_object::ObjectKind;
use super::sprite::iso_sprite_manager::IsoSpriteManager;
use super::sprite_details::iso_flag_type::IsoFlagType as F;
use super::sprite_details::iso_object_type::IsoObjectType as T;
use crate::zombie::core::physics::ragdoll_builder::RagdollPhysics;
use crate::zombie::core::tile_property_alias_map::TilePropertyAliasMap;

/// zombie.iso.IsoChunk.PhysicsShapes, by ordinal
pub const SOLID: i32 = 0;
pub const WALL_N: i32 = 1;
pub const WALL_W: i32 = 2;
pub const WALL_S: i32 = 3;
pub const WALL_E: i32 = 4;
pub const TREE: i32 = 5;
pub const FLOOR: i32 = 6;
pub const STAIRS_MIDDLE_NORTH: i32 = 7;
pub const STAIRS_MIDDLE_WEST: i32 = 8;
pub const SOLID_STAIRS: i32 = 9;
pub const FIRST_MESH: i32 = 10;

/// zombie.iso.IsoChunk.isPhysicsShapeExcludedBy
fn excluded_by(shape1: i32, shape2: i32) -> bool {
    match shape1 {
        SOLID => shape2 == SOLID_STAIRS,
        SOLID_STAIRS => shape2 == SOLID,
        TREE => shape2 == SOLID || shape2 == SOLID_STAIRS,
        _ => false,
    }
}

/// The `shapes` and `count` of calcPhysics
struct Shapes {
    shapes: [i32; 4],
    count: usize,
    too_many: bool,
}

impl Shapes {
    /// zombie.iso.IsoChunk.removeExcludedPhysicsShapes: the loop goes on after the removed one, over the old places
    fn remove_excluded(&mut self, shape: i32) {
        let mut i = 0;
        while i < self.count {
            if excluded_by(self.shapes[i], shape) {
                for j in i..self.count - 1 {
                    self.shapes[j] = self.shapes[j + 1];
                }
                self.shapes[self.count - 1] = -1;
                self.count -= 1;
            }
            i += 1;
        }
    }
    /// zombie.iso.IsoChunk.addPhysicsShape
    fn add(&mut self, shape: i32) {
        let known = &self.shapes[..self.count];
        if known.contains(&shape) || known.iter().any(|s| excluded_by(shape, *s)) {
            return;
        }
        self.remove_excluded(shape);
        if self.count == self.shapes.len() {
            // "Error: Too many physics objects on gridsquare"
            self.too_many = true;
            return;
        }
        self.shapes[self.count] = shape;
        self.count += 1;
    }
}

/// zombie.iso.IsoChunk.calcPhysics of a square. `meshes`: Bullet.physicsShapeNameToIndex. `delayed` is set when a
/// ragdoll lies in a doorway whose door is closed (`delayedPhysicsShapeSet`): the door comes later.
pub fn calc_physics(
    sq: &IsoGridSquare,
    sm: &IsoSpriteManager,
    alias: &TilePropertyAliasMap,
    meshes: &HashMap<String, i32>,
    ragdolls: Option<&RagdollPhysics>,
    delayed: &mut bool,
) -> [i32; 4] {
    let in_doorway = || ragdolls.is_some_and(|r| r.check_for_active_ragdoll(sq.x, sq.y));
    let mut s = Shapes {
        shapes: [-1; 4],
        count: 0,
        too_many: false,
    };
    let props = &sq.properties;
    if sq.z == 0 {
        let is_column = sq.objects.iter().any(|o| {
            let Some(sprite) = o.sprite.map(|r| sm.sprite(r)) else {
                return false;
            };
            let Some(name) = sprite.name.as_deref() else {
                return false;
            };
            !sprite.properties.has_str(alias, "PhysicsShape")
                && (name.contains("lighting_outdoor_")
                    || name == "recreational_sports_01_21"
                    || name == "recreational_sports_01_19"
                    || name == "recreational_sports_01_32")
                && sprite.properties.get(alias, "MoveType") != Some("WallObject")
        });
        if is_column {
            s.add(TREE);
        }
    }
    let solid_thumpable = sq.objects.iter().any(
        |o| matches!(&o.kind, ObjectKind::IsoThumpable(t) if o.special && t.block_all_the_square),
    );
    let stairs = sq.has_stairs();
    if stairs {
        if sq.has_type(T::stairsMN) {
            s.add(STAIRS_MIDDLE_NORTH);
        }
        if sq.has_type(T::stairsMW) {
            s.add(STAIRS_MIDDLE_WEST);
        }
    }
    if sq.has_type(T::isMoveAbleObject) {
        s.add(TREE);
    }
    if sq.has_type(T::tree) {
        let tree = props.get(alias, "tree");
        let wind_type = props.get(alias, "WindType");
        if tree.is_none() {
            s.add(TREE);
        }
        if tree.is_some_and(|t| t != "1" && (wind_type != Some("2") || t != "2")) {
            s.add(TREE);
        }
    } else if props.has(F::solid)
        || props.has(F::solidtrans)
        || props.has(F::blocksight)
        || stairs
        || solid_thumpable
    {
        s.add(if stairs { SOLID_STAIRS } else { SOLID });
    }
    if props.has(F::solidfloor) {
        s.add(FLOOR);
    }
    if props.has_str(alias, "CarSlowFactor") {
        return s.shapes;
    }
    if props.has(F::DoorWallW) && props.has(F::doorW) && !props.has(F::open) {
        if in_doorway() {
            *delayed = true;
        } else {
            s.add(WALL_W);
        }
    }
    if props.has(F::collideW) || props.has(F::windowW) {
        s.add(WALL_W);
    }
    if props.has(F::DoorWallN) && props.has(F::doorN) && !props.has(F::open) {
        if in_doorway() {
            *delayed = true;
        } else {
            s.add(WALL_N);
        }
    }
    if props.has(F::collideN) || props.has(F::windowN) {
        s.add(WALL_N);
    }
    match props.get(alias, "PhysicsShape") {
        Some("Solid") => s.add(SOLID),
        Some("WallN") => s.add(WALL_N),
        Some("WallW") => s.add(WALL_W),
        Some("WallS") => s.add(WALL_S),
        Some("WallE") => s.add(WALL_E),
        Some("Tree") => s.add(TREE),
        Some("Floor") => s.add(FLOOR),
        _ => {}
    }
    if let Some(shape) = props.get(alias, "PhysicsMesh") {
        let index = if shape.contains('.') {
            meshes.get(shape)
        } else {
            meshes.get(&format!("Base.{shape}"))
        };
        if let Some(index) = index {
            s.add(FIRST_MESH + index);
        }
    }
    s.shapes
}

/// zombie.iso.IsoChunk.updatePhysicsForLevel: the command Bullet.beginUpdateChunk .. endUpdateChunk make,
/// and whether the level has to be told again (`checkPhysicsLaterForActiveRagdoll`)
pub fn update_physics_for_level(
    chunk: &IsoChunk,
    z: i32,
    sm: &IsoSpriteManager,
    alias: &TilePropertyAliasMap,
    meshes: &HashMap<String, i32>,
    ragdolls: Option<&RagdollPhysics>,
) -> (Vec<u8>, bool) {
    let mut delayed = false;
    let mut cmd = vec![8u8];
    for v in [
        chunk.wx,
        chunk.wy,
        chunk.get_min_level(),
        chunk.get_max_level(),
        z,
    ] {
        cmd.extend((v as i16).to_le_bytes());
    }
    for y in 0..8 {
        for x in 0..8 {
            let shapes = chunk.get_grid_square(x, y, z).map_or([-1; 4], |sq| {
                calc_physics(sq, sm, alias, meshes, ragdolls, &mut delayed)
            });
            let known = shapes.iter().filter(|s| **s != -1);
            cmd.extend([x as u8, y as u8, known.clone().count() as u8]);
            cmd.extend(known.map(|s| (s + 1) as u8));
        }
    }
    cmd.extend([0xff, 0xff]);
    (cmd, delayed)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_solid_takes_the_place_of_a_tree_and_not_of_a_wall() {
        let mut s = Shapes {
            shapes: [-1; 4],
            count: 0,
            too_many: false,
        };
        s.add(TREE);
        s.add(WALL_N);
        s.add(SOLID);
        s.add(TREE);
        s.add(SOLID_STAIRS);
        assert_eq!((s.shapes, s.count), ([WALL_N, SOLID, -1, -1], 2));
    }
}
