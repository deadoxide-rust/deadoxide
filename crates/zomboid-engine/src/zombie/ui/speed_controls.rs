//! zombie.ui.SpeedControls: the game speed buttons (UIManager.init makes them; UIManager.resize places them). The
//! speed itself (`currentSpeed`, `speedBeforePause`, `multiBeforePause` and GameTime's multiplier) stays in
//! `UIManager.speed` (`SpeedControlsState`), which setGameSpeed and GameTime.isGamePaused also read; this object is the
//! element and its buttons. Drawing, input and the Lua methods are in `lua::exposed_speed_controls`.
use std::cell::RefCell;
use std::rc::Rc;

use super::new_health_panel::{HudButton, HudButtonObject, TextureLoader};
use super::ui_element::{UIElement, UIElementObject};
use crate::se::krka::kahlua::vm::object::{JavaClass, Userdata};

/// The buttons, in the constructor's order: stepForward, pause, play, fastForward, fasterForward, wait.
pub const STEP_FORWARD: usize = 0;
pub const PAUSE: usize = 1;
pub const PLAY: usize = 2;
pub const FAST_FORWARD: usize = 3;
pub const FASTER_FORWARD: usize = 4;
pub const WAIT: usize = 5;

/// zombie.ui.SpeedControls' own fields (the speed is in `UIManager.speed`).
pub struct SpeedControls {
    pub do_frame_step: bool,
    pub frame_skipped: bool,
    pub mouse_over: bool,
    /// The static `HUDButton` fields (the last SpeedControls made sets them)
    pub buttons: Vec<Rc<HudButtonObject>>,
}

/// A SpeedControls as a Lua value.
pub struct SpeedControlsObject {
    pub element: UIElementObject,
    pub controls: RefCell<SpeedControls>,
}

impl Userdata for SpeedControlsObject {
    fn class(&self) -> &'static JavaClass {
        crate::zombie::lua::exposer::class_named("zombie.ui.SpeedControls")
    }
    fn java_to_string(&self) -> String {
        format!(
            "zombie.ui.SpeedControls@{:x}",
            crate::zombie::lua::exposed_methods::hash(self)
        )
    }
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
}

/// zombie.ui.SpeedControls.SCButton.<init>: a HUDButton 6 pixels wider and taller (a 3-pixel border).
fn sc_button(
    name: &str,
    x: f32,
    texture: &str,
    highlight: &str,
    tex: &mut TextureLoader<'_>,
) -> HudButton {
    let mut b = HudButton::new(name, f64::from(x), 0.0, texture, highlight, tex);
    b.sc_button = true;
    b.element.width += 6.0;
    b.element.height += 6.0;
    b
}

impl SpeedControlsObject {
    /// zombie.ui.SpeedControls.<init>: at (0, 0), the six SCButtons in a row 2 pixels apart, the element as wide as
    /// to the end of `wait` and as tall as it; stepForward is a child only under Core.debug.
    pub fn new(debug: bool, tex: &mut TextureLoader<'_>) -> Rc<SpeedControlsObject> {
        const DIR: &str = "media/ui/speedControls/";
        let specs: [(&str, &str, &str); 6] = [
            ("StepForward", "StepForward_Off.png", "StepForward_Off.png"),
            ("Pause", "Pause_Off.png", "Pause_On.png"),
            ("Play", "Play_Off.png", "Play_On.png"),
            ("Fast Forward x 1", "FFwd1_Off.png", "FFwd1_On.png"),
            ("Fast Forward x 2", "FFwd2_Off.png", "FFwd2_On.png"),
            ("Wait", "Wait_Off.png", "Wait_On.png"),
        ];
        let mut buttons: Vec<HudButton> = Vec::with_capacity(6);
        for (i, (name, off, on)) in specs.iter().enumerate() {
            // stepForward at 1; each next one at `(float)(prev.x + prev.width + 2.0)`
            let x = match buttons.last() {
                None => 1.0,
                Some(p) => (p.element.x + f64::from(p.element.width) + 2.0) as f32,
            };
            debug_assert_eq!(i, buttons.len());
            buttons.push(sc_button(
                name,
                x,
                &format!("{DIR}{off}"),
                &format!("{DIR}{on}"),
                tex,
            ));
        }
        let mut e = UIElement::new(None);
        e.x = 0.0;
        e.y = 0.0;
        let wait = &buttons[WAIT];
        // `this.width = (int)wait.x + wait.width`
        e.width = (wait.element.x as i32) as f32 + wait.element.width;
        e.height = wait.element.height;
        let buttons: Vec<Rc<HudButtonObject>> =
            buttons.into_iter().map(|b| Rc::new(b.into())).collect();
        let o = Rc::new(SpeedControlsObject {
            element: UIElementObject(RefCell::new(e)),
            controls: RefCell::new(SpeedControls {
                do_frame_step: false,
                frame_skipped: false,
                mouse_over: false,
                buttons: buttons.clone(),
            }),
        });
        let me: Rc<dyn Userdata> = o.clone();
        for (i, b) in buttons.into_iter().enumerate() {
            if i == STEP_FORWARD && !debug {
                continue;
            }
            let b: Rc<dyn Userdata> = b;
            // AddChild of a fresh element on a fresh element cannot fail
            let _ = super::ui_element::add_child(&me, &b);
        }
        o
    }
}
