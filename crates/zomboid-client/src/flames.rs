//! The flames and smoke of what burns (IsoFire, IsoFireplace, IsoBarbecue) and the flies over the corpses, between the
//! session, the player's tick and the world's picture. Drawn by `weather_renderer.rs` against the world's depth.
use std::cell::RefCell;

use zomboid_engine::zombie::lua::fire::Flames;

type At = (i32, i32, i32);

thread_local! {
    static FLAMES: RefCell<Flames> = RefCell::default();
    static FLIES: RefCell<Vec<At>> = const { RefCell::new(Vec::new()) };
}

/// The session's flames of this frame.
pub fn set(flames: Flames) {
    FLAMES.with(|f| *f.borrow_mut() = flames);
}

pub fn with<R>(f: impl FnOnce(&Flames) -> R) -> R {
    FLAMES.with(|v| f(&v.borrow()))
}

/// The squares that `hasFlies()`
pub fn set_flies(squares: impl Iterator<Item = At>) {
    FLIES.with(|f| {
        let mut f = f.borrow_mut();
        f.clear();
        f.extend(squares);
    });
}

pub fn flies() -> Vec<At> {
    FLIES.with(|f| f.borrow().clone())
}

/// A new game, or none
pub fn reset() {
    set(Flames::default());
    set_flies(std::iter::empty());
}

/// zombie.iso.sprite.CorpseFlies.render: the texture coordinates of the frame a square shows, of 8 x 7
pub fn flies_uv(frame: i32, (x, y, _): At, size: (i32, i32)) -> [f32; 4] {
    let n = (frame + x + y).rem_euclid(56);
    let (column, row) = (n % 8, n / 8);
    [
        (column * 128) as f32 / size.0 as f32,
        (row * 128) as f32 / size.1 as f32,
        ((column + 1) * 128) as f32 / size.0 as f32,
        ((row + 1) * 128) as f32 / size.1 as f32,
    ]
}

/// The screen rectangle (left, top, right, bottom) of a flame, from the top corner of its square: the texture's own size,
/// and where the trimmed part lies in it.
pub fn flame_rect(
    corner: [f32; 2],
    f: &zomboid_engine::zombie::lua::fire::Flame,
    (off_x, off_y, orig_w, orig_h): (i32, i32, i32, i32),
    (w, h): (i32, i32),
) -> [f32; 4] {
    let s = f.scale;
    let (mut x, mut y) = (corner[0] + f.offset[0], corner[1] + f.offset[1]);
    if !f.top_left {
        x -= orig_w as f32 * s / 2.0;
        y -= orig_h as f32 * s;
    }
    let (x, y) = (x + off_x as f32 * s, y + off_y as f32 * s);
    [x, y, x + w as f32 * s, y + h as f32 * s]
}

#[cfg(test)]
mod tests {
    use super::*;
    use zomboid_engine::zombie::lua::fire::Flame;

    #[test]
    fn a_flame_stands_in_the_middle_of_its_square() {
        let f = Flame {
            at: (0, 0, 0),
            fire: true,
            kind: 1,
            frame: 0,
            scale: 0.5,
            alpha: 1.0,
            offset: [0.0, 32.0],
            top_left: false,
        };
        // a 128 x 256 texture without a trimmed border: 64 wide and 128 high, its foot 32 below the corner
        let r = flame_rect([100.0, 200.0], &f, (0, 0, 128, 256), (128, 256));
        assert_eq!(r, [68.0, 104.0, 132.0, 232.0]);
        let r = flame_rect([100.0, 200.0], &f, (20, 40, 128, 256), (10, 30));
        assert_eq!(r, [78.0, 124.0, 83.0, 139.0]);
    }

    #[test]
    fn the_flies_of_neighbours_are_a_frame_apart() {
        assert_eq!(flies_uv(0, (0, 0, 0), (1024, 896))[..2], [0.0, 0.0]);
        assert_eq!(flies_uv(0, (4, 4, 0), (1024, 896))[..2], [0.0, 1.0 / 7.0]);
        assert_eq!(flies_uv(55, (1, 0, 0), (1024, 896))[..2], [0.0, 0.0]);
    }
}
