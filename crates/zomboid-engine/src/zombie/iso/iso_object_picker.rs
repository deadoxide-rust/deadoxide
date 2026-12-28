//! What is under the cursor: zombie.iso.IsoObjectPicker.ClickObject and the lists
//! zombie.iso.fboRenderChunk.FBORenderObjectPicker makes of them. The world scene, which knows where each object was
//! drawn, fills the list each frame at the cursor (`zomboid_scene`'s object_picker); the session's Lua picks from it.
//! NOT PORTED: corpses, vehicles, water, the characters.
use std::collections::HashSet;

type At = (i32, i32, i32);

/// zombie.iso.IsoObjectPicker.ClickObject of an object whose rectangle holds the cursor.
#[derive(Clone, Debug, PartialEq)]
pub struct ClickObject {
    pub at: At,
    /// the object's index in the square's `objects`
    pub index: usize,
    /// the drawn rectangle, in the pixels of the frame before the zoom
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
    /// where the trimmed texture starts in it, and its height
    pub texture_y: i32,
    pub texture_height: i32,
    /// FBORenderObjectPicker.renderLayerIndex
    pub layer: i32,
    /// ObjectRenderInfo.targetAlpha
    pub target_alpha: f32,
    /// `isMaskClicked` at the cursor
    pub mask: bool,
    /// `isMaskClicked` somewhere above and somewhere below the cursor in its column (the pane of a window)
    pub column: bool,
}

/// The objects at the cursor, in FBORenderObjectPicker.getClickObjects' order, and the squares seen so far.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ClickObjects {
    /// the cursor in the pixels of the frame before the zoom
    pub cursor: (f32, f32),
    pub objects: Vec<ClickObject>,
}

/// What the session keeps of the picking: UIManager.picked among them.
#[derive(Default)]
pub struct Picking {
    pub under: ClickObjects,
    /// the squares `lighting[0].bSeen()` holds for
    pub seen: HashSet<At>,
    /// UIManager.picked: the object's square and index, and `lx`, `ly`
    pub picked: Option<Picked>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Picked {
    pub at: At,
    pub index: usize,
    pub lx: i32,
    pub ly: i32,
}

impl ClickObject {
    /// ClickObject.contains
    pub fn contains(&self, (x, y): (f32, f32), z: i32) -> bool {
        x >= self.x as f32
            && y >= self.y as f32
            && x < (self.x + self.width) as f32
            && y < (self.y + self.height) as f32
            && self.at.2 == z
    }
    /// The bounds FBORenderObjectPicker.ContextPick tests, which are not `contains`'.
    pub fn context_contains(&self, (x, y): (f32, f32)) -> bool {
        x > self.x as f32
            && y > self.y as f32
            && x <= (self.x + self.width) as f32
            && y <= (self.y + self.height) as f32
    }
}

impl ClickObjects {
    /// The end of FBORenderObjectPicker.getClickObjects: by level, layer, then square. A stable sort, as List.sort.
    pub fn sort(&mut self) {
        self.objects.sort_by_key(|o| {
            (
                o.at.2,
                o.layer,
                o.at.0.wrapping_add(o.at.1.wrapping_mul(100_000)),
            )
        });
    }
}

/// The squares FBORenderObjectPicker.getObjectsAt looks at on one level, from the cursor's place on it.
pub fn squares_at(world_x: f32, world_y: f32, z: i32) -> [At; 7] {
    const LEFT: [(i32, i32); 7] = [(0, 0), (0, 1), (1, 1), (1, 2), (2, 2), (2, 3), (3, 3)];
    const RIGHT: [(i32, i32); 7] = [(0, 0), (1, 0), (1, 1), (2, 1), (2, 2), (3, 2), (3, 3)];
    // below the ground the original uses `%` and a cast, on it coordmodulof and fastfloor
    let (right, x, y) = if z < 0 {
        (
            world_x % 1.0 > world_y % 1.0,
            world_x as i32,
            world_y as i32,
        )
    } else {
        let part = |v: f32| v - v.floor();
        (
            part(world_x) > part(world_y),
            world_x.floor() as i32,
            world_y.floor() as i32,
        )
    };
    (if right { RIGHT } else { LEFT }).map(|(dx, dy)| (x + dx, y + dy, z))
}

/// IsoObjectPicker.comp over (score, square, object index): the best is last.
pub fn compare(a: (i32, At, usize), b: (i32, At, usize)) -> std::cmp::Ordering {
    a.0.cmp(&b.0).then_with(|| {
        if a.1 == b.1 {
            a.2.cmp(&b.2)
        } else {
            std::cmp::Ordering::Equal
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The pairs of leftSideXy / rightSideXy in the class file.
    #[test]
    fn the_squares_a_cursor_can_touch() {
        let l = squares_at(10.2, 20.7, 0);
        assert_eq!(l[1], (10, 21, 0));
        assert_eq!(l[6], (13, 23, 0));
        assert_eq!(squares_at(10.7, 20.2, 1)[1], (11, 20, 1));
    }
}
