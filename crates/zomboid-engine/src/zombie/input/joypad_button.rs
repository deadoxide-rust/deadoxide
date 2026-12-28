//! zombie.input.JoypadButton: the controller buttons, kept by constant name (the exposer publishes one
//! JavaEnum per constant).

/// JoypadButton.values, in declaration order (the button-down suppliers need a controller: not ported).
pub const VALUES: [&str; 15] = [
    "A",
    "B",
    "X",
    "Y",
    "LeftStick",
    "RightStick",
    "LeftBump",
    "RightBump",
    "Back",
    "Start",
    "Guide",
    "DPadLeft",
    "DPadRight",
    "DPadUp",
    "DPadDown",
];

/// zombie.input.JoypadButton.getButtons: the static `values` array.
pub fn get_buttons() -> &'static [&'static str] {
    &VALUES
}

/// zombie.input.JoypadButton.getNameTranslationKey
pub fn get_name_translation_key(name: &str) -> String {
    format!("UI_optionscreen_gamepad_JoypadButton_name_{name}")
}

#[cfg(test)]
pub(crate) mod tests {
    use crate::zombie::lua::exposed_table::{CLASSES, JAVA_CLASSES};
    use crate::zombie::lua::exposer::Static;

    /// The constants of `class` in ordinal order, as the original's exposer published them (measured table).
    pub(crate) fn measured_constants(class: &str) -> Vec<&'static str> {
        let mut v: Vec<(i32, &str)> = CLASSES
            .iter()
            .filter(|c| JAVA_CLASSES[usize::from(c.class)].name == class)
            .flat_map(|c| c.statics.iter())
            .filter_map(|(_, s)| match *s {
                Static::Enum(_, name, ordinal) => Some((ordinal, name)),
                _ => None,
            })
            .collect();
        v.sort_unstable();
        v.into_iter().map(|(_, n)| n).collect()
    }

    #[test]
    fn get_buttons_is_values_in_ordinal_order() {
        assert_eq!(
            super::get_buttons(),
            measured_constants("zombie.input.JoypadButton").as_slice()
        );
    }
}
