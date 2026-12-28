//! zombie.LoadGridsquarePerformanceWorkaround: what `IsoChunk.loadGridSquareIfNeeded` does to a square of a chunk that
//! joined the world: the first container of each map object is filled with loot, once.
//!
//! NOT PORTED: the overlay sprites (`ItemPickerJava.updateOverlaySprite`, `TileOverlays.updateTileOverlaySprite`): a
//! shelf's goods and the stains on floors and walls. They draw from LocationRNG, not from `Rand`, so the loot is the
//! original's without them.
use crate::java::JavaRandom;
use crate::zombie::core::math::pz_math::fastfloor;
use crate::zombie::core::tile_property_alias_map::TilePropertyAliasMap;
use crate::zombie::inventory::item_picker_roll::{
    LootBuilding, LootBuildingDef, LootParent, LootRoller, LootRoom, LootRoomRef, LootSquare,
    LootSurroundings,
};
use crate::zombie::iso::iso_chunk::IsoChunk;
use crate::zombie::iso::iso_grid_square::IsoGridSquare;
use crate::zombie::iso::iso_meta_grid::IsoMetaGrid;
use crate::zombie::iso::iso_object::{IsoObject, ObjectKind};
use crate::zombie::iso::sprite::iso_sprite_manager::{GridRef, IsoSpriteManager};
use std::collections::HashMap;

/// `IsoCell.getGridSquare`: the squares of the chunks that are loaded.
pub trait LoadedSquares {
    fn square(&self, x: i32, y: i32, z: i32) -> Option<&IsoGridSquare>;
    fn square_mut(&mut self, x: i32, y: i32, z: i32) -> Option<&mut IsoGridSquare>;
}

/// Chunks by (wx, wy).
impl LoadedSquares for HashMap<(i32, i32), IsoChunk> {
    fn square(&self, x: i32, y: i32, z: i32) -> Option<&IsoGridSquare> {
        let key = (x.div_euclid(8), y.div_euclid(8));
        self.get(&key)?
            .get_grid_square(x.rem_euclid(8), y.rem_euclid(8), z)
    }
    fn square_mut(&mut self, x: i32, y: i32, z: i32) -> Option<&mut IsoGridSquare> {
        let key = (x.div_euclid(8), y.div_euclid(8));
        self.get_mut(&key)?
            .get_grid_square_mut(x.rem_euclid(8), y.rem_euclid(8), z)
    }
}

/// The running game around the rolls.
pub struct LoadGridsquare<'w> {
    pub sprites: &'w IsoSpriteManager,
    pub alias: &'w TilePropertyAliasMap,
    pub meta_grid: &'w mut IsoMetaGrid,
    /// `LootRoller::buildings` of the runtime buildings met so far, by their index in `IsoMetaGrid::iso_buildings`. The
    /// caller keeps it as long as the roller's buildings: they hold the procedural containers a room already has.
    pub buildings: &'w mut HashMap<usize, usize>,
    /// `IsoPlayer.getInstance()` of a single player game: its position.
    pub player: Option<(f32, f32)>,
}

/// What a fill could not do, per container: `x y z <container type>: <why>`.
pub type FillNotes = Vec<String>;

impl LoadGridsquare<'_> {
    /// zombie.iso.IsoChunk.loadGridSquareIfNeeded: every square of the chunk with objects, by level, x, y.
    pub fn load_chunk<R: JavaRandom>(
        &mut self,
        roller: &mut LootRoller<'_, R>,
        world: &mut impl LoadedSquares,
        chunk: (i32, i32),
        levels: (i32, i32),
        notes: &mut FillNotes,
    ) {
        for z in levels.0..=levels.1 {
            for x in 0..8 {
                for y in 0..8 {
                    let at = (chunk.0 * 8 + x, chunk.1 * 8 + y, z);
                    if world
                        .square(at.0, at.1, at.2)
                        .is_some_and(|s| !s.objects.is_empty())
                    {
                        self.load_gridsquare(roller, world, at, notes);
                    }
                }
            }
        }
    }

    /// LoadGridsquare: the objects of a square whose overlay is not done yet, in order, then `setOverlayDone(true)`.
    pub fn load_gridsquare<R: JavaRandom>(
        &mut self,
        roller: &mut LootRoller<'_, R>,
        world: &mut impl LoadedSquares,
        at: (i32, i32, i32),
        notes: &mut FillNotes,
    ) {
        let Some(sq) = world.square(at.0, at.1, at.2) else {
            return;
        };
        if sq.is_overlay_done() {
            return;
        }
        for i in 0..sq.objects.len() {
            self.check_object(roller, world, at, i, notes);
        }
        if let Some(sq) = world.square_mut(at.0, at.1, at.2) {
            sq.set_overlay_done(true);
        }
    }

    /// ItemPicker.checkObject: the primary container of an object with a named sprite, unless it was explored.
    fn check_object<R: JavaRandom>(
        &mut self,
        roller: &mut LootRoller<'_, R>,
        world: &mut impl LoadedSquares,
        at: (i32, i32, i32),
        index: usize,
        notes: &mut FillNotes,
    ) {
        let Some(sq) = world.square(at.0, at.1, at.2) else {
            return;
        };
        let o = &sq.objects[index];
        if o.kind == ObjectKind::IsoWorldInventoryObject
            || self.sprite_name(o).is_none()
            || o.containers.first().is_none_or(|c| c.explored)
        {
            return;
        }
        let room = sq.room.map(|r| self.loot_room(roller, r));
        roller.around = self.surroundings(roller, world, sq, o);
        let Some(o) = world
            .square_mut(at.0, at.1, at.2)
            .map(|s| &mut s.objects[index])
        else {
            return;
        };
        let c = &mut o.containers[0];
        c.square = Some(LootSquare {
            x: at.0,
            y: at.1,
            z: at.2,
            room,
        });
        if let Err(e) = roller.fill_container(c) {
            notes.push(format!("{} {} {} {}: {e}", at.0, at.1, at.2, c.type_name));
        }
        c.explored = true;
        roller.around = LootSurroundings::default();
    }

    fn sprite_name(&self, o: &IsoObject) -> Option<&str> {
        self.sprites.sprite(o.sprite?).name.as_deref()
    }

    /// The building of a runtime room as the rolls see it, made on first use.
    fn loot_room<R: JavaRandom>(
        &mut self,
        roller: &mut LootRoller<'_, R>,
        room: usize,
    ) -> LootRoomRef {
        let meta = &*self.meta_grid;
        let b = meta.iso_rooms[room].building;
        let building = *self.buildings.entry(b).or_insert_with(|| {
            let rooms = meta.iso_buildings[b].rooms.iter();
            roller.buildings.push(LootBuilding {
                rooms: rooms
                    .map(|r| LootRoom {
                        name: meta.room(meta.iso_rooms[*r].def).name.clone(),
                        procedural_spawned: HashMap::new(),
                    })
                    .collect(),
                def: Some(LootBuildingDef {
                    key_id: meta.building(meta.iso_buildings[b].def).key_id,
                    key_spawned: 0,
                }),
            });
            roller.buildings.len() - 1
        });
        let rooms = &meta.iso_buildings[b].rooms;
        LootRoomRef {
            building,
            room: rooms.iter().position(|r| *r == room).unwrap_or(0),
        }
    }

    fn surroundings<R: JavaRandom>(
        &mut self,
        roller: &LootRoller<'_, R>,
        world: &impl LoadedSquares,
        sq: &IsoGridSquare,
        o: &IsoObject,
    ) -> LootSurroundings {
        // IsoWorld.getMetaChunk of the player's chunk, or of the square's without a player
        let (tx, ty) = match self.player {
            Some((x, y)) => (fastfloor(x), fastfloor(y)),
            None => (sq.x, sq.y),
        };
        let zombie_intensity = self
            .meta_grid
            .get_chunk_data_from_tile(tx, ty)
            .map(|c| c.get_unadjusted_zombie_intensity() as u8);
        let names = |s: &IsoGridSquare| -> Vec<String> {
            let names = s.objects.iter().filter_map(|o| self.sprite_name(o));
            names.map(str::to_string).collect()
        };
        let mut room_sprites = Vec::new();
        if let Some(room) = sq.room {
            let def = self.meta_grid.room(self.meta_grid.iso_rooms[room].def);

            for x in def.x..def.x2 {
                for y in def.y..def.y2 {
                    if let Some(s) = world.square(x, y, sq.z) {
                        room_sprites.extend(names(s));
                    }
                }
            }
            room_sprites.sort_unstable();
            room_sprites.dedup();
        }
        let square_sprites = names(sq);
        let parent = self.parent(roller, world, sq, o);
        let zones = self.meta_grid.get_zones_at(sq.x, sq.y, 0);
        let zone = |z| {
            let z: &crate::zombie::iso::zones::zone::Zone = z;
            (z.type_.clone(), z.name.clone())
        };
        LootSurroundings {
            zombie_intensity,
            intensity_of_player: self.player.is_some(),
            zones: zones
                .into_iter()
                .map(|z| zone(&self.meta_grid.zones[z.0 as usize]))
                .collect(),
            square_sprites,
            room_sprites,
            parent: Some(parent),
        }
    }

    fn parent<R: JavaRandom>(
        &mut self,
        roller: &LootRoller<'_, R>,
        world: &impl LoadedSquares,
        sq: &IsoGridSquare,
        o: &IsoObject,
    ) -> LootParent {
        let mut p = LootParent {
            mannequin: o.kind == ObjectKind::IsoMannequin,
            ..LootParent::default()
        };
        let Some(sprite) = o.sprite else { return p };
        let props = &self.sprites.sprite(sprite).properties;
        p.custom_name = props.get(self.alias, "CustomName").map(str::to_string);
        p.group_name = props.get(self.alias, "GroupName").map(str::to_string);
        p.is_fridge = props.has_str(self.alias, "IsFridge");
        // only a freezer asks (Food.isFreezing)
        if o.containers
            .first()
            .is_some_and(|c| c.type_name == "freezer")
        {
            p.powered = self.is_object_powered(roller, world, sq, o);
        }
        p
    }

    /// ItemContainer.isObjectPowered for an object that is neither a street light nor a fuel pump: its square, or any
    /// square with another object of its sprite grid. Generators (`haveElectricity`) are not modelled.
    fn is_object_powered<R: JavaRandom>(
        &mut self,
        roller: &LootRoller<'_, R>,
        world: &impl LoadedSquares,
        sq: &IsoGridSquare,
        o: &IsoObject,
    ) -> bool {
        // SandboxOptions.doesPowerGridExist
        let shut = roller.sandbox.get_int("ElecShutModifier").unwrap_or(-1);
        if !roller
            .world_age_days()
            .is_ok_and(|d| d as f32 <= shut as f32)
        {
            return false;
        }
        let squares = self.sprite_grid_squares(world, sq, o);
        if squares.is_empty() {
            return self.is_square_powered(world, (sq.x, sq.y, sq.z));
        }
        squares
            .into_iter()
            .any(|at| self.is_square_powered(world, at))
    }

    fn grid_of(&self, o: &IsoObject) -> Option<GridRef> {
        self.sprites.sprite(o.sprite?).sprite_grid
    }

    /// IsoObject.getSpriteGridObjects: the squares of the other objects of the sprite grid.
    fn sprite_grid_squares(
        &self,
        world: &impl LoadedSquares,
        sq: &IsoGridSquare,
        o: &IsoObject,
    ) -> Vec<(i32, i32, i32)> {
        let (Some(grid_ref), Some(sprite)) = (self.grid_of(o), o.sprite) else {
            return Vec::new();
        };
        let grid = self.sprites.grid(grid_ref);
        let (x0, y0, z0) = (
            sq.x - grid.get_sprite_grid_pos_x(sprite),
            sq.y - grid.get_sprite_grid_pos_y(sprite),
            sq.z - grid.get_sprite_grid_pos_z(sprite),
        );
        let mut found = Vec::new();
        for z in z0..z0 + grid.get_levels() {
            for y in y0..y0 + grid.get_height() {
                for x in x0..x0 + grid.get_width() {
                    let Some(s) = world.square(x, y, z) else {
                        continue;
                    };
                    let others = s.objects.iter().filter(|other| !std::ptr::eq(*other, o));
                    let n = others.filter(|o| self.grid_of(o) == Some(grid_ref)).count();
                    found.extend(std::iter::repeat_n((x, y, z), n));
                }
            }
        }
        found
    }

    /// ItemContainer.isSquarePowered, the grid half: the square has grid power and it or a neighbour is in a room.
    fn is_square_powered(&mut self, world: &impl LoadedSquares, at: (i32, i32, i32)) -> bool {
        let (x, y, z) = at;
        let room = |x, y| world.square(x, y, z).and_then(|s| s.room);
        // IsoGridSquare.isNoPower
        if let Some(r) = room(x, y) {
            let def = self.meta_grid.room(self.meta_grid.iso_rooms[r].def);
            if def.user_defined || def.name.to_lowercase().contains("derelict") {
                return false;
            }
        }
        let zones = self.meta_grid.get_zones_at(x, y, 0);
        let no_power = zones.into_iter().any(|z| {
            let t = self.meta_grid.zones[z.0 as usize].type_.as_deref();
            matches!(t, Some("NoPower" | "NoPowerOrWater"))
        });
        !no_power
            && [(0, 0), (0, -1), (0, 1), (-1, 0), (1, 0)]
                .iter()
                .any(|(dx, dy)| room(x + dx, y + dy).is_some())
    }
}
