//! zombie.core.SpriteRenderer, zombie.core.sprite.GenericSpriteRenderState / SpriteRenderState /
//! SpriteRenderStateUI, zombie.core.opengl.GLState and zombie.IndieGL: the queue of TextureDraws the main thread
//! fills each frame (the populating render state). One `SpriteRenderer` value per Lua state instead of the
//! `SpriteRenderer.instance` singleton; the render thread (ring buffer, `postRender`) is not ported.
//!
//! Not ported: the cutaway textures, `wallShaderTexRender` and the vertex-colour arrays of
//! GenericSpriteRenderState (null / -1 until the world renderer sets them), the FBO styles (UIManager.useUiFbo is
//! false here), the player cameras of SpriteRenderState.
use super::color::color_to_abgr;
use super::textures::texture::TextureRef;
use super::textures::texture_draw::TextureDraw;

/// The Style a queued sprite carries (zombie.core.Styles.*; only TransparentStyle so far).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Style {
    #[default]
    TransparentStyle,
}

impl Style {
    /// `getClass().getSimpleName()`
    pub fn name(self) -> &'static str {
        match self {
            Style::TransparentStyle => "TransparentStyle",
        }
    }
}

/// zombie.core.sprite.GenericSpriteRenderState: the sprites and their styles, `numSprites` long.
#[derive(Default)]
pub struct GenericSpriteRenderState {
    /// `sprite`: the slots made so far (`liveSprites` of them); the first `num_sprites` are queued.
    pub sprite: Vec<TextureDraw>,
    pub style: Vec<Style>,
    pub num_sprites: usize,
    pub default_style: Style,
    /// IsoObject.OutlineShader, while it is on: the first sprite under it and its uniforms
    outline: Option<(usize, [f32; 6])>,
}

impl GenericSpriteRenderState {
    /// IsoObject.OutlineShader.StartShader, setOutlineColor and setStepSize: the shader's `uniforms` (`stepSize`, then
    /// `outlineColor`) for the sprites queued until `end_outline`
    pub fn start_outline(&mut self, uniforms: [f32; 6]) {
        self.outline = Some((self.num_sprites, uniforms));
    }

    /// zombie.IndieGL.EndShader after `start_outline`
    pub fn end_outline(&mut self) {
        if let Some((from, uniforms)) = self.outline.take() {
            for d in &mut self.sprite[from..self.num_sprites] {
                d.outline = Some(uniforms);
            }
        }
    }

    /// zombie.core.sprite.GenericSpriteRenderState.CheckSpriteSlots: the next slot exists (a new TextureDraw).
    fn check_sprite_slots(&mut self) {
        if self.sprite.len() == self.num_sprites {
            self.sprite.push(TextureDraw::default());
            self.style.push(Style::default());
        }
    }

    /// zombie.core.sprite.GenericSpriteRenderState.clear: releaseUnusedSprites (at most 8 of the slots above the
    /// last frame's `numSprites`, from the top, go back to null: a later frame gets a new TextureDraw there), then
    /// `numSprites = 0`. The postRender list and the cached chunk index map are not ported.
    pub fn clear(&mut self) {
        let mut n = 0;
        while n < 8 && self.sprite.len() > self.num_sprites {
            self.sprite.pop();
            self.style.pop();
            n += 1;
        }
        self.num_sprites = 0;
    }

    /// zombie.core.sprite.GenericSpriteRenderState.render(Texture, float x, y, width, height, r, g, b, a, Consumer)
    /// with a null modifier (a texture that is not ready queues nothing), on the branch without cutaways or wall
    /// shader.
    #[allow(clippy::too_many_arguments)]
    pub fn render(
        &mut self,
        tex: Option<&TextureRef>,
        x: f32,
        y: f32,
        width: f32,
        height: f32,
        r: f32,
        g: f32,
        b: f32,
        a: f32,
    ) {
        if tex.is_some_and(|t| !t.borrow().ready) {
            return;
        }
        if a != 0.0 {
            self.check_sprite_slots();
            let n = self.num_sprites;
            self.sprite[n].reset();
            let col0 = color_to_abgr(r, g, b, a);
            let x2 = x + width;
            let y2 = y + height;
            self.sprite[n].create(tex, x, y, x2, y, x2, y2, x, y2, col0, col0, col0, col0);
            self.style[n] = self.default_style;
            self.num_sprites += 1;
        }
    }

    /// zombie.core.sprite.GenericSpriteRenderState.renderline(Texture, float x1, y1, x2, y2, r, g, b, a, thickness)
    /// (SpriteRenderer.renderline's int ends widened): a quad around the segment, its corners by the ends' order;
    /// no alpha test, and the slot is taken even when no branch matches (a NaN end).
    #[allow(clippy::too_many_arguments)]
    pub fn renderline(
        &mut self,
        tex: Option<&TextureRef>,
        [x1, y1, x2, y2]: [f32; 4],
        r: f32,
        g: f32,
        b: f32,
        a: f32,
        thickness: f32,
    ) {
        self.check_sprite_slots();
        let n = self.num_sprites;
        self.sprite[n].reset();
        let t = thickness;
        let c = color_to_abgr(r, g, b, a);
        let q = if x1 <= x2 && y1 <= y2 {
            Some([
                x1 + t,
                y1 - t,
                x2 + t,
                y2 - t,
                x2 - t,
                y2 + t,
                x1 - t,
                y1 + t,
            ])
        } else if x1 >= x2 && y1 >= y2 {
            Some([
                x1 + t,
                y1 - t,
                x1 - t,
                y1 + t,
                x2 - t,
                y2 + t,
                x2 + t,
                y2 - t,
            ])
        } else if x1 >= x2 && y1 <= y2 {
            Some([
                x2 - t,
                y2 - t,
                x1 - t,
                y1 - t,
                x1 + t,
                y1 + t,
                x2 + t,
                y2 + t,
            ])
        } else if x1 <= x2 && y1 >= y2 {
            Some([
                x1 - t,
                y1 - t,
                x1 + t,
                y1 + t,
                x2 + t,
                y2 + t,
                x2 - t,
                y2 - t,
            ])
        } else {
            None
        };
        if let Some([a0, b0, a1, b1, a2, b2, a3, b3]) = q {
            self.sprite[n].create(tex, a0, b0, a1, b1, a2, b2, a3, b3, c, c, c, c);
        }
        self.style[n] = self.default_style;
        self.num_sprites += 1;
    }

    /// zombie.core.sprite.GenericSpriteRenderState.renderPoly(float x1, y1, x2, y2, x3, y3, x4, y4, r, g, b, a): an
    /// untextured quad of the four corners, one colour, no alpha test.
    #[allow(clippy::too_many_arguments)]
    pub fn render_poly(
        &mut self,
        [x1, y1, x2, y2, x3, y3, x4, y4]: [f32; 8],
        r: f32,
        g: f32,
        b: f32,
        a: f32,
    ) {
        self.check_sprite_slots();
        let n = self.num_sprites;
        self.sprite[n].reset();
        let c = color_to_abgr(r, g, b, a);
        self.sprite[n].create(None, x1, y1, x2, y2, x3, y3, x4, y4, c, c, c, c);
        self.style[n] = self.default_style;
        self.num_sprites += 1;
    }

    /// zombie.core.sprite.GenericSpriteRenderState.render(Texture, float x, y, width, height, r, g, b, a, u1, v1,
    /// u2, v2, u3, v3, u4, v4, Consumer) with a null modifier: unlike the overload above, no readiness check.
    /// `uv`: the four corners' (u, v), top left, top right, bottom right, bottom left.
    #[allow(clippy::too_many_arguments)]
    pub fn render_uv(
        &mut self,
        tex: Option<&TextureRef>,
        x: f32,
        y: f32,
        width: f32,
        height: f32,
        r: f32,
        g: f32,
        b: f32,
        a: f32,
        uv: [f32; 8],
    ) {
        if a != 0.0 {
            self.check_sprite_slots();
            let n = self.num_sprites;
            let d = &mut self.sprite[n];
            d.reset();
            let col = color_to_abgr(r, g, b, a);
            let x2 = x + width;
            let y2 = y + height;
            d.create(tex, x, y, x2, y, x2, y2, x, y2, col, col, col, col);
            [d.u0, d.v0, d.u1, d.v1, d.u2, d.v2, d.u3, d.v3] = uv;
            self.style[n] = self.default_style;
            self.num_sprites += 1;
        }
    }

    /// zombie.core.SpriteRenderer.render(Texture, double x1, y1, ..., x4, y4, the corners' colours, Consumer): one
    /// colour for the four corners.
    pub fn render_texture_quad(&mut self, tex: &TextureRef, xy: [f32; 8], [r, g, b, a]: [f32; 4]) {
        if !tex.borrow().ready {
            return;
        }
        self.check_sprite_slots();
        let n = self.num_sprites;
        self.sprite[n].reset();
        let c = color_to_abgr(r, g, b, a);
        let [x0, y0, x1, y1, x2, y2, x3, y3] = xy;
        self.sprite[n].create(Some(tex), x0, y0, x1, y1, x2, y2, x3, y3, c, c, c, c);
        self.style[n] = self.default_style;
        self.num_sprites += 1;
    }

    /// zombie.core.sprite.GenericSpriteRenderState.render(Texture, double x1, y1, ..., x4, y4, u1, v1, ..., u4, v4, r,
    /// g, b, a): the corners and their UVs, one colour, no readiness check.
    pub fn render_quad_uv(
        &mut self,
        tex: &TextureRef,
        xy: [f32; 8],
        uv: [f32; 8],
        [r, g, b, a]: [f32; 4],
    ) {
        self.check_sprite_slots();
        let n = self.num_sprites;
        let d = &mut self.sprite[n];
        d.reset();
        let c = color_to_abgr(r, g, b, a);
        let [x0, y0, x1, y1, x2, y2, x3, y3] = xy;
        d.create(Some(tex), x0, y0, x1, y1, x2, y2, x3, y3, c, c, c, c);
        [d.u0, d.v0, d.u1, d.v1, d.u2, d.v2, d.u3, d.v3] = uv;
        self.style[n] = self.default_style;
        self.num_sprites += 1;
    }

    /// The world map Drawer's untextured VBORenderer quads and triangles (WorldMapRenderer.Drawer draws through
    /// its own GL calls on the render thread; here as one TextureDraw each, in the UI's order): four corners (top
    /// left, top right, bottom right, bottom left; a triangle repeats its last corner), one colour each.
    pub fn render_quad_colors(&mut self, xy: [f32; 8], cols: [[f32; 4]; 4]) {
        self.check_sprite_slots();
        let n = self.num_sprites;
        self.sprite[n].reset();
        let c = cols.map(|[r, g, b, a]| color_to_abgr(r, g, b, a));
        let [x0, y0, x1, y1, x2, y2, x3, y3] = xy;
        self.sprite[n].create(None, x0, y0, x1, y1, x2, y2, x3, y3, c[0], c[1], c[2], c[3]);
        self.style[n] = self.default_style;
        self.num_sprites += 1;
    }

    /// zombie.core.sprite.GenericSpriteRenderState.drawGeneric: a GenericDrawer in the stream; here the runs its
    /// render would draw, already in window pixels.
    pub fn draw_generic(&mut self, runs: std::rc::Rc<Vec<super::opengl::vbo_renderer::Run>>) {
        self.check_sprite_slots();
        let n = self.num_sprites;
        self.sprite[n].reset();
        self.sprite[n].r#type = super::textures::texture_draw::Type::DrawModel;
        self.sprite[n].drawer = Some(runs);
        self.style[n] = self.default_style;
        self.num_sprites += 1;
    }

    /// zombie.core.sprite.GenericSpriteRenderState.glEnable
    pub fn gl_enable(&mut self, a: i32) {
        self.check_sprite_slots();
        self.sprite[self.num_sprites].gl_enable(a);
        self.style[self.num_sprites] = Style::TransparentStyle;
        self.num_sprites += 1;
    }

    /// zombie.core.sprite.GenericSpriteRenderState.glDisable
    pub fn gl_disable(&mut self, a: i32) {
        self.check_sprite_slots();
        self.sprite[self.num_sprites].gl_disable(a);
        self.style[self.num_sprites] = self.default_style;
        self.num_sprites += 1;
    }

    /// zombie.core.sprite.GenericSpriteRenderState.glBlendFuncSeparate
    pub fn gl_blend_func_separate(&mut self, a: i32, b: i32, c: i32, d: i32) {
        self.check_sprite_slots();
        self.sprite[self.num_sprites].gl_blend_func_separate(a, b, c, d);
        self.style[self.num_sprites] = Style::TransparentStyle;
        self.num_sprites += 1;
    }

    /// zombie.core.sprite.GenericSpriteRenderState.glStencilMask
    pub fn gl_stencil_mask(&mut self, a: i32) {
        self.check_sprite_slots();
        self.sprite[self.num_sprites].gl_stencil_mask(a);
        self.style[self.num_sprites] = Style::TransparentStyle;
        self.num_sprites += 1;
    }

    /// zombie.core.sprite.GenericSpriteRenderState.glClear
    pub fn gl_clear(&mut self, a: i32) {
        self.check_sprite_slots();
        self.sprite[self.num_sprites].gl_clear(a);
        self.style[self.num_sprites] = Style::TransparentStyle;
        self.num_sprites += 1;
    }

    /// zombie.core.sprite.GenericSpriteRenderState.glStencilFunc
    pub fn gl_stencil_func(&mut self, a: i32, b: i32, c: i32) {
        self.check_sprite_slots();
        self.sprite[self.num_sprites].gl_stencil_func(a, b, c);
        self.style[self.num_sprites] = Style::TransparentStyle;
        self.num_sprites += 1;
    }

    /// zombie.core.sprite.GenericSpriteRenderState.glStencilOp
    pub fn gl_stencil_op(&mut self, a: i32, b: i32, c: i32) {
        self.check_sprite_slots();
        self.sprite[self.num_sprites].gl_stencil_op(a, b, c);
        self.style[self.num_sprites] = Style::TransparentStyle;
        self.num_sprites += 1;
    }

    /// zombie.core.sprite.GenericSpriteRenderState.glColorMask
    pub fn gl_color_mask(&mut self, a: i32, b: i32, c: i32, d: i32) {
        self.check_sprite_slots();
        self.sprite[self.num_sprites].gl_color_mask(a, b, c, d);
        self.style[self.num_sprites] = Style::TransparentStyle;
        self.num_sprites += 1;
    }

    /// zombie.core.sprite.GenericSpriteRenderState.glAlphaFunc
    pub fn gl_alpha_func(&mut self, a: i32, b: f32) {
        self.check_sprite_slots();
        self.sprite[self.num_sprites].gl_alpha_func(a, b);
        self.style[self.num_sprites] = Style::TransparentStyle;
        self.num_sprites += 1;
    }
}

/// zombie.core.sprite.SpriteRenderState: the main sprite list and the UI one (SpriteRenderStateUI, `active` only
/// while it clears).
#[derive(Default)]
pub struct SpriteRenderState {
    pub main: GenericSpriteRenderState,
    pub state_ui: GenericSpriteRenderState,
    pub state_ui_active: bool,
}

impl SpriteRenderState {
    /// zombie.core.sprite.SpriteRenderState.getActiveState
    pub fn get_active_state(&mut self) -> &mut GenericSpriteRenderState {
        if self.state_ui_active {
            &mut self.state_ui
        } else {
            &mut self.main
        }
    }
}

/// zombie.core.opengl.IOpenGLState for one value: `set` queues the change when dirty or different.
#[derive(Clone, Copy)]
struct GlValue<T: Copy + PartialEq> {
    current: T,
    dirty: bool,
}

impl<T: Copy + PartialEq> GlValue<T> {
    fn new(current: T) -> Self {
        GlValue {
            current,
            dirty: true,
        }
    }

    /// zombie.core.opengl.IOpenGLState.set: true when `Set` runs.
    fn set(&mut self, value: T) -> bool {
        if self.dirty || value != self.current {
            self.dirty = false;
            self.current = value;
            true
        } else {
            false
        }
    }
}

/// zombie.core.opengl.GLState: the states the UI frame touches.
#[derive(Clone, Copy)]
struct GlState {
    /// GLState.Blend (CBlend: current value true)
    blend: GlValue<bool>,
    /// GLState.BlendFuncSeparate (Base4Ints: 0, 0, 0, 0)
    blend_func_separate: GlValue<[i32; 4]>,
    /// GLState.DepthTest (CDepthTest: current value false)
    depth_test: GlValue<bool>,
    /// GLState.AlphaFunc (BaseIntFloat: 0, 0.0)
    alpha_func: GlValue<(i32, f32)>,
    /// GLState.AlphaTest (BaseBoolean: current value true)
    alpha_test: GlValue<bool>,
    /// GLState.ColorMask (Base4Booleans: all false)
    color_mask: GlValue<[bool; 4]>,
    /// GLState.StencilFunc (Base3Ints: 0, 0, 0)
    stencil_func: GlValue<[i32; 3]>,
    /// GLState.StencilMask (CStencilMask: current value 255)
    stencil_mask: GlValue<i32>,
    /// GLState.StencilOp (Base3Ints: 0, 0, 0)
    stencil_op: GlValue<[i32; 3]>,
    /// GLState.StencilTest (BaseBoolean: current value true)
    stencil_test: GlValue<bool>,
}

impl Default for GlState {
    fn default() -> Self {
        GlState {
            blend: GlValue::new(true),
            blend_func_separate: GlValue::new([0; 4]),
            depth_test: GlValue::new(false),
            alpha_func: GlValue::new((0, 0.0)),
            alpha_test: GlValue::new(true),
            color_mask: GlValue::new([false; 4]),
            stencil_func: GlValue::new([0; 3]),
            stencil_mask: GlValue::new(255),
            stencil_op: GlValue::new([0; 3]),
            stencil_test: GlValue::new(true),
        }
    }
}

/// zombie.core.SpriteRenderer: the populating state and the GL state cache in front of it.
pub struct SpriteRenderer {
    /// `states.getPopulating()` (the render thread's two other states are not ported).
    pub populating: SpriteRenderState,
    /// SpriteRenderer.glBlendfuncEnabled
    pub gl_blendfunc_enabled: bool,
    gl_state: GlState,
    pub(crate) avatar_previews: bool,
    pub(crate) menu_avatars: Vec<crate::zombie::ui::ui_3d_model::MenuAvatar>,
}

impl Default for SpriteRenderer {
    fn default() -> Self {
        SpriteRenderer {
            populating: SpriteRenderState::default(),
            gl_blendfunc_enabled: true,
            gl_state: GlState::default(),
            avatar_previews: false,
            menu_avatars: Vec::new(),
        }
    }
}

impl SpriteRenderer {
    /// zombie.core.sprite.SpriteRenderState.prePopulating (the part the UI frame needs): both sprite lists cleared
    /// (SpriteRenderState.clear: the UI list, then the main one), TransparentStyle as the default style,
    /// GLState.startFrame (every state dirty).
    pub fn pre_populating(&mut self) {
        self.menu_avatars.clear();
        let p = &mut self.populating;
        p.state_ui.clear();
        p.main.clear();
        p.main.default_style = Style::TransparentStyle;
        self.gl_state.blend.dirty = true;
        self.gl_state.blend_func_separate.dirty = true;
        self.gl_state.depth_test.dirty = true;
        self.gl_state.alpha_func.dirty = true;
        self.gl_state.alpha_test.dirty = true;
        self.gl_state.color_mask.dirty = true;
        self.gl_state.stencil_func.dirty = true;
        self.gl_state.stencil_mask.dirty = true;
        self.gl_state.stencil_op.dirty = true;
        self.gl_state.stencil_test.dirty = true;
    }

    /// zombie.core.SpriteRenderer.renderPoly(float x1, y1, x2, y2, x3, y3, x4, y4, r, g, b, a)
    #[allow(clippy::too_many_arguments)]
    pub fn render_poly(&mut self, xy: [f32; 8], r: f32, g: f32, b: f32, a: f32) {
        self.populating
            .get_active_state()
            .render_poly(xy, r, g, b, a);
    }

    /// zombie.core.SpriteRenderer.renderi(Texture, int x, y, width, height, float r, g, b, a, Consumer) with a null
    /// modifier.
    #[allow(clippy::too_many_arguments)]
    pub fn renderi(
        &mut self,
        tex: Option<&TextureRef>,
        x: i32,
        y: i32,
        width: i32,
        height: i32,
        r: f32,
        g: f32,
        b: f32,
        a: f32,
    ) {
        self.populating.get_active_state().render(
            tex,
            x as f32,
            y as f32,
            width as f32,
            height as f32,
            r,
            g,
            b,
            a,
        );
    }

    /// zombie.IndieGL.enableBlend: GLState.Blend.set(TRUE) (CBlend.Set: SpriteRenderer.glEnable(GL_BLEND)).
    pub fn indie_enable_blend(&mut self) {
        if self.gl_state.blend.set(true) {
            self.populating.get_active_state().gl_enable(3042);
        }
    }

    /// zombie.IndieGL.disableDepthTest: GLState.DepthTest.set(FALSE) (CDepthTest.Set: glDisable(GL_DEPTH_TEST)).
    pub fn indie_disable_depth_test(&mut self) {
        if self.gl_state.depth_test.set(false) {
            self.populating.get_active_state().gl_disable(2929);
        }
    }

    /// zombie.IndieGL.glBlendFunc: GLState.BlendFuncSeparate.set(a, b, a, b) when glBlendfuncEnabled.
    pub fn indie_gl_blend_func(&mut self, a: i32, b: i32) {
        self.indie_gl_blend_func_separate(a, b, a, b);
    }

    /// zombie.IndieGL.glBlendFuncSeparate (CBlendFuncSeparate.Set: SpriteRenderer.glBlendFuncSeparate).
    pub fn indie_gl_blend_func_separate(&mut self, a: i32, b: i32, c: i32, d: i32) {
        if self.gl_blendfunc_enabled && self.gl_state.blend_func_separate.set([a, b, c, d]) {
            self.populating
                .get_active_state()
                .gl_blend_func_separate(a, b, c, d);
        }
    }

    /// zombie.IndieGL.glStencilMask: GLState.StencilMask.set (CStencilMask.Set: SpriteRenderer.glStencilMask).
    pub fn indie_gl_stencil_mask(&mut self, a: i32) {
        if self.gl_state.stencil_mask.set(a) {
            self.populating.get_active_state().gl_stencil_mask(a);
        }
    }

    /// zombie.IndieGL.enableStencilTest / disableStencilTest: GLState.StencilTest.set (CStencilTest.Set:
    /// glEnable / glDisable(GL_STENCIL_TEST)).
    pub fn indie_stencil_test(&mut self, on: bool) {
        if self.gl_state.stencil_test.set(on) {
            let st = self.populating.get_active_state();
            if on {
                st.gl_enable(2960);
            } else {
                st.gl_disable(2960);
            }
        }
    }

    /// zombie.IndieGL.enableAlphaTest / disableAlphaTest: GLState.AlphaTest.set (CAlphaTest.Set:
    /// glEnable / glDisable(GL_ALPHA_TEST)).
    pub fn indie_alpha_test(&mut self, on: bool) {
        if self.gl_state.alpha_test.set(on) {
            let st = self.populating.get_active_state();
            if on {
                st.gl_enable(3008);
            } else {
                st.gl_disable(3008);
            }
        }
    }

    /// zombie.IndieGL.glStencilFunc: GLState.StencilFunc.set (CStencilFunc.Set: SpriteRenderer.glStencilFunc).
    pub fn indie_gl_stencil_func(&mut self, a: i32, b: i32, c: i32) {
        if self.gl_state.stencil_func.set([a, b, c]) {
            self.populating.get_active_state().gl_stencil_func(a, b, c);
        }
    }

    /// zombie.IndieGL.glStencilOp: GLState.StencilOp.set (CStencilOp.Set: SpriteRenderer.glStencilOp).
    pub fn indie_gl_stencil_op(&mut self, a: i32, b: i32, c: i32) {
        if self.gl_state.stencil_op.set([a, b, c]) {
            self.populating.get_active_state().gl_stencil_op(a, b, c);
        }
    }

    /// zombie.IndieGL.glColorMask: GLState.ColorMask.set (CColorMask.Set: SpriteRenderer.glColorMask with 1/0).
    pub fn indie_gl_color_mask(&mut self, a: bool, b: bool, c: bool, d: bool) {
        if self.gl_state.color_mask.set([a, b, c, d]) {
            self.populating.get_active_state().gl_color_mask(
                i32::from(a),
                i32::from(b),
                i32::from(c),
                i32::from(d),
            );
        }
    }

    /// zombie.IndieGL.glAlphaFunc: GLState.AlphaFunc.set when glBlendfuncEnabled (CAlphaFunc.Set:
    /// SpriteRenderer.glAlphaFunc).
    pub fn indie_gl_alpha_func(&mut self, a: i32, b: f32) {
        if self.gl_blendfunc_enabled && self.gl_state.alpha_func.set((a, b)) {
            self.populating.get_active_state().gl_alpha_func(a, b);
        }
    }

    /// zombie.IndieGL.glClear: SpriteRenderer.glClear, queued with no state cache.
    pub fn indie_gl_clear(&mut self, a: i32) {
        self.populating.get_active_state().gl_clear(a);
    }
}
