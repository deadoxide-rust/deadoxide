use super::ui_element::UIElement;

/// zombie.ui.GenericButton.GenericButton
pub struct GenericButton {
    pub element: UIElement,
    pub clicked: bool,
    pub mouse_over: bool,
    pub name: String,
    pub text: String,
}

impl GenericButton {
    /// zombie.ui.GenericButton.GenericButton
    pub fn new(x: f32, y: f32, width: f32, height: f32, name: String, text: String) -> Self {
        let mut element = UIElement::new(None);
        element.x = x as f64;
        element.y = y as f64;
        element.width = width;
        element.height = height;
        Self {
            element,
            clicked: false,
            mouse_over: false,
            name,
            text,
        }
    }
}

#[test]
fn test_new() {
    let button = GenericButton::new(
        100.5,
        200.5,
        50.5,
        30.5,
        "test_name".to_string(),
        "test_text".to_string(),
    );
    assert_eq!(button.element.x, 100.5);
    assert_eq!(button.element.y, 200.5);
    assert_eq!(button.element.width, 50.5);
    assert_eq!(button.element.height, 30.5);
    assert_eq!(button.name, "test_name");
    assert_eq!(button.text, "test_text");
    assert!(!button.clicked);
    assert!(!button.mouse_over);
}

impl GenericButton {
    /// zombie.ui.GenericButton.onMouseDown
    pub fn on_mouse_down(&mut self, x: f64, y: f64, lua: impl FnOnce(&mut Self, f64, f64)) -> bool {
        if !self.element.visible {
            return false;
        }

        lua(self, x, y);

        self.clicked = true;
        true
    }
}

#[test]
fn test_on_mouse_down() {
    let mut button = GenericButton::new(
        100.5,
        200.5,
        50.5,
        30.5,
        "test_name".to_string(),
        "test_text".to_string(),
    );

    // Test invisible rejection
    button.element.visible = false;
    let mut called = false;
    button.on_mouse_down(100.5, 200.5, |_, _, _| {
        called = true;
    });
    assert!(!called);
    assert!(!button.clicked);

    // Test visible event order
    button.element.visible = true;
    let mut called = false;
    button.on_mouse_down(100.5, 200.5, |b, x, y| {
        called = true;
        assert_eq!(x, 100.5);
        assert_eq!(y, 200.5);
        assert!(!b.clicked);
    });
    assert!(called);
    assert!(button.clicked);
}

impl GenericButton {
    /// zombie.ui.GenericButton.onMouseMove
    pub fn on_mouse_move(
        &mut self,
        dx: f64,
        dy: f64,
        lua: impl FnOnce(&mut Self, f64, f64),
    ) -> bool {
        lua(self, dx, dy);

        self.mouse_over = true;
        true
    }
}

#[test]
fn test_on_mouse_move() {
    let mut button = GenericButton::new(
        100.5,
        200.5,
        50.5,
        30.5,
        "test_name".to_string(),
        "test_text".to_string(),
    );

    // Test invisible button: callback runs, mouse_over becomes true
    let mut called = false;
    button.element.visible = false;
    button.on_mouse_move(10.5, 20.5, |b, x, y| {
        called = true;
        assert_eq!(x, 10.5);
        assert_eq!(y, 20.5);
        assert!(!b.mouse_over);
    });
    assert!(called);
    assert!(button.mouse_over);
}

impl GenericButton {
    /// zombie.ui.GenericButton.onMouseMoveOutside
    pub fn on_mouse_move_outside(
        &mut self,
        dx: f64,
        dy: f64,
        lua: impl FnOnce(&mut Self, f64, f64),
    ) {
        lua(self, dx, dy);

        self.clicked = false;
        self.mouse_over = false;
    }
}

#[test]
fn test_on_mouse_move_outside() {
    let mut button = GenericButton::new(
        100.5,
        200.5,
        50.5,
        30.5,
        "test_name".to_string(),
        "test_text".to_string(),
    );

    // Test invisible button: callback runs, mouse_over and clicked are true before being cleared
    button.element.visible = false;
    button.clicked = true;
    button.mouse_over = true;
    let mut called = false;
    button.on_mouse_move_outside(10.5, 20.5, |b, x, y| {
        called = true;
        assert_eq!(x, 10.5);
        assert_eq!(y, 20.5);
        assert!(b.clicked);
        assert!(b.mouse_over);
    });
    assert!(called);
    assert!(!button.clicked);
    assert!(!button.mouse_over);

    // Test visible button: same behavior
    button.element.visible = true;
    button.clicked = true;
    button.mouse_over = true;
    let mut called = false;
    button.on_mouse_move_outside(10.5, 20.5, |b, x, y| {
        called = true;
        assert_eq!(x, 10.5);
        assert_eq!(y, 20.5);
        assert!(b.clicked);
        assert!(b.mouse_over);
    });
    assert!(called);
    assert!(!button.clicked);
    assert!(!button.mouse_over);
}

impl GenericButton {
    /// zombie.ui.GenericButton.onMouseUp
    #[allow(clippy::type_complexity)]
    pub fn on_mouse_up(
        &mut self,
        x: f64,
        y: f64,
        lua: impl FnOnce(&mut Self, f64, f64),
        selected: Option<&mut dyn FnMut(&str, i32, i32)>,
        button_clicked: impl FnOnce(&str),
    ) -> bool {
        lua(self, x, y);

        if self.clicked {
            if let Some(target) = selected {
                target(&self.name, 0, 0);
            } else {
                button_clicked(&self.name);
            }
        }

        self.clicked = false;
        true
    }
}

#[test]
fn test_on_mouse_up() {
    let mut button = GenericButton::new(
        100.5,
        200.5,
        50.5,
        30.5,
        "test_name".to_string(),
        "test_text".to_string(),
    );

    // Test with element.visible = false, clicked = true, selected callback
    button.element.visible = false;
    button.clicked = true;
    let mut called_lua = false;
    let mut called_selected = false;
    let mut called_button_clicked = false;
    button.on_mouse_up(
        100.5,
        200.5,
        |_, _, _| {
            called_lua = true;
        },
        Some(&mut |s, _, _| {
            called_selected = true;
            assert_eq!(s, "test_name");
        }),
        |s| {
            called_button_clicked = true;
            assert_eq!(s, "test_name");
        },
    );
    assert!(called_lua);
    assert!(called_selected);
    assert!(!called_button_clicked);
    assert!(!button.clicked);

    // Test with element.visible = true, clicked = true, selected callback
    button.element.visible = true;
    button.clicked = true;
    let mut called_lua = false;
    let mut called_selected = false;
    let mut called_button_clicked = false;
    button.on_mouse_up(
        100.5,
        200.5,
        |_, _, _| {
            called_lua = true;
        },
        Some(&mut |s, _, _| {
            called_selected = true;
            assert_eq!(s, "test_name");
        }),
        |s| {
            called_button_clicked = true;
            assert_eq!(s, "test_name");
        },
    );
    assert!(called_lua);
    assert!(called_selected);
    assert!(!called_button_clicked);
    assert!(!button.clicked);

    // Test with element.visible = true, clicked = true, button_clicked callback
    button.element.visible = true;
    button.clicked = true;
    let mut called_lua = false;
    let called_selected = false;
    let mut called_button_clicked = false;
    button.on_mouse_up(
        100.5,
        200.5,
        |_, _, _| {
            called_lua = true;
        },
        None,
        |s| {
            called_button_clicked = true;
            assert_eq!(s, "test_name");
        },
    );
    assert!(called_lua);
    assert!(!called_selected);
    assert!(called_button_clicked);
    assert!(!button.clicked);
}

impl GenericButton {
    /// zombie.ui.GenericButton.render
    pub fn render(
        &self,
        draw_texture: impl FnOnce(bool, f64, f64),
        draw_text: impl FnOnce(&str, f64, f64),
        render_parent: impl FnOnce(),
    ) {
        if !self.element.visible {
            return;
        }

        if self.clicked {
            draw_texture(true, self.element.width as f64, self.element.height as f64);
        } else {
            draw_texture(false, self.element.width as f64, self.element.height as f64);
        }

        draw_text(&self.text, self.element.width as f64 / 2.0, 1.0);

        render_parent();
    }
}

#[test]
fn test_render() {
    let mut button = GenericButton::new(
        100.5,
        200.5,
        50.5,
        30.5,
        "test_name".to_string(),
        "test_text".to_string(),
    );
    let mut called_draw_texture = false;
    let mut called_draw_text = false;
    let mut called_render_parent = false;

    // Test invisible skip
    button.element.visible = false;
    button.render(
        |_, _, _| {
            called_draw_texture = true;
        },
        |_, _, _| {
            called_draw_text = true;
        },
        || {
            called_render_parent = true;
        },
    );
    assert!(!called_draw_texture);
    assert!(!called_draw_text);
    assert!(!called_render_parent);

    // Test visible with odd width and pressed state
    button.element.visible = true;
    button.clicked = true;
    button.element.width = 51.0;
    button.render(
        |pressed, w, h| {
            called_draw_texture = true;
            assert!(pressed);
            assert_eq!(w, 51.0);
            assert_eq!(h, 30.5);
        },
        |text, x, y| {
            called_draw_text = true;
            assert_eq!(text, "test_text");
            assert_eq!(x, 25.5);
            assert_eq!(y, 1.0);
        },
        || {
            called_render_parent = true;
        },
    );
    assert!(called_draw_texture);
    assert!(called_draw_text);
    assert!(called_render_parent);
}
