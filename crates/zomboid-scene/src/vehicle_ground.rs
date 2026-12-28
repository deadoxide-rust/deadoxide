//! The scene's chunks as the ground of the session's vehicles (`zomboid_engine::zombie::lua::vehicles::Ground`): the
//! host lends its `SceneState` for the length of the session's frame.
use std::cell::RefCell;

use zomboid_engine::zombie::audio::footstep::road_material;
use zomboid_engine::zombie::audio::meta_sounds::get_nearest_building;
use zomboid_engine::zombie::inventory::inventory_item::ItemKind;
use zomboid_engine::zombie::inventory::item_container::ItemContainer;
use zomboid_engine::zombie::iso::iso_grid_square::GetSquare;
use zomboid_engine::zombie::iso::iso_object::{IsoObject, ObjectKind};
use zomboid_engine::zombie::iso::sprite::iso_sprite::IsoSprite;
use zomboid_engine::zombie::iso::sprite_details::iso_flag_type::IsoFlagType as F;
use zomboid_engine::zombie::iso::sprite_details::iso_object_type::IsoObjectType as T;
use zomboid_engine::zombie::lua::vehicles::{
    Ground, GroundSquare, HitObject, NearBuilding, SquareContainer,
};
use zomboid_engine::zombie::pathfind::line_clear_collide_main::is_not_clear_old;

use crate::scene::SceneState;

/// The lent scene; without one nothing is loaded.
#[derive(Default)]
pub struct SceneGround(pub RefCell<Option<SceneState>>);

fn sprite_of<'a>(st: &'a SceneState, o: &IsoObject) -> Option<&'a IsoSprite> {
    o.sprite.map(|s| st.world.sprites.sprite(s))
}

/// Integer.parseInt of a tile property
fn number(st: &SceneState, sprite: &IsoSprite, name: &str) -> Option<i32> {
    let text = sprite.properties.get(&st.world.alias, name)?;
    zomboid_engine::java::parse_int(text)
}

fn hit_object(st: &SceneState, at: (i32, i32, i32), index: usize, o: &IsoObject) -> HitObject {
    let mut h = HitObject {
        square: at,
        index,
        minimum_car_speed_dmg: 150,
        window: matches!(o.kind, ObjectKind::IsoWindow(_)),
        tree_size: match &o.kind {
            ObjectKind::IsoTree(t) => Some(t.size),
            _ => None,
        },
        ..HitObject::default()
    };
    let Some(s) = sprite_of(st, o) else {
        return h;
    };
    let alias = &st.world.alias;
    h.sprite.clone_from(&s.name);
    h.car_slow_factor = number(st, s, "CarSlowFactor");
    h.hit_by_car = s.properties.has_str(alias, "HitByCar");
    if let Some(speed) = number(st, s, "MinimumCarSpeedDmg") {
        h.minimum_car_speed_dmg = speed;
    }
    let tileset = s.tileset_name.as_deref().unwrap_or_default();
    // IsoObject.isBush
    h.bush = tileset == "f_bushes_1" || s.properties.get(alias, "Bush").is_some();
    h.plant = ["d_generic_1", "d_plants_1"]
        .iter()
        .any(|t| tileset.eq_ignore_ascii_case(t));
    h
}

/// The full types of the items, those inside the bags too (`getFirstTagRecurse` looks there)
fn item_types(c: &ItemContainer, out: &mut Vec<String>) {
    for i in &c.items {
        out.push(i.full_type.clone());
        if let ItemKind::Container(bag) = &i.kind {
            item_types(&bag.container, out);
        }
    }
}

impl Ground for SceneGround {
    fn square(&self, x: i32, y: i32, z: i32) -> Option<GroundSquare> {
        let st = self.0.borrow();
        let st = st.as_ref()?;
        let sq = st.get_grid_square(x, y, z)?;
        let floor = sq.get_floor(&st.world.sprites).map(|i| &sq.objects[i]);
        let grid = &st.world.meta_grid;
        let room = sq.room.and_then(|r| grid.iso_rooms.get(r));
        let name = room.and_then(|r| grid.room_defs.get(r.def.0 as usize));
        Some(GroundSquare {
            has_floor: floor.is_some(),
            floor: floor.and_then(|o| sprite_of(st, o)?.name.clone()),
            garage: name.is_some_and(|d| d.name.contains("garagestorage")),
            in_room: room.is_some(),
            room: name.map(|d| d.name.clone()),
            solid: sq.has(F::solid),
            solid_trans: sq.has(F::solidtrans),
            tree: sq.has_type(T::tree),
            water: floor
                .and_then(|o| {
                    sprite_of(st, o)?
                        .properties
                        .get(&st.world.alias, "FloorMaterial")
                })
                .is_some_and(|m| m == "Water"),
            outside: sq.has(F::exterior),
            free: sq.is_free(false, false),
        })
    }
    fn has_square(&self, x: i32, y: i32, z: i32) -> bool {
        let st = self.0.borrow();
        st.as_ref()
            .is_some_and(|st| st.get_grid_square(x, y, z).is_some())
    }
    fn zone_type(&self, x: i32, y: i32, z: i32) -> Option<String> {
        let st = self.0.borrow();
        let found = st.as_ref()?.world.meta_grid.zone_type_at(x, y, z);
        found.map(str::to_string)
    }
    fn zones(&self, x: i32, y: i32) -> Vec<(String, Option<String>)> {
        let mut st = self.0.borrow_mut();
        let Some(st) = st.as_mut() else {
            return Vec::new();
        };
        let grid = &mut st.world.meta_grid;
        let found = grid.get_zones_at(x, y, 0);
        let zones = found.iter().map(|r| &grid.zones[r.0 as usize]);
        zones
            .map(|z| (z.type_.clone().unwrap_or_default(), z.name.clone()))
            .collect()
    }
    /// zombie.iso.IsoMetaGrid.getVehicleZoneAt
    fn vehicle_zone_name(&self, x: i32, y: i32, z: i32) -> Option<String> {
        let mut st = self.0.borrow_mut();
        let grid = &mut st.as_mut()?.world.meta_grid;
        let cell = grid.get_cell_data(x.div_euclid(256), y.div_euclid(256))?;
        for r in cell.vehicle_zones.clone() {
            let zone = &mut grid.vehicle_zones[r.0 as usize].zone;
            if zone.contains(x, y, z) {
                return zone.name.clone();
            }
        }
        None
    }
    /// AmbientStreamManager.getNearestBuilding, and the choices of BuildingDef.getFreeSquareInRoom
    fn nearest_building(&self, x: f32, y: f32) -> Option<NearBuilding> {
        let st = self.0.borrow();
        let st = st.as_ref()?;
        let grid = &st.world.meta_grid;
        let b = grid.building(get_nearest_building(grid, x, y)?);
        let mut free_squares = 0;
        for room in &b.rooms {
            let def = &grid.room_defs[room.0 as usize];
            for r in &def.rects {
                for x in r.x..r.x + r.w {
                    for y in r.y..r.y + r.h {
                        let sq = st.get_grid_square(x, y, def.level);
                        free_squares += i32::from(sq.is_some_and(|s| s.is_free(false, false)));
                    }
                }
            }
        }
        Some(NearBuilding {
            key_id: b.key_id,
            free_squares,
        })
    }
    fn is_valid_chunk(&self, wx: i32, wy: i32) -> bool {
        let st = self.0.borrow();
        st.as_ref()
            .is_some_and(|s| s.world.meta_grid.is_valid_chunk(wx, wy))
    }
    fn hit_objects(&self, at: (i32, i32, i32), out: &mut Vec<HitObject>) {
        let st = self.0.borrow();
        let Some(st) = st.as_ref() else {
            return;
        };
        let Some(sq) = st.get_grid_square(at.0, at.1, at.2) else {
            return;
        };
        let collides = sq.has(F::collideN) || sq.has(F::collideW);
        for (i, o) in sq.objects.iter().enumerate() {
            if !matches!(o.kind, ObjectKind::IsoWorldInventoryObject) {
                let h = hit_object(st, at, i, o);
                out.push(HitObject {
                    square_collides: collides,
                    ..h
                });
            }
        }
    }
    fn containers(&self, at: (i32, i32, i32), out: &mut Vec<SquareContainer>) {
        let st = self.0.borrow();
        let sq = st
            .as_ref()
            .and_then(|s| s.get_grid_square(at.0, at.1, at.2));
        for (index, o) in sq.iter().flat_map(|s| s.objects.iter().enumerate()) {
            let saved = o.save.as_ref().and_then(|v| v.containers.first());
            if let Some(c) = saved {
                let mut items = Vec::new();
                item_types(c, &mut items);
                out.push(SquareContainer {
                    index,
                    kind: c.r#type.clone(),
                    looted: c.has_been_looted,
                    items,
                });
            } else if let Some(c) = o.containers.first() {
                out.push(SquareContainer {
                    index,
                    kind: c.type_name.clone(),
                    ..SquareContainer::default()
                });
            }
        }
    }
    fn road_material(&self, x: i32, y: i32, z: i32) -> f32 {
        let st = self.0.borrow();
        let square = st
            .as_ref()
            .and_then(|s| Some((s, s.get_grid_square(x, y, z)?)));
        square.map_or(0.0, |(s, sq)| {
            let snow = s.grid_square_is_snow((x, y, z));
            road_material(sq, snow, s.puddles_in_ground((x, y, z)), &s.world.sprites) as f32
        })
    }
    fn line_clear_collide(
        &self,
        from: [f32; 2],
        to: [f32; 2],
        z: i32,
        flags: i32,
    ) -> Result<bool, String> {
        let st = self.0.borrow();
        let Some(st) = st.as_ref() else {
            return Ok(false);
        };
        let alias = &st.world.alias;
        is_not_clear_old(st, alias, from[0], from[1], to[0], to[1], z, flags)
    }
}
