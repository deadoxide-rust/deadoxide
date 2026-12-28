//! zombie.input.JoypadAxis1d: the controller's one-dimensional axes, kept by constant name.

/// JoypadAxis1d.values, in declaration order (the axis and dead-zone suppliers need a controller: not ported).
pub const VALUES: [&str; 6] = [
    "LeftTrigger",
    "RightTrigger",
    "LeftStickX",
    "LeftStickY",
    "RightStickX",
    "RightStickY",
];

/// zombie.input.JoypadAxis1d.getAxes: the static `values` array.
pub fn get_axes() -> &'static [&'static str] {
    &VALUES
}

/// zombie.input.JoypadAxis1d.getNameTranslationKey
pub fn get_name_translation_key(name: &str) -> String {
    format!("UI_optionscreen_gamepad_JoypadAxis1d_name_{name}")
}

#[cfg(test)]
mod tests {
    #[test]
    fn get_axes_is_values_in_ordinal_order() {
        let m = crate::zombie::input::joypad_button::tests::measured_constants(
            "zombie.input.JoypadAxis1d",
        );
        assert_eq!(super::get_axes(), m.as_slice());
    }
}
