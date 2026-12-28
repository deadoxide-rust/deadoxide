//! zombie.ui.RadialMenu (ISRadialMenu's `javaObject`): the slices, the hovered one, the open/select/deselect
//! transitions. The drawing is in `lua::exposed_radial_menu` (it needs the session's renderer and fonts).
use std::cell::RefCell;

use super::ui_element::{UIElement, UIElementObject};
use super::ui_transition::UITransition;
use crate::se::krka::kahlua::vm::object::{JavaClass, Userdata};
use crate::zombie::core::textures::texture::TextureRef;

/// zombie.ui.RadialMenu.Slice
#[derive(Clone, Default)]
pub struct Slice {
    pub text: Option<String>,
    pub texture: Option<TextureRef>,
}

impl Slice {
    /// zombie.ui.RadialMenu.Slice.isEmpty
    pub fn is_empty(&self) -> bool {
        self.text.is_none() && self.texture.is_none()
    }
}

/// zombie.ui.RadialMenu's fields beyond UIElement's.
pub struct RadialMenu {
    pub outer_radius: i32,
    pub inner_radius: i32,
    pub slices: Vec<Slice>,
    pub highlight: i32,
    pub joypad: i32,
    pub transition: UITransition,
    pub select: UITransition,
    pub deselect: UITransition,
    pub select_index: i32,
    pub deselect_index: i32,
}

/// A RadialMenu as a Lua value (identity: the Rc).
pub struct RadialMenuObject {
    pub element: UIElementObject,
    pub menu: RefCell<RadialMenu>,
}

impl Userdata for RadialMenuObject {
    fn class(&self) -> &'static JavaClass {
        crate::zombie::lua::exposer::class_named("zombie.ui.RadialMenu")
    }
    fn java_to_string(&self) -> String {
        format!(
            "zombie.ui.RadialMenu@{:x}",
            crate::zombie::lua::exposed_methods::hash(self)
        )
    }
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
}

impl RadialMenuObject {
    /// zombie.ui.RadialMenu.<init>(int x, int y, int innerRadius, int outerRadius): setX, setY, the size
    /// `outerRadius * 2` both ways (setWidth / setHeight), the two radii.
    pub fn new(x: i32, y: i32, inner_radius: i32, outer_radius: i32) -> RadialMenuObject {
        let mut e = UIElement::new(None);
        e.set_x(f64::from(x));
        e.set_y(f64::from(y));
        e.set_width(f64::from(outer_radius * 2));
        e.set_height(f64::from(outer_radius * 2));
        RadialMenuObject {
            element: UIElementObject(RefCell::new(e)),
            menu: RefCell::new(RadialMenu {
                outer_radius,
                inner_radius,
                slices: Vec::new(),
                highlight: -1,
                joypad: -1,
                transition: UITransition::default(),
                select: UITransition::default(),
                deselect: UITransition::default(),
                select_index: -1,
                deselect_index: -1,
            }),
        }
    }
}

impl RadialMenu {
    /// zombie.ui.RadialMenu.clear: no slices, the open transition restarted (66.666664 ms, fading in), nothing
    /// selected.
    pub fn clear(&mut self) {
        self.slices.clear();
        // UITransition.reset
        self.transition.elapsed = 0.0;
        self.transition.init(66.666_664, false);
        self.select_index = -1;
        self.deselect_index = -1;
    }

    /// zombie.ui.RadialMenu.addSlice
    pub fn add_slice(&mut self, text: Option<String>, texture: Option<TextureRef>) {
        self.slices.push(Slice { text, texture });
    }

    /// zombie.ui.RadialMenu.getSlice
    pub fn get_slice(&self, slice_index: i32) -> Option<&Slice> {
        usize::try_from(slice_index)
            .ok()
            .and_then(|i| self.slices.get(i))
    }

    /// zombie.ui.RadialMenu.getStartAngle
    pub fn get_start_angle(&self) -> f32 {
        let degrees_per_slice = 360.0f32 / self.slices.len().max(2) as f32;
        90.0 - degrees_per_slice / 2.0
    }

    /// zombie.ui.RadialMenu.getSliceIndexFromMouse(mx, my) for an element `width` by `height`: -1 outside the
    /// ring, else the slice under the angle.
    pub fn get_slice_index_from_mouse(&self, mx: i32, my: i32, width: f32, height: f32) -> i32 {
        let center_x = 0.0f32 + width / 2.0;
        let center_y = 0.0f32 + height / 2.0;
        let dx = f64::from(mx as f32 - center_x);
        let dy = f64::from(my as f32 - center_y);
        let dist = (dx.powf(2.0) + dy.powf(2.0)).sqrt();
        // `!(dist > outer) && !(dist < inner)`: dist comes from ints, never NaN
        if dist <= f64::from(self.outer_radius) && dist >= f64::from(self.inner_radius) {
            let radians = crate::java_fdlibm::atan2(dy, dx) + std::f64::consts::PI;
            self.slice_at_degrees(radians.to_degrees())
        } else {
            -1
        }
    }

    /// The tail of getSliceIndexFromMouse / getSliceIndexFromJoypad: the slice at `degrees`.
    pub fn slice_at_degrees(&self, degrees: f64) -> i32 {
        let degrees_per_slice = 360.0f32 / self.slices.len().max(2) as f32;
        let start = f64::from(self.get_start_angle());
        if degrees < start {
            ((degrees + 360.0 - start) / f64::from(degrees_per_slice)) as i32
        } else {
            ((degrees - start) / f64::from(degrees_per_slice)) as i32
        }
    }
}
