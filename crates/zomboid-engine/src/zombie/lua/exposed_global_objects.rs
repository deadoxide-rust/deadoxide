//! zombie.globalObjects as the Lua reaches it: SGlobalObjects and CGlobalObjects, their systems (campfires, crops, rain
//! barrels, traps, feeding troughs) and objects over live tables, the `gos_<name>.bin` files, and the single-player
//! messages between the two sides (SGlobalObjectNetwork, CGlobalObjectNetwork, zombie.spnetwork's queues). Same
//! conventions as `exposed_methods`; the lookup by square is `global_objects::global_object_lookup`.
//! NOT PORTED: GlobalObject.getSquare / getIsoObject, and what the world tells a system (chunkLoaded,
//! OnIsoObjectChangedItself, OnModDataChangeItself: the world scene has no Lua objects to pass).
use std::cell::{Cell, RefCell};
use std::collections::{HashSet, VecDeque};
use std::path::PathBuf;
use std::rc::{Rc, Weak};

use super::exposed_methods::{
    hash, instance_of, int_arg, npe, ret, ret_bool, ret_int, string_arg, string_arg_nn, table_arg,
    this, ud, want_args, ArrayListObject,
};
use super::exposed_player::GridSquareObject;
use super::exposer::{class_named, Fail, Imp, JavaStatics, Ret};
use crate::java_nio::{ByteBuffer, ByteBufferWriter};
use crate::se::krka::kahlua::j2se::kahlua_table_impl::{KahluaTable, KahluaTableImpl, LuaValue};
use crate::se::krka::kahlua::vm::coroutine::FrameRef as Frame;
use crate::se::krka::kahlua::vm::kahlua_thread::KahluaThread;
use crate::se::krka::kahlua::vm::object::{JavaClass, Object, TableRef, Throwable, Userdata};
use crate::zombie::global_objects::global_object_lookup::{
    GlobalObjectLookup, MetaGridBounds, ObjectRef,
};

const S_SYSTEM: &str = "zombie.globalObjects.SGlobalObjectSystem";
const C_SYSTEM: &str = "zombie.globalObjects.CGlobalObjectSystem";
const S_OBJECT: &str = "zombie.globalObjects.SGlobalObject";
const C_OBJECT: &str = "zombie.globalObjects.CGlobalObject";

/// zombie.globalObjects.SGlobalObjectSystem (`server`) or CGlobalObjectSystem.
pub struct SystemObject {
    me: Weak<SystemObject>,
    server: bool,
    index: usize,
    pub name: String,
    pub mod_data: TableRef,
    pub objects: RefCell<Vec<Rc<GlobalObjectObject>>>,
    /// The server side's fields
    loaded_world_version: Cell<i32>,
    mod_data_keys: RefCell<HashSet<String>>,
    object_mod_data_keys: RefCell<HashSet<String>>,
    object_sync_keys: RefCell<HashSet<String>>,
}

impl Userdata for SystemObject {
    fn class(&self) -> &'static JavaClass {
        class_named(if self.server { S_SYSTEM } else { C_SYSTEM })
    }
    fn java_to_string(&self) -> String {
        format!("{}@{:x}", self.class().name, hash(self))
    }
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
}

/// zombie.globalObjects.SGlobalObject / CGlobalObject.
pub struct GlobalObjectObject {
    me: Weak<GlobalObjectObject>,
    server: bool,
    /// Its number in the lookup
    id: usize,
    /// `system`; gone after Reset
    system: RefCell<Option<Weak<SystemObject>>>,
    pub x: i32,
    pub y: i32,
    pub z: i32,
    pub mod_data: TableRef,
}

impl Userdata for GlobalObjectObject {
    fn class(&self) -> &'static JavaClass {
        class_named(if self.server { S_OBJECT } else { C_OBJECT })
    }
    fn java_to_string(&self) -> String {
        format!("{}@{:x}", self.class().name, hash(self))
    }
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
}

impl GlobalObjectObject {
    fn system(&self) -> Option<Rc<SystemObject>> {
        self.system.borrow().as_ref().and_then(Weak::upgrade)
    }
}

/// SGlobalObjects or CGlobalObjects: `systems`, and GlobalObjectLookup's shared cells of that side.
#[derive(Default)]
pub struct Side {
    pub systems: Vec<Rc<SystemObject>>,
    /// None before GlobalObjectLookup.init
    lookup: Option<GlobalObjectLookup>,
    objects_made: usize,
}

/// A message of SGlobalObjectNetwork or CGlobalObjectNetwork on its way, its table already a copy.
enum Packet {
    ServerCommand(String, String, Option<TableRef>),
    ClientCommand(i32, String, String, Option<TableRef>),
    /// SinglePlayerClient.sendClientCommand: player, module, command, arguments
    ModuleCommand(i32, String, String, Option<TableRef>),
    /// SinglePlayerServer.sendObjectChange(player, MECHANIC_ACTION_DONE, success)
    MechanicActionDone(Object, bool),
    NewLuaObjectAt(String, [i32; 3], TableRef),
    RemoveLuaObjectAt(String, [i32; 3]),
    UpdateLuaObjectAt(String, [i32; 3], TableRef),
}

/// The statics of the package.
#[derive(Default)]
pub struct GlobalObjects {
    pub server: Side,
    pub client: Side,
    /// CGlobalObjects.initialState
    initial_state: Vec<(String, TableRef)>,
    /// SinglePlayerServer.MainLoopNetData and SinglePlayerClient.MainLoopNetData, the messages of this package
    to_server: VecDeque<Packet>,
    to_client: VecDeque<Packet>,
    /// The current save's folder
    pub save_dir: PathBuf,
    /// The exceptions the original logs and goes on
    pub logged: Vec<String>,
}

impl GlobalObjects {
    fn side(&mut self, server: bool) -> &mut Side {
        if server {
            &mut self.server
        } else {
            &mut self.client
        }
    }
    /// zombie.globalObjects.GlobalObjectLookup.init in single player: both sides.
    pub fn lookup_init(&mut self, bounds: MetaGridBounds) {
        self.server.lookup = Some(GlobalObjectLookup::new(bounds));
        self.client.lookup = Some(GlobalObjectLookup::new(bounds));
    }
}

fn state_error(message: String) -> Fail {
    Fail::Java(Throwable::Java {
        class: "java.lang.IllegalStateException",
        message: Some(message),
    })
}

/// getSystemByName of either side
fn system_by_name(s: &JavaStatics, server: bool, name: &str) -> Option<Rc<SystemObject>> {
    let mut g = s.state.global_objects.borrow_mut();
    let systems = &g.side(server).systems;
    systems.iter().find(|x| x.name == name).cloned()
}

/// The modData of IsoGridSquare.getFarmingPlant (single player: SGlobalObjects)
pub(crate) fn farming_plant(s: &JavaStatics, x: i32, y: i32, z: i32) -> Option<TableRef> {
    let system = system_by_name(s, true, "farming")?;
    system.object_at(s, x, y, z).map(|o| o.mod_data.clone())
}

/// newSystem and the GlobalObjectSystem constructor
fn new_system(s: &JavaStatics, server: bool, name: &str) -> Result<Rc<SystemObject>, Fail> {
    if system_by_name(s, server, name).is_some() {
        return Err(state_error("system with that name already exists".into()));
    }
    // StringUtils.containsDoubleDot
    if name.contains("..") || name.contains("\u{0}.\u{0}.") {
        return Err(state_error(format!(
            "Name of GlobalObjectSystem invalid: {name}"
        )));
    }
    let mut g = s.state.global_objects.borrow_mut();
    let side = g.side(server);
    let system = Rc::new_cyclic(|me| SystemObject {
        me: me.clone(),
        server,
        index: side.systems.len(),
        name: name.to_string(),
        mod_data: s.platform.new_table(),
        objects: RefCell::default(),
        loaded_world_version: Cell::new(-1),
        mod_data_keys: RefCell::default(),
        object_mod_data_keys: RefCell::default(),
        object_sync_keys: RefCell::default(),
    });
    side.systems.push(system.clone());
    Ok(system)
}

fn overwrite(to: &TableRef, from: &TableRef) {
    for (k, v) in KahluaTableImpl::iterate_snapshot(from) {
        KahluaTableImpl::rawset(to, k, v);
    }
}

/// KahluaTableImpl.load into a live table
fn load_table(t: &TableRef, bb: &mut ByteBuffer, world_version: i32) -> Result<(), String> {
    let mut saved = KahluaTable::default();
    let r = saved.load_into(bb, world_version);
    t.borrow_mut().wipe();
    overwrite(t, &saved.to_live());
    r
}

/// The saved form of a live value; None for what a table cannot save.
fn saved_value(o: &Object) -> Option<LuaValue> {
    Some(match o {
        Object::String(_) => LuaValue::String(o.java_to_string()),
        Object::Number(d) => LuaValue::Number(*d),
        Object::Boolean(b) => LuaValue::Boolean(*b),
        Object::Table(t) => LuaValue::Table(saved_table(t, None)),
        _ => return None,
    })
}

/// What KahluaTableImpl.save writes of `t`, only its entries under `keys` when given.
pub(super) fn saved_table(t: &TableRef, keys: Option<&HashSet<String>>) -> KahluaTable {
    let mut entries = Vec::new();
    for (k, v) in KahluaTableImpl::iterate_snapshot(t) {
        if keys.is_some_and(|keys| !has_key(keys, &k)) {
            continue;
        }
        if let (Some(k), Some(v)) = (saved_value(&k), saved_value(&v)) {
            entries.push((k, v));
        }
    }
    KahluaTable { entries }
}

fn has_key(keys: &HashSet<String>, key: &Object) -> bool {
    matches!(key, Object::String(_)) && keys.contains(&key.java_to_string())
}

/// zombie.network.TableNetworkUtils.save (saveSome with `keys`) then load: the copy the other side gets. String and
/// number keys; strings, numbers, booleans, tables and Java objects as values. PLACEHOLDER: an InventoryItem is the same
/// object, where the original's is a copy; any other object is dropped, IsoDirections and IsoDeadBody included.
fn network_copy(t: &TableRef, keys: Option<&HashSet<String>>) -> TableRef {
    let copy = KahluaTableImpl::new_ref();
    for (k, v) in KahluaTableImpl::iterate_snapshot(t) {
        if keys.is_some_and(|keys| !has_key(keys, &k))
            || !matches!(k, Object::String(_) | Object::Number(_))
        {
            continue;
        }
        let v = match &v {
            Object::Table(t) => Object::Table(network_copy(t, None)),
            v @ (Object::String(_) | Object::Number(_) | Object::Boolean(_)) => v.clone(),
            v if instance_of(v, "zombie.inventory.InventoryItem") => v.clone(),
            _ => continue,
        };
        KahluaTableImpl::rawset(&copy, k, v);
    }
    copy
}

/// The arguments of a command: null for none or an empty table.
fn command_args(args: Option<TableRef>) -> Option<TableRef> {
    args.filter(|t| !t.borrow().is_empty())
        .map(|t| network_copy(&t, None))
}

impl SystemObject {
    /// GlobalObjectSystem.getObjectAt(x, y, z)
    fn object_at(&self, s: &JavaStatics, x: i32, y: i32, z: i32) -> Option<Rc<GlobalObjectObject>> {
        let mut g = s.state.global_objects.borrow_mut();
        let lookup = g.side(self.server).lookup.as_ref()?;
        let objects = self.objects.borrow();
        let find = |o: ObjectRef| objects.iter().find(|x| x.id == o.index);
        // an object of another system is refused before its place is asked for
        let locate = |o: ObjectRef| find(o).map_or((i32::MIN, 0, 0), |o| (o.x, o.y, o.z));
        let found = lookup.get_object_at(self.index, x, y, z, &locate)?;
        find(found).cloned()
    }

    /// GlobalObjectSystem.newObject
    fn new_object(
        self: &Rc<Self>,
        s: &JavaStatics,
        x: i32,
        y: i32,
        z: i32,
    ) -> Result<Rc<GlobalObjectObject>, Fail> {
        if self.object_at(s, x, y, z).is_some() {
            return Err(state_error(format!("already an object at {x},{y},{z}")));
        }
        let mut g = s.state.global_objects.borrow_mut();
        let side = g.side(self.server);
        let id = side.objects_made;
        side.objects_made += 1;
        let object = Rc::new_cyclic(|me| GlobalObjectObject {
            me: me.clone(),
            server: self.server,
            id,
            system: RefCell::new(Some(Rc::downgrade(self))),
            x,
            y,
            z,
            mod_data: s.platform.new_table(),
        });
        self.objects.borrow_mut().push(object.clone());
        let lookup = side.lookup.as_mut().ok_or_else(npe)?;
        let entry = ObjectRef {
            system: self.index,
            index: id,
        };
        lookup.add_object(entry, x, y).map_err(|e| {
            // the lookup's text names the exception too
            state_error(
                e.trim_start_matches("java.lang.IllegalStateException: ")
                    .into(),
            )
        })?;
        Ok(object)
    }

    /// GlobalObjectSystem.removeObject, then GlobalObject.Reset
    fn remove_object(&self, s: &JavaStatics, object: &GlobalObjectObject) -> Result<(), Fail> {
        let own = object.system();
        if !own.is_some_and(|x| std::ptr::eq(&*x, self)) {
            return Err(state_error("object not in this system".into()));
        }
        self.objects.borrow_mut().retain(|o| o.id != object.id);
        let mut g = s.state.global_objects.borrow_mut();
        let lookup = g.side(self.server).lookup.as_mut().ok_or_else(npe)?;
        let entry = ObjectRef {
            system: self.index,
            index: object.id,
        };
        lookup
            .remove_object(entry, object.x, object.y)
            .map_err(state_error)?;
        *object.system.borrow_mut() = None;
        object.mod_data.borrow_mut().wipe();
        Ok(())
    }

    /// GlobalObjectSystem.getObjectsInChunk / getObjectsAdjacentTo's lists
    fn objects_in_chunk(&self, s: &JavaStatics, wx: i32, wy: i32) -> Vec<Rc<GlobalObjectObject>> {
        let mut g = s.state.global_objects.borrow_mut();
        let Some(lookup) = g.side(self.server).lookup.as_ref() else {
            return Vec::new();
        };
        let objects = self.objects.borrow();
        let found = lookup.get_objects_in_chunk(self.index, wx, wy);
        found
            .iter()
            .filter_map(|o| objects.iter().find(|x| x.id == o.index).cloned())
            .collect()
    }

    /// zombie.globalObjects.SGlobalObjectSystem.load(ByteBuffer, int)
    fn load(
        self: &Rc<Self>,
        s: &JavaStatics,
        bb: &mut ByteBuffer,
        version: i32,
    ) -> Result<(), String> {
        if bb.get()? != 0 {
            load_table(&self.mod_data, bb, version)?;
        }
        for _ in 0..bb.get_int()? {
            let (x, y, z) = (bb.get_int()?, bb.get_int()?, i32::from(bb.get()?));
            let object = self.new_object(s, x, y, z).map_err(|e| format!("{e:?}"))?;
            if bb.get()? != 0 {
                load_table(&object.mod_data, bb, version)?;
            }
        }
        self.loaded_world_version.set(version);
        Ok(())
    }

    /// zombie.globalObjects.SGlobalObjectSystem.load(): `gos_<name>.bin` of the save; what fails is logged and the
    /// objects read before stay.
    fn load_file(self: &Rc<Self>, s: &JavaStatics) {
        let file = {
            let g = s.state.global_objects.borrow();
            g.save_dir.join(format!("gos_{}.bin", self.name))
        };
        let Ok(data) = crate::vfs::read(&file) else {
            return;
        };
        let read = || -> Result<(), String> {
            let mut bb = ByteBuffer::wrap_slice_buffer(&data);
            if bb.get_bytes(4)? != b"GLOS" {
                return Err(format!(
                    "java.io.IOException: doesn't appear to be a GlobalObjectSystem file:{}",
                    file.display()
                ));
            }
            let version = bb.get_int()?;
            if version > 253 {
                return Err(format!(
                    "java.io.IOException: file is from a newer version {version} of the game: {}",
                    file.display()
                ));
            }
            self.load(s, &mut bb, version)
        };
        if let Err(e) = read() {
            s.state.global_objects.borrow_mut().logged.push(e);
        }
    }

    /// zombie.globalObjects.SGlobalObjectSystem.save: the bytes of `gos_<name>.bin`.
    pub fn save(&self) -> Vec<u8> {
        let mut w = ByteBufferWriter::new();
        w.put_bytes(b"GLOS");
        w.put_int(253);
        let optional = |w: &mut ByteBufferWriter, t: &TableRef, keys: &RefCell<HashSet<String>>| {
            // `tempTable.isEmpty()` counts what cannot be saved too
            let keys = keys.borrow();
            let any = KahluaTableImpl::iterate_snapshot(t)
                .iter()
                .any(|(k, _)| has_key(&keys, k));
            w.put(i8::from(any));
            if any {
                saved_table(t, Some(&keys)).save(w);
            }
        };
        optional(&mut w, &self.mod_data, &self.mod_data_keys);
        let objects = self.objects.borrow();
        w.put_int(objects.len() as i32);
        for o in objects.iter() {
            w.put_int(o.x);
            w.put_int(o.y);
            w.put(o.z as i8);
            optional(&mut w, &o.mod_data, &self.object_mod_data_keys);
        }
        w.bytes().to_vec()
    }

    /// The function `name` of the system's table; the original throws without it.
    fn function(&self, name: &str) -> Result<Object, Fail> {
        let f = KahluaTableImpl::rawget(&self.mod_data, &Object::str(name)).map_err(Fail::Lua)?;
        if f.is_nil() {
            return Err(state_error(format!(
                "{name} method undefined for system '{}'",
                self.name
            )));
        }
        Ok(f)
    }

    /// LuaManager.caller.pcall of that function on the table
    fn call(
        &self,
        thread: &mut KahluaThread,
        name: &str,
        args: &[Object],
    ) -> Result<Vec<Object>, Fail> {
        let f = self.function(name)?;
        let mut all = vec![Object::Table(self.mod_data.clone())];
        all.extend_from_slice(args);
        let r = thread.pcall_args(&f, &all).map_err(Fail::Lua)?;
        super::exposed_ui::report_failure(&r);
        Ok(r)
    }

    /// zombie.globalObjects.SGlobalObjectSystem.getInitialStateForClient: null after an error or for another value
    fn initial_state(&self, thread: &mut KahluaThread) -> Result<Option<TableRef>, Fail> {
        let r = self.call(thread, "getInitialStateForClient", &[])?;
        Ok(match (r.first(), r.get(1)) {
            (Some(Object::Boolean(true)), Some(Object::Table(t))) => Some(t.clone()),
            _ => None,
        })
    }
}

fn number(v: i32) -> Object {
    Object::Number(f64::from(v))
}

/// zombie.globalObjects.SGlobalObjects.initSystems in single player: the event that makes the server systems, then what
/// the client systems start from (saveInitialStateForClient, CGlobalObjects.loadInitialState); an exception is logged.
pub fn init_systems(s: &Rc<JavaStatics>, thread: &mut KahluaThread) {
    if let Err(e) = send_initial_state(s, thread) {
        let mut g = s.state.global_objects.borrow_mut();
        g.logged.push(format!("SGlobalObjects.initSystems: {e:?}"));
    }
}

/// saveInitialStateForClient and loadInitialState
fn send_initial_state(s: &Rc<JavaStatics>, thread: &mut KahluaThread) -> Result<(), Fail> {
    let systems = s.state.global_objects.borrow().server.systems.clone();
    let mut state = Vec::new();
    for system in systems {
        let table = system.initial_state(thread)?;
        let table = table.unwrap_or_else(|| s.platform.new_table());
        let objects = s.platform.new_table();
        KahluaTableImpl::rawset(
            &table,
            Object::str("_objects"),
            Object::Table(objects.clone()),
        );
        for (i, o) in (1..).zip(system.objects.borrow().iter()) {
            let t = s.platform.new_table();
            for (name, v) in [("x", o.x), ("y", o.y), ("z", o.z)] {
                KahluaTableImpl::rawset(&t, Object::str(name), number(v));
            }
            for key in system.object_sync_keys.borrow().iter() {
                let key = Object::str(key);
                let v = KahluaTableImpl::rawget(&o.mod_data, &key).map_err(Fail::Lua)?;
                KahluaTableImpl::rawset(&t, key, v);
            }
            KahluaTableImpl::rawset(&objects, number(i), Object::Table(t));
        }
        state.push((system.name.clone(), network_copy(&table, None)));
    }
    let mut g = s.state.global_objects.borrow_mut();
    for (name, table) in state {
        g.initial_state.retain(|(n, _)| *n != name);
        g.initial_state.push((name, table));
    }
    Ok(())
}

/// zombie.globalObjects.SGlobalObjects.Reset and CGlobalObjects.Reset, with the messages on their way
/// (SinglePlayerServer.Reset, SinglePlayerClient.Reset).
pub fn reset(s: &JavaStatics) {
    let old = std::mem::take(&mut *s.state.global_objects.borrow_mut());
    for system in old.server.systems.iter().chain(&old.client.systems) {
        for o in system.objects.borrow_mut().drain(..) {
            *o.system.borrow_mut() = None;
            o.mod_data.borrow_mut().wipe();
        }
        system.mod_data.borrow_mut().wipe();
    }
}

/// zombie.globalObjects.CGlobalObjects.registerSystem: a new system takes what the server sent for it.
fn register_client_system(s: &JavaStatics, name: &str) -> Result<Rc<SystemObject>, Fail> {
    if let Some(system) = system_by_name(s, false, name) {
        return Ok(system);
    }
    let system = new_system(s, false, name)?;
    let state = {
        let g = s.state.global_objects.borrow();
        g.initial_state
            .iter()
            .find(|(n, _)| n == name)
            .map(|(_, t)| t.clone())
    };
    let Some(state) = state else {
        return Ok(system);
    };
    for (key, value) in KahluaTableImpl::iterate_snapshot(&state) {
        if !(matches!(key, Object::String(_)) && key.java_to_string() == "_objects") {
            KahluaTableImpl::rawset(&system.mod_data, key, value);
            continue;
        }
        let Object::Table(objects) = value else {
            return Err(npe());
        };
        for i in 1..=KahluaTableImpl::len(&objects).map_err(Fail::Lua)? {
            let Object::Table(t) = KahluaTableImpl::rawget_int(&objects, i).map_err(Fail::Lua)?
            else {
                return Err(npe());
            };
            let mut at = [0; 3];
            for (v, axis) in at.iter_mut().zip(["x", "y", "z"]) {
                *v = KahluaTableImpl::rawget_int_of(&t, axis).map_err(Fail::Lua)?;
            }
            for axis in ["x", "y", "z"] {
                KahluaTableImpl::rawset(&t, Object::str(axis), Object::Nil);
            }
            let object = system.new_object(s, at[0], at[1], at[2])?;
            overwrite(&object.mod_data, &t);
        }
        objects.borrow_mut().wipe();
    }
    Ok(system)
}

/// zombie.spnetwork.SinglePlayerServer.update and SinglePlayerClient.update, the messages of this package: one that
/// throws ends the update (GameWindow.logic logs it), and the rest wait for the next frame.
pub fn single_player_update(s: &Rc<JavaStatics>, thread: &mut KahluaThread) -> Result<(), String> {
    for server in [true, false] {
        loop {
            let packet = {
                let mut g = s.state.global_objects.borrow_mut();
                let queue = if server {
                    &mut g.to_server
                } else {
                    &mut g.to_client
                };
                queue.pop_front()
            };
            let Some(packet) = packet else {
                break;
            };
            receive(s, thread, packet).map_err(|e| format!("{e:?}"))?;
        }
    }
    Ok(())
}

/// zombie.spnetwork.SinglePlayerServer.getPlayerFromConnection, getAnyPlayerFromConnection for -1
fn player_of(s: &JavaStatics, index: i32) -> Option<Object> {
    let players = s.state.iso_players.borrow();
    match usize::try_from(index) {
        Ok(i) => players.get(i).cloned().flatten(),
        Err(_) => players.iter().flatten().next().cloned(),
    }
}

fn trigger(
    s: &Rc<JavaStatics>,
    thread: &mut KahluaThread,
    event: &str,
    args: &[Object],
) -> Result<(), Fail> {
    let env = s.env()?;
    let r = s.events.trigger_event(event, &env, thread, args);
    r.map(drop).map_err(Fail::Lua)
}

/// zombie.spnetwork.SinglePlayerClient.sendClientCommand
pub(super) fn send_client_command(
    s: &JavaStatics,
    player: i32,
    module: String,
    command: String,
    args: Option<TableRef>,
) {
    let packet = Packet::ModuleCommand(player, module, command, command_args(args));
    let mut g = s.state.global_objects.borrow_mut();
    g.to_server.push_back(packet);
}

/// zombie.spnetwork.SinglePlayerServer.sendObjectChange of IsoObjectChange.MECHANIC_ACTION_DONE
pub(super) fn send_mechanic_action_done(s: &JavaStatics, player: Object, success: bool) {
    let mut g = s.state.global_objects.borrow_mut();
    g.to_client
        .push_back(Packet::MechanicActionDone(player, success));
}

/// SGlobalObjectNetwork.receive / CGlobalObjectNetwork.receive and the systems' own receive methods
fn receive(s: &Rc<JavaStatics>, thread: &mut KahluaThread, packet: Packet) -> Result<(), Fail> {
    let table = |t: Option<TableRef>| t.map_or(Object::Nil, Object::Table);
    let missing = |name: &str| state_error(format!("system '{name}' not found"));
    match packet {
        Packet::ServerCommand(name, command, args) => {
            let system = system_by_name(s, false, &name).ok_or_else(|| missing(&name))?;
            let args = [Object::str(&command), table(args)];
            system.call(thread, "OnServerCommand", &args)?;
        }
        Packet::ClientCommand(player, name, command, args) => {
            // SinglePlayerServer.receiveGlobalObjects: `getPlayerFromConnection`, any player for -1
            let player = player_of(s, player);
            let system = system_by_name(s, true, &name).ok_or_else(|| missing(&name))?;
            let args = [
                Object::str(&command),
                player.unwrap_or(Object::Nil),
                table(args),
            ];
            system.call(thread, "OnClientCommand", &args)?;
        }
        // SinglePlayerServer.receiveClientCommand
        Packet::ModuleCommand(player, module, command, args) => {
            if let Some(player) = player_of(s, player) {
                let args = [
                    Object::str(&module),
                    Object::str(&command),
                    player,
                    table(args),
                ];
                trigger(s, thread, "OnClientCommand", &args)?;
            }
        }
        // IsoGameCharacter.loadChange
        Packet::MechanicActionDone(player, success) => {
            let args = [player, Object::Boolean(success)];
            trigger(s, thread, "OnMechanicActionDone", &args)?;
        }
        Packet::NewLuaObjectAt(name, [x, y, z], args) => {
            let Some(system) = system_by_name(s, false, &name) else {
                return Ok(());
            };
            system.call(thread, "newLuaObjectAt", &[number(x), number(y), number(z)])?;
            if let Some(o) = system.object_at(s, x, y, z) {
                overwrite(&o.mod_data, &args);
            }
        }
        Packet::RemoveLuaObjectAt(name, at) => {
            if let Some(system) = system_by_name(s, false, &name) {
                system.call(thread, "removeLuaObjectAt", &at.map(number))?;
            }
        }
        Packet::UpdateLuaObjectAt(name, [x, y, z], args) => {
            let Some(system) = system_by_name(s, false, &name) else {
                return Ok(());
            };
            if let Some(o) = system.object_at(s, x, y, z) {
                overwrite(&o.mod_data, &args);
                let data = Object::Table(o.mod_data.clone());
                system.call(thread, "OnLuaObjectUpdated", &[data])?;
            }
        }
    }
    Ok(())
}

// ---- the calls ----

fn system(cf: &Frame) -> Result<Rc<SystemObject>, Fail> {
    let u = this::<SystemObject>(cf)?;
    let system = u.as_any().downcast_ref::<SystemObject>();
    system.and_then(|x| x.me.upgrade()).ok_or_else(npe)
}

fn global_object(o: &Object) -> Result<Rc<GlobalObjectObject>, Fail> {
    let Object::Userdata(u) = o else {
        return Err(npe());
    };
    let object = u.as_any().downcast_ref::<GlobalObjectObject>();
    object.and_then(|x| x.me.upgrade()).ok_or_else(npe)
}

fn opt<T: Userdata + 'static>(cf: &Frame, o: Option<Rc<T>>) -> Ret {
    ret(cf, o.map_or(Object::Nil, |o| ud(o)))
}

/// A list of the objects as GlobalObjectSystem.allocList gives it.
fn object_list(cf: &Frame, objects: Vec<Rc<GlobalObjectObject>>) -> Ret {
    let list = objects.into_iter().map(ud).collect();
    ret(cf, ud(Rc::new(ArrayListObject(RefCell::new(list)))))
}

/// setModDataKeys and its like: the string values of a table; anything else is refused and those before it stay.
fn set_keys(cf: &Frame, keys: &RefCell<HashSet<String>>) -> Ret {
    let table = table_arg(cf, 1)?;
    let mut keys = keys.borrow_mut();
    keys.clear();
    for (_, v) in table.iter().flat_map(KahluaTableImpl::iterate_snapshot) {
        if !matches!(v, Object::String(_)) {
            return Err(Fail::Java(Throwable::Java {
                class: "java.lang.IllegalArgumentException",
                message: Some(format!(
                    "expected string but got \"{}\"",
                    v.java_to_string()
                )),
            }));
        }
        keys.insert(v.java_to_string());
    }
    Ok(0)
}

/// The SGlobalObject of an xxxGlobalObjectOnClient call, checked as the original does.
fn own_object(cf: &Frame, system: &SystemObject) -> Result<Rc<GlobalObjectObject>, Fail> {
    let refuse = |m: &str| {
        Fail::Java(Throwable::Java {
            class: "java.lang.IllegalArgumentException",
            message: Some(m.into()),
        })
    };
    if cf.get(1).is_nil() {
        return Err(refuse("globalObject is null"));
    }
    let o = global_object(&cf.get(1))?;
    if !o.system().is_some_and(|x| std::ptr::eq(&*x, system)) {
        return Err(refuse("object not in this system"));
    }
    Ok(o)
}

/// The statics of SGlobalObjects and CGlobalObjects.
pub fn static_method(class: &str, name: &str) -> Option<Imp> {
    macro_rules! side {
        ($server:literal) => {
            match name {
                "getSystemCount" => |s, _, cf, n| {
                    want_args(n, false, 0)?;
                    let count = s
                        .state
                        .global_objects
                        .borrow_mut()
                        .side($server)
                        .systems
                        .len();
                    ret_int(cf, count as i32)
                },
                "getSystemByIndex" => |s, _, cf, n| {
                    want_args(n, false, 1)?;
                    let i = usize::try_from(int_arg(cf, 0)?).unwrap_or(usize::MAX);
                    let mut g = s.state.global_objects.borrow_mut();
                    opt(cf, g.side($server).systems.get(i).cloned())
                },
                "getSystemByName" => |s, _, cf, n| {
                    want_args(n, false, 1)?;
                    let name = string_arg(cf, 0)?;
                    opt(cf, name.and_then(|name| system_by_name(s, $server, &name)))
                },
                _ => return None,
            }
        };
    }
    Some(match (class, name) {
        // zombie.globalObjects.SGlobalObjects.registerSystem: a new system reads its file
        ("zombie.globalObjects.SGlobalObjects", "registerSystem") => |s, _, cf, n| {
            want_args(n, false, 1)?;
            let name = string_arg_nn(cf, 0)?;
            let system = match system_by_name(s, true, &name) {
                Some(system) => system,
                None => {
                    let system = new_system(s, true, &name)?;
                    system.load_file(s);
                    system
                }
            };
            ret(cf, ud(system))
        },
        ("zombie.globalObjects.CGlobalObjects", "registerSystem") => |s, _, cf, n| {
            want_args(n, false, 1)?;
            let name = string_arg_nn(cf, 0)?;
            ret(cf, ud(register_client_system(s, &name)?))
        },
        ("zombie.globalObjects.SGlobalObjects", _) => side!(true),
        ("zombie.globalObjects.CGlobalObjects", _) => side!(false),
        _ => return None,
    })
}

/// The methods of the systems and of their objects.
pub fn instance_method(class: &str, name: &str) -> Option<Imp> {
    match class {
        S_SYSTEM => server_system_method(name).or_else(|| system_method(name)),
        C_SYSTEM => client_system_method(name).or_else(|| system_method(name)),
        S_OBJECT | C_OBJECT => object_method(name),
        _ => None,
    }
}

/// zombie.globalObjects.GlobalObjectSystem
fn system_method(name: &str) -> Option<Imp> {
    Some(match name {
        "getName" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            ret(cf, Object::str(&system(cf)?.name))
        },
        "getModData" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            ret(cf, Object::Table(system(cf)?.mod_data.clone()))
        },
        "newObject" => |s, _, cf, n| {
            want_args(n, true, 3)?;
            let (x, y, z) = (int_arg(cf, 1)?, int_arg(cf, 2)?, int_arg(cf, 3)?);
            ret(cf, ud(system(cf)?.new_object(s, x, y, z)?))
        },
        "removeObject" => |s, _, cf, n| {
            want_args(n, true, 1)?;
            if cf.get(1).is_nil() {
                return Err(Fail::Java(Throwable::Java {
                    class: "java.lang.NullPointerException",
                    message: Some("object is null".into()),
                }));
            }
            let object = global_object(&cf.get(1))?;
            system(cf)?.remove_object(s, &object)?;
            Ok(0)
        },
        // getObjectAt(x, y, z) and getObjectAt(IsoGridSquare)
        "getObjectAt" => |s, _, cf, n| {
            let system = system(cf)?;
            if n == 2 {
                let Object::Userdata(u) = cf.get(1) else {
                    return Err(npe());
                };
                let q = u.as_any().downcast_ref::<GridSquareObject>();
                let q = q.ok_or_else(npe)?;
                return opt(cf, system.object_at(s, q.x, q.y, q.z));
            }
            want_args(n, true, 3)?;
            let (x, y, z) = (int_arg(cf, 1)?, int_arg(cf, 2)?, int_arg(cf, 3)?);
            opt(cf, system.object_at(s, x, y, z))
        },
        "hasObjectsInChunk" => |s, _, cf, n| {
            want_args(n, true, 2)?;
            let (wx, wy) = (int_arg(cf, 1)?, int_arg(cf, 2)?);
            ret_bool(cf, !system(cf)?.objects_in_chunk(s, wx, wy).is_empty())
        },
        "getObjectsInChunk" => |s, _, cf, n| {
            want_args(n, true, 2)?;
            let (wx, wy) = (int_arg(cf, 1)?, int_arg(cf, 2)?);
            object_list(cf, system(cf)?.objects_in_chunk(s, wx, wy))
        },
        "getObjectsAdjacentTo" => |s, _, cf, n| {
            want_args(n, true, 3)?;
            let (x, y, z) = (int_arg(cf, 1)?, int_arg(cf, 2)?, int_arg(cf, 3)?);
            let system = system(cf)?;
            let mut found = Vec::new();
            for dy in -1..=1 {
                for dx in -1..=1 {
                    let (x, y) = (x.wrapping_add(dx), y.wrapping_add(dy));
                    found.extend(system.object_at(s, x, y, z));
                }
            }
            object_list(cf, found)
        },
        "getObjectCount" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            ret_int(cf, system(cf)?.objects.borrow().len() as i32)
        },
        "getObjectByIndex" => |_, _, cf, n| {
            want_args(n, true, 1)?;
            let i = usize::try_from(int_arg(cf, 1)?).unwrap_or(usize::MAX);
            opt(cf, system(cf)?.objects.borrow().get(i).cloned())
        },
        // the pool gives a new list each time here: a script sees no difference unless it keeps a list it gave back
        "allocList" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            object_list(cf, Vec::new())
        },
        "finishedWithList" => |_, _, cf, n| {
            want_args(n, true, 1)?;
            if let Object::Userdata(u) = cf.get(1) {
                if let Some(list) = u.as_any().downcast_ref::<ArrayListObject>() {
                    list.0.borrow_mut().clear();
                }
            }
            Ok(0)
        },
        _ => return None,
    })
}

/// zombie.globalObjects.SGlobalObjectSystem
fn server_system_method(name: &str) -> Option<Imp> {
    Some(match name {
        "setModDataKeys" => |_, _, cf, n| {
            want_args(n, true, 1)?;
            set_keys(cf, &system(cf)?.mod_data_keys)
        },
        "setObjectModDataKeys" => |_, _, cf, n| {
            want_args(n, true, 1)?;
            set_keys(cf, &system(cf)?.object_mod_data_keys)
        },
        "setObjectSyncKeys" => |_, _, cf, n| {
            want_args(n, true, 1)?;
            set_keys(cf, &system(cf)?.object_sync_keys)
        },
        "getInitialStateForClient" => |_, thread, cf, n| {
            want_args(n, true, 0)?;
            let t = system(cf)?.initial_state(thread)?;
            ret(cf, t.map_or(Object::Nil, Object::Table))
        },
        "loadedWorldVersion" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            ret_int(cf, system(cf)?.loaded_world_version.get())
        },
        // SGlobalObjectNetwork.sendServerCommand
        "sendCommand" => |s, _, cf, n| {
            want_args(n, true, 2)?;
            let command = string_arg_nn(cf, 1)?;
            let args = command_args(table_arg(cf, 2)?);
            let packet = Packet::ServerCommand(system(cf)?.name.clone(), command, args);
            s.state
                .global_objects
                .borrow_mut()
                .to_client
                .push_back(packet);
            Ok(0)
        },
        "addGlobalObjectOnClient" => |s, _, cf, n| {
            want_args(n, true, 1)?;
            let system = system(cf)?;
            let o = own_object(cf, &system)?;
            let data = network_copy(&o.mod_data, Some(&system.object_sync_keys.borrow()));
            // z goes as a byte
            let at = [o.x, o.y, i32::from(o.z as i8)];
            let packet = Packet::NewLuaObjectAt(system.name.clone(), at, data);
            s.state
                .global_objects
                .borrow_mut()
                .to_client
                .push_back(packet);
            Ok(0)
        },
        "removeGlobalObjectOnClient" => |s, _, cf, n| {
            want_args(n, true, 1)?;
            let system = system(cf)?;
            let o = own_object(cf, &system)?;
            let at = [o.x, o.y, i32::from(o.z as i8)];
            let packet = Packet::RemoveLuaObjectAt(system.name.clone(), at);
            s.state
                .global_objects
                .borrow_mut()
                .to_client
                .push_back(packet);
            Ok(0)
        },
        "updateGlobalObjectOnClient" => |s, _, cf, n| {
            want_args(n, true, 1)?;
            let system = system(cf)?;
            let o = own_object(cf, &system)?;
            let data = network_copy(&o.mod_data, Some(&system.object_sync_keys.borrow()));
            let at = [o.x, o.y, i32::from(o.z as i8)];
            let packet = Packet::UpdateLuaObjectAt(system.name.clone(), at, data);
            s.state
                .global_objects
                .borrow_mut()
                .to_client
                .push_back(packet);
            Ok(0)
        },
        _ => return None,
    })
}

/// zombie.globalObjects.CGlobalObjectSystem
fn client_system_method(name: &str) -> Option<Imp> {
    Some(match name {
        // CGlobalObjectNetwork.sendClientCommand
        "sendCommand" => |s, _, cf, n| {
            want_args(n, true, 3)?;
            let command = string_arg_nn(cf, 1)?;
            // the player's `playerIndex`, -1 for none
            let player = match cf.get(2) {
                Object::Nil => -1,
                Object::Userdata(u) => {
                    let players = s.state.iso_players.borrow();
                    let same = |p: &Option<Object>| matches!(p, Some(Object::Userdata(p)) if Rc::ptr_eq(p, &u));
                    players.iter().position(same).map_or(0, |i| i as i32)
                }
                _ => return Err(npe()),
            };
            let args = command_args(table_arg(cf, 3)?);
            let packet = Packet::ClientCommand(player, system(cf)?.name.clone(), command, args);
            s.state
                .global_objects
                .borrow_mut()
                .to_server
                .push_back(packet);
            Ok(0)
        },
        _ => return None,
    })
}

/// zombie.globalObjects.GlobalObject
fn object_method(name: &str) -> Option<Imp> {
    fn object(cf: &Frame) -> Result<Rc<GlobalObjectObject>, Fail> {
        this::<GlobalObjectObject>(cf)?;
        global_object(&cf.get(0))
    }
    Some(match name {
        "getSystem" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            opt(cf, object(cf)?.system())
        },
        "getX" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            ret_int(cf, object(cf)?.x)
        },
        "getY" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            ret_int(cf, object(cf)?.y)
        },
        "getZ" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            ret_int(cf, object(cf)?.z)
        },
        "getModData" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            ret(cf, Object::Table(object(cf)?.mod_data.clone()))
        },
        // GlobalObject.setLocation: an empty method
        "setLocation" => |_, _, cf, n| {
            want_args(n, true, 3)?;
            object(cf)?;
            Ok(0)
        },
        _ => return None,
    })
}
