//! zombie.core.textures.TextureDraw: one queued draw of the sprite renderer (a quad, or a GL state change).
//!
//! Only what UIManager.render reaches is ported: the quad (untextured, or with a ready texture) and the GL state
//! entries GLState and UIElement's stencil methods emit. The other types, the second and third textures, `flipped` from the texture (`Texture.flip`
//! is not in the port's Texture: false), the z/chunkDepth statics (always 0 here) and `postRender` are not ported.

use std::rc::Rc;

use crate::zombie::core::opengl::vbo_renderer::Run;

/// zombie.core.textures.TextureDraw.Type (the constants the port queues; the enum has many more).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Type {
    #[default]
    GlDraw,
    GlEnable,
    GlDisable,
    GlBlendFuncSeparate,
    GlStencilMask,
    GlClear,
    GlStencilFunc,
    GlStencilOp,
    GlColorMask,
    GlAlphaFunc,
    /// A GenericDrawer's own draws (`TextureDraw.drawer`)
    DrawModel,
}

impl Type {
    /// The Java constant's name (`Enum.toString`).
    pub fn name(self) -> &'static str {
        match self {
            Type::GlDraw => "glDraw",
            Type::GlEnable => "glEnable",
            Type::GlDisable => "glDisable",
            Type::GlBlendFuncSeparate => "glBlendFuncSeparate",
            Type::GlStencilMask => "glStencilMask",
            Type::GlClear => "glClear",
            Type::GlStencilFunc => "glStencilFunc",
            Type::GlStencilOp => "glStencilOp",
            Type::GlColorMask => "glColorMask",
            Type::GlAlphaFunc => "glAlphaFunc",
            Type::DrawModel => "DrawModel",
        }
    }
}

/// zombie.core.textures.TextureDraw, the fields the ported types write. `Default` is `new TextureDraw()`.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct TextureDraw {
    pub r#type: Type,
    pub tex: Option<super::texture::TextureRef>,
    pub flipped: bool,
    pub a: i32,
    pub b: i32,
    pub c: i32,
    pub d: i32,
    pub col0: i32,
    pub col1: i32,
    pub col2: i32,
    pub col3: i32,
    pub x0: f32,
    pub x1: f32,
    pub x2: f32,
    pub x3: f32,
    pub y0: f32,
    pub y1: f32,
    pub y2: f32,
    pub y3: f32,
    pub u0: f32,
    pub u1: f32,
    pub u2: f32,
    pub u3: f32,
    pub v0: f32,
    pub v1: f32,
    pub v2: f32,
    pub v3: f32,
    pub single_col: bool,
    pub f1: f32,
    /// Drawn while IsoObject.OutlineShader is on (media/shaders/outline.frag): `stepSize`, then `outlineColor`
    pub outline: Option<[f32; 6]>,
    /// The runs of a GenericDrawer (`drawer`), in window pixels
    pub drawer: Option<Rc<Vec<Run>>>,
}

impl TextureDraw {
    /// zombie.core.textures.TextureDraw.reset (the fields the port has).
    pub fn reset(&mut self) {
        self.r#type = Type::GlDraw;
        self.flipped = false;
        self.tex = None;
        self.drawer = None;
        self.outline = None;
        self.col0 = -1;
        self.col1 = -1;
        self.col2 = -1;
        self.col3 = -1;
        self.single_col = true;
        self.x0 = -1.0;
        self.x1 = -1.0;
        self.x2 = -1.0;
        self.x3 = -1.0;
        self.y0 = -1.0;
        self.y1 = -1.0;
        self.y2 = -1.0;
        self.y3 = -1.0;
    }

    /// zombie.core.textures.TextureDraw.Create(TextureDraw, Texture, x1..y4, int c1..c4, Consumer) with no
    /// modifier: the default UVs (0,0) (1,0) (1,1) (0,1), or the texture's xStart/yStart/xEnd/yEnd, then the
    /// 22-argument Create.
    #[allow(clippy::too_many_arguments)]
    pub fn create(
        &mut self,
        tex: Option<&super::texture::TextureRef>,
        x0: f32,
        y0: f32,
        x1: f32,
        y1: f32,
        x2: f32,
        y2: f32,
        x3: f32,
        y3: f32,
        c0: i32,
        c1: i32,
        c2: i32,
        c3: i32,
    ) {
        self.single_col = c0 == c1 && c0 == c2 && c0 == c3;
        self.x0 = x0;
        self.y0 = y0;
        self.x1 = x1;
        self.y1 = y1;
        self.x2 = x2;
        self.y2 = y2;
        self.x3 = x3;
        self.y3 = y3;
        self.col0 = c0;
        self.col1 = c1;
        self.col2 = c2;
        self.col3 = c3;
        let (mut u0, mut v0, mut u1, mut v1, mut u2, mut v2, mut u3, mut v3) =
            (0.0, 0.0, 1.0, 0.0, 1.0, 1.0, 0.0, 1.0);
        if let Some(t) = tex {
            let t = t.borrow();
            (u0, v0, u1, v1, u2, v2, u3, v3) = (
                t.x_start, t.y_start, t.x_end, t.y_start, t.x_end, t.y_end, t.x_start, t.y_end,
            );
        }
        self.tex = tex.cloned();
        self.u0 = u0;
        self.u1 = u1;
        self.u2 = u2;
        self.u3 = u3;
        self.v0 = v0;
        self.v1 = v1;
        self.v2 = v2;
        self.v3 = v3;
    }

    /// zombie.core.textures.TextureDraw.glEnable
    pub fn gl_enable(&mut self, a: i32) {
        self.r#type = Type::GlEnable;
        self.a = a;
    }

    /// zombie.core.textures.TextureDraw.glDisable
    pub fn gl_disable(&mut self, a: i32) {
        self.r#type = Type::GlDisable;
        self.a = a;
    }

    /// zombie.core.textures.TextureDraw.glBlendFuncSeparate
    pub fn gl_blend_func_separate(&mut self, a: i32, b: i32, c: i32, d: i32) {
        self.r#type = Type::GlBlendFuncSeparate;
        self.a = a;
        self.b = b;
        self.c = c;
        self.d = d;
    }

    /// zombie.core.textures.TextureDraw.glStencilMask
    pub fn gl_stencil_mask(&mut self, a: i32) {
        self.r#type = Type::GlStencilMask;
        self.a = a;
    }

    /// zombie.core.textures.TextureDraw.glClear
    pub fn gl_clear(&mut self, a: i32) {
        self.r#type = Type::GlClear;
        self.a = a;
    }

    /// zombie.core.textures.TextureDraw.glStencilFunc
    pub fn gl_stencil_func(&mut self, a: i32, b: i32, c: i32) {
        self.r#type = Type::GlStencilFunc;
        self.a = a;
        self.b = b;
        self.c = c;
    }

    /// zombie.core.textures.TextureDraw.glStencilOp
    pub fn gl_stencil_op(&mut self, a: i32, b: i32, c: i32) {
        self.r#type = Type::GlStencilOp;
        self.a = a;
        self.b = b;
        self.c = c;
    }

    /// zombie.core.textures.TextureDraw.glColorMask: the fourth value goes to `x0` (an int widened to float).
    pub fn gl_color_mask(&mut self, a: i32, b: i32, c: i32, d: i32) {
        self.r#type = Type::GlColorMask;
        self.a = a;
        self.b = b;
        self.c = c;
        self.x0 = d as f32;
    }

    /// zombie.core.textures.TextureDraw.glAlphaFunc
    pub fn gl_alpha_func(&mut self, a: i32, b: f32) {
        self.r#type = Type::GlAlphaFunc;
        self.a = a;
        self.f1 = b;
    }
}
