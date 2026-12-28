//! zombie.ui.NewHealthPanel (the body outline of the health tab, ISNewHealthPanel's `javaObject`) with what it is
//! made of: zombie.ui.NewWindow (its superclass: the dialog textures, the close button, `alpha`), zombie.ui.HUDButton
//! (that close button) and zombie.ui.UI_BodyPart (one per body part, the wound textures). The fields and the
//! constructors are here; drawing is in `lua::exposed_health_panel` (it needs the session's sprite renderer).
use std::cell::RefCell;
use std::rc::{Rc, Weak};

use super::ui_element::{UIElement, UIElementObject};
use crate::se::krka::kahlua::vm::object::{JavaClass, Userdata};
use crate::zombie::characters::body_damage::body_part_type as bpt;
use crate::zombie::core::textures::texture::TextureRef;
use crate::zombie::lua::exposed_player::IsoPlayerObject;

/// `Texture.getSharedTexture(name)` with the texture's getWidth / getHeight (None: a null texture).
pub type TextureLoader<'a> = dyn FnMut(&str) -> Option<(TextureRef, i32, i32)> + 'a;

/// A texture field: the texture and its getWidth / getHeight when loaded.
pub type Tex = Option<(TextureRef, i32, i32)>;

/// zombie.ui.NewWindow's fields beyond UIElement's (their initialisers).
pub struct NewWindow {
    pub click_x: i32,
    pub click_y: i32,
    pub client_h: i32,
    pub client_w: i32,
    pub movable: bool,
    pub moving: bool,
    pub resize_to_fit_y: bool,
    /// `alpha` (1.0F)
    pub alpha: f32,
    pub dialog_bottom_left: Tex,
    pub dialog_bottom_middle: Tex,
    pub dialog_bottom_right: Tex,
    pub dialog_left: Tex,
    pub dialog_middle: Tex,
    pub dialog_right: Tex,
    pub title_left: Tex,
    pub title_middle: Tex,
    pub title_right: Tex,
    pub close_button: Option<Rc<HudButtonObject>>,
}

impl NewWindow {
    /// zombie.ui.NewWindow.<init>(x, y, width, height, bHasClose): the size at least 156 by 78, the dialog textures,
    /// and with `bHasClose` a HUDButton "close" at (width - 16, 2), 14 by 14 (added as the first child by the caller,
    /// which holds the window's Lua value: see `NewHealthPanelObject::new`).
    pub fn new(
        element: &mut UIElement,
        x: i32,
        y: i32,
        mut width: i32,
        mut height: i32,
        has_close: bool,
        tex: &mut TextureLoader<'_>,
    ) -> NewWindow {
        element.x = f64::from(x);
        element.y = f64::from(y);
        if width < 156 {
            width = 156;
        }
        if height < 78 {
            height = 78;
        }
        element.width = width as f32;
        element.height = height as f32;
        let title_left = tex("media/ui/Dialog_Titlebar_Left.png");
        let title_middle = tex("media/ui/Dialog_Titlebar_Middle.png");
        let title_right = tex("media/ui/Dialog_Titlebar_Right.png");
        let dialog_left = tex("media/ui/Dialog_Left.png");
        let dialog_middle = tex("media/ui/Dialog_Middle.png");
        let dialog_right = tex("media/ui/Dialog_Right.png");
        let dialog_bottom_left = tex("media/ui/Dialog_Bottom_Left.png");
        let dialog_bottom_middle = tex("media/ui/Dialog_Bottom_Middle.png");
        let dialog_bottom_right = tex("media/ui/Dialog_Bottom_Right.png");
        let close_button = has_close.then(|| {
            let b = HudButton::new(
                "close",
                f64::from(width - 16),
                2.0,
                "media/ui/inventoryPanes/Button_Close.png",
                "media/ui/inventoryPanes/Button_Close.png",
                tex,
            );
            let o = Rc::new(HudButtonObject::from(b));
            {
                let mut e = o.element.0.borrow_mut();
                e.set_width(14.0);
                e.set_height(14.0);
            }
            o
        });
        NewWindow {
            click_x: 0,
            click_y: 0,
            client_h: height,
            client_w: width,
            movable: true,
            moving: false,
            resize_to_fit_y: true,
            alpha: 1.0,
            dialog_bottom_left,
            dialog_bottom_middle,
            dialog_bottom_right,
            dialog_left,
            dialog_middle,
            dialog_right,
            title_left,
            title_middle,
            title_right,
            close_button,
        }
    }
}

/// zombie.ui.HUDButton's fields beyond UIElement's.
pub struct HudButton {
    pub clicked: bool,
    pub mouse_over: bool,
    pub name: String,
    pub texture: Tex,
    pub highlight: Tex,
    pub overicon: Tex,
    pub notclicked_alpha: f32,
    pub clickedalpha: f32,
    pub activate_sound_name: &'static str,
    /// The object is a SpeedControls.SCButton (its own render, a 3-pixel border)
    pub sc_button: bool,
    pub element: UIElement,
}

impl HudButton {
    /// zombie.ui.HUDButton.<init>(String name, double x, double y, String texture, String highlight, UIElement
    /// display): the two textures, the position, and the texture's size (a client, not a server). `display` is the
    /// window that holds the button (its parent here).
    pub fn new(
        name: &str,
        x: f64,
        y: f64,
        texture: &str,
        highlight: &str,
        tex: &mut TextureLoader<'_>,
    ) -> HudButton {
        let mut element = UIElement::new(None);
        let texture = tex(texture);
        let highlight = tex(highlight);
        element.x = x;
        element.y = y;
        // `this.texture.getWidth()`: a null texture is the NullPointerException the original would throw; the
        // installed game has this one, so 0 stands for the case that cannot happen
        let (w, h) = texture.as_ref().map_or((0, 0), |t| (t.1, t.2));
        element.width = w as f32;
        element.height = h as f32;
        HudButton {
            clicked: false,
            mouse_over: false,
            name: name.to_string(),
            texture,
            highlight,
            overicon: None,
            notclicked_alpha: 0.85,
            clickedalpha: 1.0,
            activate_sound_name: "UIActivateButton",
            sc_button: false,
            element,
        }
    }
}

/// A HUDButton as a Lua value (identity: the Rc).
pub struct HudButtonObject {
    pub element: UIElementObject,
    pub button: RefCell<HudButton>,
}

impl From<HudButton> for HudButtonObject {
    fn from(mut b: HudButton) -> Self {
        let element = std::mem::replace(&mut b.element, UIElement::new(None));
        HudButtonObject {
            element: UIElementObject(RefCell::new(element)),
            button: RefCell::new(b),
        }
    }
}

impl Userdata for HudButtonObject {
    fn class(&self) -> &'static JavaClass {
        crate::zombie::lua::exposer::class_named("zombie.ui.HUDButton")
    }
    fn java_to_string(&self) -> String {
        format!(
            "zombie.ui.HUDButton@{:x}",
            crate::zombie::lua::exposed_methods::hash(self)
        )
    }
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
}

/// zombie.ui.UI_BodyPart's fields beyond UIElement's (the wound textures in the constructor's order).
pub struct UIBodyPart {
    pub alpha: f32,
    /// `bodyPartType`, as BodyPartType.ToIndex gives it
    pub body_part_type: usize,
    pub is_flipped: bool,
    pub max_oscilator_rate: f32,
    pub min_oscilator_rate: f32,
    pub oscilator: f32,
    pub oscilator_rate: f32,
    pub oscilator_step: f32,
    pub mouse_over: bool,
    pub scratch_tex: Tex,
    pub bandage_tex: Tex,
    pub dirty_bandage_tex: Tex,
    pub infection_tex: Tex,
    pub deep_wound_tex: Tex,
    pub stitch_tex: Tex,
    pub bite_tex: Tex,
    pub glass_tex: Tex,
    pub bone_tex: Tex,
    pub splint_tex: Tex,
    pub burn_tex: Tex,
    pub bullet_tex: Tex,
}

/// A UI_BodyPart as a Lua value; `chr` is the character the panel shows.
pub struct UIBodyPartObject {
    pub element: UIElementObject,
    pub part: RefCell<UIBodyPart>,
    pub chr: Weak<IsoPlayerObject>,
}

impl Userdata for UIBodyPartObject {
    fn class(&self) -> &'static JavaClass {
        crate::zombie::lua::exposer::class_named("zombie.ui.UI_BodyPart")
    }
    fn java_to_string(&self) -> String {
        format!(
            "zombie.ui.UI_BodyPart@{:x}",
            crate::zombie::lua::exposed_methods::hash(self)
        )
    }
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
}

impl UIBodyPartObject {
    /// zombie.ui.UI_BodyPart.<init>(BodyPartType type, int x, int y, String part, IsoGameCharacter character,
    /// boolean renderFlipped): "male" or "female" from character.isFemale(), the twelve
    /// `media/ui/BodyDamage/<sex>_<kind>_<part>` textures, the position, and the scratch texture's size.
    pub fn new(
        body_part_type: usize,
        (x, y): (i32, i32),
        part: &str,
        chr: &Rc<IsoPlayerObject>,
        female: bool,
        render_flipped: bool,
        tex: &mut TextureLoader<'_>,
    ) -> UIBodyPartObject {
        let sex = if female { "female" } else { "male" };
        let mut t = |kind: &str| tex(&format!("media/ui/BodyDamage/{sex}_{kind}_{part}"));
        let scratch_tex = t("scratch");
        let bandage_tex = t("bandage");
        let dirty_bandage_tex = t("bandagedirty");
        let infection_tex = t("infection");
        let bite_tex = t("bite");
        let deep_wound_tex = t("deepwound");
        let stitch_tex = t("stitches");
        let glass_tex = t("glass");
        let bone_tex = t("bones");
        let splint_tex = t("splint");
        let burn_tex = t("burn");
        let bullet_tex = t("bullet");
        let mut element = UIElement::new(None);
        element.x = f64::from(x);
        element.y = f64::from(y);
        // `this.scratchTex.getWidth()`: every part has a scratch texture in the installed game
        let (w, h) = scratch_tex.as_ref().map_or((0, 0), |t| (t.1, t.2));
        element.width = w as f32;
        element.height = h as f32;
        UIBodyPartObject {
            element: UIElementObject(RefCell::new(element)),
            part: RefCell::new(UIBodyPart {
                alpha: 1.0,
                body_part_type,
                is_flipped: render_flipped,
                max_oscilator_rate: 0.58,
                min_oscilator_rate: 0.025,
                oscilator: 0.0,
                oscilator_rate: 0.02,
                oscilator_step: 0.0,
                mouse_over: false,
                scratch_tex,
                bandage_tex,
                dirty_bandage_tex,
                infection_tex,
                deep_wound_tex,
                stitch_tex,
                bite_tex,
                glass_tex,
                bone_tex,
                splint_tex,
                burn_tex,
                bullet_tex,
            }),
            chr: Rc::downgrade(chr),
        }
    }
}

/// NewHealthPanel's body parts in its constructor's order (and its render's): the type and the texture file.
pub const PARTS: [(usize, &str); 17] = [
    (bpt::HAND_L, "hand_left.png"),
    (bpt::HAND_R, "hand_right.png"),
    (bpt::FORE_ARM_L, "lowerarm_left.png"),
    (bpt::FORE_ARM_R, "lowerarm_right.png"),
    (bpt::UPPER_ARM_L, "upperarm_left.png"),
    (bpt::UPPER_ARM_R, "upperarm_right.png"),
    (bpt::TORSO_UPPER, "chest.png"),
    (bpt::TORSO_LOWER, "abdomen.png"),
    (bpt::HEAD, "head.png"),
    (bpt::NECK, "neck.png"),
    (bpt::GROIN, "groin.png"),
    (bpt::UPPER_LEG_L, "upperleg_left.png"),
    (bpt::UPPER_LEG_R, "upperleg_right.png"),
    (bpt::LOWER_LEG_L, "lowerleg_left.png"),
    (bpt::LOWER_LEG_R, "lowerleg_right.png"),
    (bpt::FOOT_L, "foot_left.png"),
    (bpt::FOOT_R, "foot_right.png"),
];

/// zombie.ui.NewHealthPanel's fields beyond NewWindow's.
pub struct NewHealthPanel {
    pub window: NewWindow,
    pub body_outline: Tex,
    /// handL .. footR, in PARTS' order
    pub parts: Vec<Rc<UIBodyPartObject>>,
    pub health_bar: Tex,
    pub health_bar_back: Tex,
    pub health_icon: Tex,
    /// `parentChar`
    pub parent_char: Weak<IsoPlayerObject>,
}

/// A NewHealthPanel as a Lua value (identity: the Rc).
pub struct NewHealthPanelObject {
    pub element: UIElementObject,
    pub panel: RefCell<NewHealthPanel>,
}

impl Userdata for NewHealthPanelObject {
    fn class(&self) -> &'static JavaClass {
        crate::zombie::lua::exposer::class_named("zombie.ui.NewHealthPanel")
    }
    fn java_to_string(&self) -> String {
        format!(
            "zombie.ui.NewHealthPanel@{:x}",
            crate::zombie::lua::exposed_methods::hash(self)
        )
    }
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
}

impl NewHealthPanelObject {
    /// zombie.ui.NewHealthPanel.<init>(int x, int y, IsoGameCharacter parentCharacter): NewWindow(x, y, 10, 10,
    /// true) with its close button, `resizeToFitY` false, not visible; the heart, the health bar textures and
    /// `media/ui/BodyDamage/<sex>_base.png`; the size from them; then the seventeen UI_BodyParts at the outline's
    /// offset, added as children after the close button. `NewHealthPanel.instance` is not kept (nothing reads it).
    /// Returns None when the body outline is missing (the original's NullPointerException at getWidth).
    pub fn new(
        x: i32,
        y: i32,
        chr: &Rc<IsoPlayerObject>,
        female: bool,
        tex: &mut TextureLoader<'_>,
    ) -> Option<Rc<NewHealthPanelObject>> {
        let mut element = UIElement::new(None);
        let mut window = NewWindow::new(&mut element, x, y, 10, 10, true, tex);
        window.resize_to_fit_y = false;
        element.visible = false;
        let health_icon = tex("media/ui/Heart_On.png");
        let health_bar_back = tex("media/ui/BodyDamage/DamageBar_Vert.png");
        let health_bar = tex("media/ui/BodyDamage/DamageBar_Vert_Fill.png");
        let sex = if female { "female" } else { "male" };
        let body_outline = tex(&format!("media/ui/BodyDamage/{sex}_base.png"));
        let (ow, oh) = body_outline.as_ref().map(|t| (t.1, t.2))?;
        let body_outline_x = ow - 123 + 2;
        let body_outline_y = oh - 302 + 2;
        let icon_w = health_icon.as_ref().map(|t| t.1)?;
        let title_right_h = window.title_right.as_ref().map(|t| t.2)?;
        element.width = (ow + icon_w + 10) as f32;
        element.height = (270 + title_right_h + 5) as f32;
        let parts = PARTS
            .iter()
            .map(|(ty, file)| {
                Rc::new(UIBodyPartObject::new(
                    *ty,
                    (body_outline_x, body_outline_y),
                    file,
                    chr,
                    female,
                    false,
                    tex,
                ))
            })
            .collect::<Vec<_>>();
        let close = window.close_button.clone();
        let o = Rc::new(NewHealthPanelObject {
            element: UIElementObject(RefCell::new(element)),
            panel: RefCell::new(NewHealthPanel {
                window,
                body_outline,
                parts: parts.clone(),
                health_bar,
                health_bar_back,
                health_icon,
                parent_char: Rc::downgrade(chr),
            }),
        });
        let me: Rc<dyn Userdata> = o.clone();
        if let Some(c) = close {
            let c: Rc<dyn Userdata> = c;
            super::ui_element::add_child(&me, &c).ok()?;
        }
        for p in parts {
            let p: Rc<dyn Userdata> = p;
            super::ui_element::add_child(&me, &p).ok()?;
        }
        Some(o)
    }
}
