//! Whether an object of the map has electricity, as Lua asks it (zombie.inventory.ItemContainer.isPowered,
//! zombie.iso.IsoObject.checkObjectPowered). The answer is worked out at each call; the original keeps one per tick.
//! NOT PORTED: the NoPower zones (the vanilla maps have none), street lights
//! and fuel pumps.
use super::exposed_doors::{on, room_index, with_room};
use super::exposed_methods::npe;
use super::exposed_player::{with_tables, MapObjectObject};
use super::exposer::{Fail, JavaStatics};
use super::item_place::not_ported;
use crate::zombie::iso::iso_grid_square::GetSquare;
use crate::zombie::iso::iso_object::IsoObject;
use crate::zombie::iso::sprite_details::iso_flag_type::IsoFlagType;

type At = (i32, i32, i32);

/// zombie.iso.IsoObject.checkObjectPowered
pub(super) fn check_object_powered(s: &JavaStatics, m: &MapObjectObject) -> Result<bool, Fail> {
    if on(s, m, |_, o, _, _| {
        Ok(o.save.as_ref().is_some_and(|v| v.unplugged))
    })? {
        return Ok(false);
    }
    is_object_powered(s, m, true)
}

/// zombie.inventory.ItemContainer.isObjectPowered: the object's square, or any square with another object of its
/// sprite grid
pub(super) fn is_object_powered(
    s: &JavaStatics,
    m: &MapObjectObject,
    include_generators: bool,
) -> Result<bool, Fail> {
    let squares = on(s, m, |_, o, g, t| {
        let sprite = |o: &IsoObject| o.sprite.map(|r| (r, t.sprites.sprite(r)));
        let special = |o: &IsoObject| {
            sprite(o).is_some_and(|(_, v)| {
                ["streetlight", "fuelAmount"]
                    .iter()
                    .any(|p| v.properties.has_str(&t.alias, p))
            })
        };
        let grid_of = |o: &IsoObject| sprite(o).and_then(|(_, v)| v.sprite_grid);
        let mut found = Vec::new();
        let mut of_special = special(o);
        // IsoObject.getSpriteGridObjects
        if let (Some(r), Some(grid_ref)) = (o.sprite, grid_of(o)) {
            let grid = t.sprites.grid(grid_ref);
            let x0 = m.at.0 - grid.get_sprite_grid_pos_x(r);
            let y0 = m.at.1 - grid.get_sprite_grid_pos_y(r);
            let z0 = m.at.2 - grid.get_sprite_grid_pos_z(r);
            for z in z0..z0 + grid.get_levels() {
                for y in y0..y0 + grid.get_height() {
                    for x in x0..x0 + grid.get_width() {
                        let Some(q) = g.get_grid_square(x, y, z) else {
                            continue;
                        };
                        for other in &q.objects {
                            if !std::ptr::eq(other, o) && grid_of(other) == Some(grid_ref) {
                                of_special |= special(other);
                                found.push((x, y, z));
                            }
                        }
                    }
                }
            }
        }
        if of_special {
            return Err(not_ported(
                "ItemContainer.isObjectPowered of a street light or a fuel pump",
            ));
        }
        if found.is_empty() {
            found.push(m.at);
        }
        Ok(found)
    })?;
    for at in squares {
        if is_square_powered(s, at)? || (include_generators && have_electricity(s, at)?) {
            return Ok(true);
        }
    }
    Ok(false)
}

/// zombie.iso.IsoGridSquare.haveElectricity: a generator's
pub(super) fn have_electricity(s: &JavaStatics, at: At) -> Result<bool, Fail> {
    let grid = s.state.world_grid.borrow().clone().ok_or_else(npe)?;
    let range = super::generator::range(s)?;
    let powered = grid
        .borrow_mut()
        .chunk_mut(at.0, at.1)
        .is_some_and(|c| c.is_generator_powering_square(at, range));
    if !powered || super::generator::allow_exterior(s)? {
        return Ok(powered);
    }
    with_tables(s, |g, _| {
        let q = g.get_grid_square(at.0, at.1, at.2);
        Ok(!q.is_some_and(|q| q.has(IsoFlagType::exterior)))
    })
}

/// zombie.inventory.ItemContainer.isSquarePowered: grid power, in a room or next to one
fn is_square_powered(s: &JavaStatics, (x, y, z): At) -> Result<bool, Fail> {
    let grid = s.state.world_grid.borrow().clone().ok_or_else(npe)?;
    // SandboxOptions.doesPowerGridExist
    if !grid.borrow().power_grid_exists {
        return Ok(false);
    }
    let (own, near) = with_tables(s, |g, _| {
        let room = |x, y| g.get_grid_square(x, y, z).and_then(room_index);
        let near = [(0, -1), (0, 1), (-1, 0), (1, 0)];
        Ok((
            room(x, y),
            near.iter().any(|(dx, dy)| room(x + dx, y + dy).is_some()),
        ))
    })?;
    match own {
        // IsoGridSquare.isNoPower: isDerelict, isUserDefinedRoom
        Some(r) => with_room(s, r, |r| !r.no_power),
        None => Ok(near),
    }
}
