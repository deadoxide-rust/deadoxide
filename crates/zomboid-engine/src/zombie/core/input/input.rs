//! zombie.core.input.Input: getKeyName and the controller slots.
use crate::org::lwjglx::input::keyboard::Keyboard;
use crate::zombie::core::translator::Translator;

/// zombie.core.input.Input.getKeyName: a mouse button (10000 and up) is `IGUI_mouse_btn_<n>`; a key is its LWJGL name
/// translated by `IGUI_Key_<name>` when the translation exists (`"IGUI_Key_" + null` is "IGUI_Key_null").
pub fn get_key_name(
    keyboard: &Keyboard,
    translator: &mut Translator,
    code: i32,
) -> Result<Option<String>, String> {
    if code >= 10000 {
        return translator
            .get_text(&format!("IGUI_mouse_btn_{}", code - 10000), &[])
            .map(Some);
    }
    let key_name = keyboard.get_key_name(code)?;
    let translated = translator.get_text_or_null(
        &format!("IGUI_Key_{}", key_name.as_deref().unwrap_or("null")),
        &[],
    )?;
    Ok(translated.or(key_name))
}

/// An org.lwjglx.input.Controller: never made here. Input.controllers fills from the ControllerStateCache, whose
/// state is created by ControllerState.poll (the render thread's Controllers.poll); no frame runs, so every slot
/// stays null and no Controller exists.
pub enum Controller {}

/// The length of zombie.core.input.Input.controllers (`new Controller[16]`).
const CONTROLLERS: i32 = 16;

/// zombie.core.input.Input.getControllerCount: controllers.length.
pub fn get_controller_count() -> i32 {
    CONTROLLERS
}

/// zombie.core.input.Input.getController: the slot, null out of range; every slot is null (see Controller).
pub fn get_controller(_index: i32) -> Option<&'static Controller> {
    None
}
