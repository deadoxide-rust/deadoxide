//! The light a vehicle throws on the world: the torches of its headlights (zombie.characters.IsoGameCharacter.TorchInfo
//! over zombie.vehicles.VehicleLight) and the four lamps of the lightbar (zombie.vehicles.BaseVehicle.updateWorldLights).
use std::cell::Cell;

use super::vehicle::VehicleObject;
use super::Cx;
use crate::org::joml::vector3f::Vector3f;
use crate::zombie::core::math::pz_math::fastfloor;
use crate::zombie::iso::lighting_colour::Torch;
use crate::zombie::iso::lighting_lights::{Lamp, MovingLights};
use crate::zombie::iso::lighting_native::LEVEL_OFFSET;
use crate::zombie::lua::exposed_methods::npe;
use crate::zombie::lua::exposer::Fail;

/// One side of the lightbar
pub struct SideLamps {
    /// `leftLight1` and `leftLight2` (or the right ones)
    lamps: [Cell<Lamp>; 2],
    /// `leftLightIndex`: 1 or 2 is the lamp in the cell's lampposts, -1 none
    index: Cell<i32>,
}

impl SideLamps {
    fn new(rgb: [f32; 3]) -> Self {
        let lamp = Lamp {
            x: 0,
            y: 0,
            z: 0,
            rgb,
            radius: 8,
            active: true,
        };
        SideLamps {
            lamps: [Cell::new(lamp), Cell::new(lamp)],
            index: Cell::new(-1),
        }
    }

    fn set_colour(&self, rgb: [f32; 3]) {
        for l in &self.lamps {
            l.set(Lamp { rgb, ..l.get() });
        }
    }

    /// The lamp that is in the cell's lampposts
    fn lit(&self) -> Option<Lamp> {
        let i = usize::try_from(self.index.get() - 1).ok()?;
        self.lamps.get(i).map(Cell::get)
    }
}

/// `leftLight1`, `leftLight2`, `rightLight1`, `rightLight2`
pub struct LightbarLamps {
    left: SideLamps,
    right: SideLamps,
}

impl Default for LightbarLamps {
    fn default() -> Self {
        LightbarLamps {
            left: SideLamps::new([0.0, 0.0, 1.0]),
            right: SideLamps::new([1.0, 0.0, 0.0]),
        }
    }
}

impl VehicleObject {
    /// zombie.vehicles.BaseVehicle.createParts, after the parts: the script's colours of the lightbar
    pub(super) fn colour_world_lights(&self) -> Result<(), Fail> {
        let script = self.need_script()?;
        if let (true, Some(right), Some(left)) = (
            self.has_lightbar(),
            script.right_siren_col,
            script.left_siren_col,
        ) {
            self.lightbar_lamps
                .left
                .set_colour([left.r, left.g, left.b]);
            let rgb = [right.r, right.g, right.b];
            self.lightbar_lamps.right.set_colour(rgb);
        }
        Ok(())
    }

    /// zombie.vehicles.BaseVehicle.updateWorldLights
    pub(super) fn update_world_lights(&self, cx: &mut Cx) -> Result<(), Fail> {
        if !self.need_script()?.lightbar.enable
            || self.lightbar_lights_mode.get() == 0
            || self.get_battery_charge(cx)? <= 0.0
        {
            self.remove_world_lights();
            return Ok(());
        }
        let (side, x) = match self.lightbar_light(cx.world().now_ms.get()) {
            0 => {
                self.remove_world_lights();
                return Ok(());
            }
            1 => (&self.lightbar_lamps.left, 0.4),
            _ => (&self.lightbar_lamps.right, -0.4),
        };
        let pos = self.get_world_pos(cx, Vector3f::new(x, 0.0, 0.0));
        let at = (fastfloor(pos.x), fastfloor(pos.y), fastfloor(self.xyz().2));
        if side.lit().is_some_and(|l| (l.x, l.y, l.z) == at) {
            return Ok(());
        }
        let old = side.index.get();
        self.remove_world_lights();
        let i = if old == 1 { 2 } else { 1 };
        side.index.set(i);
        let lamp = &side.lamps[usize::from(i == 2)];
        lamp.set(Lamp {
            x: at.0,
            y: at.1,
            z: at.2,
            radius: 8,
            ..lamp.get()
        });
        Ok(())
    }

    /// zombie.vehicles.BaseVehicle.removeWorldLights
    pub(super) fn remove_world_lights(&self) {
        self.lightbar_lamps.left.index.set(-1);
        self.lightbar_lamps.right.index.set(-1);
    }

    /// What zombie.iso.LightingJNI.checkLights takes from the vehicle: the lampposts of its lightbar and, by TorchInfo.set,
    /// a torch for each of its lights that is on.
    pub fn world_lights(&self, cx: &Cx, out: &mut MovingLights) -> Result<(), Fail> {
        let lamps = &self.lightbar_lamps;
        out.lamps.extend(lamps.left.lit());
        out.lamps.extend(lamps.right.lit());
        let vehicle_id = i32::from(self.vehicle_id.get());
        if vehicle_id == -1 {
            return Ok(());
        }
        for (i, part) in self.lights.borrow().iter().enumerate() {
            let Some(light) = part.light.get().filter(|l| l.active) else {
                continue;
            };
            let extents = self.need_script()?.extents;
            let local = Vector3f::new(
                light.offset[0] * extents.x / 2.0,
                0.0,
                light.offset[1] * extents.z / 2.0,
            );
            let pos = self.get_world_pos(cx, local);
            let mut ahead = self.get_forward_vector();
            if part.get_id().ok_or_else(npe)?.contains("Rear") {
                ahead = Vector3f::new(-ahead.x, -ahead.y, -ahead.z);
            }
            out.torches.push(Torch {
                id: 4096 + vehicle_id * 10 + i as i32,
                x: pos.x,
                y: pos.y,
                z: pos.z + LEVEL_OFFSET as f32,
                r: light.r,
                g: light.g,
                b: light.b,
                angle_x: ahead.x,
                angle_y: ahead.z,
                dist: part.get_light_distance(),
                strength: part.get_light_intensity(),
                cone: true,
                dot: light.dot,
                focusing: part.get_light_focusing() as i32,
            });
        }
        Ok(())
    }
}
