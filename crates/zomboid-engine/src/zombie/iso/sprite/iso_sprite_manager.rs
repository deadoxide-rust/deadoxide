use std::collections::HashMap;
use std::sync::{Arc, Weak};

use crate::zombie::iso::sprite_details::iso_flag_type::IsoFlagType;

use super::iso_sprite::IsoSprite;
use super::iso_sprite_grid::IsoSpriteGrid;

/// Handle to a sprite owned by an `IsoSpriteManager` (the original passes object references).
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, PartialOrd, Ord)]
pub struct SpriteRef(pub u32);
/// Handle to a sprite grid owned by an `IsoSpriteManager`.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct GridRef(pub u32);

/// zombie.iso.sprite.IsoSpriteManager: sprites by name and by numeric id. `IsoSpriteManager.instance` is a value here.
#[derive(Clone, Debug)]
pub struct IsoSpriteManager {
    /// Shared with the equal sprites of this process's other worlds (`share_sprites`); a change copies the sprite first.
    sprites: Vec<Arc<IsoSprite>>,
    grids: Vec<IsoSpriteGrid>,
    pub named_map: HashMap<String, SpriteRef>,
    pub int_map: HashMap<i32, SpriteRef>,
}

impl Default for IsoSpriteManager {
    fn default() -> Self {
        Self::new()
    }
}

impl IsoSpriteManager {
    /// zombie.iso.sprite.IsoSpriteManager constructor: registers the invisible empty sprite under "".
    pub fn new() -> Self {
        let mut m = IsoSpriteManager {
            sprites: Vec::new(),
            grids: Vec::new(),
            named_map: HashMap::new(),
            int_map: HashMap::new(),
        };
        let mut sprite = IsoSprite {
            name: Some(String::new()),
            id: -1,
            ..IsoSprite::default()
        };
        sprite.properties.set(IsoFlagType::invisible);
        let r = m.alloc(sprite);
        m.named_map.insert(String::new(), r);
        m
    }

    fn alloc(&mut self, s: IsoSprite) -> SpriteRef {
        self.sprites.push(Arc::new(s));
        SpriteRef(self.sprites.len() as u32 - 1)
    }
    pub fn sprite(&self, r: SpriteRef) -> &IsoSprite {
        &self.sprites[r.0 as usize]
    }
    /// Not in the original: whether this copy lacks sprites `live` has, the unnamed ones (`create_sprite`) included.
    pub fn is_behind(&self, live: &Self) -> bool {
        self.sprites.len() < live.sprites.len()
    }
    /// Not in the original: brings an older copy of `live` up to date (sprites are only ever appended).
    pub fn catch_up(&mut self, live: &Self) {
        if self.named_map.len() != live.named_map.len() || self.int_map.len() != live.int_map.len()
        {
            *self = live.clone();
        } else {
            self.sprites
                .extend_from_slice(&live.sprites[self.sprites.len()..]);
        }
    }
    pub fn sprite_mut(&mut self, r: SpriteRef) -> &mut IsoSprite {
        Arc::make_mut(&mut self.sprites[r.0 as usize])
    }
    /// Not in the original: the tile definitions give every world loaded in this process the same sprites at the same
    /// places. Takes the ones of `known` that equal this manager's, and adds the places `known` lacks.
    pub(crate) fn share_sprites(&mut self, known: &mut Vec<Weak<IsoSprite>>) {
        for (i, s) in self.sprites.iter_mut().enumerate() {
            match known.get(i).map(Weak::upgrade) {
                Some(Some(k)) => {
                    if !Arc::ptr_eq(&k, s) && k == *s {
                        *s = k;
                    }
                }
                Some(None) => known[i] = Arc::downgrade(s),
                None => known.push(Arc::downgrade(s)),
            }
        }
    }
    pub fn add_grid(&mut self, g: IsoSpriteGrid) -> GridRef {
        self.grids.push(g);
        GridRef(self.grids.len() as u32 - 1)
    }
    pub fn grid(&self, r: GridRef) -> &IsoSpriteGrid {
        &self.grids[r.0 as usize]
    }

    /// zombie.iso.sprite.IsoSpriteManager.getSprite (int)
    pub fn get_sprite_by_id(&self, gid: i32) -> Option<SpriteRef> {
        self.int_map.get(&gid).copied()
    }

    /// zombie.iso.sprite.IsoSpriteManager.getSprite (String): an unknown name creates a sprite for that texture.
    pub fn get_sprite(&mut self, gid: &str) -> SpriteRef {
        match self.named_map.get(gid) {
            Some(r) => *r,
            None => self.add_sprite(gid),
        }
    }

    /// zombie.iso.sprite.IsoSprite.CreateSprite, then LoadSingleTexture(tex): a sprite of its own, in no name or id map.
    pub fn create_sprite(&mut self, tex: Option<&str>) -> SpriteRef {
        self.alloc(IsoSprite {
            texture_name: tex.map(str::to_string),
            ..IsoSprite::default()
        })
    }

    /// zombie.iso.sprite.IsoSpriteManager.AddSprite (String)
    pub fn add_sprite(&mut self, tex: &str) -> SpriteRef {
        // IsoSprite.LoadSingleTexture leaves `name` unset; only the texture is known.
        let r = self.alloc(IsoSprite {
            texture_name: Some(tex.to_string()),
            ..IsoSprite::default()
        });
        self.named_map.insert(tex.to_string(), r);
        r
    }

    /// zombie.iso.sprite.IsoSpriteManager.AddSprite (String, int): a repeated name gets a fresh sprite that takes
    /// over the name and reuses the first sprite's id.
    pub fn add_sprite_with_id(&mut self, tex: &str, mut id: i32) -> SpriteRef {
        let r = self.alloc(IsoSprite {
            texture_name: Some(tex.to_string()),
            ..IsoSprite::default()
        });
        if let Some(old) = self.named_map.get(tex) {
            id = self.sprite(*old).id;
        }
        self.named_map.insert(tex.to_string(), r);
        self.sprite_mut(r).id = id;
        self.int_map.insert(id, r);
        r
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_older_copy_catches_up_with_named_and_unnamed_sprites() {
        let mut live = IsoSpriteManager::new();
        let mut copy = live.clone();
        assert!(!copy.is_behind(&live));
        for named in [false, true] {
            let r = if named {
                live.add_sprite("floors_01_0")
            } else {
                live.create_sprite(None)
            };
            live.sprite_mut(r).id = 7 + i32::from(named);
            assert!(copy.is_behind(&live));
            copy.catch_up(&live);
            assert!(!copy.is_behind(&live));
            assert_eq!(copy.sprite(r).id, 7 + i32::from(named));
        }
        assert_eq!(copy.named_map.len(), live.named_map.len());
    }

    #[test]
    fn equal_sprites_are_shared_and_a_changed_one_stays_with_its_world() {
        let world = || {
            let mut m = IsoSpriteManager::new();
            let r = m.add_sprite("floors_01_0");
            (m, r)
        };
        let (mut a, r) = world();
        let (mut b, _) = world();
        let mut known = Vec::new();
        a.share_sprites(&mut known);
        b.share_sprites(&mut known);
        assert!(std::ptr::eq(a.sprite(r), b.sprite(r)));
        b.sprite_mut(r).solidfloor = true;
        assert!(b.sprite(r).solidfloor && !a.sprite(r).solidfloor);
    }
}
