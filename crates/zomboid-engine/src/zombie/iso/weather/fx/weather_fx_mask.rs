//! zombie.iso.weather.fx.WeatherFxMask: the statics `init` sets. NOT PORTED: the drawing of the masks (rain and fog
//! cut out over the rooms) and what serves only it: the 30,000 masks PlayerFxMask.init makes in advance (heavy, and
//! empty until a frame draws), `initGlIds` (the debug keys' places in the blend modes) and `texWhite`.
use crate::zombie::iso::sprite::iso_sprite_manager::{IsoSpriteManager, SpriteRef};

/// zombie.iso.weather.fx.WeatherFxMask.PlayerFxMask, the fields without a frame.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PlayerFxMask {
    pub mask_enabled: bool,
    pub has_mask_to_draw: bool,
    pub is_first_square: bool,
}

/// zombie.iso.weather.fx.WeatherFxMask's statics.
#[derive(Clone, Debug, Default)]
pub struct WeatherFxMask {
    pub player_masks: Vec<PlayerFxMask>,
    pub floor_sprite: Option<SpriteRef>,
    pub wall_n_sprite: Option<SpriteRef>,
    pub wall_w_sprite: Option<SpriteRef>,
    pub wall_nw_sprite: Option<SpriteRef>,
    pub wall_se_sprite: Option<SpriteRef>,
}

impl WeatherFxMask {
    /// zombie.iso.weather.fx.WeatherFxMask.init, not on a server: four new player masks, the first one ready, and the
    /// sprites the masks are drawn with (IsoSpriteManager.getSprite: made when unknown).
    pub fn init(&mut self, sprites: &mut IsoSpriteManager) {
        self.player_masks = vec![
            PlayerFxMask {
                mask_enabled: false,
                has_mask_to_draw: true,
                is_first_square: true,
            };
            4
        ];
        self.player_masks[0].mask_enabled = true;
        let mut get = |name: &str| Some(sprites.get_sprite(name));
        self.floor_sprite = get("floors_interior_tilesandwood_01_16");
        self.wall_n_sprite = get("walls_interior_house_01_21");
        self.wall_w_sprite = get("walls_interior_house_01_20");
        self.wall_nw_sprite = get("walls_interior_house_01_22");
        self.wall_se_sprite = get("walls_interior_house_01_23");
    }
}
