//! Doors, windows, curtains and light switches as Lua uses them (zombie.iso.objects.IsoDoor, IsoWindow, IsoCurtain,
//! IsoLightSwitch), the edges and the room of a square (zombie.iso.IsoGridSquare), the character facing an object and
//! walking to a square.
//!
//! The session's own squares change at once, as the original's do; the world scene, which draws and saves the world,
//! gets the same change as a `WorldRequest`. NOT PORTED: the doors of several squares (double and garage doors),
//! vehicles in front of a door, generators, the zones without power, the shake and the note above
//! the head of a blocked door, the exposed doors of IsoThumpable.
//! PLACEHOLDER: walking. The original's PathFindBehavior2 asks PolygonalMap2; here the world scene walks the player
//! over its own square path and says when it arrived.
use std::cell::{Cell, RefCell};
use std::rc::{Rc, Weak};

use super::exposed_methods::{
    bool_arg, float_arg, int_arg, npe, ret, ret_bool, ret_float, ret_int, ret_str, this,
    type_error, want_args, Vector2Object,
};
use super::exposed_player::{
    square_arg, square_object, square_xyz, with_tables, xyz, CellSquares, GridSquareObject,
    IsoPlayerObject, MapObjectObject,
};
use super::exposed_sprites::{key_arg, Key};
use super::exposer::{class_named, Fail, Imp, JavaStatics};
use super::item_place::not_ported;
use super::vehicles::vehicle::VehicleObject;
use super::world_init_host::{ChunkTables, SessionRoom};
use crate::se::krka::kahlua::j2se::kahlua_table_impl::KahluaTableImpl;
use crate::se::krka::kahlua::vm::coroutine::FrameRef;
use crate::se::krka::kahlua::vm::kahlua_thread::KahluaThread;
use crate::se::krka::kahlua::vm::object::{JavaClass, Object, Throwable, Userdata};
use crate::zombie::core::math::pz_math;
use crate::zombie::core::properties::iso_property_type as pt;
use crate::zombie::iso::chunk_save::ClassSave;
use crate::zombie::iso::iso_directions::IsoDirections;
use crate::zombie::iso::iso_grid_square::{GetSquare, IsoGridSquare};
use crate::zombie::iso::iso_object::{IsoDoor, IsoObject, ObjectKind};
use crate::zombie::iso::sprite_details::iso_flag_type::IsoFlagType as F;
use crate::zombie::iso::sprite_details::iso_object_type::IsoObjectType as T;
use crate::zombie::iso::vector2::Vector2;

const ROOM: &str = "zombie.iso.areas.IsoRoom";
const PATH: &str = "zombie.pathfind.PathFindBehavior2";
const RESULT: &str = "zombie.pathfind.PathFindBehavior2$BehaviorResult";

pub(super) type At = (i32, i32, i32);

/// What a script makes the player's body do (player_moves).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum PlayerMove {
    /// IsoGameCharacter.climbOverFence
    Fence(IsoDirections),
    /// IsoPlayer.climbOverWall
    Wall(IsoDirections),
    /// IsoGameCharacter.climb, of the rope of the player's square
    RopeUp,
    /// climbThroughWindow and climbThroughWindowFrame of the window, frame or thumpable at `objects[index]`
    Window { at: At, index: usize },
    /// smashWindow of the window at `objects[index]`
    Smash { at: At, index: usize },
    /// smashCarWindow, with the direction to the vehicle
    SmashCar { toward: (f32, f32) },
}

/// Where a script throws the dragged corpse (corpse_drag).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum ThrowTo {
    /// IsoGameCharacter.throwGrappledOverFence, to that side of the player's square
    Fence(IsoDirections),
    /// throwGrappledTargetOutWindow of the window, frame or thumpable at `objects[index]`
    Window { at: At, index: usize, north: bool },
    /// throwGrappledIntoInventory of the container at that position
    Container { at: [f32; 2] },
}

/// What Lua changed in the world, for the scene that draws and saves it.
#[derive(Clone, Debug, PartialEq)]
pub enum WorldRequest {
    /// The door at `objects[index]` of the square, as it is now.
    Door {
        at: At,
        index: usize,
        door: IsoDoor,
    },
    /// The curtain at `objects[index]` of the square: open or drawn.
    Curtain {
        at: At,
        index: usize,
        open: bool,
    },
    /// IsoGameCharacter.openWindow / closeWindow of the window at `objects[index]`: the player's state works it.
    Window {
        at: At,
        index: usize,
        open: bool,
    },
    /// IsoLightSwitch.setActive of the switch at `objects[index]`, with its room's light.
    Light {
        at: At,
        index: usize,
        active: bool,
    },
    /// The `number`-th container of the object at `objects[index]`, as it is now.
    Container {
        at: At,
        index: usize,
        number: usize,
        container: Box<crate::zombie::inventory::item_container::ItemContainer>,
    },
    /// The component `id` of the object at `objects[index]` (a FluidContainer, a rack's Resources), changed.
    Component {
        at: (i32, i32, i32),
        index: usize,
        id: i16,
        bytes: Vec<u8>,
    },
    /// The fields of the class of the object at `objects[index]` (a stove's state), changed.
    Class {
        at: At,
        index: usize,
        class: Box<crate::zombie::iso::chunk_save::ClassSave>,
    },
    /// IsoObject.setRenderEffect(kind, true) of the object at `objects[index]`: only for the scene that draws
    RenderEffect {
        at: At,
        index: usize,
        kind: crate::zombie::iso::objects::object_render_effects::RenderEffectType,
    },
    /// IsoGenerator.setSurroundingElectricity: the generator at `at` gives electricity to the chunks around it, or
    /// no longer does.
    GeneratorPower {
        at: At,
        on: bool,
        range: crate::zombie::iso::iso_chunk::GeneratorRange,
    },
    /// IsoObject.setIsUnplugged of the object at `objects[index]`.
    Unplugged {
        at: At,
        index: usize,
        unplugged: bool,
    },
    /// IsoObject.setOverlaySprite of the object at `objects[index]`.
    Overlay {
        at: At,
        index: usize,
        name: Option<String>,
    },
    /// The corpse of that `place` on the square, with its container and what it wears as they are now.
    Corpse {
        at: At,
        body: Box<crate::zombie::iso::objects::iso_dead_body::IsoDeadBody>,
    },
    /// `addBloodSplat` of each, at that `GameTime.getWorldAgeHours`
    Blood {
        spills: Vec<crate::zombie::iso::floor_blood::Spill>,
        world_age: f32,
    },
    /// IsoGridSquare.removeBlood(false, onlyWall)
    RemoveBlood {
        at: At,
        only_wall: bool,
    },
    /// IsoGridSquare.addCorpse
    AddCorpse {
        at: At,
        body: Box<crate::zombie::iso::objects::iso_dead_body::IsoDeadBody>,
    },
    /// IsoGridSquare.removeCorpse of the corpse of that `place`
    RemoveCorpse {
        at: At,
        place: [f32; 4],
    },
    /// IsoGameCharacter.pickUpCorpse of the corpse of that `place`
    PickUpCorpse {
        at: At,
        place: [f32; 4],
        kind: String,
    },
    /// The same of a corpse that was an item (pickUpCorpseItem): on no square yet
    PickUpCorpseItem {
        at: At,
        body: Box<crate::zombie::iso::objects::iso_dead_body::IsoDeadBody>,
        kind: String,
    },
    ThrowCorpse(ThrowTo),
    /// IGrappleable.setDoGrappleLetGo
    LetGoOfCorpse,
    /// IsoDeadBody.updateRotting changed the corpse of that `place`
    AgeCorpse {
        at: At,
        place: [f32; 4],
        now: crate::zombie::iso::objects::dead_body_rot::Aged,
    },
    /// ItemPickerJava.fillContainer of that corpse's container.
    FillCorpse {
        at: At,
        place: [f32; 4],
    },
    /// An object a script put in the square's `objects` at `index`.
    AddObject {
        at: At,
        index: usize,
        object: Box<super::building::PlacedObject>,
    },
    /// The object at `objects[index]`, changed by a script.
    SetObject {
        at: At,
        index: usize,
        object: Box<super::building::PlacedObject>,
    },
    /// IsoGridSquare.disableErosion of the square.
    DisableErosion {
        at: At,
    },
    /// IsoGridSquare.table of the square, as a script left it.
    SquareModData {
        at: At,
        data: crate::se::krka::kahlua::j2se::kahlua_table_impl::KahluaTable,
    },
    /// Zone.setHaveConstruction(true) of the square's zone.
    HaveConstruction {
        at: At,
    },
    /// The object at `objects[index]` is gone from the square.
    RemoveObject {
        at: At,
        index: usize,
    },
    /// An item put on the ground, last of the square's `objects`.
    AddFloorItem {
        at: At,
        save: Box<crate::zombie::iso::chunk_save::ObjectSave>,
    },
    /// The ground item with this id is gone from the square.
    RemoveFloorItem {
        at: At,
        id: i32,
    },
    /// A climb or a blow the player's state does.
    Move(PlayerMove),
    /// IsoGameCharacter.setForwardDirection
    Face(f32, f32),
    /// PathFindBehavior2.pathToLocation, or `None` for cancel(); the number names the walk.
    Walk(u32, Option<At>),
    /// A walk to the nearest of these squares.
    WalkNearest(u32, Vec<At>),
    /// A walk to the nearest of these points, or straight to the first (`direct`): PathFindBehavior2 to a vehicle.
    WalkToPoint {
        number: u32,
        to: Vec<[f32; 3]>,
        direct: bool,
    },
    /// Core.doZoomScroll
    Zoom(i32),
    /// IsoPlayer.nullifyAiming
    NullifyAiming,
    /// IsoGameCharacter.setIsAiming
    SetAiming {
        aiming: bool,
    },
    /// IsoGameCharacter.setAimingDelay: the delay the scene's shot keeps
    AimingDelay(f32),
    /// IsoPlayer.DoAttack: CombatManager.pressedAttack
    Attack,
    /// IsoGameCharacter.setRangedWeaponEmpty
    RangedWeaponEmpty(bool),
    /// IsoGameCharacter.addWorldSoundUnlessInvisible
    WorldSound {
        radius: i32,
        volume: i32,
    },
    /// IsoGameCharacter.setSneaking
    Sneak(bool),
    /// IsoPlayer.setBlockMovement
    BlockMovement(bool),
    /// IsoGameCharacter.Callout: the voice (`voicePrefix + voice`) or the shouting item's sound, and how far the
    /// zombies hear it
    Callout {
        voice: Option<String>,
        sound: Option<String>,
        radius: i32,
    },
}

/// PathFindBehavior2.BehaviorResult
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum BehaviorResult {
    #[default]
    Working,
    Failed,
    Succeeded,
}

/// The character's walk (IsoGameCharacter.pfb2), and the keys the actions ask about.
#[derive(Default)]
pub struct WalkFields {
    behavior: RefCell<Option<Rc<PathObject>>>,
    /// IsoGameCharacter.forwardDirection; None until something sets it: the vector of `dir`
    pub(super) forward: Cell<Option<(f32, f32)>>,
    /// the walk asked for last, and what the scene said of it
    pub(super) number: Cell<u32>,
    pub(super) result: Cell<BehaviorResult>,
    /// PathFindBehavior2.targetZ
    pub(super) target_z: Cell<f32>,
    /// IsoPlayer.pressedMovement
    pub(super) pressed_movement: Cell<bool>,
}

/// zombie.pathfind.PathFindBehavior2 of a player.
pub struct PathObject {
    owner: Weak<IsoPlayerObject>,
}

/// A zombie.iso.areas.IsoRoom: its index in `IsoMetaGrid::iso_rooms`.
pub struct RoomObject(usize);

impl RoomObject {
    pub(super) fn index(&self) -> usize {
        self.0
    }
}

macro_rules! userdata {
    ($t:ty, $class:expr) => {
        impl Userdata for $t {
            fn class(&self) -> &'static JavaClass {
                class_named($class)
            }
            fn java_to_string(&self) -> String {
                let at = (std::ptr::from_ref(self) as usize >> 4) & 0x7fff_ffff;
                format!("{}@{at:x}", $class)
            }
            fn as_any(&self) -> &dyn std::any::Any {
                self
            }
        }
    };
}
userdata!(PathObject, PATH);
userdata!(RoomObject, ROOM);

pub(super) fn request(s: &JavaStatics, r: WorldRequest) {
    s.state.world_requests.borrow_mut().push(r);
}

/// The square's room (IsoGridSquare.getRoom: null while `roomId` is -1).
pub(super) fn room_index(q: &IsoGridSquare) -> Option<usize> {
    if q.room_id == -1 {
        None
    } else {
        q.room
    }
}

/// What the session knows of a room.
pub(super) fn with_room<R>(
    s: &JavaStatics,
    room: usize,
    f: impl FnOnce(&SessionRoom) -> R,
) -> Result<R, Fail> {
    let grid = s.state.world_grid.borrow().clone().ok_or_else(npe)?;
    let grid = grid.borrow();
    Ok(f(grid.rooms.get(room).ok_or_else(npe)?))
}

/// `getBuilding().getDef().getKeyId()` of a square; None without a building.
fn building_key(s: &JavaStatics, room: Option<usize>) -> Result<Option<i32>, Fail> {
    room.map(|r| with_room(s, r, |r| r.building_key))
        .transpose()
}

/// The receiver as an object of the map.
pub(super) fn receiver(cf: &FrameRef) -> Result<Rc<dyn Userdata>, Fail> {
    this::<MapObjectObject>(cf)
}

/// What the loaded squares' `objects` do not hold, a corpse, is as an IsoObject: one without a sprite.
pub(super) fn no_sprite() -> IsoObject {
    IsoObject::new(ObjectKind::IsoObject, None)
}

pub(super) fn map_object(u: &Rc<dyn Userdata>) -> Result<&MapObjectObject, Fail> {
    u.as_any().downcast_ref::<MapObjectObject>().ok_or_else(npe)
}

/// Runs `f` on the object's square, the object, the loaded squares and their tables.
pub(super) fn on<R>(
    s: &JavaStatics,
    o: &MapObjectObject,
    f: impl FnOnce(&IsoGridSquare, &IsoObject, &CellSquares, &ChunkTables) -> Result<R, Fail>,
) -> Result<R, Fail> {
    with_tables(s, |g, t| {
        let q = g.get_grid_square(o.at.0, o.at.1, o.at.2).ok_or_else(npe)?;
        if o.corpse.is_some() {
            return f(q, &no_sprite(), g, t);
        }
        if let Some(o) = o.loose.object.borrow().as_deref() {
            return f(q, o, g, t);
        }
        f(q, q.objects.get(o.index.get()).ok_or_else(npe)?, g, t)
    })
}

/// Changes the object in the session's square, then `IsoGridSquare.RecalcProperties` of it. The collision and vision
/// matrices (the rest of RecalcAllWithNeighbours) are the world scene's: Lua reads none of them.
fn change<R>(
    s: &JavaStatics,
    o: &MapObjectObject,
    f: impl FnOnce(&mut IsoObject) -> R,
) -> Result<R, Fail> {
    change_at(s, o.at, o.index.get(), f)
}

/// `change` of the object at `objects[index]`.
pub(super) fn change_at<R>(
    s: &JavaStatics,
    at: At,
    index: usize,
    f: impl FnOnce(&mut IsoObject) -> R,
) -> Result<R, Fail> {
    let grid = s.state.world_grid.borrow().clone().ok_or_else(npe)?;
    let tables = s.state.world_tables.borrow().clone().ok_or_else(npe)?;
    let mut grid = grid.borrow_mut();
    let tables = tables.borrow();
    let Some(Ok(t)) = tables.as_ref() else {
        return Err(Fail::Lua(Throwable::runtime(
            "the chunk loads' tables are not loaded",
        )));
    };
    let q = grid.square_mut(at).ok_or_else(npe)?;
    let r = f(q.objects.get_mut(index).ok_or_else(npe)?);
    q.recalc_properties(&t.sprites);
    Ok(r)
}

/// A door or window the world scene changed itself (the use key, a walk, a finished window action), in the session's
/// square.
pub(super) fn follow_door(
    s: &JavaStatics,
    at: At,
    index: usize,
    scene: &ObjectKind,
) -> Result<(), Fail> {
    let grid = s.state.world_grid.borrow().clone().ok_or_else(npe)?;
    let tables = s.state.world_tables.borrow().clone().ok_or_else(npe)?;
    let (mut grid, tables) = (grid.borrow_mut(), tables.borrow());
    // a square the session has not loaded
    let (Some(Ok(t)), Some(q)) = (tables.as_ref(), grid.square_mut(at)) else {
        return Ok(());
    };
    let Some(o) = q.objects.get_mut(index) else {
        return Err(npe());
    };
    match (&mut o.kind, scene) {
        (ObjectKind::IsoWindow(w), ObjectKind::IsoWindow(now)) if w.north == now.north => {
            w.open = now.open;
            w.locked = now.locked;
            w.perma_locked = now.perma_locked;
            w.smashed = now.smashed;
            w.glass_removed = now.glass_removed;
            w.health = now.health;
            // the sprite of the state, as IsoWindow's own changes leave it
            o.sprite = if w.glass_removed {
                w.glass_removed_sprite
            } else if w.smashed {
                w.smashed_sprite
            } else if w.open {
                w.open_sprite
            } else {
                w.closed_sprite
            };
        }
        (ObjectKind::IsoDoor(d), ObjectKind::IsoDoor(door)) if d.north == door.north => {
            d.open = door.open;
            d.locked = door.locked;
            d.locked_by_key = door.locked_by_key;
            d.key_id = door.key_id;
            o.sprite = if d.open {
                d.open_sprite
            } else {
                d.closed_sprite
            };
        }
        _ => return Err(npe()),
    }
    q.recalc_properties(&t.sprites);
    Ok(())
}

/// `north` of an object that stands on an edge (BarricadeAble.isNorth, IsoCurtain.getNorth).
pub(super) fn north_of(o: &IsoObject) -> Option<bool> {
    match &o.kind {
        ObjectKind::IsoDoor(d) => Some(d.north),
        ObjectKind::IsoWindow(w) => Some(w.north),
        ObjectKind::IsoCurtain(c) => Some(c.north),
        ObjectKind::IsoThumpable(t) => Some(t.north),
        ObjectKind::IsoWindowFrame { north } => Some(*north),
        _ => None,
    }
}

pub(super) fn beyond((x, y, z): At, north: bool) -> At {
    if north {
        (x, y - 1, z)
    } else {
        (x - 1, y, z)
    }
}

/// zombie.iso.objects.IsoDoor.isHoppable: a closed gate.
pub(super) fn door_is_hoppable(d: &IsoDoor, t: &ChunkTables) -> bool {
    !d.open
        && d.closed_sprite.is_some_and(|r| {
            let p = &t.sprites.sprite(r).properties;
            p.has(F::HoppableN) || p.has(F::HoppableW)
        })
}

/// zombie.iso.objects.IsoDoor.getSpriteEdge(boolean)
pub(super) fn sprite_edge(
    o: &IsoObject,
    d: &IsoDoor,
    t: &ChunkTables,
    ignore_open: bool,
) -> IsoDirections {
    use IsoDirections as D;
    let closed = if d.north { D::N } else { D::W };
    if !d.open || ignore_open || o.has_property_str(&t.sprites, &t.alias, "GarageDoor") {
        closed
    } else if o.has_property(&t.sprites, F::attachedE) {
        D::E
    } else if o.has_property(&t.sprites, F::attachedS) {
        D::S
    } else if d.north {
        D::W
    } else {
        D::N
    }
}

/// getFacingPosition (getFacingPositionAlt with `alt`) of the object's class.
fn facing_position(q: &IsoGridSquare, o: &IsoObject, t: &ChunkTables, alt: bool) -> (f32, f32) {
    let (x, y) = (q.x as f32, q.y as f32);
    let edge = |d: IsoDirections| match d {
        IsoDirections::N => (x + 0.5, y),
        IsoDirections::S => (x + 0.5, y + 1.0),
        IsoDirections::W => (x, y + 0.5),
        IsoDirections::E => (x + 1.0, y + 0.5),
        _ => (x + 0.5, y + 0.5),
    };
    let side = |north: bool| {
        edge(if north {
            IsoDirections::N
        } else {
            IsoDirections::W
        })
    };
    let kind = o.get_type(&t.sprites);
    match &o.kind {
        ObjectKind::IsoDoor(d) if alt => edge(sprite_edge(o, d, t, false)),
        ObjectKind::IsoDoor(d) => side(d.north),
        ObjectKind::IsoWindow(w) => side(w.north),
        ObjectKind::IsoCurtain(_) if kind == T::curtainS => edge(IsoDirections::S),
        ObjectKind::IsoCurtain(_) if kind == T::curtainE => edge(IsoDirections::E),
        ObjectKind::IsoCurtain(c) => side(c.north),
        ObjectKind::IsoWindowFrame { north } => side(*north),
        _ => {
            let has = |f| o.has_property(&t.sprites, f);
            if kind == T::wall {
                if has(F::collideN) && has(F::collideW) {
                    (x, y)
                } else if has(F::collideN) {
                    side(true)
                } else if has(F::collideW) {
                    side(false)
                } else if has(F::DoorWallN) {
                    side(true)
                } else if has(F::DoorWallW) {
                    side(false)
                } else {
                    (x + 0.5, y + 0.5)
                }
            } else if has(F::attachedN) {
                edge(IsoDirections::N)
            } else if has(F::attachedS) {
                edge(IsoDirections::S)
            } else if has(F::attachedW) {
                edge(IsoDirections::W)
            } else if has(F::attachedE) {
                edge(IsoDirections::E)
            } else {
                (x + 0.5, y + 0.5)
            }
        }
    }
}

/// Runs `f` on the receiver, which must be a door.
fn door<R>(
    s: &JavaStatics,
    cf: &FrameRef,
    f: impl FnOnce(&IsoGridSquare, &IsoDoor, &IsoObject, &CellSquares, &ChunkTables) -> R,
) -> Result<R, Fail> {
    let u = receiver(cf)?;
    on(s, map_object(&u)?, |q, o, g, t| match &o.kind {
        ObjectKind::IsoDoor(d) => Ok(f(q, d, o, g, t)),
        _ => Err(npe()),
    })
}

/// Changes a door and tells the scene.
pub(super) fn set_door(
    s: &JavaStatics,
    o: &MapObjectObject,
    f: impl FnOnce(&mut IsoDoor),
) -> Result<(), Fail> {
    let (before, after) = change(s, o, |o| {
        let ObjectKind::IsoDoor(d) = &mut o.kind else {
            return None;
        };
        let before = d.clone();
        f(d);
        if d.open != before.open {
            o.sprite = if d.open {
                d.open_sprite
            } else {
                d.closed_sprite
            };
        }
        if let Some(save) = o.save.as_mut() {
            save.key_id = d.key_id;
            if let ClassSave::Door { key_id, .. } = &mut save.class {
                *key_id = d.key_id;
            }
        }
        Some((before, d.clone()))
    })?
    .ok_or_else(npe)?;
    if before != after {
        request(
            s,
            WorldRequest::Door {
                at: o.at,
                index: o.index.get(),
                door: after,
            },
        );
    }
    Ok(())
}

/// zombie.iso.objects.IsoDoor.checkKeyId: a door between a building and the outside takes the building's key.
fn check_key_id(s: &JavaStatics, o: &MapObjectObject) -> Result<i32, Fail> {
    let (d, own, other, force_locked) = on(s, o, |q, o, g, t| {
        let ObjectKind::IsoDoor(d) = &o.kind else {
            return Err(npe());
        };
        let b = beyond((q.x, q.y, q.z), d.north);
        let other = g.get_grid_square(b.0, b.1, b.2).map(room_index);
        let force_locked = o.has_property_str(&t.sprites, &t.alias, "forceLocked");
        Ok((d.clone(), room_index(q), other, force_locked))
    })?;
    if d.key_id != -1 {
        return Ok(d.key_id);
    }
    let Some(other) = other else {
        return Ok(-1);
    };
    let key_id = match (building_key(s, own)?, building_key(s, other)?) {
        (None, Some(k)) | (Some(k), None) => k,
        (Some(k), Some(_)) if force_locked => k,
        _ => -1,
    };
    set_door(s, o, |d| {
        d.key_id = key_id;
        if d.locked && !d.locked_by_key && d.key_id != -1 {
            d.locked_by_key = true;
        }
    })?;
    Ok(key_id)
}

/// zombie.iso.objects.IsoDoor.canBeOpenFromInside: from a room on either side
pub(super) fn can_be_open_from_inside(
    s: &JavaStatics,
    o: &MapObjectObject,
    p: &IsoPlayerObject,
) -> Result<bool, Fail> {
    let current = p.current.borrow().as_ref().map(|q| (q.x, q.y, q.z));
    on(s, o, |q, o, g, t| {
        let c = current.ok_or_else(npe)?;
        let c = g.get_grid_square(c.0, c.1, c.2).ok_or_else(npe)?;
        if c.has(F::exterior) || o.has_property_str(&t.sprites, &t.alias, "forceLocked") {
            return Ok(false);
        }
        if room_index(c) == room_index(q) {
            return Ok(true);
        }
        let b = beyond((q.x, q.y, q.z), north_of(o).ok_or_else(npe)?);
        let other = g.get_grid_square(b.0, b.1, b.2).ok_or_else(npe)?;
        Ok(room_index(c) == room_index(other))
    })
}

/// zombie.iso.objects.IsoDoor.setLockedByKey: the lock follows it.
fn set_locked_by_key(s: &JavaStatics, o: &MapObjectObject, v: bool) -> Result<(), Fail> {
    set_door(s, o, |d| {
        d.locked_by_key = v;
        d.locked = v;
    })
}

/// zombie.iso.objects.IsoDoor.isDoorObstructed without the vehicles.
pub(super) fn is_obstructed(q: &IsoGridSquare) -> bool {
    q.has(F::solid) || q.has(F::solidtrans) || q.has_type(T::tree)
}

/// zombie.iso.IsoGridSquare.canStand
pub(super) fn can_stand(
    q: &IsoGridSquare,
    g: &CellSquares,
    alias: &crate::zombie::core::tile_property_alias_map::TilePropertyAliasMap,
) -> bool {
    if q.has(F::solid) {
        false
    } else if !q.has(F::solidtrans) {
        q.treat_as_solid_floor(alias)
    } else {
        q.is_adjacent_to_window(g) || q.is_adjacent_to_hoppable(g)
    }
}

/// A barricade on either side of the object's edge (isBarricaded of a door and a window).
pub(super) fn is_barricaded(q: &IsoGridSquare, o: &IsoObject, g: &CellSquares) -> bool {
    north_of(o).is_some_and(|north| q.has_barricade_at_edge(north, g))
}

fn door_sound(s: &Rc<JavaStatics>, p: &IsoPlayerObject, file: String) -> Result<(), Fail> {
    super::timed_action::play_sound(s, p, file).map(|_| ())
}

/// zombie.iso.objects.IsoDoor.ToggleDoorActual by a player.
fn toggle_door(
    s: &Rc<JavaStatics>,
    thread: &mut KahluaThread,
    o: &MapObjectObject,
    p: &IsoPlayerObject,
) -> Result<(), Fail> {
    let (hoppable, barricaded, prefix) = on(s, o, |q, o, g, t| {
        let ObjectKind::IsoDoor(d) = &o.kind else {
            return Err(npe());
        };
        let many = |k| o.has_property_str(&t.sprites, &t.alias, k);
        if many("DoubleDoor") || many("GarageDoor") {
            return Err(not_ported(
                "IsoDoor.ToggleDoor of a door of several squares",
            ));
        }
        // getSoundPrefix
        let sound = d.closed_sprite.and_then(|r| {
            let p = &t.sprites.sprite(r).properties;
            p.get(&t.alias, "DoorSound").map(str::to_string)
        });
        Ok((
            door_is_hoppable(d, t),
            is_barricaded(q, o, g),
            sound.unwrap_or_else(|| "WoodDoor".into()),
        ))
    })?;
    if hoppable {
        set_locked_by_key(s, o, false)?;
    }
    if barricaded {
        return door_sound(s, p, prefix + "Blocked");
    }
    check_key_id(s, o)?;
    set_door(s, o, |d| {
        if d.locked && !d.locked_by_key && d.key_id != -1 {
            d.locked_by_key = true;
        }
    })?;
    if can_be_open_from_inside(s, o, p)? {
        set_locked_by_key(s, o, false)?;
    }
    let read = |s: &JavaStatics| {
        on(s, o, |q, o, _, _| match &o.kind {
            ObjectKind::IsoDoor(d) => Ok((d.clone(), is_obstructed(q))),
            _ => Err(npe()),
        })
    };
    let (d, _) = read(s)?;
    let has_key = super::container_items::player_has_key(s, p, d.key_id)?;
    if (d.locked_by_key || o.mod_data_true(s, "CustomLock")?) && !d.open {
        if !has_key {
            return door_sound(s, p, prefix + "Locked");
        }
        door_sound(s, p, prefix.clone() + "Unlock")?;
        door_sound(s, p, prefix.clone() + "Open")?;
        set_locked_by_key(s, o, false)?;
    }
    let (d, obstructed) = read(s)?;
    if d.locked && !has_key && !d.open {
        return door_sound(s, p, prefix + "Locked");
    }
    if obstructed {
        return door_sound(s, p, prefix + "Blocked");
    }
    set_door(s, o, |d| {
        d.locked = false;
        d.locked_by_key = false;
        d.open = !d.open;
    })?;
    door_sound(s, p, prefix + if d.open { "Close" } else { "Open" })?;
    let env = s.env()?;
    s.events
        .trigger_event("OnContainerUpdate", &env, thread, &[])?;
    Ok(())
}

/// zombie.iso.objects.IsoCurtain.ToggleDoor. `barricaded` and `locked` are false for a curtain of the map.
fn toggle_curtain(
    s: &Rc<JavaStatics>,
    o: &MapObjectObject,
    p: Option<&IsoPlayerObject>,
) -> Result<(), Fail> {
    let sound = on(s, o, |_, o, _, t| {
        let ObjectKind::IsoCurtain(c) = &o.kind else {
            return Err(npe());
        };
        // getSoundPrefix
        let kind = c.closed_sprite.and_then(|r| {
            let p = &t.sprites.sprite(r).properties;
            p.get(&t.alias, "CurtainSound").map(str::to_string)
        });
        Ok(format!("Curtain{}", kind.as_deref().unwrap_or("Short")))
    })?;
    let open = toggle_curtain_silent(s, o)?;
    match p {
        Some(p) => door_sound(s, p, sound + if open { "Open" } else { "Close" }),
        None => Ok(()),
    }
}

/// zombie.iso.objects.IsoCurtain.ToggleDoorSilent; whether it is open now.
pub(super) fn toggle_curtain_silent(s: &JavaStatics, o: &MapObjectObject) -> Result<bool, Fail> {
    let open = change(s, o, |o| {
        let ObjectKind::IsoCurtain(c) = &mut o.kind else {
            return false;
        };
        c.open = !c.open;
        o.sprite = if c.open {
            c.open_sprite
        } else {
            c.closed_sprite
        };
        c.open
    })?;
    request(
        s,
        WorldRequest::Curtain {
            at: o.at,
            index: o.index.get(),
            open,
        },
    );
    Ok(open)
}

/// zombie.iso.objects.IsoLightSwitch.canSwitchLight with hasElectricityAround. NOT PORTED: the zones
/// without power, the fascia of a building next to the switch.
pub(super) fn can_switch_light(s: &JavaStatics, o: &MapObjectObject) -> Result<bool, Fail> {
    let grid = s.state.world_grid.borrow().clone().ok_or_else(npe)?;
    let power = grid.borrow().power_grid_exists;
    // IsoLightSwitch.hasElectricityAround: a square around it with a generator's electricity
    let (x, y, z) = o.at;
    let mut generated = false;
    for i in 0..18 {
        let at = (x + i % 3 - 1, y + i / 3 % 3 - 1, z - i / 9);
        generated |= super::object_power::have_electricity(s, at)?;
    }
    on(s, o, |q, o, g, _| {
        let Some(ClassSave::LightSwitch(l)) = o.save.as_ref().map(|v| &v.class) else {
            // made from the map: a bulb and no battery
            return Ok(power || generated);
        };
        if l.bulb_item.is_none() {
            return Ok(false);
        }
        if l.use_battery {
            return Ok(l.can_be_modified && l.has_battery && l.power > 0.0);
        }
        let building =
            |q: &IsoGridSquare| room_index(q).is_some() || q.roof_hide_building.is_some();
        let near = || {
            (-1..=0).any(|dz| {
                (-1..=1).any(|dx| {
                    (-1..=1).any(|dy| {
                        g.get_grid_square(q.x + dx, q.y + dy, q.z + dz)
                            .is_some_and(building)
                    })
                })
            })
        };
        Ok(generated || (power && (l.street_light || near())))
    })
}

/// The player at argument `i`; None for nil.
pub(super) fn player_arg(cf: &FrameRef, i: i32) -> Result<Option<Rc<dyn Userdata>>, Fail> {
    match cf.get(i) {
        Object::Nil => Ok(None),
        Object::Userdata(u) if u.as_any().is::<IsoPlayerObject>() => Ok(Some(u)),
        o => Err(type_error("zombie.characters.IsoGameCharacter", &o)),
    }
}

pub(super) fn as_player(u: &Rc<dyn Userdata>) -> Result<&IsoPlayerObject, Fail> {
    u.as_any().downcast_ref::<IsoPlayerObject>().ok_or_else(npe)
}

pub(super) fn square_or_nil(s: &JavaStatics, at: Option<At>) -> Object {
    at.map_or(Object::Nil, |(x, y, z)| {
        Object::Userdata(square_object(&s.state, x, y, z))
    })
}

/// The loaded square at `at`, as a Lua value.
fn loaded(s: &JavaStatics, at: At) -> Result<Object, Fail> {
    let there = with_tables(s, |g, _| Ok(g.get_grid_square(at.0, at.1, at.2).is_some()))?;
    Ok(square_or_nil(s, there.then_some(at)))
}

/// A boolean of the receiver door: `|square, door, object, squares, tables| bool`.
macro_rules! door_is {
    ($f:expr) => {
        |s, _, cf, n| {
            want_args(n, true, 0)?;
            let b = door(s, cf, $f)?;
            ret_bool(cf, b)
        }
    };
}

/// A boolean of the receiver object's kind.
macro_rules! object_is {
    ($p:pat => $v:expr) => {
        |s, _, cf, n| {
            want_args(n, true, 0)?;
            let u = receiver(cf)?;
            let b = on(s, map_object(&u)?, |_, o, _, _| match &o.kind {
                $p => Ok($v),
                _ => Err(npe()),
            })?;
            ret_bool(cf, b)
        }
    };
}

fn door_method(name: &str) -> Option<Imp> {
    Some(match name {
        // IsoDoor.isLocked, isLockedByKey, getKeyId, isDestroyed (false: a destroyed door leaves the square)
        "isLocked" => door_is!(|_, d, _, _, _| d.locked),
        "isLockedByKey" => door_is!(|_, d, _, _, _| d.locked_by_key),
        "isDestroyed" => door_is!(|_, _, _, _, _| false),
        "isHoppable" => door_is!(|_, d, _, _, t| door_is_hoppable(d, t)),
        "isObstructed" => door_is!(|q, _, _, _, _| is_obstructed(q)),
        "getKeyId" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let v = door(s, cf, |_, d, _, _, _| d.key_id)?;
            ret_int(cf, v)
        },
        "checkKeyId" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let v = check_key_id(s, map_object(&receiver(cf)?)?)?;
            ret_int(cf, v)
        },
        "setKeyId" => |s, _, cf, n| {
            want_args(n, true, 1)?;
            let v = int_arg(cf, 1)?;
            set_door(s, map_object(&receiver(cf)?)?, |d| d.key_id = v)?;
            Ok(0)
        },
        "setIsLocked" => |s, _, cf, n| {
            want_args(n, true, 1)?;
            let v = bool_arg(cf, 1)?;
            set_door(s, map_object(&receiver(cf)?)?, |d| d.locked = v)?;
            Ok(0)
        },
        "setLockedByKey" => |s, _, cf, n| {
            if n != 3 {
                want_args(n, true, 1)?;
            }
            set_locked_by_key(s, map_object(&receiver(cf)?)?, bool_arg(cf, 1)?)?;
            Ok(0)
        },
        // IsoDoor.isExterior: one side in a building, the other outside
        "isExterior" | "isExteriorDoor" => |s, _, cf, n| {
            if n != 2 {
                want_args(n, true, 0)?;
            }
            let b = door(s, cf, |q, d, _, g, _| {
                let b = beyond((q.x, q.y, q.z), d.north);
                g.get_grid_square(b.0, b.1, b.2).is_some_and(|other| {
                    q.has(F::exterior) && room_index(other).is_some()
                        || room_index(q).is_some() && other.has(F::exterior)
                })
            })?;
            ret_bool(cf, b)
        },
        // IsoDoor.ToggleDoor: ToggleDoorActual; nothing without a character
        "ToggleDoor" | "ToggleDoorActual" => |s, t, cf, n| {
            want_args(n, true, 1)?;
            let o = receiver(cf)?;
            if let Some(p) = player_arg(cf, 1)? {
                toggle_door(s, t, map_object(&o)?, as_player(&p)?)?;
            }
            Ok(0)
        },
        // IsoDoor.HasCurtains: the door itself when a sheet hangs on it
        "HasCurtains" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let b = door(s, cf, |_, _, o, _, _| {
                matches!(
                    o.save.as_ref().map(|v| &v.class),
                    Some(ClassSave::Door {
                        has_curtain: true,
                        ..
                    })
                )
            })?;
            let v = if b { cf.get(0) } else { Object::Nil };
            ret(cf, v)
        },
        _ => return None,
    })
}

fn window_method(name: &str) -> Option<Imp> {
    Some(match name {
        "isLocked" => object_is!(ObjectKind::IsoWindow(w) => w.locked),
        "isPermaLocked" => object_is!(ObjectKind::IsoWindow(w) => w.perma_locked),
        "isSmashed" | "isDestroyed" => object_is!(ObjectKind::IsoWindow(w) => w.smashed),
        "isGlassRemoved" => object_is!(ObjectKind::IsoWindow(w) => w.glass_removed),
        // IsoWindow.HasCurtains: the sheet on the other side, else on its own
        "HasCurtains" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let u = receiver(cf)?;
            let found = on(s, map_object(&u)?, |q, o, g, t| {
                let north = north_of(o).ok_or_else(npe)?;
                let sheet = |at: At, kind: T| {
                    let q = g.get_grid_square(at.0, at.1, at.2)?;
                    let i = q.objects.iter().position(|o| {
                        o.special
                            && matches!(o.kind, ObjectKind::IsoCurtain(_))
                            && o.get_type(&t.sprites) == kind
                    })?;
                    Some((at, i))
                };
                let at = (q.x, q.y, q.z);
                let (there, here) = if north {
                    (T::curtainS, T::curtainN)
                } else {
                    (T::curtainE, T::curtainW)
                };
                Ok(sheet(beyond(at, north), there).or_else(|| sheet(at, here)))
            })?;
            let v = match found {
                Some((at, i)) => object_at(s, at, Some(i))?,
                None => Object::Nil,
            };
            ret(cf, v)
        },
        _ => return None,
    })
}

fn curtain_method(name: &str) -> Option<Imp> {
    Some(match name {
        "ToggleDoor" => |s, _, cf, n| {
            want_args(n, true, 1)?;
            let (o, p) = (receiver(cf)?, player_arg(cf, 1)?);
            let p = p.as_ref().map(as_player).transpose()?;
            toggle_curtain(s, map_object(&o)?, p)?;
            Ok(0)
        },
        _ => return None,
    })
}

fn light_switch_method(name: &str) -> Option<Imp> {
    Some(match name {
        "isActivated" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let u = receiver(cf)?;
            let b = on(s, map_object(&u)?, |_, o, _, _| {
                Ok(matches!(
                    o.save.as_ref().map(|v| &v.class),
                    Some(ClassSave::LightSwitch(l)) if l.activated
                ))
            })?;
            ret_bool(cf, b)
        },
        "canSwitchLight" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let b = can_switch_light(s, map_object(&receiver(cf)?)?)?;
            ret_bool(cf, b)
        },
        _ => return None,
    })
}

/// What the objects on an edge share, and IsoObject's own.
fn object_method(name: &str) -> Option<Imp> {
    Some(match name {
        // IsoObject.getObjectIndex: `square.getObjects().indexOf(this)`
        "getObjectIndex" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            let v = map_object(&receiver(cf)?)?.index.get() as i32;
            ret_int(cf, v)
        },
        "getModData" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let u = receiver(cf)?;
            let t = map_object(&u)?.mod_data(s)?;
            ret(cf, Object::Table(t))
        },
        // syncIsoObject: only a client or a server sends it
        "syncIsoObject" => |_, _, cf, _| {
            receiver(cf)?;
            Ok(0)
        },
        // IsoObject.getType: the sprite's
        "getType" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let u = receiver(cf)?;
            let v = on(s, map_object(&u)?, |_, o, _, t| {
                Ok(format!("{:?}", o.get_type(&t.sprites)))
            })?;
            let v = s.field("zombie.iso.SpriteDetails.IsoObjectType", &v);
            ret(cf, v)
        },
        "getNorth" | "isNorth" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let u = receiver(cf)?;
            let b = on(s, map_object(&u)?, |_, o, _, _| north_of(o).ok_or_else(npe))?;
            ret_bool(cf, b)
        },
        "IsOpen" | "isOpen" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let u = receiver(cf)?;
            let b = on(s, map_object(&u)?, |_, o, _, _| match &o.kind {
                ObjectKind::IsoDoor(d) => Ok(d.open),
                ObjectKind::IsoWindow(w) => Ok(w.open),
                ObjectKind::IsoCurtain(c) => Ok(c.open),
                ObjectKind::IsoThumpable(t) => Ok(t.open),
                _ => Err(npe()),
            })?;
            ret_bool(cf, b)
        },
        "isBarricaded" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let u = receiver(cf)?;
            let b = on(s, map_object(&u)?, |q, o, g, _| Ok(is_barricaded(q, o, g)))?;
            ret_bool(cf, b)
        },
        // the square on the other side of the edge; a curtain's by its type
        "getOppositeSquare" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let u = receiver(cf)?;
            let at = on(s, map_object(&u)?, |q, o, g, t| {
                let (x, y, z) = (q.x, q.y, q.z);
                let kind = o.get_type(&t.sprites);
                let b = match (&o.kind, kind) {
                    (ObjectKind::IsoCurtain(_), T::curtainS) => (x, y + 1, z),
                    (ObjectKind::IsoCurtain(_), T::curtainE) => (x + 1, y, z),
                    _ => beyond((x, y, z), north_of(o).ok_or_else(npe)?),
                };
                Ok(g.get_grid_square(b.0, b.1, b.2).map(|_| b))
            })?;
            let v = square_or_nil(s, at);
            ret(cf, v)
        },
        _ => return None,
    })
}

/// The receiver square and the one at argument 1, for the edge between them.
pub(super) fn between(
    s: &JavaStatics,
    cf: &FrameRef,
    f: impl FnOnce(&IsoGridSquare, &IsoGridSquare, &CellSquares) -> bool,
) -> Result<bool, Fail> {
    let (a, b) = (square_xyz(cf)?, xyz(&square_arg(cf, 1)?)?);
    with_tables(s, |g, _| {
        let at = |(x, y, z): At| g.get_grid_square(x, y, z).ok_or_else(npe);
        Ok(f(at(a)?, at(b)?, g))
    })
}

macro_rules! edge {
    ($f:expr) => {
        |s, _, cf, n| {
            want_args(n, true, 1)?;
            let b = between(s, cf, $f)?;
            ret_bool(cf, b)
        }
    };
}

/// The neighbour (dx, dy) of the receiver square.
macro_rules! neighbour {
    ($dx:expr, $dy:expr) => {
        |s, _, cf, n| {
            want_args(n, true, 0)?;
            let (x, y, z) = square_xyz(cf)?;
            let v = loaded(s, (x + $dx, y + $dy, z))?;
            ret(cf, v)
        }
    };
}

/// zombie.iso.IsoUtils.DistanceTo
fn distance_to(from: (f32, f32), to: (f32, f32)) -> f32 {
    let (dx, dy) = (f64::from(to.0 - from.0), f64::from(to.1 - from.1));
    (dx * dx + dy * dy).sqrt() as f32
}

fn square_method(name: &str) -> Option<Imp> {
    Some(match name {
        "isBlockedTo" => edge!(|a, b, g| a.is_blocked_to(b, g)),
        "isDoorBlockedTo" => edge!(|a, b, g| a.is_door_blocked_to(b, g)),
        "isDoorTo" => edge!(|a, b, g| a.is_door_to(b, g)),
        "isWindowTo" => edge!(|a, b, g| a.is_window_to(b, g)),
        // IsoGridSquare.getN, getS, getE, getW: the loaded neighbours
        "getN" | "getNorth" => neighbour!(0, -1),
        "getS" | "getSouth" => neighbour!(0, 1),
        "getE" | "getEast" => neighbour!(1, 0),
        "getW" | "getWest" => neighbour!(-1, 0),
        // IsoGridSquare.getAdjacentSquare: `nav[dir.ordinal()]`
        "getAdjacentSquare" => |s, _, cf, n| {
            want_args(n, true, 1)?;
            let o = cf.get(1);
            let Object::Userdata(u) = &o else {
                return Err(if o.is_nil() {
                    npe()
                } else {
                    type_error("zombie.iso.IsoDirections", &o)
                });
            };
            let d = u
                .as_any()
                .downcast_ref::<super::exposer::JavaEnum>()
                .filter(|e| e.class.name == "zombie.iso.IsoDirections")
                .ok_or_else(|| type_error("zombie.iso.IsoDirections", &o))?;
            let d = IsoDirections::from_index(d.ordinal);
            let (x, y, z) = square_xyz(cf)?;
            let v = loaded(s, (x + d.dx(), y + d.dy(), z))?;
            ret(cf, v)
        },
        "canStand" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let (x, y, z) = square_xyz(cf)?;
            let b = with_tables(s, |g, t| {
                let q = g.get_grid_square(x, y, z).ok_or_else(npe)?;
                Ok(can_stand(q, g, &t.alias))
            })?;
            ret_bool(cf, b)
        },
        // IsoGridSquare.DistToProper: (int, int) is the Manhattan distance; (IsoGridSquare) and (IsoMovingObject)
        // the straight one
        "DistToProper" => |_, _, cf, n| {
            let (x, y, _) = square_xyz(cf)?;
            let from = (x as f32 + 0.5, y as f32 + 0.5);
            if n == 3 {
                let to = (int_arg(cf, 1)? as f32 + 0.5, int_arg(cf, 2)? as f32 + 0.5);
                return ret_float(cf, (from.0 - to.0).abs() + (from.1 - to.1).abs());
            }
            want_args(n, true, 1)?;
            let to = match cf.get(1) {
                Object::Userdata(u) if u.as_any().is::<GridSquareObject>() => {
                    let (x, y, _) = xyz(&u)?;
                    (x as f32 + 0.5, y as f32 + 0.5)
                }
                _ => {
                    let u = player_arg(cf, 1)?.ok_or_else(npe)?;
                    let p = as_player(&u)?.player.borrow();
                    (p.character.moving.x, p.character.moving.y)
                }
            };
            ret_float(cf, distance_to(from, to))
        },
        // IsoGridSquare.has: (IsoFlagType), (IsoPropertyType), (String), (IsoObjectType)
        "has" => |s, _, cf, n| {
            want_args(n, true, 1)?;
            if let Some(index) = super::exposed_sprites::object_type_arg(cf, 1) {
                let (x, y, z) = square_xyz(cf)?;
                let b = with_tables(s, |g, _| {
                    let q = g.get_grid_square(x, y, z).ok_or_else(npe)?;
                    Ok(q.has_types & (1u64 << index) != 0)
                })?;
                return ret_bool(cf, b);
            }
            let k = key_arg(cf, 1)?;
            let (x, y, z) = square_xyz(cf)?;
            let b = with_tables(s, |g, t| {
                let q = g.get_grid_square(x, y, z).ok_or_else(npe)?;
                Ok(match &k {
                    Key::Flag(f) => q.has(*f),
                    Key::Name(name) => q.properties.has_str(&t.alias, name),
                })
            })?;
            ret_bool(cf, b)
        },
        // IsoGridSquare.getRoom, one value per room
        "getRoom" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let (x, y, z) = square_xyz(cf)?;
            let r = with_tables(s, |g, _| {
                Ok(room_index(g.get_grid_square(x, y, z).ok_or_else(npe)?))
            })?;
            let v = r.map(|r| {
                let mut rooms = s.state.rooms.borrow_mut();
                let o = rooms.entry(r).or_insert_with(|| Rc::new(RoomObject(r)));
                Object::Userdata(o.clone())
            });
            ret(cf, v.unwrap_or(Object::Nil))
        },
        // IsoGridSquare.getIsoDoor, getWindow(): the first special object of the class
        "getIsoDoor" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            first_special(s, cf, |k| matches!(k, ObjectKind::IsoDoor(_)))
        },
        "getWindow" => |s, _, cf, n| {
            // NOT PORTED: the overload with a GridSquareEdge
            if n == 2 {
                return super::world_object::window_of_edge(s, cf);
            }
            want_args(n, true, 0)?;
            first_special(s, cf, |k| matches!(k, ObjectKind::IsoWindow(_)))
        },
        _ => return None,
    })
}

/// zombie.iso.IsoGridSquare.findSpecialObject over the receiver square.
fn first_special(
    s: &Rc<JavaStatics>,
    cf: &FrameRef,
    f: impl Fn(&ObjectKind) -> bool,
) -> super::exposer::Ret {
    let u = square_arg(cf, 0)?;
    let q = u
        .as_any()
        .downcast_ref::<GridSquareObject>()
        .ok_or_else(npe)?;
    let i = with_tables(s, |g, _| {
        let q = g.get_grid_square(q.x, q.y, q.z).ok_or_else(npe)?;
        Ok(q.objects.iter().position(|o| o.special && f(&o.kind)))
    })?;
    let v = object_at(s, (q.x, q.y, q.z), i)?;
    ret(cf, v)
}

/// `objects[i]` of the square at `at`, as a Lua value.
pub(super) fn object_at(s: &Rc<JavaStatics>, at: At, i: Option<usize>) -> Result<Object, Fail> {
    let Some(i) = i else {
        return Ok(Object::Nil);
    };
    let u = square_object(&s.state, at.0, at.1, at.2);
    let q = u
        .as_any()
        .downcast_ref::<GridSquareObject>()
        .ok_or_else(npe)?;
    let v = q.objects(s)?.0.borrow().get(i).cloned();
    Ok(v.unwrap_or(Object::Nil))
}

fn room_method(name: &str) -> Option<Imp> {
    Some(match name {
        // IsoRoom.getName: `def.name`
        "getName" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let u = this::<RoomObject>(cf)?;
            let r = u.as_any().downcast_ref::<RoomObject>().ok_or_else(npe)?.0;
            let name = with_room(s, r, |r| r.name.clone())?;
            ret_str(cf, Some(&name))
        },
        _ => return None,
    })
}

/// zombie.characters.IsoGameCharacter.setForwardDirection(float, float)
pub(super) fn set_forward(
    s: &JavaStatics,
    p: &IsoPlayerObject,
    x: f32,
    y: f32,
) -> Result<(), Fail> {
    let mut v = Vector2::new(x, y);
    let length = v.normalize();
    p.player.borrow_mut().character.moving.dir = IsoDirections::from_angle_xy(x, y) as i32;
    p.walk.forward.set(Some((v.x, v.y)));
    if pz_math::equal(length, 0.0, 1.0e-7) {
        return Err(Fail::Java(Throwable::Java {
            class: "java.lang.IllegalStateException",
            message: Some("Forward Direction cannot be zero length vector.".into()),
        }));
    }
    request(s, WorldRequest::Face(v.x, v.y));
    Ok(())
}

/// zombie.characters.IsoGameCharacter.faceThisObject, and faceThisObjectAlt with `alt`. NOT PORTED:
/// characters, and the nearest part of an object of several squares.
fn face_object(
    s: &Rc<JavaStatics>,
    t: &mut KahluaThread,
    cf: &FrameRef,
    alt: bool,
) -> super::exposer::Ret {
    let me = this::<IsoPlayerObject>(cf)?;
    let p = as_player(&me)?;
    let u = match cf.get(1) {
        Object::Nil => return Ok(0),
        Object::Userdata(u) if u.as_any().is::<MapObjectObject>() => u,
        Object::Userdata(u) if !alt && u.as_any().is::<VehicleObject>() => {
            let car = u.as_any().downcast_ref::<VehicleObject>().ok_or_else(npe)?;
            let (x, y) = {
                let m = &p.player.borrow().character.moving;
                (m.x, m.y)
            };
            let to = car.get_facing_position(&super::vehicles::Cx { s, t }, x, y)?;
            let mut v = Vector2::new(to.x - x, to.y - y);
            v.normalize();
            set_forward(s, p, v.x, v.y)?;
            return Ok(0);
        }
        o => return Err(type_error("zombie.iso.IsoObject", &o)),
    };
    let o = map_object(&u)?;
    if let Some(corpse) = &o.corpse {
        let [x, y, _] = corpse.pos.get();
        let v = {
            let m = &p.player.borrow().character.moving;
            Vector2::new(x - m.x, y - m.y)
        };
        if v.get_length() > 0.0 {
            set_forward(s, p, v.x, v.y)?;
        }
        return Ok(0);
    }
    // BarricadeAble: a character on one of its two squares faces the edge itself
    let (north, to) = on(s, o, |q, o, _, t| {
        let barricade_able = !matches!(o.kind, ObjectKind::IsoCurtain(_));
        let north = north_of(o).filter(|_| barricade_able && !alt);
        Ok((north, facing_position(q, o, t, alt)))
    })?;
    let current = p.current.borrow().as_ref().map(|q| (q.x, q.y, q.z));
    if let Some(north) = north {
        let toward = if current == Some(o.at) {
            Some(if north {
                IsoDirections::N
            } else {
                IsoDirections::W
            })
        } else if current == Some(beyond(o.at, north)) {
            Some(if north {
                IsoDirections::S
            } else {
                IsoDirections::E
            })
        } else {
            None
        };
        if let Some(d) = toward {
            let (x, y) = d.to_vector();
            set_forward(s, p, x, y)?;
            return Ok(0);
        }
    }
    let (x, y) = {
        let m = &p.player.borrow().character.moving;
        (to.0 - m.x, to.1 - m.y)
    };
    let mut v = Vector2::new(x, y);
    if !alt {
        v.normalize();
    }
    if v.get_length() > 0.0 {
        set_forward(s, p, v.x, v.y)?;
    }
    Ok(0)
}

macro_rules! player {
    ($cf:expr, $p:ident) => {
        let u = this::<IsoPlayerObject>($cf)?;
        let $p = as_player(&u)?;
    };
}

fn player_method(name: &str) -> Option<Imp> {
    Some(match name {
        // IsoPlayer.nullifyAiming: `isForceAim` and `isCharging` are the simulated player's
        "nullifyAiming" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            super::exposed_player::player_receiver(cf)?
                .is_aiming
                .set(false);
            s.state
                .world_requests
                .borrow_mut()
                .push(WorldRequest::NullifyAiming);
            Ok(0)
        },
        "faceThisObject" => |s, t, cf, n| {
            want_args(n, true, 1)?;
            face_object(s, t, cf, false)
        },
        "faceThisObjectAlt" => |s, t, cf, n| {
            want_args(n, true, 1)?;
            face_object(s, t, cf, true)
        },
        // IsoGameCharacter.faceLocation: the middle of the square; faceLocationF: the point
        "faceLocation" | "faceLocationF" => {
            const fn imp<const HALF: bool>() -> Imp {
                |s, _, cf, n| {
                    want_args(n, true, 2)?;
                    let add = if HALF { 0.5 } else { 0.0 };
                    let to = (float_arg(cf, 1)? + add, float_arg(cf, 2)? + add);
                    player!(cf, p);
                    let (x, y) = {
                        let m = &p.player.borrow().character.moving;
                        (to.0 - m.x, to.1 - m.y)
                    };
                    let turn = x.abs() > 1.0e-7 || y.abs() > 1.0e-7;
                    if turn {
                        set_forward(s, p, x, y)?;
                    }
                    ret_bool(cf, turn)
                }
            }
            if name == "faceLocation" {
                imp::<true>()
            } else {
                imp::<false>()
            }
        }
        // IsoGameCharacter.getForwardDirection. shortcut: a copy; the character's own vector once a script writes it
        "getForwardDirection" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            player!(cf, p);
            let (x, y) = p.walk.forward.get().unwrap_or_else(|| {
                let dir = p.player.borrow().character.moving.dir;
                let (x, y) = IsoDirections::from_index(dir).to_vector();
                let mut v = Vector2::new(x, y);
                v.normalize();
                (v.x, v.y)
            });
            let v = Vector2::new(x, y);
            ret(
                cf,
                Object::Userdata(Rc::new(Vector2Object(RefCell::new(v)))),
            )
        },
        // IsoPlayer.shouldBeTurning and isTurning, what it last answered. PLACEHOLDER: false (the animation player
        // that turns the body is the scene's), so an action starts without waiting for the turn
        "shouldBeTurning" | "isTurning" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            ret_bool(cf, false)
        },
        // IsoPlayer.pressedMovement(ignoreBlock): the keys of the world scene's last frame
        "pressedMovement" => |_, _, cf, n| {
            want_args(n, true, 1)?;
            bool_arg(cf, 1)?;
            player!(cf, p);
            ret_bool(cf, p.walk.pressed_movement.get())
        },
        // IsoPlayer.pressedCancelAction: a joypad button, false without one
        "pressedCancelAction" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            ret_bool(cf, false)
        },
        // IsoGameCharacter.getPathFindBehavior2: `pfb2`
        "getPathFindBehavior2" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            player!(cf, p);
            let mut b = p.walk.behavior.borrow_mut();
            let v = b.get_or_insert_with(|| {
                Rc::new(PathObject {
                    owner: p.inventory.owner.clone(),
                })
            });
            ret(cf, Object::Userdata(v.clone()))
        },
        // IsoGameCharacter.setPath2(null): the walk's cancel() already dropped the path
        "setPath2" => |_, _, cf, n| {
            want_args(n, true, 1)?;
            if cf.get(1).is_nil() {
                Ok(0)
            } else {
                Err(not_ported("IsoGameCharacter.setPath2 with a path"))
            }
        },
        _ => return None,
    })
}

pub(super) fn path_owner(cf: &FrameRef) -> Result<Rc<IsoPlayerObject>, Fail> {
    let u = this::<PathObject>(cf)?;
    let b = u.as_any().downcast_ref::<PathObject>().ok_or_else(npe)?;
    b.owner.upgrade().ok_or_else(npe)
}

fn path_method(name: &str) -> Option<Imp> {
    Some(match name {
        "pathToLocation" => |s, _, cf, n| {
            want_args(n, true, 3)?;
            let to = (int_arg(cf, 1)?, int_arg(cf, 2)?, int_arg(cf, 3)?);
            let w = &path_owner(cf)?.walk;
            w.number.set(w.number.get().wrapping_add(1));
            w.result.set(BehaviorResult::Working);
            w.target_z.set(to.2 as f32);
            request(s, WorldRequest::Walk(w.number.get(), Some(to)));
            Ok(0)
        },
        // PathFindBehavior2.pathToNearestTable. PLACEHOLDER: to the locations' squares, not to the points in them
        "pathToNearestTable" => |s, _, cf, n| {
            want_args(n, true, 1)?;
            let bad = |why: &str| {
                let why = format!("java.lang.IllegalArgumentException: {why}");
                Fail::Lua(Throwable::runtime(why))
            };
            let Object::Table(t) = cf.get(1) else {
                return Err(bad("locations table is null or empty"));
            };
            let mut all = Vec::new();
            for i in 1.. {
                match KahluaTableImpl::rawget(&t, &Object::Number(f64::from(i)))? {
                    Object::Number(v) => all.push((v as f32).floor() as i32),
                    Object::Nil => break,
                    _ => return Err(bad("locations table should be multiples of x,y,z")),
                }
            }
            if all.is_empty() {
                return Err(bad("locations table is null or empty"));
            }
            if all.len() % 3 != 0 {
                return Err(bad("locations table should be multiples of x,y,z"));
            }
            let z = all[2];
            let all = all
                .as_chunks::<3>()
                .0
                .iter()
                .map(|p| (p[0], p[1], p[2]))
                .collect();
            let w = &path_owner(cf)?.walk;
            w.number.set(w.number.get().wrapping_add(1));
            w.result.set(BehaviorResult::Working);
            w.target_z.set(z as f32);
            request(s, WorldRequest::WalkNearest(w.number.get(), all));
            Ok(0)
        },
        // PathFindBehavior2.pathToLocationF. PLACEHOLDER: to the location's square, not to the point in it
        "pathToLocationF" => |s, _, cf, n| {
            want_args(n, true, 3)?;
            let at = |i| float_arg(cf, i).map(|v| v.floor() as i32);
            let to = (at(1)?, at(2)?, at(3)?);
            let w = &path_owner(cf)?.walk;
            w.number.set(w.number.get().wrapping_add(1));
            w.result.set(BehaviorResult::Working);
            request(s, WorldRequest::Walk(w.number.get(), Some(to)));
            Ok(0)
        },
        "cancel" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let w = &path_owner(cf)?.walk;
            w.number.set(w.number.get().wrapping_add(1));
            request(s, WorldRequest::Walk(w.number.get(), None));
            Ok(0)
        },
        "update" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let r = match path_owner(cf)?.walk.result.get() {
                BehaviorResult::Working => "Working",
                BehaviorResult::Failed => "Failed",
                BehaviorResult::Succeeded => "Succeeded",
            };
            let v = s.field(RESULT, r);
            ret(cf, v)
        },
        _ => {
            return super::vehicles::path::path_method(name)
                .or_else(|| super::sit_furniture::path_method(name))
                .or_else(|| super::corpse_drag::path_method(name))
        }
    })
}

/// A door of several squares, as IsoDoor.getDoubleDoorIndex and getGarageDoorIndex see an object: `count` squares with
/// the numbers 1..=count closed and the next ones open. None for -1.
fn part_index(
    o: &IsoObject,
    t: &ChunkTables,
    property: &str,
    count: i32,
) -> Result<Option<i32>, Fail> {
    let props = o.sprite.map(|r| &t.sprites.sprite(r).properties);
    let Some(v) = props.and_then(|p| p.get(&t.alias, property)) else {
        return Ok(None);
    };
    let index = crate::java::parse_int(v).ok_or_else(|| {
        Fail::Lua(Throwable::runtime(format!(
            "java.lang.NumberFormatException: For input string: \"{v}\""
        )))
    })?;
    let open = match &o.kind {
        ObjectKind::IsoDoor(d) => d.open,
        ObjectKind::IsoThumpable(d) => d.open,
        _ => return Ok(None),
    };
    Ok(match index {
        i if i < 1 || i > count * 2 => None,
        i if !open => Some(i),
        i if i > count => Some(i - count),
        _ => None,
    })
}

/// The part of the same class and side at `at` whose number `want` accepts: the search shared by
/// getDoubleDoorObject, getGarageDoorPrev and getGarageDoorNext.
fn part_at(
    s: &Rc<JavaStatics>,
    of: &MapObjectObject,
    at: At,
    property: &str,
    count: i32,
    want: impl Fn(i32) -> bool,
) -> Result<Object, Fail> {
    let found = on(s, of, |_, o, g, t| {
        let Some(q) = g.get_grid_square(at.0, at.1, at.2) else {
            return Ok(None);
        };
        for (i, other) in q.objects.iter().enumerate() {
            let same = other.special
                && std::mem::discriminant(&other.kind) == std::mem::discriminant(&o.kind)
                && north_of(other) == north_of(o);
            if same && part_index(other, t, property, count)?.is_some_and(&want) {
                return Ok(Some(i));
            }
        }
        Ok(None)
    })?;
    object_at(s, at, found)
}

/// The object, its number, `north`, `open`.
type Part = (Rc<dyn Userdata>, i32, bool, bool);

/// The number of argument 0 among its door's squares; None for -1, as for null.
fn arg_part(
    s: &JavaStatics,
    cf: &FrameRef,
    property: &str,
    count: i32,
) -> Result<Option<Part>, Fail> {
    let u = match cf.get(0) {
        Object::Nil => return Ok(None),
        Object::Userdata(u) if u.as_any().is::<MapObjectObject>() => u,
        o => return Err(type_error("zombie.iso.IsoObject", &o)),
    };
    let part = on(s, map_object(&u)?, |_, o, _, t| {
        let open = match &o.kind {
            ObjectKind::IsoDoor(d) => d.open,
            ObjectKind::IsoThumpable(d) => d.open,
            _ => return Ok(None),
        };
        let north = north_of(o).ok_or_else(npe)?;
        Ok(part_index(o, t, property, count)?.map(|i| (i, north, open)))
    })?;
    Ok(part.map(|(i, north, open)| (u, i, north, open)))
}

/// The static methods of zombie.iso.objects.IsoDoor.
pub fn static_method(class: &str, name: &str) -> Option<Imp> {
    if class != "zombie.iso.objects.IsoDoor" {
        return None;
    }
    Some(match name {
        "getDoubleDoorIndex" => |s, _, cf, n| {
            want_args(n, false, 1)?;
            let v = arg_part(s, cf, pt::DOUBLE_DOOR, 4)?;
            ret_int(cf, v.map_or(-1, |v| v.1))
        },
        "getGarageDoorIndex" => |s, _, cf, n| {
            want_args(n, false, 1)?;
            let v = arg_part(s, cf, pt::GARAGE_DOOR, 3)?;
            ret_int(cf, v.map_or(-1, |v| v.1))
        },
        "getDoubleDoorObject" => |s, _, cf, n| {
            want_args(n, false, 2)?;
            let want = int_arg(cf, 1)?;
            let v = match arg_part(s, cf, pt::DOUBLE_DOOR, 4)? {
                Some((u, index, north, open)) if want > 0 => {
                    // DoubleDoor{North,West}{Closed,Open}{X,Y}Offset
                    let offsets = match (north, open) {
                        (true, false) => [(0, 0), (1, 0), (2, 0), (3, 0)],
                        (true, true) => [(0, 0), (0, 1), (3, 1), (3, 0)],
                        (false, false) => [(0, 0), (0, -1), (0, -2), (0, -3)],
                        (false, true) => [(0, 0), (1, 0), (1, -3), (0, -3)],
                    };
                    // shortcut: a number over 4 is Java's ArrayIndexOutOfBounds, here null; Lua asks for 1 to 4
                    let of = map_object(&u)?;
                    match (
                        offsets.get(index as usize - 1),
                        offsets.get(want as usize - 1),
                    ) {
                        (Some(a), Some(b)) => {
                            let at = (of.at.0 - a.0 + b.0, of.at.1 - a.1 + b.1, of.at.2);
                            part_at(s, of, at, pt::DOUBLE_DOOR, 4, |i| i == want)?
                        }
                        _ => Object::Nil,
                    }
                }
                _ => Object::Nil,
            };
            ret(cf, v)
        },
        "getGarageDoorPrev" => |s, _, cf, n| {
            want_args(n, false, 1)?;
            let v = match arg_part(s, cf, pt::GARAGE_DOOR, 3)? {
                Some((u, index, north, _)) if index != 1 => {
                    let of = map_object(&u)?;
                    let at = along(of.at, north, -1);
                    part_at(s, of, at, pt::GARAGE_DOOR, 3, |i| i <= index)?
                }
                _ => Object::Nil,
            };
            ret(cf, v)
        },
        "getGarageDoorNext" => |s, _, cf, n| {
            want_args(n, false, 1)?;
            let v = match arg_part(s, cf, pt::GARAGE_DOOR, 3)? {
                Some((u, index, north, _)) if index != 3 => {
                    let of = map_object(&u)?;
                    let at = along(of.at, north, 1);
                    part_at(s, of, at, pt::GARAGE_DOOR, 3, |i| i >= index)?
                }
                _ => Object::Nil,
            };
            ret(cf, v)
        },
        _ => return None,
    })
}

/// The next square along a garage door: east of a north one, north of a west one.
fn along((x, y, z): At, north: bool, step: i32) -> At {
    if north {
        (x + step, y, z)
    } else {
        (x, y - step, z)
    }
}

pub fn instance_method(class: &str, name: &str) -> Option<Imp> {
    match class {
        "zombie.iso.IsoGridSquare" => square_method(name)
            .or_else(|| super::world_click::square_method(name))
            .or_else(|| super::fire::square_method(name)),
        "zombie.characters.IsoPlayer" => player_method(name)
            .or_else(|| super::world_click::player_method(name))
            .or_else(|| super::player_moves::player_method(name))
            .or_else(|| super::force_open::player_method(name))
            .or_else(|| super::sit_furniture::player_method(name))
            .or_else(|| super::corpse_drag::player_method(name))
            .or_else(|| super::fire::player_method(name)),
        ROOM => room_method(name),
        PATH => path_method(name),
        _ => {
            let own = match class.strip_prefix("zombie.iso.objects.") {
                Some("IsoDoor") => door_method(name),
                Some("IsoWindow") => window_method(name),
                Some("IsoCurtain") => curtain_method(name),
                Some("IsoLightSwitch") => light_switch_method(name),
                Some("IsoStove") => super::appliances::stove_method(name),
                Some("IsoTrap") => super::iso_trap::trap_method(name),
                Some("IsoCarBatteryCharger") => super::battery_charger::charger_method(name),
                Some("IsoGenerator") => super::generator::generator_method(name),
                Some("IsoClothingWasher" | "IsoClothingDryer" | "IsoCombinationWasherDryer") => {
                    super::laundry::machine_method(name)
                }
                None if class != "zombie.iso.IsoObject" => return None,
                _ => None,
            };
            own.or_else(|| super::appliances::object_method(name))
                .or_else(|| super::world_click::object_method(class, name))
                .or_else(|| object_method(name))
        }
    }
}
