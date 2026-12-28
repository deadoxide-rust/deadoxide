//! zombie.vehicles.BaseVehicle: the keys (where a new vehicle's key lies), the locks and the ignition.
use std::rc::Rc;

use super::object_hits::objects_of;
use super::part::{Item, VehiclePartObject};
use super::vehicle::{Chr, VehicleObject};
use super::{Cx, SquareContainer};
use crate::se::krka::kahlua::j2se::kahlua_table_impl::KahluaTableImpl;
use crate::se::krka::kahlua::vm::object::{Object, TableRef, Userdata};
use crate::zombie::core::color::Color;
use crate::zombie::inventory::inventory_item::InventoryItem;
use crate::zombie::inventory::item_picker_roll::has_tag;
use crate::zombie::lua::container_items::{have_this_key_id, inner, with_script_and_all};
use crate::zombie::lua::exposed_doors::{as_player, map_object};
use crate::zombie::lua::exposed_inventory_item::write_item;
use crate::zombie::lua::exposed_methods::{npe, translator_get_text};
use crate::zombie::lua::exposer::Fail;
use crate::zombie::lua::item_place::{
    add_item, container_of, containing_item, do_remove_item, id_of, is_bag, item_of, read_item,
    values_of,
};
use crate::zombie::lua::new_game_player::{client, shared};
use crate::zombie::scripting::item::Value;

const KEY_RING: &str = "Base.KeyRing";

/// zombie.characters.IsoZombie.shouldZombieHaveKey. NOT PORTED: a skeleton, which has none.
fn should_zombie_have_key(outfit: Option<&str>, allow_bandits: bool) -> bool {
    let Some(o) = outfit else {
        return true;
    };
    let has = ["Inmate", "Backpacker", "Stripper", "Naked"];
    let is = [
        "Bathrobe",
        "Bedroom",
        "Hobbo",
        "HockeyPyscho",
        "HospitalPatient",
        "Swimmer",
    ];
    !(has.iter().any(|p| o.contains(p))
        || (!allow_bandits && (o.contains("Evacuee") || o == "Bandit"))
        || is.contains(&o))
}

/// The rest of zombie.vehicles.BaseVehicle.checkZombieKeyForVehicle, after the outfit and the script's zombie types:
/// `classes` is `!young/student || (Small && Rand.Next(2) == 0)`, the branch of the car classes.
fn zombie_outfit_fits(kind: &str, outfit: &str, skin: i32, classes: bool) -> bool {
    let v = |s: &str| kind.contains(s);
    let o = |s: &str| outfit.contains(s);
    let any_o = |l: &[&str]| l.iter().any(|s| outfit.contains(s));
    let any_v = |l: &[&str]| l.iter().any(|s| kind.contains(s));
    for special in ["Fire", "Police", "Spiffo"] {
        if v(special) || o(special) {
            return v(special) && o(special);
        }
    }
    if v("Ranger") || (v("Lights") && skin == 0) {
        return o("Ranger");
    }
    if (v("Lights") && skin == 1) || (v("VanSpecial") && skin == 0) || v("Fossoil") {
        return any_o(&[
            "ConstructionWorker",
            "Fossoil",
            "Foreman",
            "Mechanic",
            "MetalWorker",
        ]);
    }
    if o("Postal") {
        return v("Mail") || (v("VanSpecial") && skin == 2);
    }
    if v("Mccoy") || (v("VanSpecial") && skin == 1) {
        return o("Foreman") || o("Mccoy");
    }
    if v("Taxi") {
        return o("Generic");
    }
    if any_o(&["Cook", "Security", "Waiter"]) {
        return any_v(&["Normal", "Small"]);
    }
    if any_o(&["Farmer", "Fisherman", "Hunter"]) {
        return any_v(&["Pickup", "OffRoad", "SUV"])
            || kind == "Trailer_Horsebox"
            || kind == "Trailer_Livestock";
    }
    if o("Teacher") {
        return any_v(&["Normal", "Small", "StationWagon", "SUV"]);
    }
    if !classes {
        return false;
    }
    if any_v(&["Luxury", "Modern", "SUV"]) {
        return any_o(&[
            "Classy",
            "Doctor",
            "Dress",
            "Generic",
            "Golfer",
            "OfficeWorker",
            "Foreman",
            "Priest",
            "Thug",
            "Trader",
            "FitnessInstructor",
        ]);
    }
    if v("Sports") {
        return any_o(&[
            "Classy",
            "Doctor",
            "Dress",
            "Generic",
            "Golfer",
            "OfficeWorker",
            "Trader",
            "Bandit",
            "Biker",
            "Redneck",
            "Veteran",
            "Thug",
            "Foreman",
        ]);
    }
    if any_v(&["Small", "StationWagon"])
        && any_o(&["Foreman", "Classy", "Doctor", "Golfer", "Trader", "Biker"])
    {
        return false;
    }
    if any_v(&["Pickup", "Van"]) && any_o(&["Classy", "Doctor", "Golfer", "Trader"]) {
        return false;
    }
    if any_o(&["ConstructionWorker", "Fossoil"]) {
        return any_v(&["Pickup", "Offroad"]);
    }
    if v("OffRoad") {
        return any_o(&[
            "Classy", "Doctor", "Generic", "Golfer", "Foreman", "Trader", "Biker", "Redneck",
        ]);
    }
    if any_o(&["Redneck", "Thug", "Veteran"]) {
        return any_v(&["Normal", "Pickup", "Offroad", "Small"]);
    }
    !o("Biker") || any_v(&["Normal", "Pickup", "Offroad"])
}

/// The containers trySpawnVehicleKeyInObject takes
const HIDING_PLACES: [&str; 13] = [
    "counter",
    "officedrawers",
    "shelves",
    "desk",
    "filingcabinet",
    "locker",
    "metal_shelves",
    "tent",
    "shelter",
    "sidetable",
    "plankstash",
    "wardrobe",
    "dresser",
];

/// A key on its way to the container of `objects[index]`, or to the ground
pub struct HiddenKey {
    pub at: (i32, i32, i32),
    pub index: Option<usize>,
    pub item: Item,
}

fn waiting_key(cx: &Cx, at: (i32, i32, i32), index: usize) -> bool {
    let all = cx.world().hidden_keys.borrow();
    all.iter().any(|k| k.at == at && k.index == Some(index))
}

/// Puts the keys at the places chosen for them, those whose square the session's map has.
pub fn hide_keys(cx: &mut Cx) {
    for k in cx.world().hidden_keys.take() {
        let chunk = (k.at.0.div_euclid(8), k.at.1.div_euclid(8));
        // a chunk that left the scene can come back
        let loaded = cx.world().chunks.borrow().contains(&chunk);
        if !cx.has_squares_around(k.at) || !loaded {
            cx.world().hidden_keys.borrow_mut().push(k);
        } else if let Err(e) = hide_key(cx, &k) {
            let line = format!("the car key at {:?}: {e:?}", k.at);
            cx.world().log.borrow_mut().push(line);
        }
    }
}

fn hide_key(cx: &mut Cx, k: &HiddenKey) -> Result<(), Fail> {
    let Some(index) = k.index else {
        return cx.drop_item(k.at, &k.item);
    };
    let objects = objects_of(cx, k.at)?;
    let container = match objects.get(index) {
        Some(u) => map_object(u)?.containers(cx.s)?.first().cloned(),
        None => None,
    };
    let container: Rc<dyn Userdata> = container.ok_or_else(npe)?;
    add_item(cx.s, cx.t, &container, &k.item).map(|_| ())
}

/// zombie.iso.areas.IsoRoom.isShop: `ItemPickerJava.rooms.get(name).isShop`, read from the table it is made of
pub(super) fn is_shop_room(cx: &Cx, name: &str) -> bool {
    let field = |t: &TableRef, key: &str| {
        KahluaTableImpl::rawget(t, &Object::str(key)).unwrap_or(Object::Nil)
    };
    let Ok(env) = cx.s.env() else { return false };
    let Object::Table(all) = field(&env, "SuburbsDistributions") else {
        return false;
    };
    let Object::Table(room) = field(&all, name) else {
        return false;
    };
    matches!(field(&room, "isShop"), Object::Boolean(true))
}

/// zombie.vehicles.BaseVehicle.doKeySandboxSettings
pub fn do_key_sandbox_settings(value: i32) -> f32 {
    match value {
        1 => 0.0,
        2 => 0.05,
        3 => 0.2,
        5 => 1.0,
        6 => 2.0,
        7 => 2.4,
        _ => 0.6,
    }
}

pub(super) fn on_item(item: &Item, f: impl FnOnce(&mut InventoryItem)) -> Result<(), Fail> {
    write_item(&item_of(item)?.place(), f)
}

/// `item.getModData().rawset("keyRing", value)`
fn set_key_ring(item: &Item, id: Option<i32>) -> Result<(), Fail> {
    use crate::se::krka::kahlua::j2se::kahlua_table_impl::LuaValue as L;
    on_item(item, |i| {
        let key = L::String("keyRing".into());
        match id {
            Some(id) => i
                .table
                .get_or_insert_with(Default::default)
                .rawset(key, L::Number(f64::from(id))),
            // `hasModData` or not, a null value leaves no entry
            None => {
                if let Some(t) = &mut i.table {
                    t.rawset_nil(&key);
                }
            }
        }
    })
}

impl VehicleObject {
    /// `keySpawnChancedD100`
    fn key_spawn_chance_d100(&self, cx: &mut Cx) -> Result<f32, Fail> {
        Ok(cx.sandbox_double("KeyLootNew")? as f32 * 25.0)
    }
    /// `Rand.Next(100) < 1.0F * keySpawnChancedD100`
    fn key_chance(&self, cx: &mut Cx) -> Result<bool, Fail> {
        let chance = self.key_spawn_chance_d100(cx)?;
        Ok((cx.rand(|r| r.next(100))? as f32) < chance)
    }

    /// zombie.vehicles.BaseVehicle.keyNamerVehicle (`setOrigin` has no field in this port)
    fn key_namer_vehicle(&self, cx: &mut Cx, item: &Item) -> Result<(), Fail> {
        let display = with_script_and_all(cx.s, item, |i, script, _| {
            let ring = i.full_type.ends_with(".KeyRing") || has_tag(script, "KeyRing");
            (!ring).then(|| match script.get("displayName") {
                // Item.getDisplayName
                Some(Value::Str(Some(d))) if !d.is_empty() => d.clone(),
                _ => script.full_name(),
            })
        })?;
        let Some(display) = display else {
            return Ok(());
        };
        let script = self.need_script()?;
        let car = script.car_model_name.as_ref().or(script.name.as_ref());
        let car = car.map_or("null", |c| c);
        let display = translator_get_text(cx.s, &display, &[])?;
        let car = translator_get_text(cx.s, &format!("IGUI_VehicleName{car}"), &[])?;
        on_item(item, |i| i.name = Some(format!("{display} - {car}")))
    }

    /// zombie.vehicles.BaseVehicle.createVehicleKey
    pub fn create_vehicle_key(&self, cx: &mut Cx) -> Result<Option<Item>, Fail> {
        let Some(item) = cx.create_item("Base.CarKey")? else {
            return Ok(None);
        };
        on_item(&item, |i| i.key_id = self.key_id.get())?;
        self.key_namer_vehicle(cx, &item)?;
        let [hue, saturation, value] = self.color.get();
        let c = Color::hsb_to_rgb(hue, saturation * 0.5, value);
        on_item(&item, |i| {
            i.col = [c.r, c.g, c.b, c.a];
            i.custom_color = true;
        })?;
        Ok(Some(item))
    }

    /// zombie.vehicles.BaseVehicle.tryCreateKeyRing
    fn try_create_key_ring(&self, cx: &mut Cx) -> Result<Option<Item>, Fail> {
        let script = self.need_script()?;
        let special = script.special_key_ring.as_ref().filter(|l| !l.is_empty());
        let mut ring = KEY_RING.to_string();
        if let Some(special) = special {
            let chance = self
                .key_spawn_chance_d100(cx)?
                .max(script.special_key_ring_chance as f32);
            if (cx.rand(|r| r.next(100))? as f32) < chance {
                // PZArrayUtil.pickRandom
                let i = cx.rand(|r| r.next(special.len() as i32))?;
                ring = special[i as usize].clone();
            }
        }
        let Some(item) = cx.create_item(&ring)? else {
            return Ok(None);
        };
        if !is_bag(&item)? {
            return Ok(None);
        }
        self.key_namer_vehicle(cx, &item)?;
        Ok(Some(item))
    }

    /// zombie.vehicles.BaseVehicle.randomlyAddNearestBuildingKeyToContainer. NOT PORTED: the building's name on the
    /// key (KeyNamer.nameKey, which draws nothing).
    fn randomly_add_nearest_building_key(
        &self,
        cx: &mut Cx,
        container: &Rc<dyn Userdata>,
    ) -> Result<(), Fail> {
        if !self.key_chance(cx)? {
            return Ok(());
        }
        let (x, y, _) = self.xyz();
        let Some(near) = cx.ground().and_then(|g| g.nearest_building(x, y)) else {
            return Ok(());
        };
        // tryCreateBuildingKey
        if near.key_id == -1 {
            return Ok(());
        }
        let Some(key) = cx.create_item("Base.Key1")? else {
            return Ok(());
        };
        on_item(&key, |i| i.key_id = near.key_id)?;
        if near.free_squares > 0 {
            cx.rand(|r| r.next(near.free_squares))?;
        }
        add_item(cx.s, cx.t, container, &key).map(|_| ())
    }

    /// A key of this vehicle alone or on a ring with the key of the building near by, as the original hides it
    /// (`keySpawned` set). `glovebox`: the glove box also gets the building's key when the car key lies loose.
    fn key_to_hide(
        &self,
        cx: &mut Cx,
        glovebox: Option<&Rc<dyn Userdata>>,
    ) -> Result<Option<Item>, Fail> {
        let Some(key) = self.create_vehicle_key(cx)? else {
            return Ok(None);
        };
        self.key_spawned.set(1);
        let ring = if self.key_chance(cx)? {
            self.try_create_key_ring(cx)?
        } else {
            None
        };
        let Some(ring) = ring else {
            if let Some(c) = glovebox {
                add_item(cx.s, cx.t, c, &key)?;
                self.randomly_add_nearest_building_key(cx, c)?;
            }
            return Ok(Some(key));
        };
        let on_ring = inner(&ring)?;
        add_item(cx.s, cx.t, &on_ring, &key)?;
        self.randomly_add_nearest_building_key(cx, &on_ring)?;
        if let Some(c) = glovebox {
            add_item(cx.s, cx.t, c, &ring)?;
        }
        Ok(Some(ring))
    }

    /// zombie.vehicles.BaseVehicle.addKeyToGloveBox
    pub fn add_key_to_glove_box(&self, cx: &mut Cx) -> Result<(), Fail> {
        if self.key_spawned.get() != 0 {
            return Ok(());
        }
        let Some(glovebox) = self.part("GloveBox") else {
            return Ok(());
        };
        let c: Rc<dyn Userdata> = glovebox.get_item_container().ok_or_else(npe)?;
        self.key_to_hide(cx, Some(&c)).map(|_| ())
    }

    /// zombie.vehicles.BaseVehicle.trySpawnKey
    pub fn try_spawn_key(&self, cx: &mut Cx, crashed: bool) -> Result<(), Fail> {
        if self.script().is_none_or(|s| s.never_spawn_key) || self.key_spawned.get() == 1 {
            return Ok(());
        }
        if cx.sandbox_bool("VehicleEasyUse")? {
            return self.add_key_to_glove_box(cx);
        }
        if self.previously_entered.get()
            || self.previously_moved.get()
            || self.hotwired.get()
            || self.is_burnt()
        {
            return Ok(());
        }
        let chance = self.vehicle_type(cx).map_or(70, |t| t.chance_to_spawn_key);
        if cx.rand(|r| r.next(100))? <= chance {
            self.add_key_to_world(cx, crashed)?;
        }
        Ok(())
    }

    /// zombie.vehicles.BaseVehicle.haveOneDoorUnlocked
    fn have_one_door_unlocked(&self) -> bool {
        self.part_list().iter().any(|part| {
            let door = part.door.borrow();
            let id = part.get_id().unwrap_or_default();
            door.as_ref().is_some_and(|d| {
                (id.contains("Left") || id.contains("Right")) && (!d.locked.get() || d.open.get())
            })
        })
    }

    /// zombie.vehicles.BaseVehicle.addKeyToWorld(boolean)
    pub fn add_key_to_world(&self, cx: &mut Cx, mut crashed: bool) -> Result<(), Fail> {
        if self.previously_entered.get()
            || self.previously_moved.get()
            || self.hotwired.get()
            || self.is_burnt()
        {
            return Ok(());
        }
        if self.is_in_traffic_jam(cx) {
            crashed = true;
        }
        let name = self.script_name.borrow().clone();
        // checkIfGoodVehicleForKey, then the three names
        if name.contains("Burnt") || name == "Trailer" || name == "TrailerAdvert" {
            return Ok(());
        }
        if !name.contains("Smashed") && self.have_one_door_unlocked() {
            if self.key_chance(cx)? {
                self.keys_in_ignition.set(true);
                let key = self.create_vehicle_key(cx)?;
                *self.current_key.borrow_mut() = key.clone();
                *self.ignition_switch.borrow_mut() = key.into_iter().collect();
                self.key_spawned.set(1);
                return Ok(());
            }
            if self.key_chance(cx)? {
                return self.add_key_to_glove_box(cx);
            }
        }
        let (x, y, z) = self.square_at();
        if cx.square(x, y, z).is_some() {
            let crashed = crashed || self.is_burnt() || self.is_smashed();
            self.add_key_to_square(cx, (x, y, z), crashed)?;
        }
        Ok(())
    }

    /// zombie.vehicles.BaseVehicle.addKeyToSquare
    fn add_key_to_square(
        &self,
        cx: &mut Cx,
        (sx, sy, sz): (i32, i32, i32),
        crashed: bool,
    ) -> Result<bool, Fail> {
        for _ in 0..3 {
            let up = cx.rand(|r| r.next(2))? == 0;
            for i in 0..20 {
                let x2 = if up { sx - 10 + i } else { sx + 10 - i };
                if self.add_key_to_square2(cx, (sx, sy, sz), x2, crashed)? {
                    return Ok(true);
                }
            }
        }
        if !self.attempted_key_drop.get() {
            self.attempted_key_drop.set(true);
            if self.key_chance(cx)? {
                for _ in 0..100 {
                    let x = sx - 10 + cx.rand(|r| r.next(20))?;
                    let y = sy - 10 + cx.rand(|r| r.next(20))?;
                    let clear = |s: &super::GroundSquare| !s.solid && !s.solid_trans && !s.tree;
                    if cx.square(x, y, sz).as_ref().is_some_and(clear) {
                        // putKeyToWorld
                        if let Some(item) = self.key_to_hide(cx, None)? {
                            cx.world().hidden_keys.borrow_mut().push(HiddenKey {
                                at: (x, y, sz),
                                index: None,
                                item,
                            });
                        }
                        return Ok(true);
                    }
                }
            }
        }
        Ok(false)
    }

    /// zombie.vehicles.BaseVehicle.addKeyToSquare2
    fn add_key_to_square2(
        &self,
        cx: &mut Cx,
        (_, sy, sz): (i32, i32, i32),
        x2: i32,
        crashed: bool,
    ) -> Result<bool, Fail> {
        let up = cx.rand(|r| r.next(100))? < 50;
        for i in 0..20 {
            let y = if up { sy - 10 + i } else { sy + 10 - i };
            if cx.square(x2, y, sz).is_some()
                && self.check_square_for_vehicle_key_spot(cx, (x2, y, sz), crashed)?
            {
                return Ok(true);
            }
        }
        Ok(false)
    }

    /// zombie.vehicles.BaseVehicle.checkSquareForVehicleKeySpot
    fn check_square_for_vehicle_key_spot(
        &self,
        cx: &mut Cx,
        at: (i32, i32, i32),
        crashed: bool,
    ) -> Result<bool, Fail> {
        if self.is_burnt() || self.is_smashed() || crashed {
            return self.check_square_for_vehicle_key_spot_zombie(cx, at);
        }
        Ok(self.check_square_for_vehicle_key_spot_container(cx, at)?
            || self.check_square_for_vehicle_key_spot_zombie(cx, at)?)
    }

    /// zombie.vehicles.BaseVehicle.checkSquareForVehicleKeySpotZombie. The square's zombies are the host's list, in
    /// its order, where the original walks `getMovingObjects`.
    fn check_square_for_vehicle_key_spot_zombie(
        &self,
        cx: &mut Cx,
        at: (i32, i32, i32),
    ) -> Result<bool, Fail> {
        let here: Vec<(usize, Option<String>)> = cx
            .world()
            .pedestrians
            .borrow()
            .iter()
            .filter(|p| {
                let [x, y, z] = p.at.map(crate::zombie::core::math::pz_math::fastfloor);
                (x, y, z) == at && p.alive
            })
            .map(|p| (p.id, p.outfit.clone()))
            .collect();
        for (id, outfit) in here {
            if should_zombie_have_key(outfit.as_deref(), true)
                && self.try_spawn_vehicle_key_on_zombie(cx, id, outfit.as_deref())?
            {
                return Ok(true);
            }
        }
        Ok(false)
    }

    /// zombie.vehicles.BaseVehicle.trySpawnVehicleKeyOnZombie
    pub(super) fn try_spawn_vehicle_key_on_zombie(
        &self,
        cx: &mut Cx,
        zombie: usize,
        outfit: Option<&str>,
    ) -> Result<bool, Fail> {
        if !should_zombie_have_key(outfit, true)
            || !self.check_zombie_key_for_vehicle(cx, outfit)?
        {
            return Ok(false);
        }
        let Some(key) = self.create_vehicle_key(cx)? else {
            return Ok(false);
        };
        self.key_spawned.set(1);
        let script = self.need_script()?;
        let special = script
            .special_key_ring
            .as_ref()
            .is_some_and(|l| !l.is_empty());
        let mut random_ring = false;
        if special {
            // getSpecialKeyRingChance
            let chance = self
                .key_spawn_chance_d100(cx)?
                .max(script.special_key_ring_chance as f32);
            random_ring = chance > 0.0 && (cx.rand(|r| r.next(100))? as f32) < chance;
        }
        let mut given = key.clone();
        if random_ring || cx.rand(|r| r.next(2))? != 0 {
            if let Some(ring) = self.try_create_key_ring(cx)? {
                add_item(cx.s, cx.t, &inner(&ring)?, &key)?;
                self.randomly_add_nearest_building_key(cx, &inner(&ring)?)?;
                given = ring;
            }
        }
        let item = read_item(&given, |i| Ok(i.clone()))?;
        cx.world().death_items.borrow_mut().push((zombie, item));
        Ok(true)
    }

    /// zombie.vehicles.BaseVehicle.checkZombieKeyForVehicle
    fn check_zombie_key_for_vehicle(
        &self,
        cx: &mut Cx,
        outfit: Option<&str>,
    ) -> Result<bool, Fail> {
        let kind = self.script_name.borrow().clone();
        if kind.contains("Burnt") || kind == "Trailer" || kind == "TrailerAdvert" {
            return Ok(false);
        }
        let Some(outfit) = outfit else {
            return Ok(false);
        };
        // `getZombieType() != null && hasZombieType(outfit)`: hasZombieType compares the strings with `==`, which
        // an outfit's name and the script's never pass
        if outfit.contains("Survivalist") {
            return Ok(true);
        }
        if self.need_script()?.zombie_type.is_some() {
            return Ok(false);
        }
        let skin = self.skin_index.get();
        // `vehicleType.contains("Small") && Rand.Next(2) == 0`, drawn only for a young or student outfit
        let young = outfit.contains("Young") || outfit.contains("Student");
        let small_draw = young && kind.contains("Small") && cx.rand(|r| r.next(2))? == 0;
        Ok(zombie_outfit_fits(
            &kind,
            outfit,
            skin,
            !young || small_draw,
        ))
    }

    /// zombie.vehicles.BaseVehicle.checkSquareForVehicleKeySpotContainer
    fn check_square_for_vehicle_key_spot_container(
        &self,
        cx: &mut Cx,
        at: (i32, i32, i32),
    ) -> Result<bool, Fail> {
        let room = cx.square(at.0, at.1, at.2).and_then(|s| s.room);
        if room.is_some_and(|r| is_shop_room(cx, &r)) {
            return Ok(false);
        }
        let mut all = Vec::new();
        if let Some(g) = cx.ground() {
            g.containers(at, &mut all);
        }
        for c in all {
            if self.try_spawn_vehicle_key_in_object(cx, at, &c)? {
                return Ok(true);
            }
        }
        Ok(false)
    }

    /// zombie.vehicles.BaseVehicle.trySpawnVehicleKeyInObject and putKeyToContainer. The port fills a new chunk's
    /// containers when it loads, so `hasBeenLooted` stands for `isExplored` here. The place is found in the scene's
    /// squares, all of the loaded ones; the key goes in once the session's map has the square (`hide_keys`). NOT PORTED:
    /// the key of the building the vehicle itself stands in.
    fn try_spawn_vehicle_key_in_object(
        &self,
        cx: &mut Cx,
        at: (i32, i32, i32),
        place: &SquareContainer,
    ) -> Result<bool, Fail> {
        if place.looted || !HIDING_PLACES.contains(&place.kind.as_str()) {
            return Ok(false);
        }
        let all = client(cx.s)?;
        let scripts = &shared(&all)?.scripts;
        let is_key = |i: &String| {
            let script = scripts.item(i);
            script.is_some_and(|s| has_tag(s, "base:carkey"))
        };
        if place.items.iter().any(is_key) || waiting_key(cx, at, place.index) {
            return Ok(false);
        }
        if let Some(key) = self.create_vehicle_key(cx)? {
            self.key_spawned.set(1);
            let ring = if self.key_chance(cx)? {
                self.try_create_key_ring(cx)?
            } else {
                None
            };
            let item = match ring {
                Some(ring) => {
                    add_item(cx.s, cx.t, &inner(&ring)?, &key)?;
                    ring
                }
                None => key,
            };
            cx.world().hidden_keys.borrow_mut().push(HiddenKey {
                at,
                index: Some(place.index),
                item,
            });
        }
        // the draw of addBuildingKeyToGloveBox
        self.key_chance(cx)?;
        Ok(true)
    }

    // ---- locks ----

    /// What canLockDoor, canUnlockDoor and canOpenDoor end with: a seat, the key, or a way in by the window.
    fn has_way_to_lock(
        &self,
        cx: &mut Cx,
        part: &Rc<VehiclePartObject>,
        chr: &Chr,
    ) -> Result<bool, Fail> {
        if self.get_seat(Some(chr)) != -1 {
            return Ok(true);
        }
        if self.find_key(cx, chr)?.is_some() {
            return Ok(true);
        }
        let Some(window_part) = part.get_child_window() else {
            return Ok(false);
        };
        if window_part.get_inventory_item().is_none() {
            return Ok(true);
        }
        let window = window_part.window.borrow();
        // VehicleWindow.isDestroyed: `part.getCondition() == 0`
        Ok(window
            .as_ref()
            .is_some_and(|w| w.open.get() || window_part.condition.get() == 0))
    }
    /// zombie.vehicles.BaseVehicle.canLockDoor (`lock`) / canUnlockDoor
    pub fn can_lock_door(
        &self,
        cx: &mut Cx,
        part: Option<&Rc<VehiclePartObject>>,
        chr: Option<&Chr>,
        lock: bool,
    ) -> Result<bool, Fail> {
        let (Some(part), Some(chr)) = (part, chr) else {
            return Ok(false);
        };
        let Some(door) = part.door.borrow().clone() else {
            return Ok(false);
        };
        if door.lock_broken.get() || door.locked.get() == lock {
            return Ok(false);
        }
        self.has_way_to_lock(cx, part, chr)
    }
    /// zombie.vehicles.BaseVehicle.canOpenDoor
    pub fn can_open_door(
        &self,
        cx: &mut Cx,
        part: Option<&Rc<VehiclePartObject>>,
        chr: Option<&Chr>,
    ) -> Result<bool, Fail> {
        let (Some(part), Some(chr)) = (part, chr) else {
            return Ok(false);
        };
        let Some(door) = part.door.borrow().clone() else {
            return Ok(false);
        };
        if door.lock_broken.get() {
            return Ok(false);
        }
        if !door.locked.get() {
            return Ok(true);
        }
        self.has_way_to_lock(cx, part, chr)
    }
    /// zombie.vehicles.BaseVehicle.toggleLockedDoor
    pub fn toggle_locked_door(
        &self,
        cx: &mut Cx,
        part: Option<&Rc<VehiclePartObject>>,
        chr: Option<&Chr>,
        locked: bool,
    ) -> Result<(), Fail> {
        if self.can_lock_door(cx, part, chr, locked)? {
            if let Some(d) = part.and_then(|p| p.door.borrow().clone()) {
                d.locked.set(locked);
            }
        }
        Ok(())
    }
    fn trunk_door(&self) -> Option<Rc<super::part::VehicleDoor>> {
        let trunk = self.part("TrunkDoor").or_else(|| self.part("DoorRear"))?;
        trunk.get_inventory_item()?;
        let door = trunk.door.borrow().clone();
        door
    }
    pub fn is_trunk_locked(&self) -> bool {
        self.trunk_door().is_some_and(|d| d.locked.get())
    }
    pub fn set_trunk_locked(&self, locked: bool) {
        if let Some(d) = self.trunk_door() {
            d.locked.set(locked);
        }
    }
    /// zombie.vehicles.BaseVehicle.areAllDoorsLocked
    pub fn are_all_doors_locked(&self) -> bool {
        !self.any_seat_door(false)
    }
    pub fn is_any_door_locked(&self) -> bool {
        self.any_seat_door(true)
    }
    fn any_seat_door(&self, locked: bool) -> bool {
        (0..self.get_max_passengers()).any(|seat| {
            let door = self.get_passenger_door(seat);
            let door = door.and_then(|p| p.door.borrow().clone());
            door.is_some_and(|d| d.locked.get() == locked)
        })
    }

    // ---- ignition ----

    /// `chr.getInventory().haveThisKeyId(getKeyId())`
    pub fn find_key(&self, cx: &Cx, chr: &Chr) -> Result<Option<Item>, Fail> {
        let inventory: Rc<dyn Userdata> = as_player(chr)?.inventory.clone();
        have_this_key_id(cx.s, &inventory, self.key_id.get())
    }
    pub fn is_keys_in_ignition(&self) -> bool {
        !self.ignition_switch.borrow().is_empty()
    }
    pub fn set_alarmed(&self, alarmed: bool) {
        self.alarmed.set(alarmed);
        if alarmed {
            self.previously_entered.set(false);
        }
    }

    /// zombie.vehicles.BaseVehicle.setKeysInIgnition
    pub fn set_keys_in_ignition(&self, cx: &mut Cx, on: bool) -> Result<(), Fail> {
        let Some(driver) = self.get_driver() else {
            return Ok(());
        };
        self.set_alarmed(false);
        if self.hotwired.get() {
            return Ok(());
        }
        if on && !self.is_keys_in_ignition() {
            if let Some(key) = self.find_key(cx, &driver)? {
                let mut container_id = -1;
                let held = container_of(item_of(&key)?)?;
                if let Some(c) = &held {
                    let ring = containing_item(c)?;
                    let ring = match ring {
                        Some(r) if is_bag(&r)? && is_key_ring(cx, &r)? => Some(id_of(&r)?),
                        _ => None,
                    };
                    set_key_ring(&key, ring)?;
                    container_id = ring.unwrap_or(-1);
                }
                self.keys_in_ignition.set(true);
                if let Some(c) = &held {
                    do_remove_item(c, &key)?;
                }
                self.ignition_switch.borrow_mut().push(key);
                self.keys_container_id.set(container_id);
            }
        }
        if !on && self.is_keys_in_ignition() {
            if self.current_key.borrow().is_none() {
                // the key made here only fills `currentKey`, which goes null below
                let made = self.create_vehicle_key(cx)?;
                *self.current_key.borrow_mut() = made;
            }
            let key = self.ignition_switch.borrow()[0].clone();
            let mut container: Rc<dyn Userdata> = as_player(&driver)?.inventory.clone();
            if self.keys_container_id.get() != -1 {
                if let Some(ring) = item_with_id(&container, self.keys_container_id.get())? {
                    container = inner(&ring)?;
                    set_key_ring(&key, Some(id_of(&ring)?))?;
                }
            }
            add_item(cx.s, cx.t, &container, &key)?;
            self.ignition_switch.borrow_mut().clear();
            *self.current_key.borrow_mut() = None;
            self.keys_in_ignition.set(false);
        }
        Ok(())
    }

    /// zombie.vehicles.BaseVehicle.tryHotwire
    pub fn try_hotwire(&self, cx: &mut Cx, electricity_level: i32) -> Result<(), Fail> {
        let quality = (100 - self.engine.quality.get()).clamp(5, 50);
        let chance = quality + electricity_level * 4;
        let mut sound = "VehicleHotwireFail";
        if cx.rand(|r| r.next(100))? <= 11 - electricity_level && self.alarmed.get() {
            self.trigger_alarm(cx)?;
        }
        if cx.rand(|r| r.next(100))? <= chance {
            self.hotwired.set(true);
            sound = "VehicleHotwireSuccess";
        } else if cx.rand(|r| r.next(100))? <= 10 - electricity_level {
            self.hotwired_broken.set(true);
        }
        if self.get_driver().is_some() {
            self.play_sound(cx, sound);
        }
        Ok(())
    }
}

fn is_key_ring(cx: &Cx, item: &Item) -> Result<bool, Fail> {
    with_script_and_all(cx.s, item, |i, script, _| {
        has_tag(script, "KeyRing") || i.full_type.rsplit('.').next() == Some("KeyRing")
    })
}

/// zombie.inventory.ItemContainer.getItemWithID: only the container's own items
fn item_with_id(c: &Rc<dyn Userdata>, id: i32) -> Result<Option<Item>, Fail> {
    for item in values_of(c)? {
        if read_item(&item, |i| Ok(i.id == id))? {
            return Ok(Some(item));
        }
    }
    Ok(None)
}

#[cfg(test)]
mod tests {
    use super::{should_zombie_have_key as has_key, zombie_outfit_fits as fits};

    /// The answers of IsoZombie.shouldZombieHaveKey and BaseVehicle.checkZombieKeyForVehicle, read off the Java.
    #[test]
    fn outfits_and_their_cars() {
        assert!(has_key(None, true) && has_key(Some("Bandit"), true));
        assert!(!has_key(Some("InmateEscaped"), true) && !has_key(Some("Bandit"), false));
        assert!(fits("Base.CarLightsPolice", "Police", 0, true));
        assert!(!fits("Base.CarNormal", "Police", 0, true));
        assert!(fits("Base.PickUpVanLightsRanger", "Ranger", 1, true));
        assert!(fits("Base.VanSpecial", "Postal", 2, true));
        assert!(fits("Base.CarTaxi", "Generic01", 0, true));
        assert!(fits("Base.SmallCar", "Cook_Generic", 0, false));
        assert!(!fits("Base.CarNormal", "Student", 0, false));
        assert!(fits("Base.SportsCar", "Biker", 0, true));
        assert!(!fits("Base.SmallCar", "Biker", 0, true));
    }
}
