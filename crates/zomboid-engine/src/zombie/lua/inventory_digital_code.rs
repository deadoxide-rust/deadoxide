//! The installed ISDigitalCode owns dialog layout, +/- buttons, digit
//! clamping, getCode, confirmation and cancellation. UITextBox2's general
//! editing backend is not ported. Supply a scoped single-digit panel only
//! during this dialog's construction; no global textbox replacement.
use super::*;
use crate::se::krka::kahlua::luaj::compiler::lua_compiler::loadstring;

const OPEN: &str = r#"
local callback = ...
local Digit = ISPanelJoypad:derive("DeadoxideCodeDigit")
function Digit:new(title, x, y, width, height)
    local o = ISPanelJoypad.new(self, x, y, width, height)
    o.title = title
    o.font = UIFont.Small
    return o
end
function Digit:setOnlyNumbers(value)
    assert(value == true)
end
function Digit:getText() return self.title end
function Digit:setText(value)
    assert(tonumber(value) and tonumber(value) >= 0 and tonumber(value) <= 9)
    self.title = value
end
function Digit:prerender()
    self:drawRect(0,0,self.width,self.height,0.5,0,0,0)
    self:drawRectBorder(0,0,self.width,self.height,1,0.4,0.4,0.4)
    self:drawText(self.title,2,0,1,1,1,1,self.font)
end
function Digit:onMouseDown(x,y)
    self.parent.nativeFocusedDigit = self
    return true
end
local modal = ISDigitalCode:new(0,0,230,120,nil,function(target,button)
    callback(button.parent:getCode())
end,0,nil,nil,true)
local original = ISTextEntryBox
ISTextEntryBox = Digit
local ok, err = pcall(function() modal:initialise() end)
ISTextEntryBox = original
if not ok then error(err) end
modal:addToUIManager()
modal:setAlwaysOnTop(true)
return modal
"#;

impl InventoryUi {
    /// ISWorldObjectContextMenu.onPutDigitalPadlockWalkToComplete /
    /// onRemoveDigitalPadlockWalkToComplete, admitted already-adjacent branch.
    /// Both original callsites pass new=true. The host owns the actual object
    /// identity, item ownership and final code equality check.
    pub fn open_digital_code(&self, manager: &mut LuaManager) -> R<()> {
        self.close_digital_code(manager)?;
        self.state.borrow_mut().code_result = None;
        let weak = Rc::downgrade(&self.state);
        let callback = function("ISDigitalCode host completion", move |_, cf, n| {
            if n != 1 {
                return Err(unsupported("digital code callback"));
            }
            let v = num_obj(&cf.get(0))?;
            if !v.is_finite() || v.fract() != 0.0 || !(0.0..=999.0).contains(&v) {
                return Err(unsupported("invalid digital code"));
            }
            if let Some(s) = weak.upgrade() {
                s.borrow_mut().code_result = Some(v as i32);
            }
            Ok(0)
        });
        let files = manager.platform.compile_files.borrow().clone();
        let code = loadstring(
            &OPEN.encode_utf16().collect::<Vec<_>>(),
            Some("NativeDigitalCode"),
            manager.env.clone(),
            &files,
        )?;
        let result = manager
            .thread
            .pcall_args(&Object::Closure(code), &[callback])?;
        if !matches!(result.first(), Some(Object::Boolean(true))) {
            return Err(Throwable::runtime(format!(
                "digital code dialog: {}\n{}",
                result
                    .get(1)
                    .map(Object::java_to_string)
                    .unwrap_or_default(),
                result
                    .get(2)
                    .map(Object::java_to_string)
                    .unwrap_or_default()
            )));
        }
        let modal = result
            .get(1)
            .cloned()
            .ok_or_else(|| unsupported("missing digital code dialog"))?;
        self.state.borrow_mut().code_dialog = Some(modal);
        Ok(())
    }
    pub fn digital_code_visible(&self, manager: &mut LuaManager) -> R<bool> {
        let modal = self.state.borrow().code_dialog.clone();
        if let Some(modal) = modal {
            boolean(&invoke(&mut manager.thread, &modal, "getIsVisible", &[])?)
        } else {
            Ok(false)
        }
    }
    pub fn close_digital_code(&self, manager: &mut LuaManager) -> R<()> {
        let modal = self.state.borrow_mut().code_dialog.take();
        if let Some(modal) = modal {
            if boolean(&invoke(&mut manager.thread, &modal, "getIsVisible", &[])?)? {
                invoke(&mut manager.thread, &modal, "destroy", &[])?;
            }
        }
        self.state.borrow_mut().code_result = None;
        Ok(())
    }
    pub fn take_digital_code(&self) -> Option<i32> {
        self.state.borrow_mut().code_result.take()
    }
    /// Numeric keyboard entry for the selected single-digit field. This is
    /// not the general UITextBox2 cursor/IME/clipboard implementation.
    pub fn digital_code_digit(&self, manager: &mut LuaManager, digit: u8) -> R<()> {
        if digit > 9 {
            return Err(unsupported("non-digit code input"));
        }
        if let Some(modal) = self.state.borrow().code_dialog.clone() {
            let focused = manager
                .thread
                .tableget(&modal, &Object::str("nativeFocusedDigit"))?;
            if !focused.is_nil() {
                invoke(
                    &mut manager.thread,
                    &focused,
                    "setText",
                    &[Object::str(&digit.to_string())],
                )?;
            }
        }
        Ok(())
    }
    pub fn character_position(&self) -> Option<[f32; 3]> {
        self.state.borrow().snapshot.as_ref()?.position
    }
    pub fn set_character_position(&self, position: [f32; 3]) {
        if let Some(snapshot) = self.state.borrow_mut().snapshot.as_mut() {
            snapshot.position = Some(position);
        }
    }
}
