use super::ui_element::UIElement;

pub struct ActionProgressBar {
    pub element: UIElement,
    pub delta_value: f32,
    pub animation_progress: f32,
    pub delay_hide: i32,
    pub offset_x: i32,
    pub offset_y: i32,
}

impl ActionProgressBar {
    /// zombie.ui.ActionProgressBar.ActionProgressBar
    pub fn new(x: i32, y: i32, background_width: i32, background_height: i32) -> Self {
        let mut element = UIElement::new(None);
        element.width = background_width as f32;
        element.height = background_height as f32;
        element.follow_game_world = true;
        ActionProgressBar {
            element,
            delta_value: 1.0,
            animation_progress: 0.0,
            delay_hide: 0,
            offset_x: x,
            offset_y: y,
        }
    }

    /// zombie.ui.ActionProgressBar.setValue
    pub fn set_value(&mut self, delta: f32) {
        self.delta_value = delta;
    }

    /// zombie.ui.ActionProgressBar.getValue
    pub fn get_value(&self) -> f32 {
        self.delta_value
    }
}

#[test]
fn test_action_progress_bar_initial_state() {
    let mut bar = ActionProgressBar::new(10, 20, 100, 50);
    assert_eq!(bar.delta_value, 1.0);
    assert_eq!(bar.animation_progress, 0.0);
    assert_eq!(bar.delay_hide, 0);
    assert_eq!(bar.offset_x, 10);
    assert_eq!(bar.offset_y, 20);
    assert_eq!(bar.element.width, 100.0);
    assert_eq!(bar.element.height, 50.0);
    assert!(bar.element.follow_game_world);
    bar.set_value(2.5);
    assert_eq!(bar.get_value(), 2.5);
}

impl ActionProgressBar {
    /// zombie.ui.ActionProgressBar.update
    pub fn update(
        &mut self,
        seconds: f32,
        visible_all_ui: bool,
        update_screen_pos: impl FnOnce(&mut Self),
    ) {
        if self.delta_value == f32::INFINITY {
            self.animation_progress += 0.02 * (seconds * 60.0);
            if self.animation_progress > 1.0 {
                self.animation_progress = 0.0;
            }

            self.element.visible = true;
            update_screen_pos(self);
            self.delay_hide = 2;
        } else {
            if self.get_value() > 0.0 && self.get_value() < 1.0 {
                self.element.visible = true;
                self.delay_hide = 2;
            } else if self.element.visible && self.delay_hide > 0 {
                self.delay_hide -= 1;
                if self.delay_hide == 0 {
                    self.element.visible = false;
                }
            }

            if !visible_all_ui {
                self.element.visible = false;
            }

            if self.element.visible {
                update_screen_pos(self);
            }
        }
    }
}

#[test]
fn test_action_progress_bar_update() {
    let mut bar = ActionProgressBar::new(10, 20, 100, 50);
    let mut calls = 0;

    // Test case 1: delta_value = 0.5, visible_all_ui = true
    bar.delta_value = 0.5;
    bar.update(0.1, true, |_| {
        calls += 1;
    });

    assert_eq!(calls, 1);
    assert!(bar.element.visible);
    assert_eq!(bar.delay_hide, 2);

    // Test case 2: delta_value = 1.0, visible_all_ui = true
    bar.delta_value = 1.0;
    bar.update(0.1, true, |_| {
        calls += 1;
    });

    assert_eq!(calls, 2);
    assert!(bar.element.visible);
    assert_eq!(bar.delay_hide, 1);

    // Test case 3: delta_value = 1.0, visible_all_ui = true
    bar.delta_value = 1.0;
    bar.update(0.1, true, |_| {
        calls += 1;
    });

    assert_eq!(calls, 2);
    assert!(!bar.element.visible);
    assert_eq!(bar.delay_hide, 0);

    // Test case 4: delta_value = f32::INFINITY, visible_all_ui = false
    bar.delta_value = f32::INFINITY;
    bar.animation_progress = 0.99;
    bar.update(0.1, false, |_| {
        calls += 1;
    });

    assert_eq!(calls, 3);
    assert!(bar.element.visible);
    assert_eq!(bar.animation_progress, 0.0);
    assert_eq!(bar.delay_hide, 2);
}

impl ActionProgressBar {
    /// zombie.ui.ActionProgressBar.updateScreenPos
    #[allow(clippy::too_many_arguments)]
    pub fn update_screen_pos(
        &mut self,
        projected: Option<(f32, f32)>,
        background: (i32, i32),
        scale: f32,
        camera: (f32, f32),
        player_offset: (f32, f32),
        zoom: f32,
        username_height: i32,
    ) {
        if let Some((mut sx, mut sy)) = projected {
            let (background_width, background_height) = background;
            self.element.width = background_width as f32 * scale;
            self.element.height = background_height as f32 * scale;

            // Apply camera offset
            sx -= camera.0;
            sy -= camera.1;

            // Apply player offset
            sx -= player_offset.0;
            sy -= player_offset.1;

            sy -= 128.0;

            // Apply zoom
            sx /= zoom;
            sy /= zoom;

            // Center the progress bar horizontally
            sx -= self.element.width / 2.0;
            // Position vertically below the player
            sy -= self.element.height;

            // Adjust for username height if present
            if username_height > 0 {
                sy -= username_height.wrapping_add(2) as f32;
            }

            // Set final position
            self.element.set_x((sx + self.offset_x as f32) as f64);
            self.element.set_y((sy + self.offset_y as f32) as f64);
        }
    }
}

#[test]
fn test_update_screen_pos() {
    let mut bar = ActionProgressBar::new(10, 20, 100, 50);

    // Test case: With player
    bar.update_screen_pos(
        Some((240.0, 400.0)),
        (100, 50),
        1.0,
        (20.0, 30.0),
        (4.0, 2.0),
        2.0,
        10,
    );

    assert_eq!(bar.element.x, 68.0);
    assert_eq!(bar.element.y, 78.0);

    // Test case: No player
    bar.update_screen_pos(None, (100, 50), 1.0, (20.0, 30.0), (4.0, 2.0), 2.0, 10);
    assert_eq!(bar.element.x, 68.0);
    assert_eq!(bar.element.y, 78.0);
}

impl ActionProgressBar {
    /// zombie.ui.ActionProgressBar.render
    pub fn render(
        &self,
        visible_all_ui: bool,
        scale: f32,
        background: (i32, i32),
        foreground: (i32, i32, f32),
        blend: impl FnOnce(i32, i32, i32, i32),
        mut draw: impl FnMut(bool, f32, f32, f32, f32, f32, f32),
    ) {
        if self.element.visible && visible_all_ui {
            let (bg_w, bg_h) = background;
            let (fg_w, fg_h, fg_offset_y) = foreground;
            blend(770, 771, 1, 771);
            draw(
                false,
                0.0,
                0.0,
                bg_w as f32 * scale,
                bg_h as f32 * scale,
                0.0,
                1.0,
            );
            let fg_y = fg_offset_y * scale - fg_offset_y;
            let fg_w_f32 = fg_w.wrapping_add(1) as f32;
            let fg_h_f32 = fg_h.wrapping_add(1) as f32;
            let x = 3.0 * scale;
            let (u0, u1) = if self.delta_value == f32::INFINITY {
                if self.animation_progress < 0.5 {
                    (0.0, self.animation_progress * 2.0)
                } else {
                    ((self.animation_progress - 0.5) * 2.0, 1.0)
                }
            } else {
                (0.0, self.delta_value)
            };
            draw(true, x, fg_y, fg_w_f32 * scale, fg_h_f32 * scale, u0, u1);
        }
    }
}

#[test]
fn test_render_uv_ranges() {
    let mut bar = ActionProgressBar::new(10, 20, 100, 50);
    let mut uv_calls = Vec::new();

    bar.render(
        true,
        1.0,
        (100, 50),
        (3, 10, 5.0),
        |_, _, _, _| (),
        |_, x, y, w, h, u_start, u_end| {
            uv_calls.push((x, y, w, h, u_start, u_end));
        },
    );

    let test_cases = [
        (f32::INFINITY, 0.25, 0.0, 0.5),
        (f32::INFINITY, 0.75, 0.5, 1.0),
        (0.4, 0.0, 0.0, 0.4),
    ];

    for (value, progress, expected_u0, expected_u1) in test_cases {
        bar.delta_value = value;
        bar.animation_progress = progress;
        uv_calls.clear();
        bar.render(
            true,
            1.0,
            (100, 50),
            (3, 10, 5.0),
            |_, _, _, _| (),
            |_, x, y, w, h, u_start, u_end| {
                uv_calls.push((x, y, w, h, u_start, u_end));
            },
        );

        assert_eq!(uv_calls.len(), 2);
        assert_eq!(uv_calls[1].4, expected_u0);
        assert_eq!(uv_calls[1].5, expected_u1);
    }
}
