//! zombie.worldMap.symbols.WorldMapSymbolCollisions: the boxes of the symbols, in the order they are laid out.

/// zombie.worldMap.symbols.WorldMapSymbolCollisions
#[derive(Clone, Debug, Default)]
pub struct WorldMapSymbolCollisions {
    /// x1, y1, x2, y2
    pub boxes: Vec<[f32; 4]>,
    pub collide: Vec<bool>,
}

impl WorldMapSymbolCollisions {
    pub fn clear(&mut self) {
        // the original clears `boxes` only: `collide` keeps growing and is read by box index
        self.boxes.clear();
    }

    /// zombie.worldMap.symbols.WorldMapSymbolCollisions.addBox: true when the box collides with an earlier one, which
    /// shrinks it to a dot
    pub fn add_box(&mut self, x: f32, y: f32, w: f32, h: f32, collide: bool) -> bool {
        let b2 = self.boxes.len();
        self.boxes.push([x, y, x + w, y + h]);
        self.collide.push(collide);
        if !collide {
            return false;
        }
        for b in 0..b2 {
            if self.is_collision_pair(b, b2) {
                let x = x + w / 2.0;
                let y = y + h / 2.0;
                // (y2 is y - 3 + 1, as written in the original)
                self.boxes[b2] = [x - 3.0 - 1.0, y - 3.0 - 1.0, x + 3.0 + 1.0, y - 3.0 + 1.0];
                return true;
            }
        }
        false
    }

    /// zombie.worldMap.symbols.WorldMapSymbolCollisions.isCollision(int, int)
    pub fn is_collision_pair(&self, b1: usize, b2: usize) -> bool {
        if self.collide.get(b1) != Some(&true) || self.collide.get(b2) != Some(&true) {
            return false;
        }
        let (Some(&[x1, y1, x2, y2]), Some(&[x3, y3, x4, y4])) =
            (self.boxes.get(b1), self.boxes.get(b2))
        else {
            return false;
        };
        x1 < x4 && x2 > x3 && y1 < y4 && y2 > y3
    }

    /// zombie.worldMap.symbols.WorldMapSymbolCollisions.isCollision(int)
    pub fn is_collision(&self, b1: usize) -> bool {
        (0..self.boxes.len()).any(|i| i != b1 && self.is_collision_pair(b1, i))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_second_of_two_overlapping_boxes_becomes_a_dot() {
        let mut c = WorldMapSymbolCollisions::default();
        assert!(!c.add_box(0.0, 0.0, 20.0, 20.0, true));
        assert!(!c.add_box(5.0, 5.0, 20.0, 20.0, false));
        assert!(c.add_box(10.0, 10.0, 20.0, 20.0, true));
        assert_eq!(c.boxes[2], [16.0, 16.0, 24.0, 18.0]);
        assert!(c.is_collision(0));
    }
}
