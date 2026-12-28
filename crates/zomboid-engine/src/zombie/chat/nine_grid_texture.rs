//! zombie.chat.NineGridTexture
use crate::zombie::core::sprite_renderer::SpriteRenderer;
use crate::zombie::core::textures::texture::TextureRef;

/// Its nine pictures, from the top left to the bottom right, line by line
pub struct NineGridTexture {
    grid: [Option<TextureRef>; 9],
    outer: i32,
}

impl NineGridTexture {
    /// zombie.chat.NineGridTexture.<init>, `texture` being Texture.getSharedTexture
    pub fn new(
        base: &str,
        outer: i32,
        mut texture: impl FnMut(&str) -> Option<TextureRef>,
    ) -> NineGridTexture {
        let names = [
            "topleft", "topmid", "topright", "left", "mid", "right", "botleft", "botmid",
            "botright",
        ];
        NineGridTexture {
            grid: names.map(|n| texture(&format!("{base}_{n}"))),
            outer,
        }
    }

    /// zombie.chat.NineGridTexture.renderInnerBased
    pub fn render_inner_based(
        &self,
        sr: &mut SpriteRenderer,
        [x, mut y, w, mut h]: [i32; 4],
        [r, g, b, a]: [f32; 4],
    ) {
        y += 5;
        h -= 7;
        let o = self.outer;
        let columns = [(x - o, o), (x, w), (x + w, o)];
        let rows = [(y - o, o), (y, h), (y + h, o)];
        for (i, tex) in self.grid.iter().enumerate() {
            let ((x, w), (y, h)) = (columns[i % 3], rows[i / 3]);
            sr.renderi(tex.as_ref(), x, y, w, h, r, g, b, a);
        }
    }
}
