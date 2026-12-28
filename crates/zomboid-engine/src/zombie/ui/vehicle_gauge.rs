//! zombie.ui.VehicleGauge (ISVehicleGauge's `javaObject`): a dial texture and a red needle. The drawing is in
//! `lua::exposed_vehicle_gauge`.
use std::cell::RefCell;

use super::ui_element::{UIElement, UIElementObject};
use crate::se::krka::kahlua::vm::object::{JavaClass, Userdata};
use crate::zombie::core::textures::texture::TextureRef;

/// zombie.ui.VehicleGauge's fields beyond UIElement's.
pub struct VehicleGauge {
    pub needle_x: i32,
    pub needle_y: i32,
    pub min_angle: f32,
    pub max_angle: f32,
    pub value: f32,
    pub texture: Option<TextureRef>,
    /// `needleWidth` (45)
    pub needle_width: i32,
}

/// A VehicleGauge as a Lua value.
pub struct VehicleGaugeObject {
    pub element: UIElementObject,
    pub gauge: RefCell<VehicleGauge>,
}

impl Userdata for VehicleGaugeObject {
    fn class(&self) -> &'static JavaClass {
        crate::zombie::lua::exposer::class_named("zombie.ui.VehicleGauge")
    }
    fn java_to_string(&self) -> String {
        format!(
            "zombie.ui.VehicleGauge@{:x}",
            crate::zombie::lua::exposed_methods::hash(self)
        )
    }
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
}

impl VehicleGaugeObject {
    /// zombie.ui.VehicleGauge.<init>(Texture, int needleX, int needleY, float minAngle, float maxAngle): the fields,
    /// and `width` / `height` the texture's (`size`: its getWidth / getHeight).
    pub fn new(
        texture: TextureRef,
        size: (i32, i32),
        (needle_x, needle_y): (i32, i32),
        min_angle: f32,
        max_angle: f32,
    ) -> VehicleGaugeObject {
        let mut e = UIElement::new(None);
        e.width = size.0 as f32;
        e.height = size.1 as f32;
        VehicleGaugeObject {
            element: UIElementObject(RefCell::new(e)),
            gauge: RefCell::new(VehicleGauge {
                needle_x,
                needle_y,
                min_angle,
                max_angle,
                value: 0.0,
                texture: Some(texture),
                needle_width: 45,
            }),
        }
    }
}
