//! The running game as the world of the vehicle stories (`randomized_world::vehicle_story_bodies::StoryHost`): the
//! vehicles, items and animals are made here, the zombies and the corpses by the host that has the scene
//! (`VehicleWorld.story_people`), the loot of the bags by its tables (`VehicleWorld.bags`).
//!
//! NOT PORTED: the picture of the giblets, of which only the blood falls; the bandages of a zombie.
use std::rc::Rc;

use super::exposed::get_vehicle_container;
use super::fixed_stories::is_removed;
use super::part::Item;
use super::store::VehicleStore;
use super::vehicle::VehicleObject;
use super::{BulletCall, Cx};
use crate::org::joml::quaternionf::Quaternionf;
use crate::org::uncommons::maths::random::cellular_automaton_rng::CellularAutomatonRng;
use crate::se::krka::kahlua::j2se::kahlua_table_impl::KahluaTableImpl;
use crate::se::krka::kahlua::vm::object::{Object, TableRef, Userdata};
use crate::zombie::core::math::pz_math;
use crate::zombie::core::random::rand_abstract::RandAbstract;
use crate::zombie::inventory::inventory_item::{InventoryItem, ItemKind};
use crate::zombie::inventory::item_container::ItemContainer;
use crate::zombie::iso::iso_directions::IsoDirections;
use crate::zombie::iso::vector2::Vector2;
use crate::zombie::lua::animals::story as animals;
use crate::zombie::lua::exposed_item_container::MapContainerObject;
use crate::zombie::lua::exposed_player::square_object;
use crate::zombie::lua::exposer::Fail;
use crate::zombie::lua::floor_blood;
use crate::zombie::lua::floor_items::{add_to_ground, with_factory};
use crate::zombie::lua::item_place::read_item;
use crate::zombie::lua::new_game_player::add_item_type;
use crate::zombie::randomized_world::vehicle_story_bodies::{
    AnimalState, Clutter, ItemChange, StoryCorpse, StoryHost, StoryZombie, VehicleAsk, ZombieCorpse,
};
use crate::zombie::vehicles::quadrangles_intersection::is_quadrangles_are_intersected;
use crate::zombie::vehicles::spawned_vehicle::{corners, SpawnedVehicle};
use crate::zombie::vehicles::vehicle_type::VehicleType;

type At = (i32, i32, i32);

/// What the stories ask of the host's zombies.
#[derive(Debug, Default)]
pub struct StoryPeople {
    /// With what `addItemToSpawnAtDeath` gave each
    pub zombies: Vec<(StoryZombie, Vec<InventoryItem>)>,
    /// With what is put in the container of each
    pub corpses: Vec<(StoryCorpse, Vec<InventoryItem>)>,
}

/// A bag to be filled by ItemPickerJava.rollContainerItem before it is put on the ground.
pub struct BagRequest {
    pub item: Item,
    /// Its full type, a key of `ItemPickerJava.containers` with its short one
    pub item_type: String,
    pub at: At,
    /// On the square, and above its floor
    pub offset: [f32; 3],
    /// How many times it is rolled
    pub times: i32,
    /// An item it gets at the end
    pub then: Option<&'static str>,
}

impl BagRequest {
    /// The bag with its loot (the bytes of its container), on the ground
    pub fn put_down(&self, cx: &mut Cx, loot: Option<&[u8]>) -> Result<(), Fail> {
        if let Some(raw) = loot {
            let made = with_factory(cx.s, |f| ItemContainer::from_saved_bytes(raw, f))?;
            let inner = crate::zombie::lua::container_items::inner(&self.item)?;
            if let Some(c) = inner.as_any().downcast_ref::<MapContainerObject>() {
                c.c.borrow_mut().items.extend(made.items);
            }
            let kind = self.item_type.split_once('.').map_or("", |(_, t)| t);
            let args = [
                Object::str("Container"),
                Object::str(kind),
                Object::Userdata(inner),
            ];
            cx.trigger("OnFillContainer", &args)?;
        }
        if let Some(item) = self.then {
            let inner = crate::zombie::lua::container_items::inner(&self.item)?;
            add_item_type(cx.s, cx.t, &inner, item)?;
        }
        put_down(cx, &self.item, self.at, self.offset)
    }
}

/// `square.AddWorldInventoryItem(item, x, y, z)` as ItemSpawner.spawnItem does
pub(super) fn put_down(cx: &mut Cx, item: &Item, at: At, [x, y, z]: [f32; 3]) -> Result<(), Fail> {
    if cx.square(at.0, at.1, at.2).is_none() {
        return Ok(());
    }
    if read_item(item, |i| Ok(matches!(i.kind, ItemKind::Food(..))))? {
        crate::zombie::lua::appliances::set_auto_age_on_ground(cx.s, item)?;
    }
    let q = square_object(&cx.s.state, at.0, at.1, at.2);
    add_to_ground(cx.s, &q, item, (x, y, z), true)
}

/// `new BaseVehicle(IsoWorld.instance.currentCell)`
fn new_vehicle(cx: &mut Cx) -> Result<Rc<VehicleObject>, Fail> {
    let _t = crate::perf::span("story: new vehicle");
    let new = cx.rand(SpawnedVehicle::new)?;
    VehicleObject::from_saved(cx, &new.vehicle, false)
}

fn set_rotation(v: &VehicleObject, q: Quaternionf) {
    v.saved_rot.set(q);
    let mut t = v.jni_transform.get();
    t.set_rotation(&q);
    v.jni_transform.set(t);
}

fn set_dir(v: &VehicleObject, dir: IsoDirections) {
    v.moving.borrow_mut().dir = dir.ordinal() as i32;
}

/// zombie.iso.IsoChunk.doSpawnedVehiclesInInvalidPosition: true for a place the vehicle fits in. The vehicle is still
/// where its transform was made, at the origin of the physics world, as in the original.
/// shortcut: `BaseVehicleCheckedVehicles` is the vehicles that are here; keep a list when one that is not matters.
fn fits(cx: &Cx, v: &VehicleObject) -> bool {
    let (x, y, z) = v.square_at();
    let Some(sq) = cx.square(x, y, z) else {
        return false;
    };
    if cx.vehicle_zone_name(x, y, z).is_none() && !sq.outside {
        return false;
    }
    let Some(script) = v.script() else {
        return false;
    };
    let offset = cx.world().offset.get();
    let own = corners(&v.jni_transform.get(), &script, offset);
    let w = cx.world();
    let (here, new) = (w.vehicles.borrow(), w.add_vehicles.borrow());
    !here.iter().chain(new.iter()).any(|o| {
        o.script().is_some_and(|s| {
            is_quadrangles_are_intersected(&corners(&o.jni_transform.get(), &s, offset), &own)
        })
    })
}

/// zombie.iso.IsoChunk.RandomizeModel
fn randomize_model(cx: &mut Cx, v: &VehicleObject, ty: &VehicleType) -> Result<bool, Fail> {
    let Some(last) = ty.vehicles_definition.last() else {
        return Ok(false);
    };
    let rand = cx.rand(|r| r.next_float(0.0, 100.0))?;
    let mut index = 0.0f32;
    let chosen = ty.vehicles_definition.iter().find(|d| {
        index += d.spawn_chance;
        rand < index
    });
    let chosen = chosen.unwrap_or(last);
    if cx.vehicle_script(&chosen.vehicle_type)?.is_none() {
        let line = format!(
            "no such vehicle script \"{}\" in IsoChunk.RandomizeModel",
            chosen.vehicle_type
        );
        cx.world().log.borrow_mut().push(line);
        return Ok(false);
    }
    v.set_script(cx, &chosen.vehicle_type)?;
    if chosen.index > -1 {
        v.set_skin_index(chosen.index);
    } else {
        let count = v.script().map_or(0, |s| s.skins.len() as i32);
        v.set_skin_index(cx.rand(|r| r.next(count))?);
    }
    Ok(true)
}

/// The chunk gets the vehicle, and `addToWorld`
fn enter_world(cx: &mut Cx, v: &VehicleObject, crashed: bool) -> Result<(), Fail> {
    let (x, y, _) = v.square_at();
    v.chunk.set(Some((x.div_euclid(8), y.div_euclid(8))));
    v.add_to_world(cx, crashed)
}

fn table(t: Option<TableRef>, key: &str) -> Result<Option<TableRef>, Fail> {
    match t {
        Some(t) => KahluaTableImpl::rawget_table(&t, key).map_err(Fail::Lua),
        None => Ok(None),
    }
}

/// LuaManager.GlobalObject.addVehicleDebug. The database gets the vehicle with its chunk.
pub fn add_vehicle_debug(
    cx: &mut Cx,
    script: Option<&str>,
    dir: Option<IsoDirections>,
    skin: Option<i32>,
    at: At,
) -> Result<Rc<VehicleObject>, Fail> {
    let dir = match dir {
        Some(d) => d,
        None => cx.rand(IsoDirections::get_random)?,
    };
    let v = new_vehicle(cx)?;
    if let Some(script) = script.filter(|s| !s.is_empty()) {
        v.set_script(cx, script)?;
        if let Some(skin) = skin {
            v.set_skin_index(skin);
        }
    }
    set_dir(&v, dir);
    let turn = cx.rand(|r| r.next_float(-0.2, 0.2))?;
    let mut angle = dir.to_angle() + std::f32::consts::PI + turn;
    while f64::from(angle) > std::f64::consts::PI * 2.0 {
        angle = (f64::from(angle) - std::f64::consts::PI * 2.0) as f32;
    }
    let mut q = Quaternionf::default();
    q.set_angle_axis(angle, 0.0, 1.0, 0.0);
    set_rotation(&v, q);
    v.set_xyz(at.0 as f32, at.1 as f32, at.2 as f32);
    if fits(cx, &v) {
        enter_world(cx, &v, false)?;
    }
    v.set_general_part_condition(cx, 1.3, 10.0)?;
    v.rust.set(0.0);
    Ok(v)
}

/// The world of the session for a story.
pub struct SessionStoryHost<'a, 'b> {
    pub cx: &'a mut Cx<'b>,
    pub(super) store: &'a mut VehicleStore,
    /// The sandbox option Zombies
    pub zombies_option: i32,
}

impl SessionStoryHost<'_, '_> {
    /// `addToWorld` and VehiclesDB2.addVehicle
    fn enter(&mut self, v: &VehicleObject, crashed: bool) -> Result<(), Fail> {
        let _t = crate::perf::span("story: vehicle into the world");
        enter_world(self.cx, v, crashed)?;
        self.store.update(self.cx, v)
    }

    /// addItemToSpawnAtDeath
    pub(super) fn give_zombie(&mut self, zombie: usize, item: &Item) -> Result<(), Fail> {
        let item = read_item(item, |i| Ok(i.clone()))?;
        let mut people = self.cx.world().story_people.borrow_mut();
        people.zombies[zombie].1.push(item);
        Ok(())
    }
    /// The number of the corpse the story made last
    pub(super) fn last_corpse(&self) -> usize {
        self.cx.world().story_people.borrow().corpses.len() - 1
    }
    pub(super) fn human_corpse(&mut self, corpse: usize, wound: Option<&'static str>) {
        let mut people = self.cx.world().story_people.borrow_mut();
        people.corpses[corpse].0.human = true;
        people.corpses[corpse].0.wound = wound;
    }
    /// `body.getContainer().AddItem(item)`
    pub(super) fn give_corpse(&mut self, corpse: usize, item: &Item) -> Result<(), Fail> {
        let item = read_item(item, |i| Ok(i.clone()))?;
        let mut people = self.cx.world().story_people.borrow_mut();
        people.corpses[corpse].1.push(item);
        Ok(())
    }
    /// ItemPickerJava.getSquareRegion
    pub(super) fn region(&self, (x, y, _): At) -> Option<String> {
        let mut zones = self.cx.zones(x, y).into_iter();
        let region = zones.find(|(t, _)| t == "Region");
        region.map_or(Some("General".into()), |(_, name)| name)
    }
    /// RandomizedWorldBase.spawnCar
    pub(super) fn spawn_car(
        &mut self,
        script: &str,
        (x, y, _): At,
        crashed: bool,
    ) -> Result<Rc<VehicleObject>, Fail> {
        let v = new_vehicle(self.cx)?;
        v.set_script(self.cx, script)?;
        v.set_xyz(x as f32 + 0.5, y as f32 + 0.5, 0.0);
        let angle = self
            .cx
            .rand(|r| r.next_float(0.0, std::f32::consts::PI * 2.0))?;
        let mut q = Quaternionf::default();
        q.set_angle_axis(angle, 0.0, 1.0, 0.0);
        set_rotation(&v, q);
        if fits(self.cx, &v) {
            v.key_spawned.set(1);
            self.enter(&v, crashed)?;
        }
        v.set_general_part_condition(self.cx, 0.3, 70.0)?;
        Ok(v)
    }

    /// zombie.vehicles.BaseVehicle.positionTrailer; one of the two that is not in the world is left as it is
    fn position_trailer(
        &mut self,
        v: &VehicleObject,
        trailer: &Rc<VehicleObject>,
    ) -> Result<(), Fail> {
        let hook = Some("trailer");
        let (Some(mut v1), Some(mut v2)) = (
            v.get_attachment_world_pos(self.cx, hook),
            trailer.get_attachment_world_pos(self.cx, hook),
        ) else {
            return Ok(());
        };
        if v.chunk.get().is_none() || trailer.chunk.get().is_none() {
            return Ok(());
        }
        let (x, y, z) = trailer.xyz();
        (v2.x, v2.y, v2.z) = (v2.x - x, v2.y - y, v2.z - z);
        (v1.x, v1.y, v1.z) = (v1.x - v2.x, v1.y - v2.y, v1.z - v2.z);
        let offset = self.cx.world().offset.get();
        let mut t = trailer.jni_transform.get();
        (t.origin.x, t.origin.z) = (v1.x - offset[0], v1.y - offset[1]);
        trailer.set_world_transform(self.cx, t);
        trailer.set_xyz(v1.x, v1.y, z);
        v.add_point_constraint(self.cx, trailer, hook, hook)
    }
}

/// The list of the stories that StoryTable_Initialization.lua makes of `StoryClutter.<name>`: its `addItemToClutterTable`
/// adds an item of the game twice, and once one that has no script
pub(super) fn clutter_table(cx: &Cx, name: &str) -> Vec<String> {
    let env = cx.s.env().ok();
    let list = table(env, "StoryClutter").and_then(|t| table(t, name));
    let Ok(Some(list)) = list else {
        return Vec::new();
    };
    let items = (1..).map_while(|i| match KahluaTableImpl::rawget_int(&list, i) {
        Ok(Object::String(s)) => Some(String::from_utf16_lossy(&s)),
        _ => None,
    });
    let client = cx.s.state.client.borrow().clone();
    let known = |i: &String| client.as_ref().is_some_and(|c| c.find_item(i).is_some());
    items
        .flat_map(|i| {
            let times = 1 + usize::from(known(&i));
            std::iter::repeat_n(i, times)
        })
        .collect()
}

impl StoryHost for SessionStoryHost<'_, '_> {
    type Rng = CellularAutomatonRng;
    type Vehicle = Rc<VehicleObject>;
    type Error = Fail;

    fn rand<T>(&mut self, f: impl FnOnce(&mut RandAbstract<Self::Rng>) -> T) -> Result<T, Fail> {
        self.cx.rand(f)
    }
    fn has_square(&self, (x, y, z): At) -> bool {
        self.cx.ground().is_some_and(|g| g.has_square(x, y, z))
    }
    fn is_water_square(&self, (x, y, z): At) -> bool {
        self.cx.square(x, y, z).is_some_and(|q| q.water)
    }
    fn has_vehicle(&self, at: At) -> bool {
        // the vehicles of this frame are not among the updated ones yet
        let new = self.cx.world().add_vehicles.borrow();
        get_vehicle_container(self.cx, at).is_some()
            || new
                .iter()
                .any(|v| v.is_intersecting_square(self.cx, at.0, at.1, at.2))
    }
    fn is_free(&self, at: At) -> bool {
        let people = self.cx.world().pedestrians.borrow();
        let someone = people.iter().any(|p| {
            let [x, y, z] = p.at.map(pz_math::fastfloor);
            (x, y, z) == at
        });
        self.cx.square(at.0, at.1, at.2).is_some_and(|q| q.free)
            && !someone
            && !self.has_vehicle(at)
    }
    fn zombies_disabled(&self) -> bool {
        // IsoWorld.getZombiesDisabled
        self.zombies_option == 6
    }

    fn add_vehicle(&mut self, ask: VehicleAsk<'_>) -> Result<Option<Rc<VehicleObject>>, Fail> {
        let [x, y, mut z] = ask.at;
        let zone_name = ask.zone_name.filter(|z| !z.is_empty());
        let zone_name = zone_name.unwrap_or("junkyard");
        let at = (
            pz_math::fastfloor(x),
            pz_math::fastfloor(y),
            pz_math::fastfloor(z),
        );
        if !self.has_square(at) {
            return Ok(None);
        }
        let dir = IsoDirections::from_angle(ask.direction);
        let v = new_vehicle(self.cx)?;
        *v.specific_distribution.borrow_mut() = ask.specific_container.map(Into::into);
        let ty = match self.cx.world().types() {
            Some(types) => self
                .cx
                .rand(|r| types.get_random_vehicle_type(zone_name, false, r).cloned())?,
            None => None,
        };
        if let Some(script) = ask.script_name.filter(|s| !s.is_empty()) {
            v.set_script(self.cx, script)?;
        } else {
            let Some(ty) = &ty else { return Ok(None) };
            v.vehicle_type.borrow_mut().clone_from(&ty.name);
            if !randomize_model(self.cx, &v, ty)? {
                return Ok(None);
            }
        }
        if ty.is_some_and(|t| t.is_special_car) {
            v.do_color.set(false);
        }
        set_dir(&v, dir);
        let mut angle = ask.direction - std::f32::consts::FRAC_PI_2;
        while f64::from(angle) > std::f64::consts::PI * 2.0 {
            angle = (f64::from(angle) - std::f64::consts::PI * 2.0) as f32;
        }
        let mut physics_z = None;
        if ask.flipped {
            set_rotation(
                &v,
                Quaternionf::rotation_xyz(0.0, -angle, std::f32::consts::PI),
            );
            let height = v.script().map_or(0.0, |s| s.extents.y);
            let up = (z * 3.0 * 0.816_496_7).max(pz_math::fastfloor(z) as f32 + height + 0.1);
            let mut t = v.jni_transform.get();
            t.origin.y = up;
            v.jni_transform.set(t);
            z = up / 2.44949;
            physics_z = Some(up);
        } else {
            let mut q = Quaternionf::default();
            q.set_angle_axis(-angle, 0.0, 1.0, 0.0);
            set_rotation(&v, q);
        }
        v.set_xyz(x, y, z);
        if fits(self.cx, &v) {
            if let Some(up) = physics_z {
                v.saved_physics_z.set(up);
            }
            self.enter(&v, ask.flipped || ask.crashed)?;
        }
        if let Some(up) = physics_z {
            v.saved_physics_z.set(up);
        }
        v.set_general_part_condition(self.cx, 0.2, 70.0)?;
        let rusty = self.cx.rand(|r| r.next(100))? < 70;
        v.rust.set(if rusty { 1.0 } else { 0.0 });
        if !ask.flipped {
            v.previously_moved.set(true);
            v.set_alarmed(false);
        }
        Ok(Some(v))
    }

    fn add_trailer(
        &mut self,
        v: &Rc<VehicleObject>,
        zone_name: Option<&str>,
        distrib: Option<&str>,
        trailer: &str,
    ) -> Result<Option<Rc<VehicleObject>>, Fail> {
        // the original stops the story where the car has no square
        let Some((x, y, z)) = self.vehicle_square(v) else {
            return Ok(None);
        };
        let dir = IsoDirections::from_index(v.moving.borrow().dir);
        let (dx, dy) = match dir {
            IsoDirections::S => (0, -3),
            IsoDirections::N => (0, 3),
            IsoDirections::W => (3, 0),
            IsoDirections::E => (-3, 0),
            _ => (0, 0),
        };
        let at = (x + dx, y + dy, z);
        if !self.has_square(at) {
            return Ok(None);
        }
        let (vx, vy) = dir.to_vector();
        let mut angle = Vector2::new(vx, vy);
        angle.rotate(self.cx.rand(|r| r.next_float(-0.5, 0.5))?);
        let trailer = self.add_vehicle(VehicleAsk {
            at: [at.0 as f32, at.1 as f32, at.2 as f32],
            direction: angle.get_direction(),
            zone_name,
            script_name: Some(trailer),
            specific_container: distrib,
            crashed: false,
            flipped: false,
        })?;
        if let Some(trailer) = &trailer {
            self.position_trailer(v, trailer)?;
        }
        Ok(trailer)
    }

    fn vehicle_square(&self, v: &Rc<VehicleObject>) -> Option<At> {
        v.chunk.get().map(|_| v.square_at())
    }
    fn vehicle_at(&self, v: &Rc<VehicleObject>) -> [f32; 2] {
        let (x, y, _) = v.xyz();
        [x, y]
    }

    /// zombie.vehicles.BaseVehicle.setSmashed(String)
    fn set_smashed(
        &mut self,
        old: Rc<VehicleObject>,
        location: &str,
    ) -> Result<Rc<VehicleObject>, Fail> {
        let env = self.cx.s.env().map_err(Fail::Lua)?;
        let cars = table(table(Some(env), "SmashedCarDefinitions")?, "cars")?;
        let car = table(cars, &old.script_name.borrow())?;
        let Some(car) = car else { return Ok(old) };
        let script = KahluaTableImpl::rawget_str(&car, &location.to_lowercase());
        let Some(script) = script.map_err(Fail::Lua)? else {
            return Ok(old);
        };
        let mut skin = KahluaTableImpl::rawget_int_of(&car, "skin").map_err(Fail::Lua)?;
        if skin == -1 {
            skin = old.skin_index.get();
        }
        old.remove_from_world(self.cx)?;
        old.permanently_remove(self.cx)?;
        let v = new_vehicle(self.cx)?;
        v.set_script(self.cx, &script)?;
        v.set_skin_index(skin);
        let (x, y, z) = old.xyz();
        v.set_xyz(x, y, z);
        v.moving.borrow_mut().dir = old.moving.borrow().dir;
        v.saved_physics_z.set(old.saved_physics_z.get());
        set_rotation(&v, old.saved_rot.get());
        if fits(self.cx, &v) {
            self.enter(&v, false)?;
        }
        v.set_general_part_condition(self.cx, 0.5, 60.0)?;
        if let Some(engine) = v.part("Engine") {
            engine.set_condition(self.cx, 0)?;
        }
        if let Some(glove_box) = v.part("GloveBox") {
            glove_box.set_inventory_item(self.cx, None, 0)?;
            glove_box.set_condition(self.cx, 0)?;
        }
        v.engine.quality.set(0);
        v.key_id.set(old.key_id.get());
        Ok(v)
    }
    fn set_blood_intensity(&mut self, v: &Rc<VehicleObject>, location: &str, intensity: f32) {
        v.set_blood_intensity(location, intensity);
    }
    fn set_general_part_condition(
        &mut self,
        v: &Rc<VehicleObject>,
        quality: f32,
        chance: f32,
    ) -> Result<(), Fail> {
        v.set_general_part_condition(self.cx, quality, chance)
    }
    fn set_rust(&mut self, v: &Rc<VehicleObject>, rust: f32) {
        v.rust.set(rust);
    }
    fn remove_tire(&mut self, v: &Rc<VehicleObject>, part: &str) -> Result<(), Fail> {
        let Some(part) = v.part(part) else {
            return Ok(());
        };
        let wheel = part.get_wheel_index();
        if v.physics.get() {
            let id = v.vehicle_id.get();
            self.cx
                .world()
                .call(BulletCall::SetTireRemoved(id, wheel, true));
        }
        part.set_model_visible(self.cx, "InflatedTirePlusWheel", false)?;
        part.set_inventory_item(self.cx, None, 0)
    }
    fn set_part_condition(
        &mut self,
        v: &Rc<VehicleObject>,
        part: &str,
        condition: i32,
    ) -> Result<(), Fail> {
        match v.part(part) {
            Some(p) => p.set_condition(self.cx, condition),
            None => Ok(()),
        }
    }
    fn empty_gas_tank(&mut self, v: &Rc<VehicleObject>) -> Result<(), Fail> {
        match v.part("GasTank") {
            Some(p) => p.set_container_content_amount(self.cx, 0.0, false, false),
            None => Ok(()),
        }
    }
    fn add_key_to_world(&mut self, v: &Rc<VehicleObject>) -> Result<(), Fail> {
        v.add_key_to_world(self.cx, false)
    }
    fn lights_on(&mut self, v: &Rc<VehicleObject>) {
        v.set_headlights_on(self.cx, true, false);
        v.lightbar_lights_mode.set(2);
        v.lightbar_lights_start.set(0);
        if let Some(battery) = v.battery() {
            battery.last_updated.set(0.0);
        }
    }
    fn set_angle_y(&mut self, v: &Rc<VehicleObject>, y: f32) {
        let [x, _, z] = v.get_angles();
        v.set_angles(self.cx, x, y, z);
    }
    fn zombie_type(&self, v: &Rc<VehicleObject>) -> Option<Vec<String>> {
        v.script()?.zombie_type.clone()
    }
    fn mechanic_type(&self, v: &Rc<VehicleObject>) -> i32 {
        v.script().map_or(0, |s| s.mechanic_type)
    }
    fn never_spawn_key(&self, v: &Rc<VehicleObject>) -> bool {
        v.script().is_some_and(|s| s.never_spawn_key)
    }

    fn add_zombie(&mut self, z: StoryZombie) -> usize {
        let mut people = self.cx.world().story_people.borrow_mut();
        people.zombies.push((z, Vec::new()));
        people.zombies.len() - 1
    }
    fn give_vehicle_key(&mut self, zombie: usize, v: &Rc<VehicleObject>) -> Result<(), Fail> {
        if let Some(key) = v.create_vehicle_key(self.cx)? {
            let key = read_item(&key, |i| Ok(i.clone()))?;
            let mut people = self.cx.world().story_people.borrow_mut();
            people.zombies[zombie].1.push(key);
        }
        Ok(())
    }
    fn bandage(&mut self, _zombie: usize) {}
    fn zombie_square(&self, zombie: usize) -> At {
        self.cx.world().story_people.borrow().zombies[zombie]
            .0
            .square
    }
    fn zombie_corpse(&mut self, zombie: usize, c: ZombieCorpse) {
        let mut people = self.cx.world().story_people.borrow_mut();
        people.zombies[zombie].0.corpse = Some(c);
    }
    fn add_corpse(&mut self, c: StoryCorpse) {
        let mut people = self.cx.world().story_people.borrow_mut();
        people.corpses.push((c, Vec::new()));
    }
    fn add_giblet(&mut self, at: [f32; 3], velocity: [f32; 2]) {
        let s = self.cx.s;
        // the generator is there: the velocity came from it
        let _ = self.cx.rand(|r| floor_blood::throw(s, r, at, velocity));
    }
    fn add_blood_splat(&mut self, at: [f32; 3], kind: i32) {
        floor_blood::spill(self.cx.s, at, kind);
    }

    fn clutter(&self, list: Clutter) -> Vec<String> {
        let name = match list {
            Clutter::DeadEnd => "DeadEndClutter",
            Clutter::RichJerk => "RichJerkClutter",
            Clutter::UtilityTool => "UtilityToolClutter",
            Clutter::CarpentryTool => "CarpentryToolClutter",
            Clutter::Bbq => "BBQClutter",
            Clutter::BeachParty => "BeachPartyClutter",
            Clutter::Hoedown => "HoedownClutter",
            Clutter::MurderScene => "MurderSceneClutter",
            Clutter::NastyMattress => "NastyMattressClutter",
            Clutter::OldShelter => "OldShelterClutter",
            Clutter::SadCampsite => "SadCampsiteClutter",
            Clutter::SurvivalistCampsite => "SurvivalistCampsiteClutter",
            Clutter::VanCamp => "VanCampClutter",
        };
        clutter_table(self.cx, name)
    }

    fn spawn_item(
        &mut self,
        item: &str,
        square: At,
        offset: Option<[f32; 2]>,
        after: ItemChange,
    ) -> Result<(), Fail> {
        if item.trim().is_empty() || !self.has_square(square) || is_removed(self.cx, item)? {
            return Ok(());
        }
        let Some(made) = self.cx.create_item(item)? else {
            return Ok(());
        };
        let offset = match offset {
            Some(o) => o,
            None => self
                .cx
                .rand(|r| [r.next_float(0.2, 0.8), r.next_float(0.2, 0.8)])?,
        };
        match after {
            ItemChange::Full => {
                super::keys::on_item(&made, |i| i.item_capacity = i.max_capacity as f32)?
            }
            ItemChange::Broken => super::keys::on_item(&made, |i| {
                i.condition = 0;
                i.broken = Some(true);
            })?,
            ItemChange::Nothing | ItemChange::Rolled => {}
        }
        if read_item(&made, |i| Ok(matches!(i.kind, ItemKind::Container(_))))? {
            let item_type = read_item(&made, |i| Ok(i.full_type.clone()))?;
            self.cx.world().bags.borrow_mut().push(BagRequest {
                item: made,
                item_type,
                at: square,
                offset: [offset[0], offset[1], 0.0],
                times: if after == ItemChange::Rolled { 2 } else { 1 },
                then: None,
            });
            return Ok(());
        }
        put_down(self.cx, &made, square, [offset[0], offset[1], 0.0])
    }
    fn add_tile_object(&mut self, square: At, sprite: &str) -> Result<(), Fail> {
        super::object_hits::put_object(self.cx, square, sprite, -1).map(drop)
    }
    fn add_animal(
        &mut self,
        at: At,
        kind: &str,
        breed: &str,
        state: AnimalState,
    ) -> Result<(), Fail> {
        animals::add(self.cx.s, self.cx.t, at, kind, breed, state)
    }
    fn trailer_animals(
        &mut self,
        square: At,
        trailer: Option<&Rc<VehicleObject>>,
    ) -> Result<(), Fail> {
        animals::trailer_animals(self.cx.s, self.cx.t, square, trailer.map(|t| &**t))
    }
    fn profession_vehicle(&mut self, square: At, dir: IsoDirections) -> Result<(), Fail> {
        let region = self.region(square);
        let q: Rc<dyn Userdata> = square_object(&self.cx.s.state, square.0, square.1, square.2);
        let args = [
            region.map_or(Object::Nil, |r| Object::str(&r)),
            Object::Userdata(q),
            self.cx.s.field("zombie.iso.IsoDirections", dir.name()),
        ];
        self.cx
            .call_void("ProfessionVehicles.OnCreateRegion", &args)
    }
    fn not_ported(&mut self, what: &str) {
        let line = format!("the story {what} is not ported");
        self.cx.world().log.borrow_mut().push(line);
    }
}
