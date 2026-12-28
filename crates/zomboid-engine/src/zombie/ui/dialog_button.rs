use super::ui_element::UIElement;

/// zombie.ui.DialogButton.DialogButton
pub struct DialogButton {
    pub element: UIElement,
    pub orig_x: f32,
    pub clicked: bool,
    pub mouse_over: bool,
    pub name: String,
    pub text: String,
}

impl DialogButton {
    /// zombie.ui.DialogButton.onMouseDown
    pub fn on_mouse_down(&mut self, x: f64, y: f64, lua: impl FnOnce(&mut Self, f64, f64)) -> bool {
        if !self.element.visible {
            return false;
        }

        lua(self, x, y);
        self.clicked = true;
        true
    }
    /// zombie.ui.DialogButton.onMouseMove
    pub fn on_mouse_move(
        &mut self,
        dx: f64,
        dy: f64,
        lua: impl FnOnce(&mut Self, f64, f64),
    ) -> bool {
        self.mouse_over = true;
        lua(self, dx, dy);
        true
    }
    /// zombie.ui.DialogButton.onMouseMoveOutside
    pub fn on_mouse_move_outside(
        &mut self,
        dx: f64,
        dy: f64,
        lua: impl FnOnce(&mut Self, f64, f64),
    ) {
        self.clicked = false;
        lua(self, dx, dy);
        self.mouse_over = false;
    }
    /// zombie.ui.DialogButton.onMouseUp
    #[allow(clippy::type_complexity)]
    pub fn on_mouse_up(
        &mut self,
        x: f64,
        y: f64,
        lua: impl FnOnce(&mut Self, f64, f64),
        selected: Option<&mut dyn FnMut(&str, i32, i32)>,
        button_clicked: Option<&mut dyn FnMut(&str)>,
    ) -> bool {
        lua(self, x, y);

        if self.clicked {
            if let Some(selected) = selected {
                selected(&self.name, 0, 0);
            } else if let Some(button_clicked) = button_clicked {
                button_clicked(&self.name);
            }
        }

        self.clicked = false;
        true
    }
    /// zombie.ui.DialogButton.DialogButton
    /// Centers button horizontally at given (x, y) with measured width and down-mid height from textures
    pub fn new(
        x: f64,
        y: f64,
        text: String,
        name: String,
        measured_width: i32,
        down_mid_height: i32,
    ) -> Self {
        let mut element = UIElement::new(None);
        element.width = (measured_width as f32 + 8.0).max(40.0);
        element.height = down_mid_height as f32;
        element.x = x - f64::from(element.width / 2.0);
        element.y = y;

        DialogButton {
            element,
            orig_x: x as f32,
            clicked: false,
            mouse_over: false,
            name,
            text,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_on_mouse_down() {
        let mut button = DialogButton::new(0.0, 0.0, String::new(), String::new(), 10, 20);
        button.element.visible = false;
        assert!(!button.on_mouse_down(1.5, -2.0, |_, _, _| {
            panic!("Callback should not be called");
        }));

        let mut button = DialogButton::new(0.0, 0.0, String::new(), String::new(), 10, 20);
        button.element.visible = true;
        assert!(button.on_mouse_down(1.5, -2.0, |b, x, y| {
            assert!(!b.clicked);
            assert_eq!(x, 1.5);
            assert_eq!(y, -2.0);
        }));
        assert!(button.clicked);
    }

    #[test]
    fn test_on_mouse_move() {
        let mut button = DialogButton::new(0.0, 0.0, String::new(), String::new(), 10, 20);
        button.clicked = true;
        button.mouse_over = false;
        let mut flag = false;
        assert!(button.on_mouse_move(-2.5, 4.0, |b, dx, dy| {
            flag = true;
            assert!(b.mouse_over);
            assert_eq!(dx, -2.5);
            assert_eq!(dy, 4.0);
            assert!(b.clicked);
        }));
        assert!(flag);
        assert!(button.mouse_over);
        assert!(button.clicked);
    }
    #[test]
    fn test_on_mouse_move_outside() {
        let mut button = DialogButton::new(0.0, 0.0, String::new(), String::new(), 10, 20);
        button.clicked = true;
        button.mouse_over = true;
        let mut flag = false;
        button.on_mouse_move_outside(-1.5, 2.25, |b, dx, dy| {
            flag = true;
            assert!(!b.clicked);
            assert!(b.mouse_over);
            assert_eq!(dx, -1.5);
            assert_eq!(dy, 2.25);
        });
        assert!(flag);
        assert!(!button.clicked);
        assert!(!button.mouse_over);
    }
    #[test]
    fn test_on_mouse_up() {
        let mut button = DialogButton::new(0.0, 0.0, String::new(), "ok".to_string(), 10, 20);
        let mut fallback_flag = false;

        assert!(button.on_mouse_up(
            1.5,
            -2.0,
            |b, x, y| {
                b.clicked = true;
                assert_eq!(x, 1.5);
                assert_eq!(y, -2.0);
            },
            None,
            Some(&mut |name| {
                assert_eq!(name, "ok");
                fallback_flag = true;
            })
        ));

        assert!(fallback_flag);
        assert!(!button.clicked);

        let mut button = DialogButton::new(0.0, 0.0, String::new(), "ok".to_string(), 10, 20);
        button.clicked = true;
        let mut selected_flag = false;
        let mut fallback_flag = false;

        assert!(button.on_mouse_up(
            1.5,
            -2.0,
            |b, x, y| {
                assert!(b.clicked);
                assert_eq!(x, 1.5);
                assert_eq!(y, -2.0);
            },
            Some(&mut |name, i, j| {
                assert_eq!(name, "ok");
                assert_eq!(i, 0);
                assert_eq!(j, 0);
                selected_flag = true;
            }),
            Some(&mut |name| {
                assert_eq!(name, "ok");
                fallback_flag = true;
            })
        ));

        assert!(selected_flag);
        assert!(!fallback_flag);
        assert!(!button.clicked);

        let mut button = DialogButton::new(0.0, 0.0, String::new(), "ok".to_string(), 10, 20);
        button.clicked = false;
        let mut lua_flag = false;

        assert!(button.on_mouse_up(
            1.5,
            -2.0,
            |b, x, y| {
                assert!(!b.clicked);
                assert_eq!(x, 1.5);
                assert_eq!(y, -2.0);
                lua_flag = true;
            },
            Some(&mut |_, _, _| {
                panic!("Selected callback should not be called");
            }),
            Some(&mut |_| {
                panic!("Button clicked callback should not be called");
            })
        ));

        assert!(lua_flag);
        assert!(!button.clicked);
    }
    #[test]
    fn test_constructor() {
        let button = DialogButton::new(100.0, 50.0, "test".to_string(), "name".to_string(), 53, 20);
        assert_eq!(button.orig_x, 100.0);
        assert_eq!(button.element.width, 61.0);
        assert_eq!(button.element.x, 69.5);

        let button = DialogButton::new(100.0, 50.0, "test".to_string(), "name".to_string(), 10, 20);
        assert_eq!(button.element.width, 40.0);
        assert_eq!(button.element.x, 80.0);
    }
}
