//! zombie.iso.LosUtil: the size of its line-of-sight cache (`lineClear` is in `iso_grid_square`).

/// zombie.iso.LosUtil's statics `sizeX`, `sizeY`, `sizeZ`: what PerPlayerData.checkSize allocates `cachedresults` with.
/// NOT PORTED: the caches themselves (`cachedresults`, `cachecleared`); the lighting's own cache is fixed at 200 x 200.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LosUtil {
    pub size_x: i32,
    pub size_y: i32,
    pub size_z: i32,
}

impl Default for LosUtil {
    /// The static initialisers.
    fn default() -> Self {
        LosUtil {
            size_x: 200,
            size_y: 200,
            size_z: 16,
        }
    }
}

impl LosUtil {
    /// zombie.iso.LosUtil.init: each size at most 200.
    pub fn init(&mut self, width: i32, height: i32) {
        self.size_x = width.min(200);
        self.size_y = height.min(200);
    }
}
