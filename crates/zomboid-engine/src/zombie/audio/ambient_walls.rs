//! zombie.audio.parameters.ParameterInside, zombie.audio.FMODAmbientWallLevelData and zombie.audio.FMODAmbientWalls: how
//! much of the outside is heard indoors, and the door, window and open-wall emitters it comes through.
use std::collections::HashMap;

use crate::zombie::audio::audio_system::{AudioSystem, EmitterId};
use crate::zombie::iso::iso_directions::IsoDirections;
use crate::zombie::iso::iso_grid_square::{GetSquare, IsoGridSquare};
use crate::zombie::iso::iso_meta_grid::IsoMetaGrid;
use crate::zombie::iso::iso_object::{IsoBarricade, IsoObject, ObjectKind};
use crate::zombie::iso::sprite::iso_sprite_manager::IsoSpriteManager;
use crate::zombie::iso::sprite_details::iso_flag_type::IsoFlagType as F;

/// The world the ambience asks: the loaded squares, the sprites and the buildings.
pub struct AmbientWorld<'a> {
    pub squares: &'a dyn GetSquare,
    pub sprites: &'a IsoSpriteManager,
    pub meta: &'a IsoMetaGrid,
}

impl AmbientWorld<'_> {
    pub fn square(&self, x: i32, y: i32, z: i32) -> Option<&IsoGridSquare> {
        self.squares.get_grid_square(x, y, z)
    }

    /// zombie.audio.FMODAmbientWallLevelData.isOutside
    pub fn is_outside(&self, square: Option<&IsoGridSquare>) -> bool {
        let Some(s) = square else { return false };
        if s.room.is_some() {
            return false;
        }
        if s.have_roof {
            if self.meta.get_associated_building_at(s.x, s.y).is_none() {
                return false;
            }
            return !(0..s.z)
                .rev()
                .any(|z| self.square(s.x, s.y, z).is_some_and(|b| b.room.is_some()));
        }
        true
    }

    /// zombie.audio.FMODAmbientWallLevelData.passesSoundNorth / passesSoundWest
    pub fn passes_sound(&self, square: Option<&IsoGridSquare>, north: bool, rattles: bool) -> bool {
        let Some(s) = square else { return false };
        let (wall, hoppable, door, window) = if north {
            (F::WallN, F::HoppableN, F::doorN, F::WindowN)
        } else {
            (F::WallW, F::HoppableW, F::doorW, F::WindowW)
        };
        if s.properties.has(wall) {
            if let Some(w) = s.get_wall(self.sprites, north) {
                let has = |f| {
                    s.objects[w]
                        .sprite
                        .is_some_and(|sp| self.sprites.sprite(sp).properties.has(f))
                };
                return has(hoppable) || has(F::SpearOnlyAttackThrough);
            }
        }
        if s.properties.has(F::WallNW) {
            return false;
        }
        if !rattles {
            if s.has(door) && door_of(s, north).is_some_and(|d| !door_is_open(d)) {
                return false;
            }
            if s.has(window) && self.is_window_blocked(s, north) {
                return false;
            }
        }
        true
    }

    /// IsoWindow.getBarricadeOnSameSquare and getBarricadeOnOppositeSquare
    fn barricades(&self, s: &IsoGridSquare, north: bool) -> [Option<IsoBarricade>; 2] {
        let on = |sq: Option<&IsoGridSquare>, dir: IsoDirections| {
            sq?.objects.iter().find_map(|o| match &o.kind {
                ObjectKind::IsoBarricade(b) if b.direction == dir => Some(b.clone()),
                _ => None,
            })
        };
        if north {
            let behind = self.square(s.x, s.y - 1, s.z);
            [on(Some(s), IsoDirections::N), on(behind, IsoDirections::S)]
        } else {
            let behind = self.square(s.x - 1, s.y, s.z);
            [on(Some(s), IsoDirections::W), on(behind, IsoDirections::E)]
        }
    }

    /// zombie.audio.FMODAmbientWallLevelData.isWindowBlocked
    fn is_window_blocked(&self, s: &IsoGridSquare, north: bool) -> bool {
        let Some(ObjectKind::IsoWindow(w)) = s.get_window(north).map(|i| &s.objects[i].kind) else {
            return false;
        };
        if !w.open && !w.smashed {
            return true;
        }
        self.barricades(s, north)
            .iter()
            .flatten()
            .any(|b| b.metal_health > 0 || b.num_planks() == 4)
    }

    /// "DoorWindowOpen" of DoorLogic, WindowLogic and OpenWallLogic
    fn door_window_open(&self, s: &IsoGridSquare, north: bool, kind: Opening) -> f32 {
        match kind {
            Opening::Wall => 1.0,
            Opening::Door => f32::from(u8::from(door_of(s, north).is_some_and(door_is_open))),
            Opening::Window => {
                let open = matches!(
                    s.get_window(north).map(|i| &s.objects[i].kind),
                    Some(ObjectKind::IsoWindow(w)) if w.open || w.smashed
                );
                if !open {
                    return 0.0;
                }
                let b = self.barricades(s, north);
                if b.iter().flatten().any(|b| b.metal_health > 0) {
                    return 0.0;
                }
                let planks = b.iter().flatten().map(IsoBarricade::num_planks).max();
                1.0 - planks.unwrap_or(0) as f32 / 4.0
            }
        }
    }
}

/// zombie.iso.IsoGridSquare.getDoor (GridSquareEdgeFacingDirection)
fn door_of(s: &IsoGridSquare, north: bool) -> Option<&IsoObject> {
    s.objects.iter().find(|o| match &o.kind {
        ObjectKind::IsoDoor(d) => o.special && d.north == north,
        ObjectKind::IsoThumpable(t) => o.special && t.is_door && t.north == north,
        _ => false,
    })
}

fn door_is_open(o: &IsoObject) -> bool {
    match &o.kind {
        ObjectKind::IsoDoor(d) => d.open,
        ObjectKind::IsoThumpable(t) => t.open,
        _ => true,
    }
}

const FLOOD_SIZE: i32 = 16;

/// zombie.audio.parameters.ParameterInside.FloodFill
#[derive(Clone, Debug)]
pub struct FloodFill {
    start: (i32, i32, i32),
    visited: [bool; 256],
    outside_adjacent: [bool; 256],
    stack: Vec<(i32, i32)>,
    choices: Vec<(i32, i32)>,
}

impl Default for FloodFill {
    fn default() -> Self {
        FloodFill {
            start: (0, 0, 0),
            visited: [false; 256],
            outside_adjacent: [false; 256],
            stack: Vec::new(),
            choices: Vec::new(),
        }
    }
}

impl FloodFill {
    /// The cell of a tile in the 16x16 grid around `start` (BooleanGrid gives false outside it)
    fn cell(&self, x: i32, y: i32) -> Option<usize> {
        let (gx, gy) = (x - (self.start.0 - 8), y - (self.start.1 - 8));
        ((0..FLOOD_SIZE).contains(&gx) && (0..FLOOD_SIZE).contains(&gy))
            .then_some((gx + gy * FLOOD_SIZE) as usize)
    }

    fn set(grid: &mut [bool; 256], cell: Option<usize>) {
        if let Some(c) = cell {
            grid[c] = true;
        }
    }

    pub fn is_outside_adjacent(&self, x: i32, y: i32) -> bool {
        self.cell(x, y).is_some_and(|c| self.outside_adjacent[c])
    }

    pub fn reset(&mut self) {
        *self = FloodFill {
            start: self.start,
            ..FloodFill::default()
        };
    }

    fn push(&mut self, w: &AmbientWorld, x: i32, y: i32) {
        if w.square(x, y, self.start.2).is_some() {
            self.stack.push((x, y));
        }
    }

    fn should_visit(
        &mut self,
        w: &AmbientWorld,
        (x1, y1): (i32, i32),
        (x2, y2): (i32, i32),
        dir: IsoDirections,
    ) -> bool {
        let Some(c2) = self.cell(x2, y2) else {
            return false;
        };
        if self.visited[c2] {
            return false;
        }
        let two = w.square(x2, y2, self.start.2);
        if two.is_none() {
            return false;
        }
        if w.is_outside(two) {
            let c1 = self.cell(x1, y1);
            Self::set(&mut self.outside_adjacent, c1);
            return false;
        }
        let one = w.square(x1, y1, self.start.2);
        match dir {
            IsoDirections::N => w.passes_sound(one, true, false),
            IsoDirections::S => w.passes_sound(two, true, false),
            IsoDirections::W => w.passes_sound(one, false, false),
            _ => w.passes_sound(two, false, false),
        }
    }

    /// FloodFill.calculate: spans of the column, then the columns beside them
    pub fn calculate(&mut self, w: &AmbientWorld, sq: (i32, i32, i32)) {
        use IsoDirections as D;
        self.start = sq;
        self.push(w, sq.0, sq.1);
        while let Some((x, mut y1)) = self.stack.pop() {
            while self.should_visit(w, (x, y1), (x, y1 - 1), D::N) {
                y1 -= 1;
            }
            let mut left = false;
            let mut right = false;
            loop {
                let c = self.cell(x, y1);
                Self::set(&mut self.visited, c);
                if w.square(x, y1, self.start.2).is_some() {
                    self.choices.push((x, y1));
                }
                for (dx, dir, span) in [(-1, D::W, &mut left), (1, D::E, &mut right)] {
                    let beside = (x + dx, y1);
                    if !*span && self.should_visit(w, (x, y1), beside, dir) {
                        self.push(w, beside.0, beside.1);
                        *span = true;
                    } else if *span && !self.should_visit(w, (x, y1), beside, dir) {
                        *span = false;
                    } else if *span && !self.should_visit(w, beside, (x + dx, y1 - 1), D::N) {
                        self.push(w, beside.0, beside.1);
                    }
                }
                y1 += 1;
                if !self.should_visit(w, (x, y1 - 1), (x, y1), D::S) {
                    break;
                }
            }
        }
    }

    /// zombie.audio.parameters.ParameterInside.calculateInsideFraction
    fn inside_fraction(&mut self, w: &AmbientWorld, sq: (i32, i32, i32)) -> f32 {
        let here = w.square(sq.0, sq.1, sq.2);
        if here.is_none() || w.is_outside(here) {
            return 0.0;
        }
        self.reset();
        self.calculate(w, sq);
        let (mut adjacent, mut exposed) = (0, 0);
        for &(x, y) in &self.choices {
            if !self.is_outside_adjacent(x, y) {
                continue;
            }
            adjacent += 1;
            let at = |dx: i32, dy: i32| w.square(x + dx, y + dy, sq.2);
            let (s, south, east) = (at(0, 0), at(0, 1), at(1, 0));
            if w.is_outside(at(0, -1)) && w.passes_sound(s, true, false)
                || w.is_outside(south) && w.passes_sound(south, true, false)
                || w.is_outside(at(-1, 0)) && w.passes_sound(s, false, false)
                || w.is_outside(east) && w.passes_sound(east, false, false)
            {
                exposed += 1;
            }
        }
        if adjacent == 0 {
            1.0
        } else {
            1.0 - exposed as f32 / adjacent as f32
        }
    }

    /// zombie.audio.parameters.ParameterInside.calculateCurrentValue of a listener on `square`
    pub fn parameter_inside(
        &mut self,
        w: &AmbientWorld,
        square: Option<(i32, i32, i32)>,
        in_vehicle: bool,
    ) -> f32 {
        let Some(sq) = square else { return 0.0 };
        let Some(s) = w.square(sq.0, sq.1, sq.2) else {
            return 0.0;
        };
        let covered = s.have_roof
            && (0..sq.2)
                .rev()
                .any(|z| w.square(sq.0, sq.1, z).is_some_and(|b| b.room.is_some()));
        if s.room.is_some() || covered {
            return self.inside_fraction(w, sq);
        }
        if in_vehicle {
            -1.0
        } else {
            0.0
        }
    }

    /// zombie.audio.parameters.ParameterInside.isAdjacentToReachableSquare
    fn reaches(&self, (x, y): (i32, i32), north: bool) -> bool {
        self.is_outside_adjacent(x, y)
            || if north {
                self.is_outside_adjacent(x, y - 1)
            } else {
                self.is_outside_adjacent(x - 1, y)
            }
    }
}

/// The logic of an ObjectWithDistance: DoorLogic, WindowLogic or OpenWallLogic.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Opening {
    Door,
    Window,
    Wall,
}

impl Opening {
    fn sound(self) -> &'static str {
        match self {
            Opening::Door => "DoorAmbiance",
            Opening::Window => "WindowAmbiance",
            Opening::Wall => "OpenWallAmbience",
        }
    }
}

/// zombie.audio.FMODAmbientWalls.ObjectWithDistance
#[derive(Clone, Debug, PartialEq)]
struct WallPiece {
    at: (i32, i32, i32),
    north: bool,
    kind: Opening,
    dist_sq: f32,
    /// PerObjectLogic.parameterValues[0]: NaN until set, new with each object
    value: f32,
}

impl WallPiece {
    fn position(&self) -> (f32, f32) {
        let (x, y) = (self.at.0 as f32, self.at.1 as f32);
        if self.north {
            (x + 0.5, y)
        } else {
            (x, y + 0.5)
        }
    }
}

#[derive(Default)]
struct WallSlot {
    piece: Option<WallPiece>,
    emitter: Option<EmitterId>,
    instance: i64,
    playing: bool,
}

impl WallSlot {
    fn stop_playing(&mut self, a: &mut AudioSystem) {
        let Some(id) = self.emitter.filter(|_| self.instance != 0) else {
            return;
        };
        stop_or_trigger(a, id, self.instance);
        self.instance = 0;
    }

    fn play_sound(&mut self, a: &mut AudioSystem, w: &AmbientWorld, mut piece: WallPiece) {
        let id = *self.emitter.get_or_insert_with(|| own_emitter(a));
        let (x, y) = piece.position();
        let file = piece.kind.sound();
        self.instance = start_if_silent(a, id, (x, y, piece.at.2 as f32), file, self.instance).0;
        if let Some(s) = w.square(piece.at.0, piece.at.1, piece.at.2) {
            let value = w.door_window_open(s, piece.north, piece.kind);
            if value != piece.value {
                piece.value = value;
                let (e, core) = a.emitter(id);
                e.set_parameter_value_by_name(core, self.instance, "DoorWindowOpen", value);
            }
        }
        self.piece = Some(piece);
        self.playing = true;
        let (e, core) = a.emitter(id);
        e.tick(core);
    }
}

/// `new FMODSoundEmitter()` that only its owner ticks
pub(super) fn own_emitter(a: &mut AudioSystem) -> EmitterId {
    let id = a.new_emitter();
    a.unregister_emitter(id);
    id
}

/// `if (!emitter.isPlaying(name)) { stopAll; clearParameters; playSoundImpl }` of a slot at (x, y, z): the instance, and
/// whether it is a new one
pub(super) fn start_if_silent(
    a: &mut AudioSystem,
    id: EmitterId,
    (x, y, z): (f32, f32, f32),
    file: &str,
    instance: i64,
) -> (i64, bool) {
    let (e, core) = a.emitter(id);
    e.set_pos(x, y, z);
    if e.is_playing_name(file) {
        return (instance, false);
    }
    e.stop_all(core);
    e.clear_parameters();
    (e.play_sound(core, file), true)
}

/// `if (emitter.hasSustainPoints(instance)) triggerCue else stopAll`
pub(super) fn stop_or_trigger(a: &mut AudioSystem, id: EmitterId, instance: i64) {
    let (e, core) = a.emitter(id);
    if e.has_sustain_points(core, instance) {
        e.trigger_cue(core, instance);
    } else {
        e.stop_all(core);
    }
}

/// zombie.audio.FMODAmbientWalls: up to 16 openings between the inside and the outside, 3 of an event.
pub struct FmodAmbientWalls {
    slots: [WallSlot; 16],
}

impl Default for FmodAmbientWalls {
    fn default() -> Self {
        FmodAmbientWalls {
            slots: std::array::from_fn(|_| WallSlot::default()),
        }
    }
}

impl FmodAmbientWalls {
    /// FMODAmbientWalls.addObjectsFromChunks with FMODAmbientWallLevelData.recreate: the edges between an outside and an
    /// inside square that let sound through, of the 3x3 chunks around the player. The wall list of a chunk is not
    /// kept: it is made again each time, in the same order.
    fn pieces(w: &AmbientWorld, (px, py, z): (i32, i32, i32)) -> Vec<WallPiece> {
        let mut out = Vec::new();
        let (cx, cy) = (px.div_euclid(8), py.div_euclid(8));
        for wy in cy - 1..=cy + 1 {
            for wx in cx - 1..=cx + 1 {
                for north in [true, false] {
                    for i in 0..64 {
                        // rows for the north edges, columns for the west ones
                        let (dx, dy) = if north {
                            (i % 8, i / 8)
                        } else {
                            (i / 8, i % 8)
                        };
                        let (x, y) = (wx * 8 + dx, wy * 8 + dy);
                        let Some(s) = w.square(x, y, z) else { continue };
                        let other = if north {
                            w.square(x, y - 1, z)
                        } else {
                            w.square(x - 1, y, z)
                        };
                        if other.is_none()
                            || w.is_outside(Some(s)) == w.is_outside(other)
                            || !w.passes_sound(Some(s), north, true)
                        {
                            continue;
                        }
                        let kind = if door_of(s, north).is_some() {
                            Opening::Door
                        } else if s.get_window(north).is_some() {
                            Opening::Window
                        } else {
                            Opening::Wall
                        };
                        out.push(WallPiece {
                            at: (x, y, z),
                            north,
                            kind,
                            dist_sq: 0.0,
                            value: f32::NAN,
                        });
                    }
                }
            }
        }
        out
    }

    /// FMODAmbientWalls.update. `inside` is AmbientStreamManager.isParameterInsideTrue, `square` the listener's square;
    /// `listener_distance_squared` is FMODParameterUtils.getClosestListenerDistanceSquared.
    pub fn update(
        &mut self,
        a: &mut AudioSystem,
        w: &AmbientWorld,
        flood: &mut FloodFill,
        inside: bool,
        square: Option<(i32, i32, i32)>,
        listener_distance_squared: impl Fn(f32, f32, f32) -> f32,
    ) {
        // ParameterInside.calculateFloodFill: over what the parameter left
        match square.filter(|_| inside) {
            Some(sq) => flood.calculate(w, sq),
            None => flood.reset(),
        }
        for s in &mut self.slots {
            s.playing = false;
        }
        let mut objects = square
            .filter(|_| inside)
            .map_or_else(Vec::new, |sq| Self::pieces(w, sq));
        objects.retain_mut(|p| {
            let (x, y) = p.position();
            p.dist_sq = listener_distance_squared(x, y, p.at.2 as f32);
            p.dist_sq <= 64.0 && flood.reaches((p.at.0, p.at.1), p.north)
        });
        objects.sort_by(|a, b| a.dist_sq.total_cmp(&b.dist_sq));
        let mut counts: HashMap<String, i32> = HashMap::new();
        objects.retain(|p| {
            let name = p.kind.sound();
            // an event played by several sounds counts once
            let event = a
                .core
                .get_sound(name)
                .and_then(|s| a.core.sounds.sound(s).clips.first())
                .and_then(|c| c.event.clone())
                .filter(|e| !e.trim().is_empty());
            let n = counts
                .entry(event.unwrap_or_else(|| name.into()))
                .or_insert(0);
            *n += 1;
            *n <= 3
        });
        objects.truncate(self.slots.len());
        let mut new = Vec::new();
        for p in objects {
            let slot = self.slots.iter_mut().find(|s| {
                s.piece
                    .as_ref()
                    .is_some_and(|q| q.at == p.at && q.north == p.north)
            });
            match slot {
                Some(s) => s.play_sound(a, w, p),
                None => new.push(p),
            }
        }
        for p in new {
            let Some(s) = self.slots.iter_mut().find(|s| !s.playing) else {
                break;
            };
            if s.piece.take().is_some() {
                let silent = s
                    .emitter
                    .is_some_and(|e| !a.emitter_ref(e).is_playing_name(p.kind.sound()));
                if silent {
                    s.stop_playing(a);
                }
            }
            s.play_sound(a, w, p);
        }
        for s in self.slots.iter_mut().filter(|s| !s.playing) {
            s.stop_playing(a);
            s.piece = None;
        }
    }

    /// The world is gone
    pub fn stop(&mut self, a: &mut AudioSystem) {
        for s in &mut self.slots {
            if let Some(e) = s.emitter.take() {
                let (em, core) = a.emitter(e);
                em.stop_all(core);
                a.drop_emitter(e);
            }
            *s = WallSlot::default();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Grid(HashMap<(i32, i32, i32), IsoGridSquare>);
    impl GetSquare for Grid {
        fn get_grid_square(&self, x: i32, y: i32, z: i32) -> Option<&IsoGridSquare> {
            self.0.get(&(x, y, z))
        }
    }

    /// A 3x3 room at (0, 0) in the open, without a wall: 8 of its 9 squares touch the outside and all are exposed.
    #[test]
    fn a_room_without_walls_is_not_inside() {
        let mut g = HashMap::new();
        for y in -6..9 {
            for x in -6..9 {
                let mut s = IsoGridSquare::new(x, y, 0);
                s.room = ((0..3).contains(&x) && (0..3).contains(&y)).then_some(0);
                g.insert((x, y, 0), s);
            }
        }
        let (g, sprites, meta) = (Grid(g), IsoSpriteManager::default(), IsoMetaGrid::default());
        let w = AmbientWorld {
            squares: &g,
            sprites: &sprites,
            meta: &meta,
        };
        let mut f = FloodFill::default();
        assert_eq!(f.parameter_inside(&w, Some((1, 1, 0)), false), 0.0);
        assert_eq!(f.choices.len(), 9);
        assert!(!f.is_outside_adjacent(1, 1) && f.is_outside_adjacent(0, 1));
        assert_eq!(FmodAmbientWalls::pieces(&w, (1, 1, 0)).len(), 12);
        assert_eq!(f.parameter_inside(&w, Some((5, 5, 0)), true), -1.0);
    }
}
