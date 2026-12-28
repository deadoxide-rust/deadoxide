//! zombie.characters.IsoPlayer as a Lua value: the session's players[0] (`IsoCell.LoadPlayer`), with the methods the
//! game's Lua calls on it written so far. Every other method is reported as not ported.
use crate::zombie::iso::iso_directions::IsoDirections;
use crate::zombie::iso::iso_object::ObjectKind;
use std::cell::RefCell;
use std::rc::{Rc, Weak};

use super::exposed_methods::{hash, npe, ret, ret_bool, ret_int, this, want_args};
use super::exposer::{class_named, Fail, Imp, JavaStatics};
use super::world_init_host::ChunkTables;
use crate::se::krka::kahlua::vm::coroutine::FrameRef;
use crate::se::krka::kahlua::vm::object::{JavaClass, Object, Throwable, Userdata};
use crate::zombie::characters::iso_player::IsoPlayer;
use crate::zombie::inventory::inventory_item::{InventoryItem, ItemKind, ItemType};
use crate::zombie::inventory::item_container::ItemContainer;
use crate::zombie::inventory::item_picker_roll::{
    has_tag, script_actual_weight, script_complex, script_float, script_item_type, script_str,
};
use crate::zombie::iso::chunk_save::ClassSave;
use crate::zombie::iso::iso_chunk_map::{ChunkStatics, IsoChunkMap};
use crate::zombie::iso::iso_grid_square::{GetSquare, IsoGridSquare};
use crate::zombie::iso::iso_object::IsoObject;
use crate::zombie::iso::sprite::iso_sprite_manager::IsoSpriteManager;
use crate::zombie::scripting::item::Item;
use crate::zombie::scripting::objects::resource_location::ResourceLocation;
use crate::zombie::scripting::script_manager::ScriptManager;

/// One IsoPlayer: the loaded state plus the fields the load does not write (their initialisers or what the
/// constructor sets).
pub struct IsoPlayerObject {
    pub player: RefCell<IsoPlayer>,
    /// `playerIndex` (0 for `new IsoPlayer(cell)`: the field's default)
    pub player_index: i32,
    /// IsoGameCharacter.health (`1.0F`, not saved)
    pub health: std::cell::Cell<f32>,
    /// the CharacterInputComponent the constructor adds: `joypadBind` -1 until a joypad is bound (the port binds none)
    pub joypad_bind: i32,
    /// IsoGameCharacter.characterActions (`new Stack<>()`)
    pub character_actions: Rc<StackObject>,
    /// the items in a hand or worn that left the inventory, which its indexes cannot say
    pub(super) away: RefCell<super::item_place::AwayItems>,
    /// IsoGameCharacter.pfb2 and the keys the actions ask about
    pub(super) walk: super::exposed_doors::WalkFields,
    /// the fields of the timed actions
    pub(super) actions: super::timed_action::ActionFields,
    /// the fields of sleeping and resting
    pub(super) sleep: super::sleep::SleepFields,
    /// IsoGameCharacter.inventory as a Lua value (one object, as the field is one ItemContainer)
    pub inventory: Rc<PlayerInventoryObject>,
    /// IsoGameCharacter.stats as a Lua value (one object, as the field is one Stats)
    pub stats: Rc<super::exposed_stats::PlayerStatsObject>,
    /// IsoMovingObject.current, set by setCurrentSquareFromPosition: the square's Lua object (one per square, so the
    /// Lua compares it by identity as the original does)
    pub current: RefCell<Option<Rc<GridSquareObject>>>,
    /// IsoPlayer.attackAnimThrowTimer (`System.currentTimeMillis()` when constructed; setAttackAnimThrowTimer is not
    /// called in the session)
    pub attack_anim_throw_timer: i64,
    /// IsoGameCharacter.isAiming, isPerformingAttackAnim/ShoveAnim/StompAnim and the grapple-grab animation: false
    /// until IsoPlayer.update and the animation states set them, which the session does not run
    pub is_aiming: std::cell::Cell<bool>,
    /// CharacterInputComponent.isAnyAimKeyDown
    pub aim_key: std::cell::Cell<bool>,
    /// IsoPlayer.isPlayerMoving, IsoGameCharacter.isRunning() and isSprinting(): the simulated player's
    /// (`session_player`), all false before the first frame in game, as the fields start
    pub motion: std::cell::Cell<(bool, bool, bool)>,
    /// IsoPlayer.invPageDirty
    pub inv_page_dirty: std::cell::Cell<bool>,
    /// IsoGameCharacter.maxWeight: the field's 8 until the simulated player's BodyDamage.Update sets it
    /// (`session_player`)
    pub max_weight: std::cell::Cell<i32>,
    /// `LocalPlayer.tissues_used` as of the last frame
    pub tissues_used: std::cell::Cell<u32>,
    /// the number of the last `XpNews` the Lua heard of
    pub xp_news: std::cell::Cell<u32>,
    /// the same of the last `CombatNews`
    pub combat_news: std::cell::Cell<u32>,
    /// IsoPlayer.justMoved and IsoGameCharacter.hasPath of the simulated player
    pub just_moved: std::cell::Cell<(bool, bool)>,
    /// IsoPlayer.nextRandXpCheckTimes
    pub next_rand_xp_check_times: RefCell<std::collections::HashMap<&'static str, i64>>,
    /// IsoGameCharacter.wornItems as a Lua value (one object), made by the first getWornItems
    pub worn: RefCell<Option<Rc<super::exposed_inventory_item::WornItemsObject>>>,
    /// The objects the character's fields hold (CharacterTraits, BodyDamage, XP, ...) as Lua values, one per field
    /// (exposed_character), keyed by Java class
    /// IsoObject.table as the live Lua table (made from the saved one, or new, by the first getModData). Saving
    /// it back into `moving.table` is not ported (the session does not save the player yet).
    pub mod_data: RefCell<Option<crate::se::krka::kahlua::vm::object::TableRef>>,
    /// IsoPlayer.seeDesignationZone (false), selectedZoneForHighlight (null), selectedZonesForHighlight (empty),
    /// offSetXUi / offSetYUi (0): fields the save does not hold
    pub see_designation_zone: std::cell::Cell<bool>,
    pub selected_zone_for_highlight: std::cell::Cell<Option<f64>>,
    pub selected_zones_for_highlight: RefCell<Vec<f64>>,
    pub off_set_ui: std::cell::Cell<(i32, i32)>,
    /// IsoGameCharacter.moodles: the simulated player's (`session_player`), None before the first frame in game
    pub moodles: RefCell<Option<crate::zombie::characters::moodles::moodles::Moodles>>,
    /// IsoGameCharacter.fitness.exercises, in the order Lua gave them (`new_game_player`)
    pub exercises: RefCell<Vec<(String, super::new_game_player::FitnessExercise)>>,
    /// `fitness.currentExe`
    pub current_exercise: RefCell<Option<super::new_game_player::FitnessExercise>>,
    /// The simulated player's root action state
    pub root_state: RefCell<String>,
    pub parts: RefCell<
        std::collections::HashMap<(&'static str, usize), Rc<super::exposed_character::PartObject>>,
    >,
}

/// A player's zombie.inventory.ItemContainer (`IsoGameCharacter.inventory`) as a Lua value.
pub struct PlayerInventoryObject {
    pub owner: Weak<IsoPlayerObject>,
    /// `items` as Lua ArrayLists, made by the first getItems: the inventory's (path empty) and each bag's inner
    /// container's (the bag's path, see exposed_inventory_item::LoadedItemObject)
    pub lists:
        RefCell<std::collections::HashMap<Vec<usize>, Rc<super::exposed_methods::ArrayListObject>>>,
}

impl Userdata for PlayerInventoryObject {
    fn class(&self) -> &'static JavaClass {
        class_named("zombie.inventory.ItemContainer")
    }
    /// ItemContainer.toString: `"ItemContainer:[type:" + getType() + ", parent:" + getParent() + "]"`; the parent's
    /// own toString is NOT PORTED, so its default form is printed.
    fn java_to_string(&self) -> String {
        let (ty, parent) = match self.owner.upgrade() {
            Some(p) => (
                p.player.borrow().character.inventory.r#type.clone(),
                format!("zombie.characters.IsoPlayer@{:x}", hash(&*p)),
            ),
            None => ("none".into(), "null".into()),
        };
        format!("ItemContainer:[type:{ty}, parent:{parent}]")
    }
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
}

/// zombie.iso.IsoCell as a Lua value: the session's one cell (its state stays in the world load).
pub struct IsoCellObject;

impl Userdata for IsoCellObject {
    fn class(&self) -> &'static JavaClass {
        class_named("zombie.iso.IsoCell")
    }
    fn java_to_string(&self) -> String {
        format!("zombie.iso.IsoCell@{:x}", hash(self))
    }
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
}

/// A zombie.iso.IsoGridSquare of the session's cell as a Lua value: its world tile.
pub struct GridSquareObject {
    pub x: i32,
    pub y: i32,
    pub z: i32,
    /// `objects` as a Lua list (made by the first getObjects)
    pub(super) objects: RefCell<Option<Rc<super::exposed_methods::ArrayListObject>>>,
    /// Those a chunk file read again did not have (`chunk_reread`)
    pub(super) before: RefCell<Vec<super::chunk_reread::Known>>,
    /// `table` as Lua has it (made by the first getModData), and whether Lua asked for it since the last look
    pub(super) mod_data: RefCell<Option<crate::se::krka::kahlua::vm::object::TableRef>>,
    pub(super) mod_data_read: std::cell::Cell<bool>,
}

/// The `index`-th zombie.iso.IsoObject of a loaded square (its class: the object's own).
pub struct MapObjectObject {
    pub at: (i32, i32, i32),
    /// moves down when an object before it goes; past the end for one taken off its square
    pub index: std::cell::Cell<usize>,
    class: &'static JavaClass,
    /// `container`, then `secondaryContainers`, as Lua values (made by the first getContainerByIndex)
    pub(super) containers:
        RefCell<Option<Vec<Rc<super::exposed_item_container::MapContainerObject>>>>,
    /// IsoWorldInventoryObject.item as a Lua value (made by the first getItem)
    pub(super) floor_item: RefCell<Option<Rc<dyn Userdata>>>,
    /// The FluidContainer component as a Lua value
    fluid: RefCell<Option<Weak<super::fluid_container::FluidContainerObject>>>,
    /// The other components Lua holds (`crafting::entity`)
    pub(super) components: RefCell<Vec<Weak<super::crafting::EntityComponent>>>,
    /// GameEntity.usingPlayer: the one player
    pub(super) used: std::cell::Cell<bool>,
    /// An IsoDeadBody: none of the square's `objects`, `index` is past their end
    pub(super) corpse: Option<super::corpse_object::CorpseFields>,
    /// IsoObject.table as Lua has it (made by the first getModData)
    pub(super) mod_data: RefCell<Option<crate::se::krka::kahlua::vm::object::TableRef>>,
    /// Lua asked for it since the last look (`building::changed_mod_data`)
    pub(super) mod_data_read: std::cell::Cell<bool>,
    /// The object itself while it is on no square
    pub(super) loose: super::building::LooseObject,
    me: Weak<MapObjectObject>,
}

/// A zombie.iso.IsoChunk as a Lua value: that there is one (its members are NOT PORTED).
struct ChunkObject(i32, i32);

/// The IsoChunk of a square.
pub(super) fn chunk_object(x: i32, y: i32) -> Object {
    Object::Userdata(Rc::new(ChunkObject(x.div_euclid(8), y.div_euclid(8))))
}

/// The receiver chunk's wx and wy.
pub(super) fn chunk_arg(cf: &FrameRef) -> Result<(i32, i32), Fail> {
    let u = this::<ChunkObject>(cf)?;
    let c = u.as_any().downcast_ref::<ChunkObject>().ok_or_else(npe)?;
    Ok((c.0, c.1))
}

impl Userdata for ChunkObject {
    fn class(&self) -> &'static JavaClass {
        class_named("zombie.iso.IsoChunk")
    }
    fn java_to_string(&self) -> String {
        format!("zombie.iso.IsoChunk@{:x}_{:x}", self.0, self.1)
    }
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
}

impl MapObjectObject {
    fn new(at: (i32, i32, i32), index: usize, class: &'static JavaClass) -> Rc<MapObjectObject> {
        MapObjectObject::with_corpse(at, index, class, None)
    }
    pub(super) fn corpse(
        at: (i32, i32, i32),
        fields: super::corpse_object::CorpseFields,
    ) -> Rc<MapObjectObject> {
        let class = class_named("zombie.iso.objects.IsoDeadBody");
        MapObjectObject::with_corpse(at, usize::MAX, class, Some(fields))
    }
    fn with_corpse(
        at: (i32, i32, i32),
        index: usize,
        class: &'static JavaClass,
        corpse: Option<super::corpse_object::CorpseFields>,
    ) -> Rc<MapObjectObject> {
        Rc::new_cyclic(|me| MapObjectObject {
            corpse,
            at,
            index: std::cell::Cell::new(index),
            class,
            containers: RefCell::new(None),
            floor_item: RefCell::new(None),
            fluid: RefCell::new(None),
            components: RefCell::default(),
            used: Default::default(),
            mod_data: RefCell::new(None),
            mod_data_read: Default::default(),
            loose: Default::default(),
            me: me.clone(),
        })
    }
    /// An object made from Lua that is on no square yet (`building`).
    pub(super) fn loose(at: (i32, i32, i32), class: &str) -> Rc<MapObjectObject> {
        MapObjectObject::new(at, usize::MAX, class_named(class))
    }
    /// `getSprite().getName()`, or the texture it was made for
    pub(super) fn sprite_name(&self, s: &JavaStatics) -> Result<Option<String>, Fail> {
        self.with(s, |o, t| {
            let sprite = o.sprite.map(|r| t.sprites.sprite(r));
            Ok(sprite.and_then(|p| p.name.clone().or_else(|| p.texture_name.clone())))
        })
    }
    /// A ground object made from Lua, and its item (`setWorldItem`).
    pub(super) fn on_floor(
        at: (i32, i32, i32),
        index: usize,
        class: &str,
        item: &Rc<dyn Userdata>,
    ) -> Result<Rc<MapObjectObject>, Fail> {
        let o = MapObjectObject::new(at, index, class_named(class));
        *super::item_place::item_of(item)?.world_item.borrow_mut() = Some(o.weak());
        *o.floor_item.borrow_mut() = Some(item.clone());
        Ok(o)
    }
    pub(super) fn weak(&self) -> Weak<MapObjectObject> {
        self.me.clone()
    }
    /// Runs `f` on the loaded object.
    pub(super) fn with<R>(
        &self,
        s: &JavaStatics,
        f: impl FnOnce(&IsoObject, &ChunkTables) -> Result<R, Fail>,
    ) -> Result<R, Fail> {
        with_tables(s, |g, t| {
            if self.corpse.is_some() {
                return f(&super::exposed_doors::no_sprite(), t);
            }
            if let Some(o) = self.loose.object.borrow().as_deref() {
                return f(o, t);
            }
            let sq = g
                .get_grid_square(self.at.0, self.at.1, self.at.2)
                .ok_or_else(npe)?;
            f(sq.objects.get(self.index.get()).ok_or_else(npe)?, t)
        })
    }
    /// The bytes of the FluidContainer component the object was loaded with or got
    pub(super) fn fluid_bytes(&self, s: &JavaStatics) -> Result<Option<Vec<u8>>, Fail> {
        self.with(s, |o, _| {
            let all = o.save.iter().flat_map(|v| &v.components);
            Ok(all
                .filter(|(id, _)| *id == 2)
                .map(|(_, b)| b.clone())
                .next())
        })
    }
    /// The bytes of a component the object already has, changed, also in the world scene
    pub(super) fn set_component_bytes(
        &self,
        s: &JavaStatics,
        id: i16,
        bytes: Vec<u8>,
    ) -> Result<(), Fail> {
        let grid = s.state.world_grid.borrow().clone().ok_or_else(npe)?;
        let mut grid = grid.borrow_mut();
        let sq = grid.square_mut(self.at).ok_or_else(npe)?;
        let o = sq.objects.get_mut(self.index.get()).ok_or_else(npe)?;
        let mut all = o.save.iter_mut().flat_map(|v| &mut v.components);
        let old = all.find(|(i, _)| *i == id).ok_or_else(npe)?;
        old.1.clone_from(&bytes);
        let (at, index) = (self.at, self.index.get());
        let r = super::exposed_doors::WorldRequest::Component {
            at,
            index,
            id,
            bytes,
        };
        s.state.world_requests.borrow_mut().push(r);
        Ok(())
    }
    /// `getSprite().getProperties().get(name)`
    pub fn property(&self, s: &JavaStatics, name: &str) -> Result<Option<String>, Fail> {
        self.with(s, |o, t| {
            Ok(o.sprite
                .and_then(|r| t.sprites.sprite(r).properties.get(&t.alias, name))
                .map(str::to_string))
        })
    }
    /// `getModData().rawget(key)` when it is a string
    pub fn mod_data_string(&self, s: &JavaStatics, key: &str) -> Result<Option<String>, Fail> {
        use crate::se::krka::kahlua::j2se::kahlua_table_impl::KahluaTableImpl;
        self.with(s, |o, _| {
            let table = o.save.as_ref().and_then(|v| v.mod_data.as_ref());
            Ok(table.and_then(
                |t| match KahluaTableImpl::rawget(&t.to_live(), &Object::str(key)) {
                    Ok(Object::String(v)) => Some(String::from_utf16_lossy(&v)),
                    _ => None,
                },
            ))
        })
    }
    /// zombie.iso.IsoObject.getModData: the saved table, or a new one.
    pub(super) fn mod_data(
        &self,
        s: &JavaStatics,
    ) -> Result<crate::se::krka::kahlua::vm::object::TableRef, Fail> {
        self.mod_data_read.set(true);
        super::container_follow::touch(self.at);
        if let Some(t) = &*self.mod_data.borrow() {
            return Ok(t.clone());
        }
        let t = self.with(s, |o, _| {
            let saved = match &o.kind {
                _ if self.corpse.is_some() => {
                    let corpse = self.corpse.as_ref();
                    corpse.and_then(|c| c.body().moving.table.as_ref())
                }
                // its own `modData` hides IsoObject.table
                crate::zombie::iso::iso_object::ObjectKind::IsoThumpable(t) => t.mod_data.as_ref(),
                _ => o.save.as_ref().and_then(|v| v.mod_data.as_ref()),
            };
            Ok(saved.map_or_else(
                crate::se::krka::kahlua::j2se::kahlua_table_impl::KahluaTableImpl::new_ref,
                |t| t.to_live(),
            ))
        })?;
        *self.mod_data.borrow_mut() = Some(t.clone());
        Ok(t)
    }
    /// `getModData().rawget(key)` is the boolean true
    pub(super) fn mod_data_true(&self, s: &JavaStatics, key: &str) -> Result<bool, Fail> {
        use crate::se::krka::kahlua::j2se::kahlua_table_impl::KahluaTableImpl;
        let t = self.mod_data(s)?;
        Ok(matches!(
            KahluaTableImpl::rawget(&t, &Object::str(key)),
            Ok(Object::Boolean(true))
        ))
    }
    /// The object's containers. PLACEHOLDER: empty ones for an object the session made from the map (the world scene
    /// rolls the loot; session_world reads the chunks around the player as it saves them).
    pub(super) fn containers(
        &self,
        s: &JavaStatics,
    ) -> Result<Vec<Rc<super::exposed_item_container::MapContainerObject>>, Fail> {
        if let Some(c) = self.containers.borrow().as_ref() {
            return Ok(c.clone());
        }
        let loaded = self.with(s, |o, _| {
            if let Some(corpse) = &self.corpse {
                return Ok(corpse.body().container.iter().cloned().collect());
            }
            let mut v = o.save.as_ref().map_or(Vec::new(), |v| v.containers.clone());
            v.extend(o.containers.iter().map(|c| ItemContainer {
                r#type: c.type_name.clone(),
                capacity: c.capacity,
                container_position: c.container_position.clone(),
                ..ItemContainer::default()
            }));
            Ok(v)
        })?;
        let v: Vec<_> = loaded
            .into_iter()
            .map(|c| super::exposed_item_container::MapContainerObject::new(c, self.me.clone()))
            .collect();
        *self.containers.borrow_mut() = Some(v.clone());
        Ok(v)
    }
}

impl Userdata for MapObjectObject {
    fn class(&self) -> &'static JavaClass {
        self.class
    }
    fn java_to_string(&self) -> String {
        format!("{}@{:x}", self.class.name, hash(self))
    }
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
}

impl GridSquareObject {
    /// `objects` as a Lua list, made from the loaded square the first time and after its chunk was replaced.
    pub(super) fn objects(
        &self,
        s: &JavaStatics,
    ) -> Result<Rc<super::exposed_methods::ArrayListObject>, Fail> {
        if let Some(l) = self.objects.borrow().as_ref() {
            return Ok(l.clone());
        }
        let at = (self.x, self.y, self.z);
        let classes = with_world(s, |g, _| {
            let sq = g.get_grid_square(at.0, at.1, at.2).ok_or_else(npe)?;
            Ok(sq
                .objects
                .iter()
                .map(|o| o.kind.class_name())
                .collect::<Vec<_>>())
        })?;
        let v = classes
            .into_iter()
            .enumerate()
            .map(|(index, c)| {
                let fq = if c == "IsoObject" {
                    "zombie.iso.IsoObject".to_string()
                } else if c == "IsoButcherHook" {
                    "zombie.iso.IsoButcherHook".to_string()
                } else {
                    format!("zombie.iso.objects.{c}")
                };
                Object::Userdata(MapObjectObject::new(at, index, class_named(&fq)))
            })
            .collect();
        let l = Rc::new(super::exposed_methods::ArrayListObject(RefCell::new(v)));
        *self.objects.borrow_mut() = Some(l.clone());
        Ok(l)
    }
    /// The containers Lua made changes in since the last call: object index, container number, container.
    pub(super) fn changed_containers(
        &self,
        out: &mut Vec<(
            usize,
            usize,
            Rc<super::exposed_item_container::MapContainerObject>,
        )>,
    ) {
        let objects = self.objects.borrow();
        let objects = objects.as_ref().map(|l| l.0.borrow());
        for o in objects.iter().flat_map(|l| l.iter()) {
            let Object::Userdata(u) = o else { continue };
            let Some(o) = u.as_any().downcast_ref::<MapObjectObject>() else {
                continue;
            };
            for (n, c) in o.containers.borrow().iter().flatten().enumerate() {
                if c.changed.take() {
                    out.push((o.index.get(), n, c.clone()));
                }
            }
        }
    }
    /// zombie.iso.IsoGridSquare.getModData: the saved table, or a new one.
    pub(super) fn mod_data(
        &self,
        s: &JavaStatics,
    ) -> Result<crate::se::krka::kahlua::vm::object::TableRef, Fail> {
        self.mod_data_read.set(true);
        super::container_follow::touch((self.x, self.y, self.z));
        if let Some(t) = &*self.mod_data.borrow() {
            return Ok(t.clone());
        }
        let t = with_world(s, |g, _| {
            let q = g.get_grid_square(self.x, self.y, self.z).ok_or_else(npe)?;
            let saved = q.save.as_ref().and_then(|v| v.mod_data.as_ref());
            Ok(saved.map_or_else(
                crate::se::krka::kahlua::j2se::kahlua_table_impl::KahluaTableImpl::new_ref,
                |t| t.to_live(),
            ))
        })?;
        *self.mod_data.borrow_mut() = Some(t.clone());
        Ok(t)
    }
    /// The objects of the list whose table Lua asked for since the last call.
    pub(super) fn objects_with_mod_data(&self) -> Vec<Rc<MapObjectObject>> {
        let objects = self.objects.borrow();
        let objects = objects.as_ref().map(|l| l.0.borrow());
        let objects = objects.iter().flat_map(|l| l.iter());
        let asked = objects.filter_map(|o| {
            let Object::Userdata(u) = o else { return None };
            let o = u.as_any().downcast_ref::<MapObjectObject>()?;
            o.mod_data_read.take().then(|| o.me.upgrade())?
        });
        asked.collect()
    }
    /// An IsoFire came to the square at `index`: the other objects stay the Lua values they were.
    pub(super) fn fire_added(&self, index: usize) {
        let list = self.objects.borrow().clone();
        let Some(list) = list else { return };
        let at = (self.x, self.y, self.z);
        let class = class_named("zombie.iso.objects.IsoFire");
        let fire = Object::Userdata(MapObjectObject::new(at, index, class));
        let index = index.min(list.0.borrow().len());
        list.0.borrow_mut().insert(index, fire);
        super::building::renumber(&list, index);
    }
    /// The object at `index` left the square: the others stay the Lua values they were.
    pub(super) fn object_removed(&self, index: usize) {
        let list = self.objects.borrow().clone();
        let Some(list) = list else { return };
        if index >= list.0.borrow().len() {
            return;
        }
        if let Object::Userdata(u) = list.0.borrow_mut().remove(index) {
            if let Some(m) = u.as_any().downcast_ref::<MapObjectObject>() {
                m.index.set(usize::MAX);
            }
        }
        super::building::renumber(&list, index);
    }
    /// The square's chunk is gone.
    pub fn forget_objects(&self) {
        *self.objects.borrow_mut() = None;
        self.before.borrow_mut().clear();
        *self.mod_data.borrow_mut() = None;
    }
}

impl Userdata for GridSquareObject {
    fn class(&self) -> &'static JavaClass {
        class_named("zombie.iso.IsoGridSquare")
    }
    fn java_to_string(&self) -> String {
        format!("zombie.iso.IsoGridSquare@{:x}", hash(self))
    }
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
}

/// java.util.Stack as a Lua value (the methods the game's Lua calls on a character's actions).
#[derive(Default)]
pub struct StackObject(pub RefCell<Vec<Object>>);

impl Userdata for StackObject {
    fn class(&self) -> &'static JavaClass {
        class_named("java.util.Stack")
    }
    fn java_to_string(&self) -> String {
        // AbstractCollection.toString of an empty stack; elements are NOT PORTED
        if self.0.borrow().is_empty() {
            "[]".into()
        } else {
            format!("java.util.Stack@{:x}", hash(self))
        }
    }
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
}

impl IsoPlayerObject {
    /// `now_ms`: System.currentTimeMillis() at construction.
    pub fn new(player: IsoPlayer, now_ms: i64) -> Rc<IsoPlayerObject> {
        Rc::new_cyclic(|me| IsoPlayerObject {
            player: RefCell::new(player),
            player_index: 0,
            health: std::cell::Cell::new(1.0),
            joypad_bind: -1,
            character_actions: Rc::new(StackObject::default()),
            away: Default::default(),
            walk: Default::default(),
            actions: Default::default(),
            sleep: Default::default(),
            inventory: Rc::new(PlayerInventoryObject {
                owner: me.clone(),
                lists: RefCell::new(std::collections::HashMap::new()),
            }),
            stats: Rc::new(super::exposed_stats::PlayerStatsObject { owner: me.clone() }),
            current: RefCell::new(None),
            attack_anim_throw_timer: now_ms,
            is_aiming: Default::default(),
            aim_key: Default::default(),
            motion: std::cell::Cell::new((false, false, false)),
            inv_page_dirty: std::cell::Cell::new(false),
            max_weight: std::cell::Cell::new(8),
            tissues_used: Default::default(),
            xp_news: Default::default(),
            combat_news: Default::default(),
            just_moved: Default::default(),
            next_rand_xp_check_times: Default::default(),
            worn: RefCell::new(None),
            parts: RefCell::new(std::collections::HashMap::new()),
            mod_data: RefCell::new(None),
            see_designation_zone: std::cell::Cell::new(false),
            selected_zone_for_highlight: std::cell::Cell::new(None),
            selected_zones_for_highlight: RefCell::new(Vec::new()),
            off_set_ui: std::cell::Cell::new((0, 0)),
            moodles: RefCell::new(None),
            exercises: Default::default(),
            current_exercise: Default::default(),
            root_state: Default::default(),
        })
    }

    /// zombie.iso.IsoMovingObject.setCurrent with the square `setCurrentSquareFromPosition` found (None: null).
    pub fn set_current(&self, square: Option<Rc<GridSquareObject>>) {
        *self.current.borrow_mut() = square;
    }
}

impl Userdata for IsoPlayerObject {
    fn class(&self) -> &'static JavaClass {
        class_named("zombie.characters.IsoPlayer")
    }
    fn java_to_string(&self) -> String {
        format!("zombie.characters.IsoPlayer@{:x}", hash(self))
    }
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
}

fn me(cf: &crate::se::krka::kahlua::vm::coroutine::FrameRef) -> Result<Rc<dyn Userdata>, Fail> {
    this::<IsoPlayerObject>(cf)
}

fn not_ported(what: &str) -> Fail {
    Fail::Lua(Throwable::Java {
        class: "java.lang.RuntimeException",
        message: Some(format!("not ported: {what}")),
    })
}

/// The receiver IsoPlayer.
pub(super) fn player_receiver(cf: &FrameRef) -> Result<Rc<IsoPlayerObject>, Fail> {
    let u = me(cf)?;
    let p = u.as_any().downcast_ref::<IsoPlayerObject>();
    p.and_then(|p| p.inventory.owner.upgrade()).ok_or_else(npe)
}

/// IsoObject.getModData: `table`, a new table when there is none (the saved one, loaded with the player)
pub(super) fn mod_data(p: &IsoPlayerObject) -> crate::se::krka::kahlua::vm::object::TableRef {
    let mut live = p.mod_data.borrow_mut();
    let saved = || match &p.player.borrow().character.moving.table {
        Some(t) => t.to_live(),
        None => crate::se::krka::kahlua::j2se::kahlua_table_impl::KahluaTableImpl::new_ref(),
    };
    live.get_or_insert_with(saved).clone()
}

macro_rules! player {
    ($cf:expr, $p:ident, $body:expr) => {{
        let u = me($cf)?;
        let $p = u
            .as_any()
            .downcast_ref::<IsoPlayerObject>()
            .ok_or_else(npe)?;
        $body
    }};
}

/// IsoGameCharacter.hasTrait(CharacterTrait...): any of them (`CharacterTrait.registerBase(id)`: the "base"
/// namespace).
pub(super) fn has_trait(p: &IsoPlayerObject, ids: &[&str]) -> bool {
    let player = p.player.borrow();
    ids.iter()
        .any(|id| ResourceLocation::of(id).is_ok_and(|r| player.character.traits.get(&r)))
}

fn stack_method(name: &str) -> Option<Imp> {
    Some(match name {
        // Vector.isEmpty / size
        "isEmpty" | "empty" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            let u = this::<StackObject>(cf)?;
            let s = u.as_any().downcast_ref::<StackObject>().ok_or_else(npe)?;
            let empty = s.0.borrow().is_empty();
            ret_bool(cf, empty)
        },
        "size" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            let u = this::<StackObject>(cf)?;
            let s = u.as_any().downcast_ref::<StackObject>().ok_or_else(npe)?;
            let len = s.0.borrow().len() as i32;
            ret_int(cf, len)
        },
        // Vector.contains: the elements are objects without an equals of their own
        "contains" => |_, _, cf, n| {
            want_args(n, true, 1)?;
            let u = this::<StackObject>(cf)?;
            let s = u.as_any().downcast_ref::<StackObject>().ok_or_else(npe)?;
            let v = match cf.get(1) {
                Object::Userdata(x) => (s.0.borrow().iter())
                    .any(|o| matches!(o, Object::Userdata(y) if Rc::ptr_eq(&x, y))),
                _ => false,
            };
            ret_bool(cf, v)
        },
        // Vector.remove(Object)
        "remove" => |_, _, cf, n| {
            want_args(n, true, 1)?;
            let Object::Userdata(x) = cf.get(1) else {
                return Err(not_ported("java.util.Stack.remove of an index"));
            };
            let u = this::<StackObject>(cf)?;
            let s = u.as_any().downcast_ref::<StackObject>().ok_or_else(npe)?;
            let mut all = s.0.borrow_mut();
            let at =
                (all.iter()).position(|o| matches!(o, Object::Userdata(y) if Rc::ptr_eq(&x, y)));
            if let Some(at) = at {
                all.remove(at);
            }
            ret_bool(cf, at.is_some())
        },
        _ => return None,
    })
}

pub fn instance_method(class: &str, name: &str) -> Option<Imp> {
    if class == "java.util.Stack" {
        return stack_method(name);
    }
    if class == "zombie.inventory.ItemContainer" {
        return inventory_method(name);
    }
    if class == "zombie.iso.IsoCell" {
        return cell_method(name);
    }
    if class == "zombie.iso.IsoGridSquare" {
        return super::transfer::square_method(name)
            .or_else(|| super::floor_items::square_method(name))
            .or_else(|| square_method(name));
    }
    if class == "zombie.iso.IsoObject" || class.starts_with("zombie.iso.objects.Iso") {
        return map_object_method(name);
    }
    if class != "zombie.characters.IsoPlayer" {
        return None;
    }
    if let Some(f) = super::item_wear::player_method(name)
        .or_else(|| super::timed_action::player_method(name))
        .or_else(|| super::transfer::player_method(name))
        .or_else(|| super::floor_items::player_method(name))
        .or_else(|| super::exercise::player_method(name))
        .or_else(|| super::crafting::player_method(name))
        .or_else(|| super::exposed_xp::player_method(name))
    {
        return Some(f);
    }
    Some(match name {
        // IsoPlayer.getIndex / getPlayerNum: `playerIndex`
        "getIndex" | "getPlayerNum" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            player!(cf, p, ret_int(cf, p.player_index))
        },
        // CharacterInputComponentEntity.getJoypadBind: the input component's `joypadBind`
        "getJoypadBind" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            player!(cf, p, ret_int(cf, p.joypad_bind))
        },
        // IsoGameCharacter.isDead: `health <= 0 || bodyDamage != null && bodyDamage.getHealth() <= 0`
        // (BodyDamage.getHealth: getOverallBodyHealth)
        "isDead" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            player!(cf, p, ret_bool(cf, super::ingame_time::is_dead(p)))
        },
        // IsoPlayer.isDoingActionThatCanBeCancelled: a timed action or an emote. NOT PORTED: the other states that can be
        // cancelled (opening, closing, forcing or smashing a window): the session's player has no state machine
        "isDoingActionThatCanBeCancelled" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            player!(cf, p, {
                // the state, not the variable `EmotePlaying`: an emote the player's state refused leaves that one set
                let busy = !p.character_actions.0.borrow().is_empty() || p.actions.emote.get();
                ret_bool(cf, !super::ingame_time::is_dead(p) && busy)
            })
        },
        // IsoGameCharacter.isInventive: hasTrait(INVENTIVE, INVENTIVE_PROF)
        "isInventive" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            player!(
                cf,
                p,
                ret_bool(cf, has_trait(p, &["Inventive", "Inventive_prof"]))
            )
        },
        // IsoGameCharacter.isFemale: `getCharacterGender() == CharacterGender.FEMALE`, where getCharacterGender is
        // FEMALE without a descriptor and the descriptor's `characterGender` otherwise (SurvivorDesc.load reads it
        // as the saved `female` int)
        "isFemale" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            player!(cf, p, {
                let female = p
                    .player
                    .borrow()
                    .character
                    .descriptor
                    .as_ref()
                    .is_none_or(|d| d.female);
                ret_bool(cf, female)
            })
        },
        // IsoPlayer.getHumanVisual: `baseVisual` (one object)
        "getHumanVisual" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let u = this::<IsoPlayerObject>(cf)?;
            ret(cf, super::exposed_creation::human_visual_object(s, &u))
        },
        // IsoPlayer.triggerMusicIntensityEvent
        "triggerMusicIntensityEvent" => |s, _, cf, n| {
            want_args(n, true, 1)?;
            me(cf)?;
            if let (Some(h), id @ Object::String(_)) = (&*s.state.audio.borrow(), cf.get(1)) {
                h.ambience.borrow_mut().music.trigger(&id.java_to_string());
            }
            Ok(0)
        },
        // IsoPlayer.getTorchStrength: getActiveLightItem's light
        "getTorchStrength" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let lights = super::item_fields::light_items(s, &player_receiver(cf)?);
            let v = lights.first().map_or(0.0, |l| l.strength);
            super::exposed_methods::ret_float(cf, v)
        },
        // IsoGameCharacter.getZombieKills: `zombieKills`
        "getZombieKills" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            player!(cf, p, {
                let kills = p.player.borrow().zombie_kills;
                super::exposed_methods::ret_int(cf, kills)
            })
        },
        // IsoPlayer.getNutrition: `nutrition` (one object)
        "getNutrition" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            player!(
                cf,
                p,
                super::exposed_character::part(cf, p, super::exposed_character::NUTRITION)
            )
        },
        // IsoGameCharacter.getDescriptor: `descriptor` (one object; IsoPlayer.load reads it, null never on a player)
        "getDescriptor" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            player!(cf, p, {
                if p.player.borrow().character.descriptor.is_none() {
                    return ret(cf, Object::Nil);
                }
                super::exposed_character::part(cf, p, super::exposed_character::SURVIVOR_DESC)
            })
        },
        // IsoGameCharacter.getKnownRecipes. NOT PORTED: the list is a copy, so what the Lua adds to it is lost
        "getKnownRecipes" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            player!(cf, p, {
                let known = p.player.borrow();
                let known = known.character.known_recipes.iter();
                let l = RefCell::new(known.map(|r| Object::str(r)).collect());
                ret(
                    cf,
                    Object::Userdata(Rc::new(super::exposed_methods::ArrayListObject(l))),
                )
            })
        },
        // IsoGameCharacter.isRecipeActuallyKnown(String): isRecipeKnown(name, true). ScriptManager.getRecipe finds
        // nothing: the game has no `recipe` script
        "isRecipeActuallyKnown" => |s, _, cf, n| {
            want_args(n, true, 1)?;
            if let Object::Userdata(_) = cf.get(1) {
                let p = super::timed_action::character_arg(cf, 0)?;
                return ret_bool(cf, super::crafting::knows_recipe(s, &p, cf, true)?);
            }
            let name = super::exposed_methods::string_arg(cf, 1)?;
            player!(cf, p, {
                let v = {
                    let player = p.player.borrow();
                    let c = &player.character;
                    c.cheats.is_set("KnowAllRecipes")
                        || name.is_some_and(|name| c.known_recipes.contains(&name))
                };
                ret_bool(cf, v)
            })
        },
        // IsoGameCharacter.hasTrait(CharacterTrait): `characterTraits.get(trait)`; hasTrait(CharacterTrait...)
        // with more arguments: any of them
        "hasTrait" => |_, _, cf, n| {
            if n < 2 {
                want_args(n, true, 1)?;
            }
            // every argument is converted before the call
            let traits = (1..n)
                .map(|i| super::exposed_character::trait_arg(cf, i))
                .collect::<Result<Vec<_>, _>>()?;
            player!(cf, p, {
                let v = {
                    let player = p.player.borrow();
                    traits.iter().any(|t| player.character.traits.get(t))
                };
                ret_bool(cf, v)
            })
        },
        // IsoGameCharacter.setSitOnGround: the simulated player's field, reached through the variable that shows it
        "setSitOnGround" => |_, _, cf, n| {
            want_args(n, true, 1)?;
            let sitting = super::exposed_methods::bool_arg(cf, 1)?;
            player!(cf, p, {
                p.actions.set_bool("sitonground", sitting);
                Ok(0)
            })
        },
        // IsoObject.transmitModData: only a client and a server send it (NOT PORTED: flagForHotSave)
        "transmitModData" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            let _ = cf;
            Ok(0)
        },
        // IsoGameCharacter.isAsleep: `asleep`
        "isAsleep" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            player!(cf, p, {
                let v = p.player.borrow().character.asleep;
                ret_bool(cf, v)
            })
        },
        // IsoPlayer.isSeeDesignationZone / setSeeDesignationZone: `seeDesignationZone`
        "isSeeDesignationZone" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            player!(cf, p, ret_bool(cf, p.see_designation_zone.get()))
        },
        "setSeeDesignationZone" => |_, _, cf, n| {
            want_args(n, true, 1)?;
            let v = super::exposed_methods::bool_arg(cf, 1)?;
            player!(cf, p, {
                p.see_designation_zone.set(v);
                Ok(0)
            })
        },
        // IsoPlayer.addSelectedZoneForHighlight(Double): added unless `contains` (Double.equals: the bits)
        "addSelectedZoneForHighlight" => |_, _, cf, n| {
            want_args(n, true, 1)?;
            let v = nullable_double(cf, 1)?;
            player!(cf, p, {
                let mut l = p.selected_zones_for_highlight.borrow_mut();
                // a null id: ArrayList.contains(null) is false for a list of Doubles, then null is added; the
                // port keeps Doubles only
                let v = v.ok_or_else(npe)?;
                if !l.iter().any(|d| d.to_bits() == v.to_bits()) {
                    l.push(v);
                }
                Ok(0)
            })
        },
        "resetSelectedZonesForHighlight" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            player!(cf, p, {
                p.selected_zones_for_highlight.borrow_mut().clear();
                Ok(0)
            })
        },
        "setSelectedZoneForHighlight" => |_, _, cf, n| {
            want_args(n, true, 1)?;
            let v = nullable_double(cf, 1)?;
            player!(cf, p, {
                p.selected_zone_for_highlight.set(v);
                Ok(0)
            })
        },
        "getSelectedZoneForHighlight" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            player!(cf, p, {
                let v = p.selected_zone_for_highlight.get();
                ret(cf, v.map_or(Object::Nil, Object::Number))
            })
        },
        // IsoPlayer.getOffSetXUI / setOffSetXUI / getOffSetYUI / setOffSetYUI: `offSetXUi` / `offSetYUi`
        "getOffSetXUI" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            player!(
                cf,
                p,
                super::exposed_methods::ret_int(cf, p.off_set_ui.get().0)
            )
        },
        "getOffSetYUI" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            player!(
                cf,
                p,
                super::exposed_methods::ret_int(cf, p.off_set_ui.get().1)
            )
        },
        "setOffSetXUI" => |_, _, cf, n| {
            want_args(n, true, 1)?;
            let v = super::exposed_methods::int_arg(cf, 1)?;
            player!(cf, p, {
                let (_, y) = p.off_set_ui.get();
                p.off_set_ui.set((v, y));
                Ok(0)
            })
        },
        "setOffSetYUI" => |_, _, cf, n| {
            want_args(n, true, 1)?;
            let v = super::exposed_methods::int_arg(cf, 1)?;
            player!(cf, p, {
                let (x, _) = p.off_set_ui.get();
                p.off_set_ui.set((x, v));
                Ok(0)
            })
        },
        // IsoObject.getModData: `table`, a new table when there is none (the saved one, loaded with the player)
        "getModData" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            player!(cf, p, ret(cf, Object::Table(mod_data(p))))
        },
        // IsoObject.hasModData: `table != null && !table.isEmpty()`
        "hasModData" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            player!(cf, p, {
                let live = p.mod_data.borrow().clone();
                let v = match live {
                    Some(t) => !t.borrow().is_empty(),
                    None => p
                        .player
                        .borrow()
                        .character
                        .moving
                        .table
                        .as_ref()
                        .is_some_and(|t| !t.entries.is_empty()),
                };
                ret_bool(cf, v)
            })
        },
        // IsoGameCharacter.getSafety: `safety` (one object)
        "getSafety" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            player!(
                cf,
                p,
                super::exposed_character::part(cf, p, super::exposed_character::SAFETY)
            )
        },
        // IsoGameCharacter.getBodyDamage: `bodyDamage` (one object)
        "getBodyDamage" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            player!(
                cf,
                p,
                super::exposed_character::part(cf, p, super::exposed_character::BODY_DAMAGE)
            )
        },
        // IsoGameCharacter.getCharacterTraits: `characterTraits` (one object)
        "getCharacterTraits" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            player!(
                cf,
                p,
                super::exposed_character::part(cf, p, super::exposed_character::CHARACTER_TRAITS)
            )
        },
        // IsoObject.getCell: `IsoWorld.instance.currentCell`
        "getCell" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            me(cf)?;
            let cell = s.state.iso_cell.borrow().clone();
            ret(cf, cell.unwrap_or(Object::Nil))
        },
        // IsoGameCharacter.getInventory: `inventory`
        // IsoGameCharacter.getWornItems: `wornItems` (one object)
        "getWornItems" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            player!(cf, p, {
                let w = p
                    .worn
                    .borrow_mut()
                    .get_or_insert_with(|| {
                        Rc::new(super::exposed_inventory_item::WornItemsObject::Player(
                            p.inventory.owner.clone(),
                        ))
                    })
                    .clone();
                ret(cf, Object::Userdata(w))
            })
        },
        // IsoGameCharacter.getPrimaryHandItem: `leftHandItem`
        "getPrimaryHandItem" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            player!(cf, p, hand_item(cf, p, true))
        },
        // IsoGameCharacter.isEquippedClothing: `wornItems.contains(item)`
        "isEquippedClothing" => |_, _, cf, n| {
            want_args(n, true, 1)?;
            let b = match cf.get(1) {
                Object::Userdata(item) => super::container_items::is_worn(&me(cf)?, &item)?,
                _ => false,
            };
            ret_bool(cf, b)
        },
        // IsoGameCharacter.setPrimaryHandItem / setSecondaryHandItem / removeFromHands: see item_place
        "setPrimaryHandItem" => |s, t, cf, n| set_hand_item(s, t, cf, n, true),
        "setSecondaryHandItem" => |s, t, cf, n| set_hand_item(s, t, cf, n, false),
        "removeFromHands" => |s, t, cf, n| {
            want_args(n, true, 1)?;
            let owner = player!(cf, p, p.inventory.owner.upgrade().ok_or_else(npe))?;
            if let Object::Userdata(item) = cf.get(1) {
                super::item_place::remove_from_hands(s, t, &owner, &item)?;
            }
            ret_bool(cf, true)
        },
        // IsoGameCharacter.getSecondaryHandItem: `rightHandItem`
        "getSecondaryHandItem" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            player!(cf, p, hand_item(cf, p, false))
        },
        // IsoGameCharacter.isHandItem: isPrimaryHandItem || isSecondaryHandItem; those: `item != null &&
        // getXHandItem() == item` (the same object)
        "isHandItem" => |_, _, cf, n| {
            want_args(n, true, 1)?;
            player!(cf, p, {
                let v = is_hand_item(cf, p, true)? || is_hand_item(cf, p, false)?;
                ret_bool(cf, v)
            })
        },
        "isPrimaryHandItem" => |_, _, cf, n| {
            want_args(n, true, 1)?;
            player!(cf, p, {
                let v = is_hand_item(cf, p, true)?;
                ret_bool(cf, v)
            })
        },
        "isSecondaryHandItem" => |_, _, cf, n| {
            want_args(n, true, 1)?;
            player!(cf, p, {
                let v = is_hand_item(cf, p, false)?;
                ret_bool(cf, v)
            })
        },
        "isItemInBothHands" => |_, _, cf, n| {
            want_args(n, true, 1)?;
            player!(cf, p, {
                let v = is_hand_item(cf, p, true)? && is_hand_item(cf, p, false)?;
                ret_bool(cf, v)
            })
        },
        // IsoGameCharacter.isEquipped: isEquippedClothing (`wornItems.contains`) or isHandItem
        "isEquipped" => |_, _, cf, n| {
            want_args(n, true, 1)?;
            player!(cf, p, {
                let e = super::exposed_inventory_item::is_equipped(p, cf, 1)?;
                ret_bool(cf, e)
            })
        },
        "getInventory" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            player!(cf, p, ret(cf, Object::Userdata(p.inventory.clone())))
        },
        // IsoPlayer.isInvPageDirty / setInvPageDirty: `invPageDirty`
        "isInvPageDirty" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            player!(cf, p, ret_bool(cf, p.inv_page_dirty.get()))
        },
        "setInvPageDirty" => |_, _, cf, n| {
            want_args(n, true, 1)?;
            let b = matches!(cf.get(1), Object::Boolean(true));
            player!(cf, p, {
                p.inv_page_dirty.set(b);
                Ok(0)
            })
        },
        "isKnownPoison" => |s, _, cf, n| {
            want_args(n, true, 1)?;
            let item = super::exposed_inventory_item::item_arg(cf, 1)?;
            let b = player!(cf, p, super::evolved_recipe::is_known_poison(s, p, &item))?;
            ret_bool(cf, b)
        },
        // IsoGameCharacter.hasReadMap: false unless the item is a MapItem
        "hasReadMap" => |_, _, cf, n| {
            want_args(n, true, 1)?;
            let item = super::exposed_inventory_item::item_arg(cf, 1)?;
            player!(cf, p, {
                let read = super::item_place::read_item(&item, |i| {
                    Ok(
                        matches!(&i.kind, ItemKind::Map(m) if super::item_tooltip::has_read_map(p, i, m)),
                    )
                })?;
                ret_bool(cf, read)
            })
        },
        "isLiteratureRead" => |s, _, cf, n| {
            want_args(n, true, 1)?;
            let Object::String(title) = cf.get(1) else {
                return ret_bool(cf, false);
            };
            let title = String::from_utf16_lossy(&title);
            player!(
                cf,
                p,
                ret_bool(cf, super::item_tooltip::is_literature_read(s, p, &title)?)
            )
        },
        // IsoGameCharacter.getAlreadyReadPages: of `readBooks`
        "getAlreadyReadPages" => |_, _, cf, n| {
            want_args(n, true, 1)?;
            let Object::String(ty) = cf.get(1) else {
                return super::exposed_methods::ret_int(cf, 0);
            };
            let ty = String::from_utf16_lossy(&ty);
            player!(cf, p, {
                let read = &p.player.borrow().character.read_books;
                let pages = read.iter().find(|b| b.0 == ty).map_or(0, |b| b.1);
                super::exposed_methods::ret_int(cf, pages)
            })
        },
        // IsoGameCharacter.isPrintMediaRead: `readPrintMedia.contains(mediaId)`
        "isPrintMediaRead" => |_, _, cf, n| {
            want_args(n, true, 1)?;
            let id = match cf.get(1) {
                Object::String(s) => String::from_utf16_lossy(&s),
                _ => return ret_bool(cf, false),
            };
            player!(cf, p, {
                let b = p.player.borrow().character.read_print_media.contains(&id);
                ret_bool(cf, b)
            })
        },
        // IsoGameCharacter.getMaxWeight: `maxWeight`
        "getMaxWeight" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            player!(cf, p, ret_int(cf, p.max_weight.get()))
        },
        // IsoMovingObject.getCurrentSquare: `current`; getSquare: `current`, else `square`, which only the update
        // writes (null in the session, which runs no IsoPlayer.update yet)
        "getCurrentSquare" | "getSquare" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            player!(cf, p, {
                let sq = p.current.borrow().clone();
                ret(cf, sq.map_or(Object::Nil, |s| Object::Userdata(s)))
            })
        },
        // IsoGameCharacter.isOutside: `getCurrentSquare() == null ? false : getCurrentSquare().isOutside()`
        "isOutside" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let at = player!(cf, p, {
                let current = p.current.borrow().clone();
                current.map(|q| (q.x, q.y, q.z))
            });
            let outside = at.map_or(Ok(false), |at| square_is_outside(s, at))?;
            ret_bool(cf, outside)
        },
        // getXi / getYi / getZi: PZMath.fastfloor of the position
        "getXi" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            player!(cf, p, {
                let v = p.player.borrow().character.moving.x;
                super::exposed_methods::ret_int(
                    cf,
                    crate::zombie::core::math::pz_math::fastfloor(v),
                )
            })
        },
        "getYi" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            player!(cf, p, {
                let v = p.player.borrow().character.moving.y;
                super::exposed_methods::ret_int(
                    cf,
                    crate::zombie::core::math::pz_math::fastfloor(v),
                )
            })
        },
        "getZi" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            player!(cf, p, {
                let v = p.player.borrow().character.moving.z;
                super::exposed_methods::ret_int(
                    cf,
                    crate::zombie::core::math::pz_math::fastfloor(v),
                )
            })
        },
        // IsoMovingObject.getX / getY / getZ
        "getX" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            player!(cf, p, {
                let v = p.player.borrow().character.moving.x;
                super::exposed_methods::ret_float(cf, v)
            })
        },
        "getY" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            player!(cf, p, {
                let v = p.player.borrow().character.moving.y;
                super::exposed_methods::ret_float(cf, v)
            })
        },
        // IsoObject.getDir: getForwardIsoDirection, the `dir` enum constant (`fromIndex` of the loaded int)
        "getDir" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            player!(cf, p, {
                let d = IsoDirections::from_index(p.player.borrow().character.moving.dir);
                ret(cf, s.field("zombie.iso.IsoDirections", d.name()))
            })
        },
        "getZ" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            player!(cf, p, {
                let v = p.player.borrow().character.moving.z;
                super::exposed_methods::ret_float(cf, v)
            })
        },
        // IsoPlayer.isLocalPlayer: one of players[0..numPlayers) (numPlayers 1) is this one; never on a server
        // IsoPlayer.isAiming: true while the throw animation's timer runs (`attackAnimThrowTimer >
        // currentTimeMillis`), else IsoGameCharacter.isAiming: an NPC's AI aiming (no AIComponent on a player),
        // true while a hostile animation plays, false when the input component ignores aiming (its default: no),
        // else the `isAiming` field. The multiplayer debug branch needs GameClient.client, false here.
        "isAiming" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            player!(cf, p, {
                let timed_out = p.attack_anim_throw_timer <= s.platform.current_time_millis.get();
                ret_bool(cf, !timed_out || p.is_aiming.get())
            })
        },
        // IsoGameCharacter.getStats: `stats`
        "getStats" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            player!(cf, p, super::exposed_stats::get_stats(cf, p))
        },
        // IsoGameCharacter.isSneaking: `sneaking` (read by IsoGameCharacter.load)
        "isSneaking" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            player!(cf, p, {
                let sneaking = p.player.borrow().character.sneaking;
                ret_bool(cf, sneaking)
            })
        },
        // IsoPlayer.isPlayerMoving: `isPlayerMoving`
        "isPlayerMoving" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            player!(cf, p, ret_bool(cf, p.motion.get().0))
        },
        // IsoGameCharacter.isRunning: false at an ENDURANCE moodle of 3 or more, else `running`
        // IsoPlayer.IsRunning: isRunning
        "isRunning" | "IsRunning" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            player!(cf, p, ret_bool(cf, p.motion.get().1))
        },
        // IsoGameCharacter.isSprinting: `sprinting && canSprint()`
        "isSprinting" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            player!(cf, p, ret_bool(cf, p.motion.get().2))
        },
        // IsoGameCharacter.isLocal: the NetworkComponent's, true without one (single player)
        "isLocal" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            player!(cf, _p, ret_bool(cf, true))
        },
        "isLocalPlayer" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let me = me(cf)?;
            let local = s.state.iso_players.borrow()[..1]
                .iter()
                .flatten()
                .any(|o| matches!(o, Object::Userdata(u) if Rc::ptr_eq(u, &me)));
            ret_bool(cf, local)
        },
        // IsoGameCharacter.getCharacterActions: `characterActions`
        "getCharacterActions" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            player!(
                cf,
                p,
                ret(cf, Object::Userdata(p.character_actions.clone()))
            )
        },
        // IsoGameCharacter.getPerkLevel: the level of `getPerkInfo(perk)` (the first perkList entry of that perk),
        // 0 when none
        "getPerkLevel" => |_, _, cf, n| {
            want_args(n, true, 1)?;
            let perk = match cf.get(1) {
                Object::Userdata(u)
                    if u.class().name == "zombie.characters.skills.PerkFactory$Perk" =>
                {
                    u.as_any()
                        .downcast_ref::<super::exposer::JavaObject>()
                        .map(|o| o.id)
                        .ok_or_else(npe)?
                }
                Object::Nil => "",
                o => return Err(super::exposed_methods::type_error("Perk", &o)),
            };
            player!(cf, p, {
                let level = p
                    .player
                    .borrow()
                    .character
                    .xp
                    .perk_list
                    .iter()
                    .find(|(id, _)| id == perk)
                    .map_or(0, |(_, l)| *l);
                ret_int(cf, level)
            })
        },
        _ => return None,
    })
}

/// InventoryItem.getUnequippedWeight: getActualWeight + getContentsWeight.
pub(super) fn unequipped_weight(
    scripts: &ScriptManager,
    item: &InventoryItem,
) -> Result<f32, String> {
    Ok(actual_weight(scripts, item)? + contents_weight(scripts, item)?)
}

/// Item.getActualWeight of the script FindItem / getItem gives for `name` (`module`: for a name without one).
pub(super) fn weight_of_script(scripts: &ScriptManager, module: &str, name: &str) -> Option<f32> {
    let full = crate::zombie::inventory::runtime::item::module_dot_type(module, Some(name))?;
    scripts.item(&full).map(script_actual_weight)
}

/// zombie.inventory.InventoryItem.getActualWeight (getActualWeightUnmodded): 0 when the display name equals the full
/// type, else `actualWeight` (the save's custom weight, else the script's); and the Food and HandWeapon overrides.
pub(super) fn actual_weight(scripts: &ScriptManager, item: &InventoryItem) -> Result<f32, String> {
    let script = script_of(scripts, item)?;
    let own = script_actual_weight(script);
    if let ItemKind::Weapon(w) = &item.kind {
        // `for (WeaponPart part : this.attachments.values()) weight += getWeaponPartWeightModifier(part)`
        let parts = w.parts.iter().filter_map(|p| scripts.item(p));
        return Ok(parts.fold(own, |weight, p| weight + script_float(p, "weightModifier")));
    }
    // Item.InstanceItem: a Moveable's script takes the item's weight, 1.0F when ReadFromWorldSprite did not read one
    let own = match item.kind {
        ItemKind::Moveable(_) => 1.0,
        _ => own,
    };
    // originalName is the script's display name (InventoryItemFactory.CreateItem); a saved custom name replaces it
    let display = match &item.name {
        Some(n) => n.clone(),
        None => script_str(script, "displayName")
            .map(str::to_string)
            .unwrap_or_else(|| script.full_name()),
    };
    let unmodded = if display == item.full_type {
        0.0
    } else {
        item.custom_weight.unwrap_or(own).max(0.0)
    };
    let ItemKind::Food(f) = &item.kind else {
        return Ok(unmodded);
    };
    let empty = script_str(script, "replaceOnUse")
        .and_then(|r| weight_of_script(scripts, &script.module, r));
    if !item.extra_items.is_empty() {
        let used = if f.base_hunger == 0.0 {
            0.0
        } else {
            f.hung_change / f.base_hunger
        };
        let empty = empty.unwrap_or(0.0);
        // InventoryItem.getExtraItemsWeight: each as InventoryItemFactory.CreateItem makes it (a Food's own used delta
        // is 1 within the rounding of `hungerChange / 100 * 100 / hungerChange`)
        let mut extra = 0.0f32;
        for i in item.extra_item_types.iter().filter_map(|t| scripts.item(t)) {
            let mut weight = script_actual_weight(i);
            let change = [
                script_float(i, "hungerChange"),
                script_float(i, "thirstChange"),
            ];
            if script_item_type(i)? == ItemType::Food {
                if let Some(c) = change.into_iter().find(|c| *c < 0.0) {
                    let empty = script_str(i, "replaceOnUse")
                        .and_then(|r| weight_of_script(scripts, &i.module, r))
                        .unwrap_or(0.0);
                    weight = (weight - empty) * (c / 100.0f32 * 100.0f32 / c) + empty;
                }
            }
            if weight > 0.0 {
                extra += weight;
            }
        }
        let actual = unmodded + extra * 0.6f32;
        return Ok((actual - empty) * used + empty);
    }
    if item.custom_weight.is_some() {
        return Ok(unmodded);
    }
    let hunger = script_float(script, "hungerChange");
    let thirst = script_float(script, "thirstChange");
    let mut used = 1.0f32;
    if hunger < 0.0 {
        used = f.hung_change * 100.0f32 / hunger;
    } else if thirst < 0.0 {
        // Food.getThirstChange
        let change = if f.burnt {
            f.thirst_change / 5.0f32
        } else if f.cooked {
            f.thirst_change / 2.0f32
        } else {
            f.thirst_change
        };
        used = change * 100.0f32 / thirst;
    }
    Ok(match (script_str(script, "replaceOnUse"), empty) {
        (Some(_), Some(e)) => (own - e) * used + e,
        // getReplaceOnUse() names no item: super.getActualWeight()
        (Some(_), None) => unmodded,
        (None, _) => own * used,
    })
}

/// zombie.inventory.InventoryItem.getWeight, and the Clothing, Food and HandWeapon overrides. The port keeps no `weight`
/// apart from `actualWeight`: NOT PORTED is a drainable with a `WeightEmpty`, whose updateWeight leaves `weight` alone.
pub(super) fn weight(scripts: &ScriptManager, item: &InventoryItem) -> Result<f32, String> {
    let script = script_of(scripts, item)?;
    match &item.kind {
        ItemKind::Weapon(_) => actual_weight(scripts, item),
        ItemKind::Clothing(c, _) => {
            let weight = actual_weight(scripts, item)?;
            let mut wet = script_float(script, "weightWet");
            if wet <= 0.0 {
                wet = weight * 1.25f32;
            }
            Ok(crate::zombie::core::math::pz_math::lerp(
                weight,
                wet,
                c.wetness / 100.0f32,
            ))
        }
        ItemKind::Food(_) if script_str(script, "replaceOnUse").is_some() => {
            actual_weight(scripts, item)
        }
        kind => {
            let own = match kind {
                ItemKind::Moveable(_) => 1.0,
                _ => script_actual_weight(script),
            };
            Ok(item.custom_weight.unwrap_or(own).max(0.0))
        }
    }
}

/// The Lua object of a hand item (`leftHandItem` for the primary hand), nil for an empty hand.
fn hand_item(cf: &FrameRef, p: &IsoPlayerObject, primary: bool) -> super::exposer::Ret {
    let owner = p.inventory.owner.upgrade().ok_or_else(npe)?;
    let v = super::item_place::hand(&owner, primary)?;
    ret(cf, v.map_or(Object::Nil, Object::Userdata))
}

/// IsoGameCharacter.isPrimaryHandItem / isSecondaryHandItem of argument 1: `item != null && hand == item`.
fn is_hand_item(cf: &FrameRef, p: &IsoPlayerObject, primary: bool) -> Result<bool, Fail> {
    let Object::Userdata(item) = cf.get(1) else {
        return Ok(false);
    };
    let owner = p.inventory.owner.upgrade().ok_or_else(npe)?;
    Ok(super::item_place::hand(&owner, primary)?.is_some_and(|h| Rc::ptr_eq(&h, &item)))
}

fn set_hand_item(
    s: &Rc<JavaStatics>,
    t: &mut crate::se::krka::kahlua::vm::kahlua_thread::KahluaThread,
    cf: &FrameRef,
    n: i32,
    primary: bool,
) -> super::exposer::Ret {
    want_args(n, true, 1)?;
    let u = me(cf)?;
    let p = u
        .as_any()
        .downcast_ref::<IsoPlayerObject>()
        .ok_or_else(npe)?;
    let owner = p.inventory.owner.upgrade().ok_or_else(npe)?;
    let item = match cf.get(1) {
        Object::Nil => None,
        Object::Userdata(_) => Some(super::exposed_inventory_item::item_arg(cf, 1)?),
        o => return Err(super::exposed_methods::type_error("InventoryItem", &o)),
    };
    super::item_place::set_hand(s, t, &owner, primary, item.as_ref())?;
    Ok(0)
}

/// The ids of the items IsoGameCharacter.isEquipped answers true for: worn (`wornItems`) or in a hand.
pub(super) fn equipped_ids(p: &IsoPlayer) -> Vec<i32> {
    let c = &p.character;
    let saved_id = |i: usize| {
        c.saved_items
            .get(i)
            .and_then(|o| o.as_ref())
            .map(|it| it.id)
    };
    p.worn_items
        .iter()
        .map(|(_, i)| *i)
        .chain(c.left_hand)
        .chain(c.right_hand)
        .filter_map(saved_id)
        .collect()
}

pub(super) fn script_of<'a>(
    scripts: &'a ScriptManager,
    item: &InventoryItem,
) -> Result<&'a Item, String> {
    scripts
        .item(&item.full_type)
        .ok_or_else(|| format!("the script of {}", item.full_type))
}

/// InventoryItem.getContentsWeight (the rounds, else the fluid's amount), HandWeapon's (the chambered round and the
/// magazine first) and InventoryContainer's (the inner container's contents plus the fluid).
pub(super) fn contents_weight(
    scripts: &ScriptManager,
    item: &InventoryItem,
) -> Result<f32, String> {
    let script = script_of(scripts, item)?;
    let fluid = || {
        super::exposed_inventory_item::fluid_of(item)
            .map_or(0.0f32, |f| f.fluids.iter().map(|(_, a)| *a).sum())
    };
    if let ItemKind::Container(c) = &item.kind {
        return Ok(container_contents_weight(scripts, &c.container)? + fluid());
    }
    let ammo = script_complex(script, "ammotype")
        .and_then(crate::zombie::inventory::item_picker_roll::firearm::ammo_item_key)
        .and_then(|k| weight_of_script(scripts, &script.module, k));
    let mut w = 0.0f32;
    if let ItemKind::Weapon(gun) = &item.kind {
        if gun.round_chambered {
            w += ammo.unwrap_or(0.0);
        }
        if gun.contains_clip {
            w += script_str(script, "magazineType")
                .and_then(|m| weight_of_script(scripts, &script.module, m))
                .unwrap_or(0.0);
        }
    }
    Ok(w + match ammo {
        Some(a) => a * item.current_ammo_count as f32,
        None => fluid(),
    })
}

/// zombie.iso.IsoGridSquare.getTotalWeightOfItemsOnFloor of the loaded square.
pub(super) fn floor_weight(s: &JavaStatics, at: (i32, i32, i32)) -> Result<f32, Fail> {
    let client = s.state.client.borrow().clone();
    let shared = client
        .as_ref()
        .and_then(|c| c.shared.get())
        .ok_or_else(|| not_ported("ScriptManager"))?;
    with_world(s, |g, _| {
        let sq = g.get_grid_square(at.0, at.1, at.2).ok_or_else(npe)?;
        let mut total = 0.0f32;
        for o in &sq.objects {
            if let Some(ClassSave::WorldInventory(w)) = o.save.as_ref().map(|v| &v.class) {
                if let Some(item) = &w.item {
                    total +=
                        unequipped_weight(&shared.scripts, item).map_err(|e| not_ported(&e))?;
                }
            }
        }
        Ok(total)
    })
}

/// ItemContainer.getContentsWeight: the sum of the items' getUnequippedWeight, in order.
pub(super) fn container_contents_weight(
    scripts: &ScriptManager,
    c: &ItemContainer,
) -> Result<f32, String> {
    let mut total = 0.0f32;
    for item in &c.items {
        total += actual_weight(scripts, item)? + contents_weight(scripts, item)?;
    }
    Ok(total)
}

/// IsoGameCharacter.getInventoryWeight over the player's own inventory (every item there has it as outermost
/// container, whose parent is the player): a hotbar-attached item that is not equipped weighs getHotbarEquippedWeight,
/// an item neither equipped (worn or in a hand) nor fake-equipped (a key ring) its getUnequippedWeight,
/// the others their getEquippedWeight (InventoryContainer's: the actual weight times the multiplier plus the contents
/// reduced by WeightReduction).
fn inventory_weight(
    scripts: &ScriptManager,
    p: &IsoPlayer,
    multiplier: f64,
) -> Result<f32, String> {
    let c = &p.character;
    let equipped_ids = equipped_ids(p);
    let mut total = 0.0f32;
    for item in &c.inventory.items {
        let equipped = equipped_ids.contains(&item.id);
        let script = script_of(scripts, item)?;
        let key_ring = script_item_type(script)? == ItemType::KeyRing
            || has_tag(script, "KeyRing") && matches!(item.kind, ItemKind::Container(_));
        if item.attached_slot > -1 && !equipped {
            // InventoryItem.getHotbarEquippedWeight
            let weight = actual_weight(scripts, item)? + contents_weight(scripts, item)?;
            total += if has_tag(script, "base:lightwhenattached") {
                weight * multiplier as f32
            } else {
                weight * 0.7f32
            };
        } else if !equipped && !key_ring {
            total += actual_weight(scripts, item)? + contents_weight(scripts, item)?;
        } else if let ItemKind::Container(bag) = &item.kind {
            let reduction = if bag.weight_reduction > 0 {
                1.0f32 - bag.weight_reduction as f32 / 100.0f32
            } else {
                1.0f32
            };
            total += actual_weight(scripts, item)? * multiplier as f32
                + contents_weight(scripts, item)? * reduction;
        } else {
            total += (actual_weight(scripts, item)? + contents_weight(scripts, item)?)
                * multiplier as f32;
        }
    }
    Ok(total)
}

/// zombie.inventory.ItemContainer.getCapacityWeight (see `inventory_method`)
pub(super) fn capacity_weight(s: &Rc<JavaStatics>, u: &Rc<dyn Userdata>) -> Result<f32, Fail> {
    let Some(inv) = u.as_any().downcast_ref::<PlayerInventoryObject>() else {
        return super::exposed_item_container::plain_capacity_weight(s, u);
    };
    player_inventory_weight(s, &*inv.owner.upgrade().ok_or_else(npe)?)
}

/// zombie.characters.IsoGameCharacter.getInventoryWeight
pub(super) fn player_inventory_weight(
    s: &Rc<JavaStatics>,
    owner: &IsoPlayerObject,
) -> Result<f32, Fail> {
    let client = s.state.client.borrow().clone();
    let shared = client
        .as_ref()
        .and_then(|c| c.shared.get())
        .ok_or_else(|| not_ported("ScriptManager"))?;
    let multiplier = s
        .state
        .zomboid_globals
        .borrow()
        .field("equippedOrWornEncumbranceMultiplier");
    let w = inventory_weight(&shared.scripts, &owner.player.borrow(), multiplier);
    w.map_err(|e| not_ported(&e))
}

fn inventory_method(name: &str) -> Option<Imp> {
    Some(match name {
        // ItemContainer.getCapacityWeight of a player's inventory: 0 for a ghost or unlimited carry (cheats, which
        // PlayerCheats.isSet allows only with Core.debug or on a client or server: never in this non-debug single
        // player session), else IsoGameCharacter.getInventoryWeight
        "getCapacityWeight" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let Object::Userdata(u) = cf.get(0) else {
                return Err(npe());
            };
            let w = capacity_weight(s, &u)?;
            super::exposed_methods::ret_float(cf, w)
        },
        _ => return None,
    })
}

/// zombie.iso.IsoCell.getGridSquare (double, double, double): the square of the three arguments from `first` on
pub(super) fn grid_square(s: &Rc<JavaStatics>, cf: &FrameRef, first: i32) -> Result<Object, Fail> {
    let mut at = [0; 3];
    for (v, k) in at.iter_mut().zip(first..) {
        *v = match cf.get(k) {
            Object::Number(d) => crate::zombie::core::math::pz_math::fastfloor_f64(d),
            o => return Err(super::exposed_methods::type_error("double", &o)),
        };
    }
    let [x, y, z] = at;
    let grid = s.state.world_grid.borrow().clone().ok_or_else(npe)?;
    let found = {
        let g = grid.borrow();
        let cell = g.cell.as_ref().ok_or_else(npe)?;
        cell.chunk_map[0]
            .cell_grid_square(&g.chunks, x, y, z)
            .map_err(|e| Fail::Lua(Throwable::runtime(e)))?
            .is_some()
    };
    Ok(if found {
        Object::Userdata(square_object(&s.state, x, y, z))
    } else {
        Object::Nil
    })
}

/// The Lua object of a new IsoCell.
fn cell_method(name: &str) -> Option<Imp> {
    Some(match name {
        // IsoCell.getGridSquare(double, double, double): `getGridSquare(fastfloor(x), fastfloor(y), fastfloor(z))`
        // through the chunk maps (the int overload truncates instead: the same for the map's positive x and y)
        "getGridSquare" => |s, _, cf, n| {
            want_args(n, true, 3)?;
            ret(cf, grid_square(s, cf, 1)?)
        },
        // IsoCell.getDrag: `drag[player]`, null outside 0..4
        "getDrag" => |s, _, cf, n| {
            want_args(n, true, 1)?;
            let player = super::exposed_methods::int_arg(cf, 1)?;
            let drag = usize::try_from(player)
                .ok()
                .and_then(|p| s.state.iso_cell_drag.borrow().get(p).cloned().flatten());
            ret(cf, drag.map_or(Object::Nil, Object::Table))
        },
        // IsoCell.setDrag: the SetDragItem event, then for another table than the dragged one the old table's
        // `deactivate(old)`, the new table in `drag[player]` and its `player` field
        "setDrag" => |s, thread, cf, n| {
            use crate::se::krka::kahlua::j2se::kahlua_table_impl::KahluaTableImpl;
            want_args(n, true, 2)?;
            let item = match cf.get(1) {
                Object::Nil => None,
                Object::Table(t) => Some(t),
                o => return Err(super::exposed_methods::type_error("KahluaTable", &o)),
            };
            let player = super::exposed_methods::int_arg(cf, 2)?;
            let env = s.env()?;
            s.events.trigger_event(
                "SetDragItem",
                &env,
                thread,
                &[
                    item.clone().map_or(Object::Nil, Object::Table),
                    Object::Number(f64::from(player)),
                ],
            )?;
            let Some(p) = usize::try_from(player).ok().filter(|p| *p < 4) else {
                return Ok(0);
            };
            let previous = s.state.iso_cell_drag.borrow()[p].clone();
            let same = match (&previous, &item) {
                (Some(a), Some(b)) => Rc::ptr_eq(a, b),
                (None, None) => true,
                _ => false,
            };
            if !same {
                if let Some(old) = previous {
                    let f = KahluaTableImpl::rawget(&old, &Object::str("deactivate"))?;
                    if matches!(f, Object::Function(_) | Object::Closure(_)) {
                        // LuaCaller.pcallvoid: the function's own error does not stop setDrag
                        let _ = thread.pcall_args(&f, &[Object::Table(old)])?;
                    }
                }
                s.state.iso_cell_drag.borrow_mut()[p].clone_from(&item);
                if let Some(t) = item {
                    KahluaTableImpl::rawset(
                        &t,
                        Object::str("player"),
                        Object::Number(f64::from(player)),
                    );
                }
            }
            Ok(0)
        },
        _ => return None,
    })
}

/// IsoCell.getGridSquare over the loaded cell's chunk map 0 (`cellGetSquare`, IsoGridSquare's GetSquare).
pub(super) struct CellSquares<'a>(&'a IsoChunkMap, &'a ChunkStatics);

impl GetSquare for CellSquares<'_> {
    fn get_grid_square(&self, x: i32, y: i32, z: i32) -> Option<&IsoGridSquare> {
        self.0.cell_grid_square(self.1, x, y, z).ok().flatten()
    }
}

/// Runs `f` on the loaded squares and the sprites their objects use.
pub(super) fn with_world<R>(
    s: &JavaStatics,
    f: impl FnOnce(&CellSquares, &IsoSpriteManager) -> Result<R, Fail>,
) -> Result<R, Fail> {
    with_tables(s, |g, t| f(g, &t.sprites))
}

/// Runs `f` on the loaded squares and the tables they were loaded with.
pub(super) fn with_tables<R>(
    s: &JavaStatics,
    f: impl FnOnce(&CellSquares, &ChunkTables) -> Result<R, Fail>,
) -> Result<R, Fail> {
    let grid = s.state.world_grid.borrow().clone().ok_or_else(npe)?;
    let tables = s.state.world_tables.borrow().clone().ok_or_else(npe)?;
    let g = grid.borrow();
    let cell = g.cell.as_ref().ok_or_else(npe)?;
    let t = tables.borrow();
    let Some(Ok(t)) = t.as_ref() else {
        return Err(Fail::Lua(Throwable::runtime(
            "the chunk loads' tables are not loaded",
        )));
    };
    f(&CellSquares(&cell.chunk_map[0], &g.chunks), t)
}

pub(super) fn square_is_outside(s: &JavaStatics, (x, y, z): (i32, i32, i32)) -> Result<bool, Fail> {
    use crate::zombie::iso::sprite_details::iso_flag_type::IsoFlagType;
    with_world(s, |g, _| {
        let sq = g.get_grid_square(x, y, z).ok_or_else(npe)?;
        Ok(sq.has(IsoFlagType::exterior))
    })
}

/// The receiver square's (x, y, z).
pub(super) fn square_xyz(cf: &FrameRef) -> Result<(i32, i32, i32), Fail> {
    xyz(&square_arg(cf, 0)?)
}

/// A square object's (x, y, z).
pub(super) fn xyz(u: &Rc<dyn Userdata>) -> Result<(i32, i32, i32), Fail> {
    let q = u
        .as_any()
        .downcast_ref::<GridSquareObject>()
        .ok_or_else(npe)?;
    Ok((q.x, q.y, q.z))
}

/// The square object at argument `i`.
pub(super) fn square_arg(cf: &FrameRef, i: i32) -> Result<Rc<dyn Userdata>, Fail> {
    match cf.get(i) {
        Object::Userdata(u) if u.as_any().is::<GridSquareObject>() => Ok(u),
        Object::Nil => Err(npe()),
        o => Err(super::exposed_methods::type_error(
            "zombie.iso.IsoGridSquare",
            &o,
        )),
    }
}

/// The `vis` bit of zombie.iso.LightingJNI.JNILighting for the square and the player index given (one player)
fn square_vis(
    s: &Rc<JavaStatics>,
    cf: &crate::se::krka::kahlua::vm::coroutine::FrameRef,
    n: i32,
    bit: u8,
) -> Result<i32, Fail> {
    want_args(n, true, 1)?;
    let (x, y, z) = square_xyz(cf)?;
    let player = super::exposed_methods::int_arg(cf, 1)?;
    let vis = s.state.square_vis.borrow();
    ret_bool(
        cf,
        player == 0 && vis.as_ref().is_some_and(|f| f(x, y, z) & bit != 0),
    )
}

fn square_method(name: &str) -> Option<Imp> {
    Some(match name {
        // IsoGridSquare.getX / getY / getZ: the square's int coordinates
        "getX" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            let v = square_xyz(cf)?.0;
            super::exposed_methods::ret_int(cf, v)
        },
        "getY" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            let v = square_xyz(cf)?.1;
            super::exposed_methods::ret_int(cf, v)
        },
        "getZ" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            let v = square_xyz(cf)?.2;
            super::exposed_methods::ret_int(cf, v)
        },
        // IsoGridSquare.canReachTo: same square, else adjacent on the level with no blocked window or door, wall or
        // stair top between (IsoGridSquare::can_reach_to)
        "canReachTo" => |s, _, cf, n| {
            want_args(n, true, 1)?;
            let (a, b) = (square_arg(cf, 0)?, square_arg(cf, 1)?);
            if Rc::ptr_eq(&a, &b) {
                return ret_bool(cf, true);
            }
            let at = |u: &Rc<dyn Userdata>| {
                let q = u
                    .as_any()
                    .downcast_ref::<GridSquareObject>()
                    .ok_or_else(npe)?;
                Ok::<_, Fail>((q.x, q.y, q.z))
            };
            let (a, b) = (at(&a)?, at(&b)?);
            let r = with_world(s, |g, sm| {
                let (Some(a), Some(b)) = (
                    g.get_grid_square(a.0, a.1, a.2),
                    g.get_grid_square(b.0, b.1, b.2),
                ) else {
                    // a square of an unloaded chunk: the original's object is still there; NOT PORTED
                    return Err(Fail::Lua(Throwable::runtime(
                        "not ported: IsoGridSquare.canReachTo with a square no longer loaded",
                    )));
                };
                Ok(a.can_reach_to(b, sm, g))
            })?;
            ret_bool(cf, r)
        },
        // IsoGridSquare.HasTree: `hasTree`, false for a square that is not loaded
        "HasTree" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let (x, y, z) = square_xyz(cf)?;
            let tree = with_world(s, |g, _| {
                Ok(g.get_grid_square(x, y, z).is_some_and(|q| q.has_tree))
            })?;
            ret_bool(cf, tree)
        },
        // IsoGridSquare.isCanSee / getCanSee, isCouldSee (int playerIndex): LightingJNI's `vis` bits 2 and 4, from the world window's lighting; nothing is seen before its first light
        "isCanSee" | "getCanSee" => |s, _, cf, n| square_vis(s, cf, n, 2),
        "isCouldSee" => |s, _, cf, n| square_vis(s, cf, n, 4),
        // IsoGridSquare.isOutside: `properties.has(IsoFlagType.exterior)`
        "isOutside" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let u = square_arg(cf, 0)?;
            let q = u
                .as_any()
                .downcast_ref::<GridSquareObject>()
                .ok_or_else(npe)?;
            let outside = square_is_outside(s, (q.x, q.y, q.z))?;
            ret_bool(cf, outside)
        },
        // IsoGridSquare.isFree. NOT PORTED: `movingObjects`, which the session does not keep (none are counted)
        "isFree" => |s, _, cf, n| {
            want_args(n, true, 1)?;
            let count = super::exposed_methods::bool_arg(cf, 1)?;
            let (x, y, z) = square_xyz(cf)?;
            let free = with_world(s, |g, _| {
                let sq = g.get_grid_square(x, y, z).ok_or_else(npe)?;
                Ok(sq.is_free(count, false))
            })?;
            ret_bool(cf, free)
        },
        // IsoGridSquare.getWorldObjects: `worldObjects`, the floor items among `objects`
        // shortcut: a new list per call where Java returns the square's own list; one list per square once a caller
        // keeps it
        "getWorldObjects" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let u = square_arg(cf, 0)?;
            let q = u
                .as_any()
                .downcast_ref::<GridSquareObject>()
                .ok_or_else(npe)?;
            let v = q
                .objects(s)?
                .0
                .borrow()
                .iter()
                .filter(|o| {
                    matches!(o, Object::Userdata(u)
                        if u.class().name == "zombie.iso.objects.IsoWorldInventoryObject")
                })
                .cloned()
                .collect();
            let l = super::exposed_methods::ArrayListObject(RefCell::new(v));
            ret(cf, Object::Userdata(Rc::new(l)))
        },
        // IsoGridSquare.getObjects: `objects`, one list per square (each object's Lua value of its own class)
        "getObjects" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let Object::Userdata(u) = cf.get(0) else {
                return Err(npe());
            };
            let q = u
                .as_any()
                .downcast_ref::<GridSquareObject>()
                .ok_or_else(npe)?;
            let l = q.objects(s)?;
            ret(cf, Object::Userdata(l))
        },
        // IsoGridSquare.getLightLevel(playerIndex): the largest of the light info's r, g, b. PLACEHOLDER: 1 (the world
        // scene owns the lighting, the session has none), so no reading or crafting penalty of the dark
        "getLightLevel" => |_, _, cf, n| {
            want_args(n, true, 1)?;
            square_at(cf)?;
            super::exposed_methods::ret_float(cf, 1.0)
        },
        _ => return None,
    })
}

/// The receiver square's (x, y, z).
fn square_at(cf: &FrameRef) -> Result<(i32, i32, i32), Fail> {
    let u = square_arg(cf, 0)?;
    let q = u
        .as_any()
        .downcast_ref::<GridSquareObject>()
        .ok_or_else(npe)?;
    Ok((q.x, q.y, q.z))
}

/// The receiver as a MapObjectObject.
macro_rules! map_object {
    ($cf:expr, $o:ident) => {
        let u = this::<MapObjectObject>($cf)?;
        let $o = u
            .as_any()
            .downcast_ref::<MapObjectObject>()
            .ok_or_else(npe)?;
    };
}

/// The `getObjectName` of each IsoObject subclass.
fn object_name(k: &ObjectKind) -> &'static str {
    match k {
        ObjectKind::IsoObject => "IsoObject",
        ObjectKind::IsoDoor(_) => "Door",
        ObjectKind::IsoThumpable(_) => "Thumpable",
        ObjectKind::IsoWindow(_) => "Window",
        ObjectKind::IsoWindowFrame { .. } => "IsoWindowFrame",
        ObjectKind::IsoCurtain(_) => "Curtain",
        ObjectKind::IsoBarricade(_) => "Barricade",
        ObjectKind::IsoLightSwitch => "LightSwitch",
        ObjectKind::IsoFireplace => "Fireplace",
        ObjectKind::IsoCombinationWasherDryer => "CombinationWasherDryer",
        ObjectKind::IsoClothingDryer => "ClothingDryer",
        ObjectKind::IsoClothingWasher => "ClothingWasher",
        ObjectKind::IsoStove => "Stove",
        ObjectKind::IsoGenerator => "IsoGenerator",
        ObjectKind::IsoCompost => "IsoCompost",
        ObjectKind::IsoBarbecue { .. } => "Barbecue",
        ObjectKind::IsoJukebox => "Jukebox",
        ObjectKind::IsoRadio => "Radio",
        ObjectKind::IsoTelevision => "Television",
        ObjectKind::IsoMannequin => "Mannequin",
        ObjectKind::IsoTree(_) => "Tree",
        ObjectKind::IsoWorldInventoryObject => "WorldInventoryItem",
        ObjectKind::IsoBrokenGlass => "IsoBrokenGlass",
        ObjectKind::IsoFire => "Fire",
        ObjectKind::IsoFeedingTrough => "FeedingTrough",
        ObjectKind::IsoHutch => "IsoHutch",
        ObjectKind::IsoAnimalTrack => "IsoAnimalTrack",
        ObjectKind::IsoButcherHook => "ButcherHook",
        ObjectKind::IsoTrap => "IsoTrap",
        ObjectKind::IsoCarBatteryCharger => "IsoCarBatteryCharger",
    }
}

/// zombie.iso.IsoObject (and its subclasses, as the superclass chain is not reproduced): the container reads.
fn map_object_method(name: &str) -> Option<Imp> {
    Some(match name {
        // IsoObject.getContainerCount: `container` (0 or 1) plus `secondaryContainers`
        "getContainerCount" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            map_object!(cf, o);
            let count = o.containers(s)?.len() as i32;
            ret_int(cf, count)
        },
        // IsoObject.getContainerByIndex: `container` for 0, else `secondaryContainers.get(index - 1)`; null outside
        "getContainerByIndex" => |s, _, cf, n| {
            want_args(n, true, 1)?;
            let i = super::exposed_methods::int_arg(cf, 1)?;
            map_object!(cf, o);
            let c = usize::try_from(i)
                .ok()
                .and_then(|i| o.containers(s).map(|v| v.get(i).cloned()).transpose())
                .transpose()?;
            ret(cf, c.map_or(Object::Nil, |c| Object::Userdata(c)))
        },
        // IsoObject.getContainer: `container`
        "getContainer" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            map_object!(cf, o);
            let c = o.containers(s)?.first().cloned();
            ret(cf, c.map_or(Object::Nil, |c| Object::Userdata(c)))
        },
        // IsoObject.getName: `name`
        "getName" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            map_object!(cf, o);
            let name = o.with(s, |o, _| {
                let saved = o.save.as_ref().and_then(|v| v.name.clone());
                Ok(saved.or_else(|| o.name.clone()))
            })?;
            ret(cf, name.map_or(Object::Nil, |v| Object::str(&v)))
        },
        // IsoObject.getOverlaySprite: `overlaySprite`
        "getOverlaySprite" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            map_object!(cf, o);
            let r = o.with(s, |o, _| Ok(o.save.as_ref().and_then(|v| v.overlay_sprite)))?;
            use super::exposed_sprites::{sprite_object, SPRITE};
            ret(cf, r.map_or(Object::Nil, |r| sprite_object(s, r, SPRITE)))
        },
        // IsoObject.getAttachedAnimSprite: `attachedAnimSprite`, null or a list; here a copy, so what Lua adds to it is lost
        "getAttachedAnimSprite" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            map_object!(cf, o);
            let attached = o.with(s, |o, _| Ok(o.attached_anim_sprite.clone()))?;
            use super::exposed_sprites::{sprite_object, SPRITE_INSTANCE};
            let list = attached.map(|l| {
                l.into_iter()
                    .map(|r| sprite_object(s, r, SPRITE_INSTANCE))
                    .collect()
            });
            ret(
                cf,
                list.map_or(Object::Nil, |l| {
                    let l = super::exposed_methods::ArrayListObject(RefCell::new(l));
                    Object::Userdata(Rc::new(l))
                }),
            )
        },
        // IsoObject.getObjectName and its overrides
        "getObjectName" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            map_object!(cf, o);
            let name = o.with(s, |o, sm| {
                Ok(match o.kind {
                    ObjectKind::IsoObject => o
                        .save
                        .as_deref()
                        .and_then(|v| v.name.clone())
                        .or_else(|| {
                            o.sprite
                                .and_then(|r| sm.sprites.sprite(r).parent_object_name.clone())
                        })
                        .unwrap_or_else(|| "IsoObject".into()),
                    ref k => object_name(k).into(),
                })
            })?;
            ret(cf, Object::str(&name))
        },
        // IsoObject.getSprite: `sprite`
        "getSprite" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            map_object!(cf, o);
            let r = o.with(s, |o, _| Ok(o.sprite))?;
            use super::exposed_sprites::{sprite_object, SPRITE};
            ret(cf, r.map_or(Object::Nil, |r| sprite_object(s, r, SPRITE)))
        },
        // IsoObject.getSquare: `square`
        "getSquare" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            map_object!(cf, o);
            let q = square_object(&s.state, o.at.0, o.at.1, o.at.2);
            ret(cf, Object::Userdata(q))
        },
        // IsoObject.canUnplug: isFridgeOrFreezer, a container of type "fridge" or "freezer"
        "canUnplug" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            map_object!(cf, o);
            let b = o
                .containers(s)?
                .iter()
                .any(|c| matches!(c.c.borrow().r#type.as_str(), "fridge" | "freezer"));
            ret_bool(cf, b)
        },
        // IsoThumpable.isLockedToCharacter. PLACEHOLDER: false (the padlock is not read)
        "isLockedToCharacter" => |_, _, cf, n| {
            want_args(n, true, 1)?;
            map_object!(cf, _o);
            ret_bool(cf, false)
        },
        // IsoObject.isFireInteractionObject: `this instanceof IsoFireplace || this instanceof IsoBarbecue`
        "isFireInteractionObject" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            map_object!(cf, o);
            let b = matches!(
                o.class.name,
                "zombie.iso.objects.IsoFireplace" | "zombie.iso.objects.IsoBarbecue"
            );
            ret_bool(cf, b)
        },
        // IsoObject.isPropaneBBQ: an IsoBarbecue whose sprite has the `propaneTank` property
        "isPropaneBBQ" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            map_object!(cf, o);
            let b = o.class.name == "zombie.iso.objects.IsoBarbecue"
                && o.property(s, "propaneTank")?.is_some();
            ret_bool(cf, b)
        },
        // IsoObject.setHighlighted / setHighlightColor / setOutlineHighlight / setOutlineHlAttached /
        // setOutlineHighlightCol. PLACEHOLDER: nothing (the world scene does not draw the session's highlights)
        "setHighlighted"
        | "setHighlightColor"
        | "setOutlineHighlight"
        | "setOutlineHlAttached"
        | "setOutlineHighlightCol" => |_, _, cf, _| {
            map_object!(cf, _o);
            Ok(0)
        },
        // IsoObject.getChunk: `getSquare().getChunk()`, null for one off its square
        "getChunk" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            map_object!(cf, o);
            if o.index.get() == usize::MAX && o.corpse.is_none() {
                return ret(cf, Object::Nil);
            }
            ret(cf, chunk_object(o.at.0, o.at.1))
        },
        // GameEntity.getFluidContainer: the component, null without one
        "getFluidContainer" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            map_object!(cf, o);
            if o.fluid_bytes(s)?.is_none() {
                return ret(cf, Object::Nil);
            }
            let made = o.fluid.borrow().as_ref().and_then(Weak::upgrade);
            let f = match made {
                Some(f) => f,
                None => {
                    let item: Rc<dyn Userdata> = o.me.upgrade().ok_or_else(npe)?;
                    let f = Rc::new(super::fluid_container::FluidContainerObject { item });
                    *o.fluid.borrow_mut() = Some(Rc::downgrade(&f));
                    f
                }
            };
            ret(cf, Object::Userdata(f))
        },
        // IsoWorldInventoryObject.getItem: `item`
        "getItem" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            map_object!(cf, o);
            ret(cf, floor_item(s, o)?.map_or(Object::Nil, Object::Userdata))
        },
        _ => return None,
    })
}

/// The Lua object of the square at (x, y, z): the same one each time.
/// IsoWorldInventoryObject.getItem
pub(super) fn floor_item(
    s: &Rc<JavaStatics>,
    o: &MapObjectObject,
) -> Result<Option<Rc<dyn Userdata>>, Fail> {
    if o.floor_item.borrow().is_none() {
        let item = o.with(s, |obj, _| {
            Ok(match obj.save.as_ref().map(|v| &v.class) {
                Some(ClassSave::WorldInventory(w)) => w.item.clone(),
                _ => None,
            })
        })?;
        let Some(item) = item else {
            return Ok(None);
        };
        let item = super::item_place::loose_item(item)?;
        *super::item_place::item_of(&item)?.world_item.borrow_mut() = Some(o.me.clone());
        *o.floor_item.borrow_mut() = Some(item);
    }
    Ok(o.floor_item.borrow().clone())
}

/// IsoObject.isGenericCraftingSurface
fn is_generic_crafting_surface(o: &IsoObject, t: &ChunkTables) -> bool {
    let Some(sprite) = o.sprite else {
        return false;
    };
    let props = &t.sprites.sprite(sprite).properties;
    match props.get(&t.alias, "GenericCraftingSurface") {
        Some("true") => true,
        Some("false") => false,
        _ => {
            let surface = props.get_surface(&t.alias);
            (24..=47).contains(&surface) && !props.is_surface_offset(&t.alias)
        }
    }
}

/// The square of the character, in the loaded world
pub(super) fn square_of(p: &IsoPlayerObject) -> (i32, i32, i32) {
    let player = p.player.borrow();
    let m = &player.character.moving;
    (m.x.floor() as i32, m.y.floor() as i32, m.z.floor() as i32)
}

/// IsoGameCharacter.canUseAsGenericCraftingSurface
pub(super) fn can_use_as_generic_crafting_surface(
    s: &JavaStatics,
    p: &IsoPlayerObject,
    o: &MapObjectObject,
) -> Result<bool, Fail> {
    if !o.with(s, |obj, t| Ok(is_generic_crafting_surface(obj, t)))? {
        return Ok(false);
    }
    let (a, b) = (square_of(p), o.at);
    with_world(s, |g, sm| {
        let a = g.get_grid_square(a.0, a.1, a.2).ok_or_else(npe)?;
        let b = g.get_grid_square(b.0, b.1, b.2).ok_or_else(npe)?;
        Ok(a.can_reach_to(b, sm, g))
    })
}

/// HandcraftLogic.findCraftSurface: the first surface in reach, by column
pub(super) fn craft_surface_near(
    s: &Rc<JavaStatics>,
    p: &IsoPlayerObject,
    radius: i32,
) -> Result<Object, Fail> {
    let (cx, cy, cz) = square_of(p);
    let found = with_tables(s, |g, t| {
        let Some(from) = g.get_grid_square(cx, cy, cz) else {
            return Ok(None);
        };
        for x in cx - radius..cx + radius {
            for y in cy - radius..cy + radius {
                let Some(sq) = g.get_grid_square(x, y, cz) else {
                    continue;
                };
                if from.can_reach_to(sq, &t.sprites, g) {
                    let is = |o: &IsoObject| is_generic_crafting_surface(o, t);
                    if let Some(i) = sq.objects.iter().position(is) {
                        return Ok(Some((x, y, i)));
                    }
                }
            }
        }
        Ok(None)
    })?;
    let Some((x, y, i)) = found else {
        return Ok(Object::Nil);
    };
    let list = square_object(&s.state, x, y, cz).objects(s)?;
    let o = list.0.borrow().get(i).cloned();
    Ok(o.unwrap_or(Object::Nil))
}

pub fn square_object(
    state: &super::exposed_methods::State,
    x: i32,
    y: i32,
    z: i32,
) -> Rc<GridSquareObject> {
    state
        .squares
        .borrow_mut()
        .entry((x, y, z))
        .or_insert_with(|| {
            Rc::new(GridSquareObject {
                x,
                y,
                z,
                before: Default::default(),
                objects: RefCell::new(None),
                mod_data: RefCell::new(None),
                mod_data_read: Default::default(),
            })
        })
        .clone()
}

pub fn cell_object() -> Object {
    Object::Userdata(Rc::new(IsoCellObject))
}

/// The Lua object of players[0], made by `IsoCell.LoadPlayer`.
pub fn object(p: &Rc<IsoPlayerObject>) -> Object {
    Object::Userdata(p.clone())
}

/// A Double parameter: null for nil.
fn nullable_double(cf: &FrameRef, i: i32) -> Result<Option<f64>, Fail> {
    match cf.get(i) {
        Object::Nil => Ok(None),
        Object::Number(d) => Ok(Some(d)),
        o => Err(super::exposed_methods::type_error("Double", &o)),
    }
}
