//! zombie.gameStates.TISLogoState: the first start-up state (GameWindow.init adds it before the TermsOfServiceState
//! unless debug turns it off): The Indie Stone logo, then the attribution screen (General Arcade, Vertex Break,
//! Arrival, FMOD with its line of text), each faded in, held and faded out; the left button, Enter, Space or Escape
//! skips to the end. Not ported: Core.StartFrame/EndFrame/StartFrameUI/EndFrameUI around the draws (as for the other
//! states, the port's frame has no GL clear or FBO) and `UIManager.useUiFbo` (false in the port).
use crate::zombie::game_states::game_state_machine::StateAction;
use std::path::Path;

use crate::zombie::core::sprite_renderer::SpriteRenderer;
use crate::zombie::core::textures::texture::{PngSize, TextureRef, Textures};
use crate::zombie::game_time::GameTime;
use crate::zombie::zomboid_file_system::ZomboidFileSystem;

/// The line under the FMOD logo
pub const FMOD_TEXT: &str = "Made with FMOD Studio by Firelight Technologies Pty Ltd.";

/// The logo files, in the order of the fields (logoTis, logoFmod, logoGa, logoAr, logoVb).
pub const LOGOS: [&str; 5] = [
    "media/ui/Logos/TheIndieStoneLogo_Lineart_White.png",
    "media/ui/Logos/FMOD.png",
    "media/ui/Logos/GeneralArcade.png",
    "media/ui/Logos/Arrival.png",
    "media/ui/Logos/VertexBreak.png",
];

/// zombie.gameStates.TISLogoState.LogoElement
#[derive(Clone, Debug, Default)]
pub struct LogoElement {
    pub texture: Option<TextureRef>,
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
}

impl LogoElement {
    /// zombie.gameStates.TISLogoState.LogoElement (the constructor): Texture.getSharedTexture, its width and height.
    pub fn new(
        textures: &mut Textures,
        fs: &ZomboidFileSystem,
        root: &Path,
        name: &str,
    ) -> LogoElement {
        let texture = textures.get_shared_texture(fs, Some(name));
        LogoElement::from_texture(texture, root, &mut textures.png_size)
    }

    /// The constructor after getSharedTexture: the texture's width and height (0 without one).
    pub fn from_texture(
        texture: Option<TextureRef>,
        root: &Path,
        png: &mut PngSize,
    ) -> LogoElement {
        let mut e = LogoElement {
            texture,
            ..Default::default()
        };
        if let Some(t) = &e.texture {
            let mut t = t.borrow_mut();
            e.width = t.get_width(root, png);
            e.height = t.get_height(root, png);
        }
        e
    }

    /// zombie.gameStates.TISLogoState.centerOnScreen (LogoElement's)
    pub fn center_on_screen(&mut self, screen_w: i32, screen_h: i32) {
        self.x = (screen_w - self.width) / 2;
        self.y = (screen_h - self.height) / 2;
    }

    /// zombie.gameStates.TISLogoState.setBounds (LogoElement's)
    pub fn set_bounds(&mut self, x: i32, y: i32, w: i32, h: i32) {
        self.x = x;
        self.y = y;
        self.width = w;
        self.height = h;
    }

    fn is_ready(&self) -> bool {
        self.texture.as_ref().is_some_and(|t| t.borrow().ready)
    }

    /// zombie.gameStates.TISLogoState.LogoElement.render: the texture fitted into the bounds keeping its aspect,
    /// centred, at `alpha`; `text_below` centred 16 px under it in TextManager's default font.
    pub fn render(&self, f: &mut LogoFrame<'_>, alpha: f32, text_below: Option<&str>) {
        let Some(tex) = self.texture.as_ref().filter(|_| self.is_ready()) else {
            return;
        };
        let (tw, th) = {
            let mut t = tex.borrow_mut();
            (t.get_width(f.root, f.png), t.get_height(f.root, f.png))
        };
        let mut width = self.width as f32;
        let mut height = self.height as f32;
        let ratio = (width / tw as f32).min(height / th as f32);
        width = tw as f32 * ratio;
        height = th as f32 * ratio;
        f.sr.indie_enable_blend();
        f.sr.indie_gl_blend_func(770, 771);
        f.sr.populating.get_active_state().render(
            Some(tex),
            self.x as f32 + (self.width as f32 - width) / 2.0,
            self.y as f32 + (self.height as f32 - height) / 2.0,
            width,
            height,
            1.0,
            1.0,
            1.0,
            alpha,
        );
        if let Some(text) = text_below {
            let text_y = self.y as f32 + (self.height as f32 - height) / 2.0 + height + 16.0;
            (f.draw_string_centre)(
                f.sr,
                f64::from(self.x as f32 + self.width as f32 / 2.0),
                f64::from(text_y),
                text,
                alpha,
            );
        }
    }
}

/// TextManager.instance.DrawStringCentre(x, y, text, 1, 1, 1, alpha), the host's.
pub type DrawStringCentre<'a> = dyn FnMut(&mut SpriteRenderer, f64, f64, &str, f32) + 'a;

/// What a render needs from the rest of the client.
pub struct LogoFrame<'a> {
    pub sr: &'a mut SpriteRenderer,
    pub draw_string_centre: &'a mut DrawStringCentre<'a>,
    /// Core.getScreenWidth/Height and getOffscreenWidth/Height(0) (the same without the UI FBO)
    pub screen_w: i32,
    pub screen_h: i32,
    pub root: &'a Path,
    pub png: &'a mut PngSize,
}

/// zombie.gameStates.TISLogoState's fields.
#[derive(Clone, Debug)]
pub struct TISLogoState {
    pub alpha: f32,
    pub alpha_step: f32,
    pub logo_display_time: f32,
    pub screen_number: i32,
    pub stage: i32,
    pub target_alpha: f32,
    pub no_render: bool,
    /// logoTis, logoFmod, logoGa, logoAr, logoVb
    pub logo_tis: LogoElement,
    pub logo_fmod: LogoElement,
    pub logo_ga: LogoElement,
    pub logo_ar: LogoElement,
    pub logo_vb: LogoElement,
}

impl Default for TISLogoState {
    /// The field initialisers without the textures (LogoElements with a null texture draw nothing).
    fn default() -> Self {
        TISLogoState {
            alpha: 0.0,
            alpha_step: 0.02,
            logo_display_time: 20.0,
            screen_number: 1,
            stage: 0,
            target_alpha: 0.0,
            no_render: false,
            logo_tis: Default::default(),
            logo_fmod: Default::default(),
            logo_ga: Default::default(),
            logo_ar: Default::default(),
            logo_vb: Default::default(),
        }
    }
}

impl TISLogoState {
    /// zombie.gameStates.TISLogoState.<init>: the field initialisers, the five LogoElements in field order.
    pub fn new(textures: &mut Textures, fs: &ZomboidFileSystem, root: &Path) -> TISLogoState {
        let [tis, fmod, ga, ar, vb] = LOGOS.map(|n| LogoElement::new(textures, fs, root, n));
        TISLogoState {
            logo_tis: tis,
            logo_fmod: fmod,
            logo_ga: ga,
            logo_ar: ar,
            logo_vb: vb,
            ..Default::default()
        }
    }

    /// zombie.gameStates.TISLogoState.enter: UIManager.suspend (`ui_suspend`) = true, alpha 0, target 1.
    pub fn enter(&mut self, ui_suspend: &mut bool) {
        *ui_suspend = true;
        self.alpha = 0.0;
        self.target_alpha = 1.0;
    }

    /// zombie.gameStates.TISLogoState.exit: UIManager.suspend (`ui_suspend`) = false.
    pub fn exit(&mut self, ui_suspend: &mut bool) {
        *ui_suspend = false;
    }

    /// zombie.gameStates.TISLogoState.update. `left_down`: Mouse.isLeftDown(); `key_down`: GameKeyboard.isKeyDown
    /// (28 Enter, 57 Space, 1 Escape).
    pub fn update(
        &mut self,
        gt: &GameTime,
        left_down: bool,
        key_down: impl Fn(usize) -> bool,
    ) -> StateAction {
        if left_down || key_down(28) || key_down(57) || key_down(1) {
            self.stage = 3;
        }
        if self.stage == 0 {
            self.target_alpha = 1.0;
            if self.alpha == 1.0 {
                self.stage = 1;
                self.logo_display_time = 20.0;
            }
        }
        if self.stage == 1 {
            self.logo_display_time -= gt.get_thirty_fps_multiplier();
            if self.logo_display_time <= 0.0 {
                self.stage = 2;
            }
        }
        if self.stage == 2 {
            self.target_alpha = 0.0;
            if self.alpha == 0.0 {
                if self.screen_number == 1 {
                    self.screen_number = 2;
                    self.stage = 0;
                } else {
                    self.stage = 3;
                }
            }
        }
        if self.stage == 3 {
            self.target_alpha = 0.0;
            if self.alpha == 0.0 {
                self.no_render = true;
                return StateAction::Continue;
            }
        }
        if self.alpha < self.target_alpha {
            self.alpha += self.alpha_step * gt.get_multiplier();
            if self.alpha > self.target_alpha {
                self.alpha = self.target_alpha;
            }
        } else if self.alpha > self.target_alpha {
            self.alpha -= self.alpha_step * gt.get_multiplier();
            if self.stage == 3 {
                self.alpha -= self.alpha_step * gt.get_multiplier();
            }
            if self.alpha < self.target_alpha {
                self.alpha = self.target_alpha;
            }
        }
        StateAction::Remain
    }

    /// zombie.gameStates.TISLogoState.render: the black screen quad, then the TIS logo centred (screen 1) or the
    /// attribution (screen 2); after the state ended (`noRender`) the black quad only.
    pub fn render(&mut self, f: &mut LogoFrame<'_>) {
        f.sr.renderi(None, 0, 0, f.screen_w, f.screen_h, 0.0, 0.0, 0.0, 1.0);
        if self.no_render {
            return;
        }
        if self.screen_number == 1 {
            self.logo_tis.center_on_screen(f.screen_w, f.screen_h);
            self.logo_tis.render(f, self.alpha, None);
        }
        if self.screen_number == 2 {
            self.render_attribution(f);
        }
    }

    /// zombie.gameStates.TISLogoState.renderAttribution: four logos on a 2x2 grid around the screen centre
    /// (General Arcade top left, Vertex Break bottom left, Arrival top right, FMOD bottom right with its text).
    fn render_attribution(&mut self, f: &mut LogoFrame<'_>) {
        let (sw, sh) = (f.screen_w, f.screen_h);
        let mut per_w = sw / 4;
        let mut per_h = per_w;
        if sh / 3 < per_w {
            per_w = sh / 3;
            per_h = per_w;
        }
        let cx1 = sw / 2 - per_w / 4 - per_w / 2;
        let cx2 = sw / 2 + per_w / 4 + per_w / 2;
        let cy1 = sh / 2 - per_h / 8 - per_h / 2;
        let cy2 = sh / 2 + per_h / 8 + per_h / 2;
        let alpha = self.alpha;
        for (e, cx, cy, text) in [
            (&mut self.logo_ga, cx1, cy1, None),
            (&mut self.logo_vb, cx1, cy2, None),
            (&mut self.logo_ar, cx2, cy1, None),
            (&mut self.logo_fmod, cx2, cy2, Some(FMOD_TEXT)),
        ] {
            if e.is_ready() {
                e.set_bounds(cx - per_w / 2, cy - per_h / 2, per_w, per_h);
                e.render(f, alpha, text);
            }
        }
    }
}
