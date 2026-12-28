//! What the world's right-click menu asks of the map's objects, squares, buildings and the player (zombie.iso.IsoObject,
//! IsoGridSquare, areas.IsoBuilding and the classes of zombie.iso.objects), beyond `exposed_doors` and `world_click`.
//! PLACEHOLDER: puddles on the ground are 0 (`getPuddlesInGround`; the session has no rain on the ground), rooms the
//! player walled off (IsoWorldRegion) are none, and no zone is NoWater or NoPower (the vanilla maps have none).
use std::rc::Rc;

use super::exposed_doors::{as_player, is_barricaded, is_obstructed};
use super::exposed_doors::{
    beyond, map_object, north_of, object_at, on, player_arg, receiver, room_index, with_room, At,
};
use super::exposed_methods::{
    int_arg, npe, ret, ret_bool, ret_float, ret_int, ret_str, string_arg, this,
    translator_get_text, type_error, want_args, ArrayListObject,
};
use super::exposed_player::{
    square_arg, square_xyz, with_tables, xyz, CellSquares, IsoPlayerObject, MapObjectObject,
};
use super::exposed_sprites::{key_arg, sprite_object, with_sprites, Key, SPRITE};
use super::exposer::{class_named, Fail, Imp, Invoker, JavaEnum, JavaStatics, Ret};
use super::fluid_container::component_id;
use super::item_place::not_ported;
use super::world_init_host::ChunkTables;
use crate::java;
use crate::se::krka::kahlua::j2se::kahlua_table_impl::KahluaTableImpl;
use crate::se::krka::kahlua::vm::coroutine::FrameRef;
use crate::se::krka::kahlua::vm::kahlua_thread::KahluaThread;
use crate::se::krka::kahlua::vm::object::{JavaClass, Object, Userdata};
use crate::zombie::core::math::pz_math;
use crate::zombie::iso::chunk_save::ClassSave;
use crate::zombie::iso::iso_directions::IsoDirections as D;
use crate::zombie::iso::iso_grid_square::{GetSquare, IsoGridSquare};
use crate::zombie::iso::iso_object::{IsoObject, ObjectKind};
use crate::zombie::iso::sprite::iso_sprite_manager::{GridRef, SpriteRef};
use crate::zombie::iso::sprite_details::iso_flag_type::IsoFlagType as F;
use crate::zombie::iso::sprite_details::iso_object_type::IsoObjectType as T;

const BUILDING: &str = "zombie.iso.areas.IsoBuilding";
const BUILDING_DEF: &str = "zombie.iso.BuildingDef";
const FLUIDS: &str = "zombie.entity.components.fluids.FluidContainer";
const FLUID: &str = "zombie.entity.components.fluids.Fluid";
const EDGE: &str = "zombie.iso.objects.GridSquareEdgeFacingDirection";

/// A zombie.iso.areas.IsoBuilding (its index among the meta grid's) or its BuildingDef: one value each.
pub struct BuildingObject {
    index: usize,
    /// `def.keyId`
    key_id: i32,
    class: &'static str,
}

impl Userdata for BuildingObject {
    fn class(&self) -> &'static JavaClass {
        class_named(self.class)
    }
    fn java_to_string(&self) -> String {
        format!("{}@{:x}", self.class, self.index)
    }
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
}

fn building_part(s: &JavaStatics, index: usize, key_id: i32, class: &'static str) -> Object {
    let mut all = s.state.buildings.borrow_mut();
    let made = all.entry((index, class)).or_insert_with(|| {
        Rc::new(BuildingObject {
            index,
            key_id,
            class,
        })
    });
    Object::Userdata(made.clone())
}

/// zombie.iso.IsoGridSquare.getBuilding: `getRoom().building`
fn building_at(s: &JavaStatics, at: Option<At>) -> Result<Object, Fail> {
    let Some((x, y, z)) = at else {
        return Ok(Object::Nil);
    };
    let room = with_tables(s, |g, _| {
        Ok(g.get_grid_square(x, y, z).and_then(room_index))
    })?;
    let Some(room) = room else {
        return Ok(Object::Nil);
    };
    building_of_room(s, room)
}

/// zombie.iso.areas.IsoRoom.getBuilding
pub(super) fn building_of_room(s: &JavaStatics, room: usize) -> Result<Object, Fail> {
    let (index, key) = with_room(s, room, |r| (r.building, r.building_key))?;
    Ok(building_part(s, index, key, BUILDING))
}

/// A Java instance method called from here, as Lua would call it.
pub(super) fn call(
    s: &Rc<JavaStatics>,
    t: &mut KahluaThread,
    class: &str,
    name: &'static str,
    args: &[Object],
) -> Result<Object, Fail> {
    let f = Invoker::new(class_named(class), name, 1, true, s);
    t.call_args(&Object::Function(Rc::new(f)), args)
        .map_err(Fail::Lua)
}

/// zombie.core.Translator.getMoveableDisplayName
pub(super) fn moveable_display_name(s: &Rc<JavaStatics>, name: &str) -> Result<String, Fail> {
    let client = s.state.client.borrow().clone().ok_or_else(npe)?;
    let t = client.translator.borrow();
    Ok(t.get_moveable_display_name(name))
}

pub(super) fn float_of(o: &Object) -> f32 {
    match o {
        Object::Number(v) => *v as f32,
        _ => 0.0,
    }
}

fn is_true(o: &Object) -> bool {
    matches!(o, Object::Boolean(true))
}

fn flag(s: &JavaStatics, o: &MapObjectObject, f: F) -> Result<bool, Fail> {
    on(s, o, |_, o, _, t| Ok(o.has_property(&t.sprites, f)))
}

/// `getModData().rawget(key)`
fn raw(s: &JavaStatics, o: &MapObjectObject, key: &str) -> Result<Object, Fail> {
    KahluaTableImpl::rawget(&o.mod_data(s)?, &Object::str(key)).map_err(Fail::Lua)
}

/// `parseInt` / `parseFloat` of a sprite property; 0 without it
fn number(s: &JavaStatics, o: &MapObjectObject, name: &str) -> Result<Option<f32>, Fail> {
    o.property(s, name)?
        .map(|v| v.trim().parse::<f32>().map_err(|_| npe()))
        .transpose()
}

/// `object.hasFluid()` and the rest of IsoObject's water, over the fluid container, the sprite and the mod data.
struct Water<'a> {
    s: &'a Rc<JavaStatics>,
    t: &'a mut KahluaThread,
}

/// GameEntity.getFluidContainer of a map object
pub(super) fn fluid_container_of(
    s: &Rc<JavaStatics>,
    t: &mut KahluaThread,
    o: &Rc<dyn Userdata>,
) -> Result<Object, Fail> {
    Water { s, t }.container(o)
}

impl Water<'_> {
    fn fc(&mut self, o: &Object, name: &'static str, args: &[Object]) -> Result<Object, Fail> {
        let mut all = vec![o.clone()];
        all.extend_from_slice(args);
        call(self.s, self.t, FLUIDS, name, &all)
    }
    /// GameEntity.getFluidContainer
    fn container(&mut self, o: &Rc<dyn Userdata>) -> Result<Object, Fail> {
        let class = o.class().name;
        call(
            self.s,
            self.t,
            class,
            "getFluidContainer",
            &[Object::Userdata(o.clone())],
        )
    }
    /// the fluid container and what it holds; None without one
    fn amount_in(&mut self, o: &Rc<dyn Userdata>) -> Result<Option<(Object, f32)>, Fail> {
        let c = self.container(o)?;
        if c.is_nil() {
            return Ok(None);
        }
        let v = float_of(&self.fc(&c, "getAmount", &[])?);
        Ok(Some((c, v)))
    }
    /// IsoObject.usesExternalWaterSource
    fn external(&self, o: &MapObjectObject) -> Result<bool, Fail> {
        on(self.s, o, |_, o, _, _| {
            Ok(o.save
                .as_ref()
                .is_some_and(|v| v.uses_external_water_source))
        })
    }
    /// IsoObject.isWaterInfinite
    fn infinite(&self, o: &MapObjectObject) -> Result<bool, Fail> {
        let s = self.s;
        if number(s, o, "waterAmount")?.is_some_and(|v| v >= 9999.0) {
            return Ok(true);
        }
        let room = on(s, o, |q, _, _, _| Ok(room_index(q)))?;
        let Some(room) = room else {
            return Ok(false);
        };
        if !flag(s, o, F::waterPiped)? || self.external(o)? || with_room(s, room, |r| r.derelict)? {
            return Ok(false);
        }
        if !water_is_on(s)? {
            return Ok(false);
        }
        Ok(!is_true(&raw(s, o, "canBeWaterPiped")?))
    }
    /// IsoObject.isUnmovedPipedWaterSource
    fn unmoved(&self, o: &MapObjectObject) -> Result<bool, Fail> {
        Ok(flag(self.s, o, F::waterPiped)? && !is_true(&raw(self.s, o, "canBeWaterPiped")?))
    }
    /// IsoObject.getReserveWaterAmount
    fn reserve(&self, o: &MapObjectObject) -> Result<f32, Fail> {
        let room = on(self.s, o, |q, _, _, _| Ok(room_index(q)))?;
        if let Some(room) = room {
            if with_room(self.s, room, |r| r.derelict)? {
                return Ok(0.0);
            }
        }
        match raw(self.s, o, "waterAmount")? {
            Object::Number(v) => Ok(v as f32),
            _ => Ok(number(self.s, o, "waterAmount")?.unwrap_or(0.0)),
        }
    }
    /// IsoObject.getReserveWaterMax
    fn reserve_max(&self, o: &MapObjectObject) -> Result<f32, Fail> {
        if let Object::Number(v) = raw(self.s, o, "waterMaxAmount")? {
            return Ok(v as f32);
        }
        if let Some(v) = number(self.s, o, "waterMaxAmount")? {
            return Ok(v);
        }
        if let Object::Number(v) = raw(self.s, o, "waterAmount")? {
            return Ok(v as f32);
        }
        Ok(number(self.s, o, "waterAmount")?.unwrap_or(0.0))
    }
    /// IsoObject.FindWaterSourceOnSquare
    fn on_square(&mut self, at: At) -> Result<Option<Rc<dyn Userdata>>, Fail> {
        let all = with_tables(self.s, |g, t| {
            Ok(g.get_grid_square(at.0, at.1, at.2).map_or(Vec::new(), |q| {
                let is = |o: &IsoObject| {
                    matches!(o.kind, ObjectKind::IsoThumpable(_))
                        && !o.has_property(&t.sprites, F::solidfloor)
                        && !o
                            .save
                            .as_ref()
                            .is_some_and(|v| v.uses_external_water_source)
                };
                let all = q.objects.iter().enumerate();
                all.filter(|(_, o)| is(o)).map(|(i, _)| i).collect()
            }))
        })?;
        for i in all {
            if let Object::Userdata(o) = object_at(self.s, at, Some(i))? {
                if self.capacity(&o)? > 0.0 {
                    return Ok(Some(o));
                }
            }
        }
        Ok(None)
    }
    /// IsoObject.FindExternalWaterSource(x, y, z): of the nine squares above, the first source that holds something
    fn above(&mut self, (x, y, z): At) -> Result<Option<Rc<dyn Userdata>>, Fail> {
        let mut around = vec![(x, y, z + 1)];
        for dy in -1..=1 {
            for dx in -1..=1 {
                if (dx, dy) != (0, 0) {
                    around.push((x + dx, y + dy, z + 1));
                }
            }
        }
        let mut empty = None;
        for at in around {
            if let Some(o) = self.on_square(at)? {
                if self.has_fluid(&o)? {
                    return Ok(Some(o));
                }
                empty = empty.or(Some(o));
            }
        }
        Ok(empty)
    }
    /// IsoObject.FindExternalWaterSource() (`checkExternalFluidSource` keeps the last answer while it holds something;
    /// here it is looked for each time)
    fn source(&mut self, o: &MapObjectObject) -> Result<Option<Rc<dyn Userdata>>, Fail> {
        let grid = on(self.s, o, |_, o, _, t| {
            Ok(o.sprite.and_then(|r| {
                let g = t.sprites.grid(t.sprites.sprite(r).sprite_grid?);
                let at = (g.get_sprite_grid_pos_x(r), g.get_sprite_grid_pos_y(r));
                Some((at, g.get_width(), g.get_height()))
            }))
        })?;
        let Some(((px, py), w, h)) = grid else {
            return self.above(o.at);
        };
        for x in 0..w {
            for y in 0..h {
                let found = self.above((o.at.0 - px + x, o.at.1 - py + y, o.at.2))?;
                if found.is_some() {
                    return Ok(found);
                }
            }
        }
        Ok(None)
    }
    /// the external source an object uses; None for one that uses none
    fn piped(&mut self, o: &MapObjectObject) -> Result<Option<Rc<dyn Userdata>>, Fail> {
        if self.external(o)? {
            self.source(o)
        } else {
            Ok(None)
        }
    }
    /// IsoObject.getFluidAmount
    fn amount(&mut self, u: &Rc<dyn Userdata>) -> Result<f32, Fail> {
        let o = map_object(u)?;
        if on(self.s, o, |_, o, _, _| Ok(o.sprite.is_none()))? {
            return Ok(0.0);
        }
        if self.infinite(o)? {
            return Ok(10000.0);
        }
        if self.external(o)? {
            return self.source(o)?.map_or(Ok(0.0), |o| self.amount(&o));
        }
        if let Some((_, v)) = self.amount_in(u)? {
            if v > 0.0 {
                return Ok(v);
            }
        }
        if self.unmoved(o)? {
            return self.reserve(o);
        }
        Ok(0.0)
    }
    /// IsoObject.useFluid: what was taken. NOT PORTED: a sync of the container (multiplayer)
    fn use_up(&mut self, u: &Rc<dyn Userdata>, amount: f32) -> Result<f32, Fail> {
        let o = map_object(u)?;
        if on(self.s, o, |_, o, _, _| Ok(o.sprite.is_none()))? {
            return Ok(0.0);
        }
        if self.external(o)? {
            if self.infinite(o)? {
                return Ok(amount);
            }
            return self.source(o)?.map_or(Ok(0.0), |o| self.use_up(&o, amount));
        }
        if flag(self.s, o, F::water)? || self.infinite(o)? {
            return Ok(amount);
        }
        let old = self.amount(u)?;
        let used = amount.clamp(0.0, old.max(0.0));
        if used > 0.0 {
            if let Some((c, _)) = self.amount_in(u)?.filter(|c| c.1 > 0.0) {
                self.fc(&c, "removeFluid", &[Object::Number(f64::from(used))])?;
                let env = self.s.env()?;
                let args = [Object::Userdata(u.clone()), Object::Number(f64::from(old))];
                self.s
                    .events
                    .trigger_event("OnWaterAmountChange", &env, self.t, &args)
                    .map_err(Fail::Lua)?;
            } else if self.unmoved(o)? && self.reserve(o)? > 0.0 {
                let left = (self.reserve(o)? - used).clamp(0.0, self.reserve_max(o)?.max(0.0));
                let t = o.mod_data(self.s)?;
                if raw(self.s, o, "waterMaxAmount")?.is_nil() {
                    let current = f64::from(self.reserve(o)?);
                    KahluaTableImpl::rawset(
                        &t,
                        Object::str("waterMaxAmount"),
                        Object::Number(current),
                    );
                }
                KahluaTableImpl::rawset(
                    &t,
                    Object::str("waterAmount"),
                    Object::Number(left.into()),
                );
            }
        }
        Ok(used)
    }
    /// IsoObject.setReserveWaterAmount
    fn set_reserve(&self, o: &MapObjectObject, amount: f32) -> Result<(), Fail> {
        let t = o.mod_data(self.s)?;
        let set = |key: &str, v: f32| {
            KahluaTableImpl::rawset(&t, Object::str(key), Object::Number(v.into()));
        };
        if raw(self.s, o, "waterMaxAmount")?.is_nil() {
            set("waterMaxAmount", self.reserve(o)?);
        }
        set(
            "waterAmount",
            amount.clamp(0.0, self.reserve_max(o)?.max(0.0)),
        );
        Ok(())
    }
    fn water_changed(&mut self, u: &Rc<dyn Userdata>, old: f32) -> Result<(), Fail> {
        let env = self.s.env()?;
        let args = [Object::Userdata(u.clone()), Object::Number(old.into())];
        self.s
            .events
            .trigger_event("OnWaterAmountChange", &env, self.t, &args)
            .map(drop)
            .map_err(Fail::Lua)
    }
    /// zombie.iso.IsoObject.transferFluidTo: what went into `target`. NOT PORTED: the puddle on a floor (the session
    /// does not have the puddles of a square, as in `amount`)
    fn give(&mut self, u: &Rc<dyn Userdata>, target: &Object, amount: f32) -> Result<f32, Fail> {
        if target.is_nil() {
            return Ok(0.0);
        }
        let o = map_object(u)?;
        let avail = self.amount(u)?;
        let free = float_of(&self.fc(target, "getFreeCapacity", &[])?);
        let used = pz_math::clamp(amount, 0.0, java::math_min_f32(free, avail));
        let s = self.s;
        let add = |w: &mut Self, fluid: &str| {
            let args = [
                super::fluid_container::static_field(s, fluid),
                Object::Number(used.into()),
            ];
            w.fc(target, "addFluid", &args).map(|_| used)
        };
        if self.external(o)? {
            if self.infinite(o)? {
                return add(self, "Water");
            }
            let Some(from) = self.source(o)? else {
                return Ok(0.0);
            };
            if let Some((fc, v)) = self.amount_in(&from)? {
                if v > 0.0 && super::fluid_container::can_transfer(s, &fc, target)? {
                    // createSampleAndPurifyWater
                    let sample = super::fluid_container::purified_sample(s, &fc, used)?;
                    super::fluid_container::transfer(s, &sample, target, None, false)?;
                    let consumed = used - float_of(&self.fc(&sample, "getAmount", &[])?);
                    self.fc(&fc, "removeFluid", &[Object::Number(consumed.into())])?;
                    self.water_changed(u, avail)?;
                    return Ok(consumed);
                }
            }
            return self.give(&from, target, used);
        }
        if flag(s, o, F::water)? {
            return add(self, "TaintedWater");
        }
        if self.infinite(o)? {
            let kind = self.infinite_type(o)?;
            return add(self, kind);
        }
        if used > 0.0 {
            let fc = self.container(u)?;
            if !fc.is_nil() {
                super::fluid_container::transfer(s, &fc, target, Some(used), false)?;
                self.water_changed(u, avail)?;
            } else if self.unmoved(o)? && self.reserve(o)? > 0.0 {
                add(self, "Water")?;
                self.set_reserve(o, self.reserve(o)? - used)?;
            }
        }
        Ok(used)
    }
    /// zombie.iso.IsoObject.transferFluidFrom
    fn take(&mut self, u: &Rc<dyn Userdata>, from: &Object, amount: f32) -> Result<f32, Fail> {
        if from.is_nil() {
            return Ok(0.0);
        }
        let o = map_object(u)?;
        let avail = float_of(&self.fc(from, "getAmount", &[])?);
        let capacity = self.capacity(u)? - self.amount(u)?;
        let used = pz_math::clamp(amount, 0.0, java::math_min_f32(capacity, avail));
        if self.external(o)? {
            if self.infinite(o)? {
                self.fc(from, "removeFluid", &[Object::Number(used.into())])?;
                return Ok(used);
            }
            if let Some(source) = self.source(o)? {
                self.take(&source, from, used)?;
            }
            return Ok(0.0);
        }
        let old = self.amount(u)?;
        if used > 0.0 {
            let fc = self.container(u)?;
            if !fc.is_nil() {
                super::fluid_container::transfer(self.s, from, &fc, Some(used), false)?;
                self.water_changed(u, old)?;
            }
        }
        Ok(used)
    }
    /// IsoObject.getFluidCapacity
    fn capacity(&mut self, u: &Rc<dyn Userdata>) -> Result<f32, Fail> {
        let o = map_object(u)?;
        if on(self.s, o, |_, o, _, _| Ok(o.sprite.is_none()))? {
            return Ok(0.0);
        }
        if self.infinite(o)? {
            return Ok(10000.0);
        }
        if self.external(o)? {
            return self.source(o)?.map_or(Ok(0.0), |o| self.capacity(&o));
        }
        let c = self.container(u)?;
        if !c.is_nil() {
            let v = float_of(&self.fc(&c, "getCapacity", &[])?);
            if v > 0.0 {
                return Ok(v);
            }
        }
        if self.unmoved(o)? && self.reserve(o)? > 0.0 {
            return self.reserve_max(o);
        }
        Ok(0.0)
    }
    /// IsoObject.hasFluid
    fn has_fluid(&mut self, u: &Rc<dyn Userdata>) -> Result<bool, Fail> {
        Ok(self.amount(u)? > 0.0)
    }
    /// IsoObject.hasWater
    fn has_water(&mut self, u: &Rc<dyn Userdata>) -> Result<bool, Fail> {
        let o = map_object(u)?;
        if !self.has_fluid(u)? {
            return Ok(false);
        }
        if self.infinite(o)? {
            return Ok(true);
        }
        if self.external(o)? {
            return self.source(o)?.map_or(Ok(false), |o| self.has_water(&o));
        }
        if let Some((c, v)) = self.amount_in(u)? {
            if v > 0.0 {
                let water = self
                    .s
                    .field("zombie.entity.components.fluids.FluidCategory", "Water");
                return Ok(is_true(&self.fc(&c, "isAllCategory", &[water])?));
            }
        }
        if self.unmoved(o)? && self.reserve(o)? > 0.0 {
            return Ok(true);
        }
        flag(self.s, o, F::taintedWater)
    }
    /// IsoObject.isTaintedWater
    fn tainted(&mut self, u: &Rc<dyn Userdata>) -> Result<bool, Fail> {
        let o = map_object(u)?;
        if self.external(o)? {
            if self.infinite(o)? {
                return Ok(false);
            }
            let Some(from) = self.source(o)? else {
                return Ok(false);
            };
            if self.amount_in(&from)?.is_some_and(|c| c.1 > 0.0) {
                return Ok(false);
            }
            return self.tainted(&from);
        }
        if let Some((c, v)) = self.amount_in(u)? {
            if v > 0.0 && is_true(&self.fc(&c, "isTainted", &[])?) {
                return Ok(true);
            }
        }
        flag(self.s, o, F::taintedWater)
    }
    /// IsoObject.getInfiniteWaterType
    fn infinite_type(&self, o: &MapObjectObject) -> Result<&'static str, Fail> {
        let name = on(self.s, o, |_, o, _, t| {
            Ok(o.sprite.and_then(|r| t.sprites.sprite(r).name.clone()))
        })?;
        let clean = matches!(
            name.as_deref(),
            Some(
                "camping_01_16"
                    | "camping_01_64"
                    | "camping_01_65"
                    | "camping_01_66"
                    | "camping_01_67"
            )
        );
        Ok(if clean || self.unmoved(o)? {
            "Water"
        } else {
            "TaintedWater"
        })
    }
    /// what an external source with a fluid container gives is a purified sample
    fn unpurified(&mut self, from: &Rc<dyn Userdata>) -> Result<(), Fail> {
        if self.amount_in(from)?.is_some_and(|c| c.1 > 0.0) {
            return Err(not_ported("IsoObject.purifyExternalWaterSample"));
        }
        Ok(())
    }
    /// IsoObject.getPrimaryFluid
    fn primary(&mut self, u: &Rc<dyn Userdata>) -> Result<Object, Fail> {
        let o = map_object(u)?;
        if let Some(from) = self.piped(o)? {
            self.unpurified(&from)?;
            return self.primary(&from);
        }
        if self.infinite(o)? {
            return super::fluid_container::get_fluid(self.s, self.infinite_type(o)?);
        }
        let c = self.container(u)?;
        if !c.is_nil() && float_of(&self.fc(&c, "getCapacity", &[])?) > 0.0 {
            return self.fc(&c, "getPrimaryFluid", &[]);
        }
        if self.unmoved(o)? && self.reserve(o)? > 0.0 {
            return Ok(super::fluid_container::static_field(self.s, "Water"));
        }
        Ok(Object::Nil)
    }
    /// IsoObject.getFluidUiName
    fn ui_name(&mut self, u: &Rc<dyn Userdata>) -> Result<Object, Fail> {
        let o = map_object(u)?;
        if let Some(from) = self.piped(o)? {
            self.unpurified(&from)?;
            return self.ui_name(&from);
        }
        let fluid = if self.infinite(o)? {
            super::fluid_container::get_fluid(self.s, self.infinite_type(o)?)?
        } else {
            let c = self.container(u)?;
            if !c.is_nil() && float_of(&self.fc(&c, "getCapacity", &[])?) > 0.0 {
                return self.fc(&c, "getUiName", &[]);
            }
            if !(self.unmoved(o)? && self.reserve(o)? > 0.0) {
                let text = translator_get_text(self.s, "Fluid_Empty", &[])?;
                return Ok(Object::str(&text));
            }
            super::fluid_container::static_field(self.s, "Water")
        };
        call(self.s, self.t, FLUID, "getTranslatedName", &[fluid])
    }
    /// IsoObject.isFluidInputLocked
    fn input_locked(&mut self, u: &Rc<dyn Userdata>) -> Result<bool, Fail> {
        if let Some(from) = self.piped(map_object(u)?)? {
            return self.input_locked(&from);
        }
        let c = self.container(u)?;
        if c.is_nil() {
            return Ok(true);
        }
        Ok(is_true(&self.fc(&c, "isInputLocked", &[])?))
    }
    /// IsoObject.canTransferFluidTo
    fn can_give(&mut self, u: &Rc<dyn Userdata>, other: &Object) -> Result<bool, Fail> {
        let o = map_object(u)?;
        if let Some(from) = self.piped(o)? {
            if self.can_give(&from, other)? {
                return Ok(true);
            }
        }
        let c = self.container(u)?;
        if !c.is_nil() {
            return super::fluid_container::can_transfer(self.s, &c, other);
        }
        if !self.has_water(u)? {
            return Ok(false);
        }
        let name = if self.tainted(u)? {
            "TaintedWater"
        } else {
            "Water"
        };
        let fluid = super::fluid_container::static_field(self.s, name);
        if other.is_nil() {
            return Err(npe());
        }
        Ok(is_true(&self.fc(other, "canAddFluid", &[fluid])?))
    }
    /// IsoObject.canTransferFluidFrom
    fn can_take(&mut self, u: &Rc<dyn Userdata>, other: &Object) -> Result<bool, Fail> {
        if let Some(from) = self.piped(map_object(u)?)? {
            return self.can_take(&from, other);
        }
        let c = self.container(u)?;
        if c.is_nil() {
            return Ok(false);
        }
        super::fluid_container::can_transfer(self.s, other, &c)
    }
}

/// `GameTime.getWorldAgeDaysSinceBegin() < SandboxOptions.getWaterShutModifier()`
fn water_is_on(s: &Rc<JavaStatics>) -> Result<bool, Fail> {
    let mut hours = 0.0;
    super::exposed_game_time::with_game_time(s, |g| hours = g.get_world_age_hours());
    let o = s.state.sandbox_options.borrow().clone().ok_or_else(npe)?;
    let o = o.0.borrow();
    let int = |name: &str| o.get_int(name).ok_or_else(npe);
    let days = hours / 24.0 + f64::from((int("TimeSinceApo")? - 1) * 30);
    Ok(days < f64::from(int("WaterShutModifier")?))
}

/// A boolean, number or value of the receiver's water: `|water, receiver| ...`.
macro_rules! water {
    ($ret:ident, $f:expr) => {
        |s, t, cf, n| {
            want_args(n, true, 0)?;
            let u = receiver(cf)?;
            let f: fn(&mut Water, &Rc<dyn Userdata>) -> _ = $f;
            let v = f(&mut Water { s, t }, &u)?;
            $ret(cf, v)
        }
    };
}

/// A boolean of the receiver object: `|square, object, squares, tables| bool`.
macro_rules! is {
    ($f:expr) => {
        |s, _, cf, n| {
            want_args(n, true, 0)?;
            let u = receiver(cf)?;
            let b = on(s, map_object(&u)?, |q, o, g, t| {
                let f: fn(&IsoGridSquare, &IsoObject, &CellSquares, &ChunkTables) -> bool = $f;
                Ok(f(q, o, g, t))
            })?;
            ret_bool(cf, b)
        }
    };
}

/// The object at `found` as Lua's value, or null.
fn give(s: &Rc<JavaStatics>, cf: &FrameRef, found: Option<(At, usize)>) -> Ret {
    let v = match found {
        Some((at, i)) => object_at(s, at, Some(i))?,
        None => Object::Nil,
    };
    ret(cf, v)
}

/// zombie.iso.objects.IsoWindow.isTopOfSheetRopeHere(square, north)
fn rope_top(q: &IsoGridSquare, north: bool, g: &CellSquares) -> bool {
    let (own, other) = if north {
        (F::climbSheetTopN, F::climbSheetTopS)
    } else {
        (F::climbSheetTopW, F::climbSheetTopE)
    };
    let b = beyond((q.x, q.y, q.z), north);
    q.has(own)
        || g.get_grid_square(b.0, b.1, b.2)
            .is_some_and(|q| q.has(other))
}

pub(super) fn rope_here(q: &IsoGridSquare) -> bool {
    [
        F::climbSheetTopW,
        F::climbSheetTopN,
        F::climbSheetTopE,
        F::climbSheetTopS,
        F::climbSheetW,
        F::climbSheetN,
        F::climbSheetE,
        F::climbSheetS,
    ]
    .iter()
    .any(|f| q.has(*f))
}

/// zombie.iso.objects.IsoWindow.canClimbHere
pub(super) fn can_climb_here(q: &IsoGridSquare) -> bool {
    let stairs = [
        T::stairsBN,
        T::stairsMN,
        T::stairsTN,
        T::stairsBW,
        T::stairsMW,
        T::stairsTW,
    ];
    !q.has(F::solid) && !stairs.iter().any(|t| q.has_type(*t))
}

/// zombie.iso.objects.IsoWindow.countAddSheetRope(square, north). `getOrCreateGridSquare` would make a missing square:
/// an empty one, which is open air here.
fn count_ropes(q: &IsoGridSquare, north: bool, g: &CellSquares, t: &ChunkTables) -> i32 {
    if rope_top(q, north, g) {
        return 0;
    }
    let mut at = (q.x, q.y, q.z);
    if q.treat_as_solid_floor(&t.alias) {
        at = beyond(at, north);
        if let Some(q) = g.get_grid_square(at.0, at.1, at.2) {
            if q.treat_as_solid_floor(&t.alias) || rope_here(q) || !can_climb_here(q) {
                return 0;
            }
        }
    }
    let mut count = 1;
    loop {
        if let Some(q) = g.get_grid_square(at.0, at.1, at.2) {
            if !can_climb_here(q) {
                return 0;
            }
            if q.treat_as_solid_floor(&t.alias) {
                return count;
            }
        }
        // the chunk's lowest level: 0 without a basement, whose squares would be there below
        if at.2 <= 0 && g.get_grid_square(at.0, at.1, at.2 - 1).is_none() {
            return count;
        }
        at.2 -= 1;
        count += 1;
    }
}

/// zombie.iso.IsoObject.isNorthHoppable; the `north` of a window or a thumpable
pub(super) fn rope_north(o: &IsoObject, t: &ChunkTables) -> bool {
    match &o.kind {
        ObjectKind::IsoWindow(_) | ObjectKind::IsoThumpable(_) => north_of(o) == Some(true),
        ObjectKind::IsoWindowFrame { north } => *north,
        _ => o.has_property(&t.sprites, F::HoppableN),
    }
}

/// zombie.iso.objects.IsoThumpable.isHoppable
fn thumpable_hoppable(o: &IsoObject, t: &ChunkTables) -> bool {
    let ObjectKind::IsoThumpable(v) = &o.kind else {
        return false;
    };
    if v.is_door && !v.open {
        if let Some(r) = v.closed_sprite {
            let p = &t.sprites.sprite(r).properties;
            return p.has(F::HoppableN) || p.has(F::HoppableW);
        }
    }
    o.has_property(&t.sprites, F::HoppableN)
        || o.has_property(&t.sprites, F::HoppableW)
        || v.is_hoppable
}

/// zombie.iso.IsoObject.isGrave
fn is_grave(o: &IsoObject, t: &ChunkTables) -> bool {
    let Some(p) = o.sprite.map(|r| t.sprites.sprite(r)) else {
        return false;
    };
    p.properties
        .get(&t.alias, "CustomName")
        .is_some_and(|v| v.contains("Grave") || v.contains("grave"))
        || p.name.as_ref().is_some_and(|v| v.contains("cemetary"))
}

/// zombie.iso.IsoObject.isWindow
pub(super) fn is_window(o: &IsoObject, t: &ChunkTables) -> bool {
    o.has_property(&t.sprites, F::WindowN) || o.has_property(&t.sprites, F::WindowW)
}

/// zombie.iso.objects.IsoThumpable.canAddSheetRope
fn thumpable_rope(q: &IsoGridSquare, o: &IsoObject, t: &ChunkTables) -> bool {
    if !thumpable_hoppable(o, t) && !is_window(o, t) {
        return false;
    }
    if north_of(o) == Some(true) {
        !q.has(F::climbSheetTopN) && !q.has(F::climbSheetTopS)
    } else {
        !q.has(F::climbSheetTopW) && !q.has(F::climbSheetTopE)
    }
}

/// countAddSheetRope of the object's class. IsoWindow.canAddSheetRope also wants the window climbable (`open`).
fn ropes(q: &IsoGridSquare, o: &IsoObject, g: &CellSquares, t: &ChunkTables) -> i32 {
    if matches!(o.kind, ObjectKind::IsoThumpable(_)) && !thumpable_rope(q, o, t) {
        return 0;
    }
    count_ropes(q, rope_north(o, t), g, t)
}

/// zombie.iso.objects.IsoWindow.canClimbThroughHelper(chr, sq, oppositeSq, north) for a single player
fn climb_helper(s: &JavaStatics, p: &IsoPlayerObject, at: At, north: bool) -> Result<bool, Fail> {
    climb_between(s, p, at, beyond(at, north), north)
}

pub(super) fn climb_between(
    s: &JavaStatics,
    p: &IsoPlayerObject,
    at: At,
    opposite: At,
    north: bool,
) -> Result<bool, Fail> {
    let (x, y) = {
        let p = p.player.borrow();
        (p.character.moving.x, p.character.moving.y)
    };
    let (mut test, mut dx, mut dy) = (at, 0.5f32, 0.5f32);
    if north {
        if y >= at.1 as f32 {
            test = opposite;
            dy = 0.7;
        } else {
            dy = 0.3;
        }
    } else if x >= at.0 as f32 {
        test = opposite;
        dx = 0.7;
    } else {
        dx = 0.3;
    }
    with_tables(s, |g, t| {
        let Some(q) = g.get_grid_square(test.0, test.1, test.2) else {
            return Ok(false);
        };
        if q.has(F::solid) || q.has(F::water) {
            return Ok(false);
        }
        let below = g.get_grid_square(test.0, test.1, test.2 - 1);
        let stand = crate::zombie::pathfind::line_clear_collide_main::can_stand_at_old(
            g,
            &t.alias,
            test.0 as f32 + dx,
            test.1 as f32 + dy,
            test.2 as f32,
            19,
        )
        .map_err(|e| not_ported(&e))?;
        if !climb_down(test, g, t) && !below.is_some_and(IsoGridSquare::has_stairs) && !stand {
            return Ok(!q.treat_as_solid_floor(&t.alias));
        }
        Ok(true)
    })
}

/// zombie.characters.IsoGameCharacter.canClimbSheetRope: a rope from here up to its top
pub(super) fn climb_rope_up(s: &JavaStatics, (x, y, z): At) -> Result<bool, Fail> {
    with_tables(s, |g, t| {
        let mut at = z;
        while let Some(q) = g.get_grid_square(x, y, at) {
            if !rope_here(q) || !can_climb_here(q) {
                return Ok(false);
            }
            if q.treat_as_solid_floor(&t.alias) && at > z {
                return Ok(false);
            }
            let tops = [
                F::climbSheetTopN,
                F::climbSheetTopS,
                F::climbSheetTopW,
                F::climbSheetTopE,
            ];
            if tops.iter().any(|f| q.has(*f)) {
                return Ok(true);
            }
            at += 1;
        }
        Ok(false)
    })
}

/// zombie.characters.IsoGameCharacter.canClimbDownSheetRope
fn climb_down((x, y, z): At, g: &CellSquares, t: &ChunkTables) -> bool {
    let mut at = z;
    while let Some(q) = g.get_grid_square(x, y, at) {
        if !rope_here(q) || !can_climb_here(q) {
            return false;
        }
        if q.treat_as_solid_floor(&t.alias) {
            return at < z;
        }
        at -= 1;
    }
    false
}

/// `chr == null || canClimbThroughHelper(chr, ...)` for the character at argument 1
fn climbs(s: &JavaStatics, cf: &FrameRef, o: &MapObjectObject, north: bool) -> Result<bool, Fail> {
    match player_arg(cf, 1)? {
        Some(p) => climb_helper(s, as_player(&p)?, o.at, north),
        None => Ok(true),
    }
}

fn curtain_on(q: &IsoGridSquare, kind: T, t: &ChunkTables) -> Option<(At, usize)> {
    let i = q.objects.iter().position(|o| {
        o.special && matches!(o.kind, ObjectKind::IsoCurtain(_)) && o.get_type(&t.sprites) == kind
    })?;
    Some(((q.x, q.y, q.z), i))
}

/// The edge an object stands on (`getGridSquareEdgeFacingDirection`): true for NORTH_SOUTH.
fn edge_name(north: bool) -> &'static str {
    if north {
        "NORTH_SOUTH"
    } else {
        "EAST_WEST"
    }
}

/// The GridSquareEdgeFacingDirection at argument `i`: true for NORTH_SOUTH.
fn edge_arg(cf: &FrameRef, i: i32) -> Result<bool, Fail> {
    let o = cf.get(i);
    match &o {
        Object::Userdata(u) if u.class().name == EDGE => {
            let e = u.as_any().downcast_ref::<JavaEnum>().ok_or_else(npe)?;
            Ok(e.name == "NORTH_SOUTH")
        }
        _ => Err(type_error(EDGE, &o)),
    }
}

/// The square's window on that edge.
fn window_on(s: &Rc<JavaStatics>, cf: &FrameRef, at: At, north: bool) -> Ret {
    let i = with_tables(s, |g, _| {
        let q = g.get_grid_square(at.0, at.1, at.2);
        Ok(q.and_then(|q| q.get_window(north)))
    })?;
    give(s, cf, i.map(|i| (at, i)))
}

/// zombie.iso.IsoGridSquare.getWindow(GridSquareEdgeFacingDirection)
pub(super) fn window_of_edge(s: &Rc<JavaStatics>, cf: &FrameRef) -> Ret {
    window_on(s, cf, square_xyz(cf)?, edge_arg(cf, 1)?)
}

/// zombie.iso.objects.IsoWorldInventoryObject.getScreenPosX and getScreenPosY. The sprite's texture is the item's own
/// (NOT PORTED: `isUseWorldItem`).
fn screen_pos(
    s: &Rc<JavaStatics>,
    t: &mut KahluaThread,
    cf: &FrameRef,
    n: i32,
) -> Result<(f32, f32), Fail> {
    use crate::zombie::inventory::item_picker_roll::script_float;
    want_args(n, true, 1)?;
    let u = receiver(cf)?;
    let m = map_object(&u)?;
    let (x, y, z) = on(s, m, |_, o, _, _| match o.save.as_ref().map(|v| &v.class) {
        Some(ClassSave::WorldInventory(w)) => Ok((
            m.at.0 as f32 + w.xoff,
            m.at.1 as f32 + w.yoff,
            m.at.2 as f32 + w.zoff,
        )),
        _ => Err(npe()),
    })?;
    let class = u.class().name;
    let mut dy = 0.0;
    if let Object::Userdata(item) = call(s, t, class, "getItem", &[Object::Userdata(u.clone())])? {
        let scale = super::container_items::with_script_and_all(s, &item, |_, i, _| {
            script_float(i, "scaleWorldIcon")
        })?;
        let class = item.class().name;
        let tex = call(s, t, class, "getTexture", &[Object::Userdata(item)])?;
        if !tex.is_nil() {
            let h = call(
                s,
                t,
                "zombie.core.textures.Texture",
                "getHeightOrig",
                &[tex],
            )?;
            dy = float_of(&h) * scale * 1.0f32 / 4.0f32;
        }
    }
    let c = s.state.camera.borrow().clone().ok_or_else(npe)?;
    Ok((
        c.iso_to_screen_x(x, y),
        c.iso_to_screen_y(x, y, z) - dy / c.zoom,
    ))
}

/// IsoObject.getFluidAmount, for the machines
pub(super) fn water_amount(
    s: &Rc<JavaStatics>,
    t: &mut KahluaThread,
    u: &Rc<dyn Userdata>,
) -> Result<f32, Fail> {
    Water { s, t }.amount(u)
}

/// IsoObject.useFluid, for the machines
pub(super) fn use_fluid(
    s: &Rc<JavaStatics>,
    t: &mut KahluaThread,
    u: &Rc<dyn Userdata>,
    amount: f32,
) -> Result<f32, Fail> {
    Water { s, t }.use_up(u, amount)
}

/// Methods of the map's objects by their class.
pub(super) fn object_method(class: &str, name: &str) -> Option<Imp> {
    if let Some(f) = super::crafting::map_object_method(name) {
        return Some(f);
    }
    let class = class.strip_prefix("zombie.iso.objects.").unwrap_or("");
    Some(match (class, name) {
        (_, "hasFluid") => water!(ret_bool, |w, o| w.has_fluid(o)),
        (_, "hasWater") => water!(ret_bool, |w, o| w.has_water(o)),
        (_, "isTaintedWater") => water!(ret_bool, |w, o| w.tainted(o)),
        (_, "isFluidInputLocked") => water!(ret_bool, |w, o| w.input_locked(o)),
        (_, "getFluidAmount") => water!(ret_float, |w, o| w.amount(o)),
        (_, "getFluidCapacity") => water!(ret_float, |w, o| w.capacity(o)),
        (_, "getPrimaryFluid") => water!(ret, |w, o| w.primary(o)),
        (_, "getFluidUiName") => water!(ret, |w, o| w.ui_name(o)),
        (_, "getUsesExternalWaterSource") => {
            water!(ret_bool, |w, o| w.external(map_object(o)?))
        }
        (_, "useFluid") => |s, t, cf, n| {
            want_args(n, true, 1)?;
            let amount = super::exposed_methods::float_arg(cf, 1)?;
            let used = use_fluid(s, t, &receiver(cf)?, amount)?;
            ret_float(cf, used)
        },
        (_, "transferFluidTo") => |s, t, cf, n| {
            want_args(n, true, 2)?;
            let amount = super::exposed_methods::float_arg(cf, 2)?;
            let v = Water { s, t }.give(&receiver(cf)?, &cf.get(1), amount)?;
            ret_float(cf, v)
        },
        (_, "transferFluidFrom") => |s, t, cf, n| {
            want_args(n, true, 2)?;
            let amount = super::exposed_methods::float_arg(cf, 2)?;
            let v = Water { s, t }.take(&receiver(cf)?, &cf.get(1), amount)?;
            ret_float(cf, v)
        },
        // IsoObject.moveFluidToTemporaryContainer
        (_, "moveFluidToTemporaryContainer") => |s, t, cf, n| {
            want_args(n, true, 1)?;
            let u = receiver(cf)?;
            let amount = super::exposed_methods::float_arg(cf, 1)?;
            let mut w = Water { s, t };
            let amount = pz_math::clamp(amount, 0.0, w.amount(&u)?);
            let to = super::fluid_container::create_container(s, amount)?;
            w.give(&u, &to, amount)?;
            ret(cf, to)
        },
        // IsoObject.setUsesExternalWaterSource
        (_, "setUsesExternalWaterSource") => |s, _, cf, n| {
            want_args(n, true, 1)?;
            let b = super::exposed_methods::bool_arg(cf, 1)?;
            super::building::change(s, map_object(&receiver(cf)?)?, |o| {
                o.save.get_or_insert_default().uses_external_water_source = b;
                Ok(())
            })?;
            Ok(0)
        },
        // IsoObject.sendObjectChange: nothing to send in single player, the object is this one
        (_, "sendObjectChange") => |_, _, _, _| Ok(0),
        // IsoObject.transmitModData: nothing to send in single player
        (_, "transmitModData") => |_, _, _, _| Ok(0),
        (_, "FindExternalWaterSource") => water!(ret, |w, o| Ok::<_, Fail>(
            w.source(map_object(o)?)?
                .map_or(Object::Nil, Object::Userdata)
        )),
        (_, "canTransferFluidTo") => |s, t, cf, n| {
            want_args(n, true, 1)?;
            let b = Water { s, t }.can_give(&receiver(cf)?, &cf.get(1))?;
            ret_bool(cf, b)
        },
        (_, "canTransferFluidFrom") => |s, t, cf, n| {
            want_args(n, true, 1)?;
            let b = Water { s, t }.can_take(&receiver(cf)?, &cf.get(1))?;
            ret_bool(cf, b)
        },
        // GameEntity.hasComponent. A map object's components are those its chunk was saved with.
        (_, "hasComponent") => |s, _, cf, n| {
            want_args(n, true, 1)?;
            let id = component_id(cf, 1)?;
            let b = on(s, map_object(&receiver(cf)?)?, |_, o, _, _| {
                let all = o.save.as_ref().map_or(&[][..], |v| &v.components);
                Ok(all.iter().any(|(i, _)| Some(*i) == id))
            })?;
            ret_bool(cf, b)
        },
        // IsoObject.hasModData: `table != null && !table.isEmpty()`
        (_, "hasModData") => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let t = map_object(&receiver(cf)?)?.mod_data(s)?;
            let b = KahluaTableImpl::len(&t).map_err(Fail::Lua)? > 0
                || !KahluaTableImpl::iterate_snapshot(&t).is_empty();
            ret_bool(cf, b)
        },
        // IsoObject.getAttachedAnimSprite: null until the first overlay
        (_, "getAttachedAnimSprite" | "getChildSprites") => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let all = on(s, map_object(&receiver(cf)?)?, |_, o, _, _| {
                Ok(o.attached_anim_sprite.clone())
            })?;
            let v = all.map(|all| {
                let list = all.into_iter().map(|r| {
                    Object::Userdata(Rc::new(SpriteInstance(sprite_object(s, r, SPRITE))))
                });
                let l = ArrayListObject::default();
                *l.0.borrow_mut() = list.collect();
                Object::Userdata(Rc::new(l))
            });
            ret(cf, v.unwrap_or(Object::Nil))
        },
        // IsoObject.getProperty: `getProperties().get(_)`
        (_, "getProperty") => |s, _, cf, n| {
            want_args(n, true, 1)?;
            let Key::Name(name) = key_arg(cf, 1)? else {
                return Err(type_error("IsoPropertyType", &cf.get(1)));
            };
            let v = map_object(&receiver(cf)?)?.property(s, &name)?;
            ret_str(cf, v.as_deref())
        },
        // IsoObject.hasProperty(IsoFlagType), (IsoPropertyType), (String)
        (_, "hasProperty") => |s, _, cf, n| {
            want_args(n, true, 1)?;
            let k = key_arg(cf, 1)?;
            let b = on(s, map_object(&receiver(cf)?)?, |_, o, _, t| {
                Ok(match &k {
                    Key::Flag(f) => o.has_property(&t.sprites, *f),
                    Key::Name(name) => o.has_property_str(&t.sprites, &t.alias, name),
                })
            })?;
            ret_bool(cf, b)
        },
        // IsoObject.propertyEquals: the property's value, ignoring case
        (_, "propertyEquals") => |s, _, cf, n| {
            want_args(n, true, 2)?;
            let name = string_arg(cf, 1)?.ok_or_else(npe)?;
            let want = string_arg(cf, 2)?;
            let v = map_object(&receiver(cf)?)?.property(s, &name)?;
            let b = match (&v, &want) {
                (Some(a), Some(b)) => a.eq_ignore_ascii_case(b),
                (None, None) => true,
                _ => false,
            };
            ret_bool(cf, b)
        },
        // IsoObject.getSpriteName: `spriteName`, else the sprite's
        (_, "getSpriteName") => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let v = on(s, map_object(&receiver(cf)?)?, |_, o, _, t| {
                let own = o.save.as_ref().and_then(|v| v.sprite_name.clone());
                Ok(own.or_else(|| o.sprite.and_then(|r| t.sprites.sprite(r).name.clone())))
            })?;
            ret_str(cf, v.as_deref())
        },
        // IsoObject.getTextureName: the sprite's name
        (_, "getTextureName") => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let v = on(s, map_object(&receiver(cf)?)?, |_, o, _, t| {
                Ok(o.sprite.and_then(|r| t.sprites.sprite(r).name.clone()))
            })?;
            ret_str(cf, v.as_deref())
        },
        // IsoObject.getTileName: the moveable's name, else the object's own
        (_, "getTileName") => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let u = receiver(cf)?;
            let o = map_object(&u)?;
            let v = match (o.property(s, "GroupName")?, o.property(s, "CustomName")?) {
                (_, None) => on(s, o, |_, o, _, _| {
                    let saved = o.save.as_ref().and_then(|v| v.name.clone());
                    Ok(saved.or_else(|| o.name.clone()))
                })?,
                (group, Some(name)) => {
                    let name = group.map_or(name.clone(), |g| format!("{g} {name}"));
                    Some(moveable_display_name(s, &name)?)
                }
            };
            ret_str(cf, v.as_deref())
        },
        // IsoObject.getTargetAlpha. PLACEHOLDER: 1 (the world scene fades the walls)
        (_, "getTargetAlpha") => |_, _, cf, _| {
            receiver(cf)?;
            ret_float(cf, 1.0)
        },
        // IsoObject.getPipedFuelAmount: -1 without a fuel pump
        (_, "getPipedFuelAmount") => |s, t, cf, n| {
            want_args(n, true, 0)?;
            let cx = &mut super::vehicles::Cx { s, t };
            let u = receiver(cf)?;
            let v = super::vehicles::extra::piped_fuel_amount(cx, map_object(&u)?)?;
            ret_int(cf, v)
        },
        (_, "setPipedFuelAmount") => |s, t, cf, n| {
            want_args(n, true, 1)?;
            let (u, units) = (receiver(cf)?, int_arg(cf, 1)?);
            let cx = &mut super::vehicles::Cx { s, t };
            super::vehicles::extra::set_piped_fuel_amount(cx, map_object(&u)?, units)?;
            Ok(0)
        },
        // IsoObject.getSpriteGridObjectsIncludingSelf(result)
        (_, "getSpriteGridObjectsIncludingSelf") => |s, _, cf, n| {
            want_args(n, true, 1)?;
            let u = receiver(cf)?;
            let result = cf.get(1);
            let list = match &result {
                Object::Userdata(l) => l.as_any().downcast_ref::<ArrayListObject>(),
                _ => None,
            };
            let list = list.ok_or_else(npe)?;
            let found = sprite_grid_objects(s, map_object(&u)?)?;
            let mut all = Vec::new();
            for (at, i) in found {
                all.push(object_at(s, at, Some(i))?);
            }
            *list.0.borrow_mut() = all;
            ret(cf, result)
        },
        // IsoObject.hasSpriteGrid: `getSpriteGrid() != null`
        (_, "hasSpriteGrid") => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let b = on(s, map_object(&receiver(cf)?)?, |_, o, _, t| {
                Ok(o.sprite
                    .and_then(|r| t.sprites.sprite(r).sprite_grid)
                    .is_some())
            })?;
            ret_bool(cf, b)
        },
        // IsoObject.getItemContainer: `container`
        (_, "getItemContainer") => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let c = map_object(&receiver(cf)?)?.containers(s)?.first().cloned();
            ret(cf, c.map_or(Object::Nil, |c| Object::Userdata(c)))
        },
        // IsoWorldInventoryObject.getCustomMenuOption: its item's
        ("IsoWorldInventoryObject", "getCustomMenuOption") => |s, t, cf, n| {
            want_args(n, true, 0)?;
            let u = receiver(cf)?;
            let v = match super::exposed_player::floor_item(s, map_object(&u)?)? {
                Some(i) => {
                    let class = i.class().name;
                    call(s, t, class, "getCustomMenuOption", &[Object::Userdata(i)])?
                }
                None => Object::Nil,
            };
            ret(cf, v)
        },
        // IsoWorldInventoryObject.removeFromWorld: out of the cell's process lists. The session finds what it processes
        // on the squares, so an object leaves those with removeFromSquare
        ("IsoWorldInventoryObject", "removeFromWorld") => |_, _, cf, n| {
            want_args(n, true, 0)?;
            receiver(cf)?;
            Ok(0)
        },
        // IsoWorldInventoryObject.removeFromSquare: the fluid goes back to the item, the object off its square
        ("IsoWorldInventoryObject", "removeFromSquare") => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let u = receiver(cf)?;
            let (x, y, z) = map_object(&u)?.at;
            let q = super::exposed_player::square_object(&s.state, x, y, z);
            super::floor_items::remove_floor_object(s, &q, &u)?;
            Ok(0)
        },
        ("IsoWorldInventoryObject", "getScreenPosX") => |s, t, cf, n| {
            let v = screen_pos(s, t, cf, n)?;
            ret_float(cf, v.0)
        },
        ("IsoWorldInventoryObject", "getScreenPosY") => |s, t, cf, n| {
            let v = screen_pos(s, t, cf, n)?;
            ret_float(cf, v.1)
        },
        ("IsoMannequin", "isFemale") => is!(|_, o, _, _| matches!(
            o.save.as_ref().map(|v| &v.class),
            Some(ClassSave::Mannequin(m)) if m.female
        )),
        (_, "isGrave") => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let b = on(s, map_object(&receiver(cf)?)?, |_, o, _, t| {
                Ok(is_grave(o, t))
            })?;
            ret_bool(cf, b)
        },
        (_, "getSpriteGrid") => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let r = on(s, map_object(&receiver(cf)?)?, |_, o, _, _| Ok(o.sprite))?;
            let v = r.map_or(Ok(Object::Nil), |r| sprite_grid(s, r))?;
            ret(cf, v)
        },
        // IsoObject.isObjectNoContainerOrEmpty. NOT PORTED: Component.isNoContainerOrEmpty (a workbench's items)
        (_, "isObjectNoContainerOrEmpty") => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let all = map_object(&receiver(cf)?)?.containers(s)?;
            let b = all.iter().all(|c| {
                let c = c.c.borrow();
                c.items.is_empty() && c.explored
            });
            ret_bool(cf, b)
        },
        (_, "getRenderYOffset") => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let v = on(s, map_object(&receiver(cf)?)?, |_, o, _, _| {
                Ok(o.render_y_offset)
            })?;
            ret_float(cf, v)
        },
        ("IsoThumpable", "isDismantable") => {
            is!(|_, o, _, _| matches!(&o.kind, ObjectKind::IsoThumpable(t) if t.dismantable))
        }
        ("IsoThumpable", "isDoorFrame") => {
            is!(|_, o, _, _| matches!(&o.kind, ObjectKind::IsoThumpable(t) if t.is_door_frame))
        }
        // IsoObject.isStump
        (_, "isStump") => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let v = map_object(&receiver(cf)?)?.property(s, "CustomName")?;
            let b = matches!(v.as_deref(), Some("Small Stump" | "Tree Stump" | "Stump"));
            ret_bool(cf, b)
        },
        // IsoObject.isFurnitureOccupied: another player sits on it; there is one player
        (_, "isFurnitureOccupied") => |_, _, cf, _| {
            receiver(cf)?;
            ret_bool(cf, false)
        },
        (_, "isUnplugged") => is!(|_, o, _, _| o.save.as_ref().is_some_and(|v| v.unplugged)),
        (_, "isOutside") => is!(|q, _, _, _| q.has(F::exterior)),
        ("IsoThumpable", "isWindowN") => is!(|_, o, _, t| o.has_property(&t.sprites, F::WindowN)),
        ("IsoThumpable", "isWindowW") => is!(|_, o, _, t| o.has_property(&t.sprites, F::WindowW)),
        (_, "isWindow") => is!(|_, o, _, t| is_window(o, t)),
        ("IsoThumpable", "isHoppable") => is!(|_, o, _, t| thumpable_hoppable(o, t)),
        (_, "isHoppable") => is!(|_, o, _, t| {
            o.has_property(&t.sprites, F::HoppableN) || o.has_property(&t.sprites, F::HoppableW)
        }),
        // IsoObject.hasGridPower: the square's
        (_, "hasGridPower") => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let b = grid_power(s, map_object(&receiver(cf)?)?.at)?;
            ret_bool(cf, b)
        },
        (_, "getKeyId") => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let v = on(s, map_object(&receiver(cf)?)?, |_, o, _, _| {
                Ok(match &o.kind {
                    ObjectKind::IsoThumpable(t) => t.key_id,
                    _ => o.save.as_ref().map_or(-1, |v| v.key_id),
                })
            })?;
            ret_int(cf, v)
        },
        ("IsoThumpable", "haveSheetRope") => is!(|q, o, _, t| !thumpable_rope(q, o, t)),
        (_, "haveSheetRope") => is!(|q, o, g, t| rope_top(q, rope_north(o, t), g)),
        ("IsoThumpable", "canAddSheetRope") => is!(|q, o, _, t| thumpable_rope(q, o, t)),
        // IsoWindow.canAddSheetRope: canClimbThrough(null) first
        ("IsoWindow", "canAddSheetRope") => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let u = receiver(cf)?;
            let m = map_object(&u)?;
            let b = on(s, m, |q, o, g, t| match &o.kind {
                ObjectKind::IsoWindow(w) => Ok((w.open || w.smashed || w.health <= 0)
                    && !is_barricaded(q, o, g)
                    && !super::world_click::is_invincible(q, o, m.index.get(), t)
                    && ropes(q, o, g, t) != 0),
                _ => Err(npe()),
            })?;
            ret_bool(cf, b)
        },
        ("IsoWindowFrame", "canAddSheetRope") => {
            is!(|q, o, g, t| !is_barricaded(q, o, g) && ropes(q, o, g, t) != 0)
        }
        (_, "canAddSheetRope") => is!(|q, o, g, t| ropes(q, o, g, t) != 0),
        (_, "countAddSheetRope") => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let v = on(s, map_object(&receiver(cf)?)?, |q, o, g, t| {
                Ok(ropes(q, o, g, t))
            })?;
            ret_int(cf, v)
        },
        ("IsoLightSwitch", "hasLightBulb") => is!(|_, o, _, _| matches!(
            o.save.as_ref().map(|v| &v.class),
            Some(ClassSave::LightSwitch(l)) if l.bulb_item.is_some()
        )),
        ("IsoLightSwitch", "getUseBattery") => is!(|_, o, _, _| matches!(
            o.save.as_ref().map(|v| &v.class),
            Some(ClassSave::LightSwitch(l)) if l.use_battery
        )),
        ("IsoLightSwitch", "getHasBattery") => is!(|_, o, _, _| matches!(
            o.save.as_ref().map(|v| &v.class),
            Some(ClassSave::LightSwitch(l)) if l.has_battery
        )),
        ("IsoLightSwitch", "getPower") => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let v = on(s, map_object(&receiver(cf)?)?, |_, o, _, _| {
                Ok(match o.save.as_ref().map(|v| &v.class) {
                    Some(ClassSave::LightSwitch(l)) => l.power,
                    _ => 0.0,
                })
            })?;
            ret_float(cf, v)
        },
        ("IsoLightSwitch", "getBulbItem") => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let v = on(s, map_object(&receiver(cf)?)?, |_, o, _, _| {
                Ok(match o.save.as_ref().map(|v| &v.class) {
                    Some(ClassSave::LightSwitch(l)) => l.bulb_item.clone(),
                    _ => None,
                })
            })?;
            ret_str(cf, v.as_deref())
        },
        ("IsoLightSwitch", "getCanBeModified") => is!(|_, o, _, _| matches!(
            o.save.as_ref().map(|v| &v.class),
            Some(ClassSave::LightSwitch(l)) if l.can_be_modified
        )),
        ("IsoStove", "isBroken") => is!(|_, o, _, _| matches!(
            o.save.as_ref().map(|v| &v.class),
            Some(ClassSave::Stove { broken: true, .. })
        )),
        ("IsoClothingDryer" | "IsoClothingWasher" | "IsoCombinationWasherDryer", "isActivated") => {
            is!(|_, o, _, _| match o.save.as_ref().map(|v| &v.class) {
                Some(ClassSave::Washer { activated, .. } | ClassSave::Dryer { activated }) =>
                    *activated,
                Some(ClassSave::WasherDryer {
                    dryer,
                    washer_activated,
                    dryer_activated,
                    ..
                }) =>
                    if *dryer {
                        *dryer_activated
                    } else {
                        *washer_activated
                    },
                _ => false,
            })
        }
        ("IsoCombinationWasherDryer", "isModeWasher") => is!(|_, o, _, _| !matches!(
            o.save.as_ref().map(|v| &v.class),
            Some(ClassSave::WasherDryer { dryer: true, .. })
        )),
        ("IsoCombinationWasherDryer", "isModeDryer") => is!(|_, o, _, _| matches!(
            o.save.as_ref().map(|v| &v.class),
            Some(ClassSave::WasherDryer { dryer: true, .. })
        )),
        ("IsoBarricade", "getNumPlanks") => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let v = on(s, map_object(&receiver(cf)?)?, |_, o, _, _| match &o.kind {
                ObjectKind::IsoBarricade(b) => Ok(b.num_planks() as i32),
                _ => Err(npe()),
            })?;
            ret_int(cf, v)
        },
        ("IsoBarricade", "isMetal") => is!(|_, o, _, _| {
            matches!(&o.kind, ObjectKind::IsoBarricade(b) if b.metal_health > 0)
        }),
        ("IsoBarricade", "isMetalBar") => is!(|_, o, _, _| {
            matches!(&o.kind, ObjectKind::IsoBarricade(b) if b.metal_bar_health > 0)
        }),
        // IsoBarricade.canAddPlank: `!isMetal() && getNumPlanks() < 4 && !isMetalBar()`
        ("IsoBarricade", "canAddPlank") => is!(|_, o, _, _| {
            matches!(&o.kind, ObjectKind::IsoBarricade(b) if b.is_wooden() && b.num_planks() < 4)
        }),
        ("IsoCurtain", "isCurtainOpen") => {
            is!(|_, o, _, _| matches!(&o.kind, ObjectKind::IsoCurtain(c) if c.open))
        }
        ("IsoCurtain", "getCurtainSprite") => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let r = on(s, map_object(&receiver(cf)?)?, |_, o, _, _| Ok(o.sprite))?;
            ret(cf, r.map_or(Object::Nil, |r| sprite_object(s, r, SPRITE)))
        },
        // IsoDoor.isCurtainOpen: `hasCurtain && curtainOpen`
        ("IsoDoor", "isCurtainOpen") => is!(|_, o, _, _| matches!(
            o.save.as_ref().map(|v| &v.class),
            Some(ClassSave::Door {
                has_curtain: true,
                curtain_open: true,
                ..
            })
        )),
        // IsoDoor.getCurtainSprite: initCurtainSprites' four
        ("IsoDoor", "getCurtainSprite") => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let name = on(s, map_object(&receiver(cf)?)?, |_, o, _, _| {
                let Some(ClassSave::Door {
                    has_curtain: true,
                    curtain_open,
                    ..
                }) = o.save.as_ref().map(|v| &v.class)
                else {
                    return Ok(None);
                };
                Ok(Some(match (north_of(o) == Some(true), curtain_open) {
                    (true, true) => "fixtures_windows_curtains_01_22",
                    (true, false) => "fixtures_windows_curtains_01_18",
                    (false, true) => "fixtures_windows_curtains_01_20",
                    (false, false) => "fixtures_windows_curtains_01_16",
                }))
            })?;
            let r = name
                .map(|v| super::exposed_sprites::with_sprites(s, |t| Ok(t.sprites.get_sprite(v))))
                .transpose()?;
            ret(cf, r.map_or(Object::Nil, |r| sprite_object(s, r, SPRITE)))
        },
        // IsoDoor.canAddCurtain: a glass door that does not slide
        ("IsoDoor", "canAddCurtain") => is!(|_, o, _, t| {
            let ObjectKind::IsoDoor(d) = &o.kind else {
                return false;
            };
            let sound = d.closed_sprite.and_then(|r| {
                let p = &t.sprites.sprite(r).properties;
                p.get(&t.alias, "DoorSound")
            });
            !o.has_property_str(&t.sprites, &t.alias, "GarageDoor")
                && !sound.is_some_and(|v| v.eq_ignore_ascii_case("SlidingGlassDoor"))
                && o.has_property_str(&t.sprites, &t.alias, "doorTrans")
        }),
        ("IsoThumpable", "canAddCurtain") => is!(|_, _, _, _| false),
        ("IsoDoor", "isBarricadeAllowed") => is!(|_, o, _, t| {
            o.sprite.is_some()
                && !o.has_property_str(&t.sprites, &t.alias, "DoubleDoor")
                && !o.has_property_str(&t.sprites, &t.alias, "GarageDoor")
        }),
        ("IsoWindow", "isBarricadeAllowed") => is!(|_, _, _, _| true),
        ("IsoWindowFrame", "isBarricadeAllowed") => {
            is!(|q, o, _, _| q.get_window(north_of(o) == Some(true)).is_none())
        }
        ("IsoThumpable", "isBarricadeAllowed") => {
            is!(|_, o, _, _| matches!(&o.kind, ObjectKind::IsoThumpable(t) if t.can_barricade))
        }
        ("IsoThumpable", "isLocked") => {
            is!(|_, o, _, _| matches!(&o.kind, ObjectKind::IsoThumpable(t) if t.locked))
        }
        ("IsoThumpable", "isLockedByKey") => {
            is!(|_, o, _, _| matches!(&o.kind, ObjectKind::IsoThumpable(t) if t.locked_by_key))
        }
        ("IsoThumpable", "isLockedByPadlock") => {
            is!(|_, o, _, _| matches!(&o.kind, ObjectKind::IsoThumpable(t) if t.locked_by_padlock))
        }
        ("IsoThumpable", "canBeLockByPadlock") => is!(|_, o, _, _| {
            matches!(&o.kind, ObjectKind::IsoThumpable(t) if t.can_be_lock_by_padlock)
        }),
        ("IsoThumpable", "getLockedByCode") => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let v = on(s, map_object(&receiver(cf)?)?, |_, o, _, _| match &o.kind {
                ObjectKind::IsoThumpable(t) => Ok(t.locked_by_code),
                _ => Err(npe()),
            })?;
            ret_int(cf, v)
        },
        // Lockable.isForceLocked: the sprite's `forceLocked`
        ("IsoDoor" | "IsoThumpable", "isForceLocked") => {
            is!(|_, o, _, t| o.has_property_str(&t.sprites, &t.alias, "forceLocked"))
        }
        ("IsoDoor" | "IsoThumpable", "isNotValidForForcing") => is!(|q, o, g, t| {
            let open = match &o.kind {
                ObjectKind::IsoDoor(d) => d.open,
                ObjectKind::IsoThumpable(v) => v.open,
                _ => true,
            };
            open || is_barricaded(q, o, g)
                || o.has_property_str(&t.sprites, &t.alias, "forceLocked")
        }),
        // IsoWindow.isNotValidForForcing: open, smashed, one that cannot open, or an invincible one
        ("IsoWindow", "isNotValidForForcing") => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let u = receiver(cf)?;
            let m = map_object(&u)?;
            let b = on(s, m, |q, o, g, t| {
                let ObjectKind::IsoWindow(w) = &o.kind else {
                    return Err(npe());
                };
                let opens = w.closed_sprite.is_some_and(|r| {
                    let p = &t.sprites.sprite(r).properties;
                    p.has_str(&t.alias, "OpenTileOffset")
                });
                Ok(w.open
                    || w.smashed
                    || is_barricaded(q, o, g)
                    || !opens
                    || super::world_click::is_invincible(q, o, m.index.get(), t))
            })?;
            ret_bool(cf, b)
        },
        // IsoWindow.canClimbThrough. A character closing the window from the other side is NOT PORTED.
        ("IsoWindow", "canClimbThrough") => |s, _, cf, n| {
            want_args(n, true, 1)?;
            let u = receiver(cf)?;
            let m = map_object(&u)?;
            let (north, open, shut) = on(s, m, |q, o, g, t| match &o.kind {
                ObjectKind::IsoWindow(w) => Ok((
                    w.north,
                    w.health <= 0 || w.smashed || w.open,
                    super::world_click::is_invincible(q, o, m.index.get(), t)
                        || is_barricaded(q, o, g),
                )),
                _ => Err(npe()),
            })?;
            let b = !shut && climbs(s, cf, m, north)? && open;
            ret_bool(cf, b)
        },
        // IsoWindowFrame.canClimbThrough: no barricade on it or on the window in it
        ("IsoWindowFrame", "canClimbThrough") => |s, _, cf, n| {
            want_args(n, true, 1)?;
            let u = receiver(cf)?;
            let m = map_object(&u)?;
            let (north, shut) = on(s, m, |q, o, g, _| {
                Ok((north_of(o).ok_or_else(npe)?, is_barricaded(q, o, g)))
            })?;
            let b = !shut && climbs(s, cf, m, north)?;
            ret_bool(cf, b)
        },
        ("IsoThumpable", "canClimbThrough") => |s, _, cf, n| {
            want_args(n, true, 1)?;
            let u = receiver(cf)?;
            let m = map_object(&u)?;
            let (north, can) = on(s, m, |q, o, g, t| {
                let north = north_of(o).ok_or_else(npe)?;
                Ok((north, is_window(o, t) && !is_barricaded(q, o, g)))
            })?;
            let b = can && climbs(s, cf, m, north)?;
            ret_bool(cf, b)
        },
        ("IsoDoor" | "IsoThumpable", "canClimbOver") => |s, _, cf, n| {
            want_args(n, true, 1)?;
            let u = receiver(cf)?;
            let m = map_object(&u)?;
            let (north, can) = on(s, m, |_, o, _, t| {
                let can = match &o.kind {
                    ObjectKind::IsoDoor(d) => super::exposed_doors::door_is_hoppable(d, t),
                    _ => thumpable_hoppable(o, t),
                };
                Ok((north_of(o).ok_or_else(npe)?, can))
            })?;
            let b = can && climbs(s, cf, m, north)?;
            ret_bool(cf, b)
        },
        ("IsoDoor", "couldBeOpen") => |s, _, cf, n| {
            want_args(n, true, 1)?;
            let u = receiver(cf)?;
            let m = map_object(&u)?;
            let p = player_arg(cf, 1)?.ok_or_else(npe)?;
            let p = as_player(&p)?;
            let (barricaded, obstructed, by_key, key) = on(s, m, |q, o, g, _| match &o.kind {
                ObjectKind::IsoDoor(d) => Ok((
                    is_barricaded(q, o, g),
                    is_obstructed(q),
                    d.locked_by_key,
                    d.key_id,
                )),
                _ => Err(npe()),
            })?;
            let b = if barricaded {
                false
            } else if super::exposed_doors::can_be_open_from_inside(s, m, p)? {
                true
            } else if (by_key || is_true(&raw(s, m, "CustomLock")?))
                && !super::container_items::player_has_key(s, p, key)?
            {
                false
            } else {
                !obstructed
            };
            ret_bool(cf, b)
        },
        ("IsoThumpable", "couldBeOpen") => |s, _, cf, n| {
            want_args(n, true, 1)?;
            let u = receiver(cf)?;
            let m = map_object(&u)?;
            let p = player_arg(cf, 1)?.ok_or_else(npe)?;
            let p = as_player(&p)?;
            let c = super::world_click::current(p).ok_or_else(npe)?;
            let (barricaded, obstructed, by_key, locked, key, outside) =
                on(s, m, |q, o, g, _| match &o.kind {
                    ObjectKind::IsoThumpable(t) => Ok((
                        is_barricaded(q, o, g),
                        is_obstructed(q),
                        t.locked_by_key,
                        t.locked && !t.open,
                        t.key_id,
                        g.get_grid_square(c.0, c.1, c.2)
                            .ok_or_else(npe)?
                            .has(F::exterior),
                    )),
                    _ => Err(npe()),
                })?;
            let keyless = by_key && outside && !super::container_items::player_has_key(s, p, key)?;
            let b = !barricaded && !keyless && !(locked && outside) && !obstructed;
            ret_bool(cf, b)
        },
        // the side and the opposite side's curtain (IsoThumpable), or the other way round (IsoWindowFrame)
        ("IsoThumpable" | "IsoWindowFrame", "HasCurtains") | ("IsoWindowFrame", "getCurtain") => {
            |s, _, cf, n| {
                want_args(n, true, 0)?;
                let found = on(s, map_object(&receiver(cf)?)?, |q, o, g, t| {
                    let north = north_of(o).ok_or_else(npe)?;
                    let (here, there) = if north {
                        (T::curtainN, T::curtainS)
                    } else {
                        (T::curtainW, T::curtainE)
                    };
                    let b = beyond((q.x, q.y, q.z), north);
                    let other = g
                        .get_grid_square(b.0, b.1, b.2)
                        .and_then(|q| curtain_on(q, there, t));
                    let own = curtain_on(q, here, t);
                    Ok(if matches!(o.kind, ObjectKind::IsoWindowFrame { .. }) {
                        own.or(other)
                    } else {
                        other.or(own)
                    })
                })?;
                give(s, cf, found)
            }
        }
        ("IsoWindowFrame", "hasWindow") => {
            is!(|q, o, _, _| q.get_window(north_of(o) == Some(true)).is_some())
        }
        ("IsoWindowFrame", "getWindow") => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let u = receiver(cf)?;
            let m = map_object(&u)?;
            let north = on(s, m, |_, o, _, _| north_of(o).ok_or_else(npe))?;
            window_on(s, cf, m.at, north)
        },
        (_, "getGridSquareEdgeFacingDirection") => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let north = on(s, map_object(&receiver(cf)?)?, |_, o, _, _| {
                north_of(o).ok_or_else(npe)
            })?;
            let v = s.field(EDGE, edge_name(north));
            ret(cf, v)
        },
        _ => return None,
    })
}

/// zombie.iso.IsoGridSquare.hasGridPower: `!isNoPower() && doesPowerGridExist()`
pub(super) fn grid_power(s: &JavaStatics, at: At) -> Result<bool, Fail> {
    let grid = s.state.world_grid.borrow().clone().ok_or_else(npe)?;
    if !grid.borrow().power_grid_exists {
        return Ok(false);
    }
    let room = with_tables(s, |g, _| {
        Ok(g.get_grid_square(at.0, at.1, at.2).and_then(room_index))
    })?;
    room.map_or(Ok(true), |r| with_room(s, r, |r| !r.no_power))
}

/// zombie.iso.IsoObject.getSpriteGridObjects(result, true)
pub(super) fn sprite_grid_objects(
    s: &JavaStatics,
    m: &MapObjectObject,
) -> Result<Vec<(At, usize)>, Fail> {
    on(s, m, |_, o, g, t| {
        let grid_of = |o: &IsoObject| o.sprite.and_then(|r| t.sprites.sprite(r).sprite_grid);
        let (Some(r), Some(own)) = (o.sprite, grid_of(o)) else {
            return Ok(vec![(m.at, m.index.get())]);
        };
        let grid = t.sprites.grid(own);
        let x0 = m.at.0 - grid.get_sprite_grid_pos_x(r);
        let y0 = m.at.1 - grid.get_sprite_grid_pos_y(r);
        let z0 = m.at.2 - grid.get_sprite_grid_pos_z(r);
        let mut found = Vec::new();
        for z in z0..z0 + grid.get_levels() {
            for y in y0..y0 + grid.get_height() {
                for x in x0..x0 + grid.get_width() {
                    let Some(q) = g.get_grid_square(x, y, z) else {
                        continue;
                    };
                    let all = q.objects.iter().enumerate();
                    let of_grid = all.filter(|(_, o)| grid_of(o) == Some(own));
                    found.extend(of_grid.map(|(i, _)| ((x, y, z), i)));
                }
            }
        }
        Ok(found)
    })
}

/// A zombie.iso.sprite.IsoSpriteGrid: one value each, its index among the sprites' grids
pub struct SpriteGridObject(GridRef);

const GRID: &str = "zombie.iso.sprite.IsoSpriteGrid";

impl Userdata for SpriteGridObject {
    fn class(&self) -> &'static JavaClass {
        class_named(GRID)
    }
    fn java_to_string(&self) -> String {
        format!("{GRID}@{:?}", self.0)
    }
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
}

/// zombie.iso.sprite.IsoSprite.getSpriteGrid
pub(super) fn sprite_grid(s: &JavaStatics, r: SpriteRef) -> Result<Object, Fail> {
    let i = with_sprites(s, |t| Ok(t.sprites.sprite(r).sprite_grid))?;
    Ok(i.map_or(Object::Nil, |i| {
        let mut all = s.state.sprite_grids.borrow_mut();
        let o = all.entry(i).or_insert_with(|| Rc::new(SpriteGridObject(i)));
        Object::Userdata(o.clone())
    }))
}

fn grid_method(name: &str) -> Option<Imp> {
    /// `f` of the receiver grid
    fn of<R>(
        s: &JavaStatics,
        cf: &FrameRef,
        f: impl FnOnce(&crate::zombie::iso::sprite::iso_sprite_grid::IsoSpriteGrid) -> R,
    ) -> Result<R, Fail> {
        let u = this::<SpriteGridObject>(cf)?;
        let g = u.as_any().downcast_ref::<SpriteGridObject>();
        let i = g.ok_or_else(npe)?.0;
        with_sprites(s, |t| Ok(f(t.sprites.grid(i))))
    }
    fn sprite(s: &Rc<JavaStatics>, cf: &FrameRef, r: Option<SpriteRef>) -> Ret {
        ret(cf, r.map_or(Object::Nil, |r| sprite_object(s, r, SPRITE)))
    }
    Some(match name {
        "getWidth" => |s, _, cf, _| {
            let v = of(s, cf, |g| g.get_width())?;
            ret_int(cf, v)
        },
        "getHeight" => |s, _, cf, _| {
            let v = of(s, cf, |g| g.get_height())?;
            ret_int(cf, v)
        },
        "getLevels" => |s, _, cf, _| {
            let v = of(s, cf, |g| g.get_levels())?;
            ret_int(cf, v)
        },
        "getSpriteCount" => |s, _, cf, _| {
            let v = of(s, cf, |g| g.get_sprite_count())?;
            ret_int(cf, v as i32)
        },
        "getAnchorSprite" => |s, _, cf, _| {
            let r = of(s, cf, |g| g.get_anchor_sprite())?;
            sprite(s, cf, r)
        },
        // IsoSpriteGrid.getSprite(x, y) and (x, y, z)
        "getSprite" => |s, _, cf, n| {
            let z = if n == 4 { int_arg(cf, 3)? } else { 0 };
            let (x, y) = (int_arg(cf, 1)?, int_arg(cf, 2)?);
            let r = of(s, cf, |g| g.get_sprite(x, y, z))?;
            sprite(s, cf, r)
        },
        "getSpriteGridPosX" | "getSpriteGridPosY" => {
            let x = name == "getSpriteGridPosX";
            if x {
                |s, _, cf, n| {
                    want_args(n, true, 1)?;
                    let r = super::exposed_sprites::sprite_ref(&cf.get(1))?;
                    let v = of(s, cf, |g| g.get_sprite_grid_pos_x(r))?;
                    ret_int(cf, v)
                }
            } else {
                |s, _, cf, n| {
                    want_args(n, true, 1)?;
                    let r = super::exposed_sprites::sprite_ref(&cf.get(1))?;
                    let v = of(s, cf, |g| g.get_sprite_grid_pos_y(r))?;
                    ret_int(cf, v)
                }
            }
        }
        _ => return None,
    })
}

/// zombie.iso.sprite.IsoSpriteInstance of an attached sprite: its parent sprite. The rest is NOT PORTED.
pub(super) struct SpriteInstance(pub(super) Object);

impl Userdata for SpriteInstance {
    fn class(&self) -> &'static JavaClass {
        class_named("zombie.iso.sprite.IsoSpriteInstance")
    }
    fn java_to_string(&self) -> String {
        format!(
            "zombie.iso.sprite.IsoSpriteInstance[{}]",
            self.0.java_to_string()
        )
    }
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
}

/// zombie.iso.IsoGridSquare.getEdgeElementTo: the element `find(square, north)` between the receiver square and the one
/// at argument 1.
fn element_to(
    s: &Rc<JavaStatics>,
    cf: &FrameRef,
    n: i32,
    find: fn(&IsoGridSquare, bool, &ChunkTables) -> Option<usize>,
) -> Ret {
    want_args(n, true, 1)?;
    if cf.get(1).is_nil() {
        return ret(cf, Object::Nil);
    }
    let (a, b) = (square_xyz(cf)?, xyz(&square_arg(cf, 1)?)?);
    if a == b {
        return ret(cf, Object::Nil);
    }
    let found = with_tables(s, |g, t| {
        let own = |at: At, north: bool| {
            let q = g.get_grid_square(at.0, at.1, at.2)?;
            find(q, north, t).map(|i| (at, i))
        };
        // the west and the north edge are the square's own, the east and the south one the next square's
        let west = |at: At| own(at, false);
        let east = |at: At| own((at.0 + 1, at.1, at.2), false);
        let north = |at: At| own(at, true);
        let south = |at: At| own((at.0, at.1 + 1, at.2), true);
        let mut r = None;
        if a.0 > b.0 {
            r = west(a).or_else(|| east(b));
        }
        if r.is_none() && a.0 < b.0 {
            r = west(b).or_else(|| east(a));
        }
        if r.is_none() && a.1 < b.1 {
            r = north(b).or_else(|| south(a));
        }
        if r.is_none() && a.1 > b.1 {
            r = north(a).or_else(|| south(b));
        }
        Ok(r)
    })?;
    give(s, cf, found)
}

/// `isWindowFrame(edge)`: `getWindowFrameDirection() == edge`, north first
pub(super) fn window_frame_edge(o: &IsoObject, north: bool, t: &ChunkTables) -> bool {
    let n = o.has_property(&t.sprites, F::WindowN);
    if north {
        n
    } else {
        !n && o.has_property(&t.sprites, F::WindowW)
    }
}

/// A boolean of the receiver square: `|square, tables| bool`.
macro_rules! square_is {
    ($f:expr) => {
        |s, _, cf, n| {
            want_args(n, true, 0)?;
            let (x, y, z) = square_xyz(cf)?;
            let b = with_tables(s, |g, t| {
                let f: fn(&IsoGridSquare, &ChunkTables) -> bool = $f;
                Ok(f(g.get_grid_square(x, y, z).ok_or_else(npe)?, t))
            })?;
            ret_bool(cf, b)
        }
    };
}

/// The first object of the receiver square that `f` accepts.
fn first(
    s: &Rc<JavaStatics>,
    cf: &FrameRef,
    n: i32,
    f: fn(&IsoObject, &ChunkTables) -> bool,
) -> Ret {
    want_args(n, true, 0)?;
    let at = square_xyz(cf)?;
    let i = with_tables(s, |g, t| {
        let q = g.get_grid_square(at.0, at.1, at.2).ok_or_else(npe)?;
        Ok(q.objects.iter().position(|o| f(o, t)))
    })?;
    give(s, cf, i.map(|i| (at, i)))
}

fn attached_name(q: &IsoGridSquare, t: &ChunkTables, names: &[&str]) -> bool {
    let all = q.objects.iter().flat_map(|o| &o.attached_anim_sprite);
    all.flatten().any(|r| {
        let name = t.sprites.sprite(*r).name.as_deref();
        name.is_some_and(|v| names.iter().any(|n| v.contains(n)))
    })
}

const LADDERS: [(D, &str); 4] = [
    (D::N, "ladderS"),
    (D::S, "ladderN"),
    (D::W, "ladderE"),
    (D::E, "ladderW"),
];

/// zombie.iso.IsoGridSquare.getLadder
fn ladder(q: &IsoGridSquare, t: &ChunkTables) -> Option<usize> {
    q.objects.iter().position(|o| {
        let is = |(_, p): &(D, &str)| o.has_property_str(&t.sprites, &t.alias, p);
        LADDERS.iter().any(is)
    })
}

/// `getLadder() != null` of a square
pub(super) fn ladder_near(s: &JavaStatics, (x, y, z): At) -> Result<bool, Fail> {
    with_tables(s, |g, t| {
        let q = g.get_grid_square(x, y, z);
        Ok(q.is_some_and(|q| ladder(q, t).is_some()))
    })
}

/// zombie.iso.IsoGridSquare.getLadderUnder: IsoDirections.values() in order
fn ladder_under(g: &CellSquares, (x, y, z): At, t: &ChunkTables) -> Option<(At, usize)> {
    (0..8).map(D::from_index).find_map(|d| {
        let next = (x + d.dx(), y + d.dy());
        g.get_grid_square(next.0, next.1, z)?;
        let at = (next.0, next.1, z - 1);
        let q = g.get_grid_square(at.0, at.1, at.2)?;
        let i = ladder(q, t)?;
        let (_, p) = LADDERS.iter().find(|(side, _)| *side == d)?;
        q.objects[i]
            .has_property_str(&t.sprites, &t.alias, p)
            .then_some((at, i))
    })
}

pub(super) fn square_method(name: &str) -> Option<Imp> {
    Some(match name {
        "getBuilding" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let v = building_at(s, Some(square_xyz(cf)?))?;
            ret(cf, v)
        },
        "hasGrave" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let at = square_xyz(cf)?;
            let b = with_tables(s, |g, t| {
                Ok(g.get_grid_square(at.0, at.1, at.2)
                    .is_some_and(|q| q.objects.iter().any(|o| is_grave(o, t))))
            })?;
            ret_bool(cf, b)
        },
        "getWindowTo" => |s, _, cf, n| element_to(s, cf, n, |q, north, _| q.get_window(north)),
        "getWindowFrameTo" => |s, _, cf, n| {
            element_to(s, cf, n, |q, north, _| {
                q.objects.iter().position(
                    |o| matches!(o.kind, ObjectKind::IsoWindowFrame { north: e } if e == north),
                )
            })
        },
        "getWindowThumpableTo" => |s, _, cf, n| {
            element_to(s, cf, n, |q, north, t| {
                q.objects.iter().position(|o| {
                    o.special
                        && matches!(&o.kind, ObjectKind::IsoThumpable(v) if v.north == north)
                        && is_window(o, t)
                })
            })
        },
        "getHoppableTo" => |s, _, cf, n| {
            element_to(s, cf, n, |q, north, t| {
                let hop = if north { F::HoppableN } else { F::HoppableW };
                q.objects
                    .iter()
                    .position(|o| o.has_property(&t.sprites, hop) || window_frame_edge(o, north, t))
            })
        },
        "getLadderUnder" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let at = square_xyz(cf)?;
            let found = with_tables(s, |g, t| Ok(ladder_under(g, at, t)))?;
            give(s, cf, found)
        },
        // IsoGridSquare.getNextNonItemObjectIndex: from that index, -1 without one
        "getNextNonItemObjectIndex" => |s, _, cf, n| {
            want_args(n, true, 1)?;
            let from = usize::try_from(int_arg(cf, 1)?).map_err(|_| npe())?;
            let (x, y, z) = square_xyz(cf)?;
            let i = with_tables(s, |g, _| {
                let q = g.get_grid_square(x, y, z).ok_or_else(npe)?;
                let mut all = q.objects.iter().enumerate().skip(from);
                Ok(all.find(|(_, o)| !matches!(o.kind, ObjectKind::IsoWorldInventoryObject)))
                    .map(|v| v.map_or(-1, |(i, _)| i as i32))
            })?;
            ret_int(cf, i)
        },
        "getOre" => |s, _, cf, n| {
            first(s, cf, n, |o, t| {
                let p = o.sprite.map(|r| &t.sprites.sprite(r).properties);
                let name = p.and_then(|p| p.get(&t.alias, "CustomName"));
                let ores = ["ironOre", "copperOre", "FlintBoulder", "LimestoneBoulder"];
                name.is_some_and(|v| ores.iter().any(|o| v.contains(o)))
            })
        },
        "getFloor" => {
            |s, _, cf, n| first(s, cf, n, |o, t| o.has_property(&t.sprites, F::solidfloor))
        }
        // The tracks of an animal are not in the session's squares: NOT PORTED, none.
        "getAnimalTrack" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            square_arg(cf, 0)?;
            ret(cf, Object::Nil)
        },
        // IsoGridSquare.getMovingObjects: the player and the animals. NOT PORTED: zombies and vehicles
        "getMovingObjects" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let at = square_xyz(cf)?;
            let l = ArrayListObject::default();
            for p in s.state.iso_players.borrow().iter().flatten() {
                let Object::Userdata(u) = p else { continue };
                let here = u.as_any().downcast_ref::<IsoPlayerObject>();
                if here.and_then(super::world_click::current) == Some(at) {
                    l.0.borrow_mut().push(p.clone());
                }
            }
            l.0.borrow_mut().extend(super::animals::on_square(s, at));
            ret(cf, Object::Userdata(Rc::new(l)))
        },
        // IsoGridSquare.getProperties: the union of its objects'
        "getProperties" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            let at = square_xyz(cf)?;
            ret(cf, Object::Userdata(Rc::new(SquareProperties(at))))
        },
        "hasProperty" => |s, _, cf, n| {
            want_args(n, true, 1)?;
            let k = key_arg(cf, 1)?;
            let b = square_has(s, square_xyz(cf)?, &k)?;
            ret_bool(cf, b)
        },
        "haveDoor" => square_is!(|q, _| {
            let is = |o: &IsoObject| matches!(o.kind, ObjectKind::IsoDoor(_));
            q.objects.iter().any(is)
        }),
        // IsoGridSquare.haveRoofFull: its own roof, else one on any level from 1 up in the column
        "haveRoofFull" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let at = square_xyz(cf)?;
            let found = with_tables(s, |g, _| {
                let q = g.get_grid_square(at.0, at.1, at.2).ok_or_else(npe)?;
                Ok(q.have_roof
                    || (1..=31).any(|z| {
                        g.get_grid_square(at.0, at.1, z)
                            .is_some_and(|q| q.have_roof)
                    }))
            })?;
            ret_bool(cf, found)
        },
        // IsoGridSquare.haveFire: an IsoFire. NOT PORTED: fires in the session's squares
        "haveFire" => square_is!(|_, _| false),
        "haveElectricity" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let b = super::object_power::have_electricity(s, square_xyz(cf)?)?;
            ret_bool(cf, b)
        },
        // IsoGridSquare.getGenerator: the first among its special objects
        "getGenerator" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let at = square_xyz(cf)?;
            let found = with_tables(s, |g, _| {
                let q = g.get_grid_square(at.0, at.1, at.2).ok_or_else(npe)?;
                let is = |o: &IsoObject| matches!(o.kind, ObjectKind::IsoGenerator);
                Ok(q.objects.iter().position(is))
            })?;
            let v = super::exposed_doors::object_at(s, at, found)?;
            ret(cf, v)
        },
        "hasGridPower" => |s, _, cf, n| {
            // NOT PORTED: hasGridPower(offset)
            want_args(n, true, 0)?;
            let b = grid_power(s, square_xyz(cf)?)?;
            ret_bool(cf, b)
        },
        "haveGraffiti" => square_is!(|q, t| attached_name(
            q,
            t,
            &[
                "overlay_graffiti",
                "overlay_messages",
                "constructedobjects_signs_01_4"
            ]
        )),
        "isInARoom" => square_is!(|q, _| room_index(q).is_some()),
        "getCurtain" => |s, _, cf, n| {
            want_args(n, true, 1)?;
            let o = cf.get(1);
            let want = match &o {
                Object::Userdata(u) => u.as_any().downcast_ref::<JavaEnum>().map(|e| e.name),
                _ => None,
            };
            let want = want.ok_or_else(|| type_error("IsoObjectType", &o))?;
            let at = square_xyz(cf)?;
            let i = with_tables(s, |g, t| {
                let q = g.get_grid_square(at.0, at.1, at.2).ok_or_else(npe)?;
                Ok(q.objects.iter().position(|o| {
                    o.special
                        && matches!(o.kind, ObjectKind::IsoCurtain(_))
                        && format!("{:?}", o.get_type(&t.sprites)) == want
                }))
            })?;
            give(s, cf, i.map(|i| (at, i)))
        },
        _ => return None,
    })
}

/// A square's PropertyContainer.
pub(super) struct SquareProperties(At);

impl Userdata for SquareProperties {
    fn class(&self) -> &'static JavaClass {
        class_named(super::exposed_sprites::PROPERTIES)
    }
    fn java_to_string(&self) -> String {
        format!("{}@{:?}", super::exposed_sprites::PROPERTIES, self.0)
    }
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
}

fn square_has(s: &JavaStatics, at: At, k: &Key) -> Result<bool, Fail> {
    with_tables(s, |g, t| {
        let q = g.get_grid_square(at.0, at.1, at.2).ok_or_else(npe)?;
        Ok(match k {
            Key::Flag(f) => q.has(*f),
            Key::Name(name) => q.properties.has_str(&t.alias, name),
        })
    })
}

/// PropertyContainer.has of a square's properties; None for a sprite's
pub(super) fn properties_has(
    s: &JavaStatics,
    cf: &FrameRef,
    k: &Key,
) -> Result<Option<bool>, Fail> {
    match cf.get(0) {
        Object::Userdata(u) => match u.as_any().downcast_ref::<SquareProperties>() {
            Some(p) => square_has(s, p.0, k).map(Some),
            None => Ok(None),
        },
        _ => Ok(None),
    }
}

/// PropertyContainer.get of a square's properties; None for a sprite's
pub(super) fn properties_get(
    s: &JavaStatics,
    cf: &FrameRef,
    name: &str,
) -> Result<Option<Option<String>>, Fail> {
    let Object::Userdata(u) = cf.get(0) else {
        return Ok(None);
    };
    let Some(p) = u.as_any().downcast_ref::<SquareProperties>() else {
        return Ok(None);
    };
    with_tables(s, |g, t| {
        let q = g.get_grid_square(p.0 .0, p.0 .1, p.0 .2).ok_or_else(npe)?;
        Ok(Some(q.properties.get(&t.alias, name).map(str::to_string)))
    })
}

fn building_method(class: &str, name: &str) -> Option<Imp> {
    macro_rules! of {
        ($cf:expr, $u:ident) => {
            this::<BuildingObject>($cf)?;
            let $u = this::<BuildingObject>($cf)?;
            let $u = $u
                .as_any()
                .downcast_ref::<BuildingObject>()
                .ok_or_else(npe)?;
        };
    }
    Some(match (class, name) {
        (BUILDING, "getDef") => |s, _, cf, n| {
            want_args(n, true, 0)?;
            of!(cf, b);
            ret(cf, building_part(s, b.index, b.key_id, BUILDING_DEF))
        },
        // IsoBuilding.forceAwake: everyone of its rectangle, on the floors 0 to 4
        (BUILDING, "forceAwake") => |s, _, cf, n| {
            want_args(n, true, 0)?;
            of!(cf, b);
            super::sleep::wake_in_building(s, b.index)?;
            Ok(0)
        },
        // IsoBuilding.isToxic / setToxic: the air a running generator fouls
        (BUILDING, "isToxic") => |s, _, cf, n| {
            want_args(n, true, 0)?;
            of!(cf, b);
            let v = s.state.generators.toxic.borrow().contains(&b.index);
            ret_bool(cf, v)
        },
        (BUILDING, "setToxic") => |s, _, cf, n| {
            want_args(n, true, 1)?;
            let v = super::exposed_methods::bool_arg(cf, 1)?;
            of!(cf, b);
            let mut all = s.state.generators.toxic.borrow_mut();
            if v {
                all.insert(b.index);
            } else {
                all.remove(&b.index);
            }
            Ok(0)
        },
        (BUILDING_DEF, "getKeyId") => |_, _, cf, n| {
            want_args(n, true, 0)?;
            of!(cf, b);
            ret_int(cf, b.key_id)
        },
        _ => return None,
    })
}

fn player_method(name: &str) -> Option<Imp> {
    Some(match name {
        // IsoMovingObject.getBuilding: the current square's room's
        "getBuilding" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let u = this::<IsoPlayerObject>(cf)?;
            let v = building_at(s, super::world_click::current(as_player(&u)?))?;
            ret(cf, v)
        },
        // IsoGameCharacter.canClimbSheetRope: a rope from here up to its top
        "canClimbSheetRope" => |s, _, cf, n| {
            want_args(n, true, 1)?;
            if cf.get(1).is_nil() {
                return ret_bool(cf, false);
            }
            let b = climb_rope_up(s, xyz(&square_arg(cf, 1)?)?)?;
            ret_bool(cf, b)
        },
        // IsoGameCharacter.getClimbLadder: the ladder of a square with a floor
        "getClimbLadder" => |s, _, cf, n| {
            want_args(n, true, 1)?;
            if cf.get(1).is_nil() {
                return ret(cf, Object::Nil);
            }
            let at = xyz(&square_arg(cf, 1)?)?;
            let found = with_tables(s, |g, t| {
                let q = g.get_grid_square(at.0, at.1, at.2).ok_or_else(npe)?;
                Ok(ladder(q, t).filter(|_| q.has(F::solidfloor)))
            })?;
            give(s, cf, found.map(|i| (at, i)))
        },
        // IsoGameCharacter.getClimbLadderDown: the ladder below an edge, with neither a floor nor a ladder above it
        "getClimbLadderDown" => |s, _, cf, n| {
            want_args(n, true, 1)?;
            if cf.get(1).is_nil() {
                return ret(cf, Object::Nil);
            }
            let at = xyz(&square_arg(cf, 1)?)?;
            let found = with_tables(s, |g, t| {
                Ok(ladder_under(g, at, t).filter(|((x, y, z), _)| {
                    g.get_grid_square(*x, *y, z + 1)
                        .is_none_or(|q| !q.has(F::solidfloor) && ladder(q, t).is_none())
                }))
            })?;
            give(s, cf, found)
        },
        // IsoPlayer.getHoursSurvived: `hoursSurvived`
        "getHoursSurvived" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            let u = this::<IsoPlayerObject>(cf)?;
            let hours = as_player(&u)?.player.borrow().hours_survived;
            ret(cf, Object::Number(hours))
        },
        // IsoGameCharacter.hasFullInventory: `inventory.isFull(this)`, no free capacity left
        "hasFullInventory" => |s, t, cf, n| {
            want_args(n, true, 0)?;
            let u = this::<IsoPlayerObject>(cf)?;
            let inventory = as_player(&u)?.inventory.clone();
            let class = "zombie.inventory.ItemContainer";
            let args = [Object::Userdata(inventory), Object::Userdata(u)];
            let v = call(s, t, class, "getFreeCapacity", &args)?;
            ret_bool(cf, float_of(&v) <= 0.0)
        },
        "isInARoom" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let u = this::<IsoPlayerObject>(cf)?;
            let at = super::world_click::current(as_player(&u)?);
            let b = with_tables(s, |g, _| {
                let q = at.and_then(|(x, y, z)| g.get_grid_square(x, y, z));
                Ok(q.and_then(room_index).is_some())
            })?;
            ret_bool(cf, b)
        },
        "isInvisible" => |_, _, cf, _| {
            this::<IsoPlayerObject>(cf)?;
            ret_bool(cf, false)
        },
        // the cheats are never on
        "isAnimal" | "isMovablesCheat" => |_, _, cf, _| {
            this::<IsoPlayerObject>(cf)?;
            ret_bool(cf, false)
        },
        // IsoGameCharacter.isOnFire. NOT PORTED: burning characters
        "isOnFire" => |_, _, cf, _| {
            this::<IsoPlayerObject>(cf)?;
            ret_bool(cf, false)
        },
        // IsoGameCharacter.getCardinalDirection
        "getCardinalDirection" => |s, t, cf, n| {
            want_args(n, true, 0)?;
            let me = cf.get(0);
            let v = call(
                s,
                t,
                "zombie.characters.IsoPlayer",
                "getForwardDirection",
                &[me],
            )?;
            let a = call(s, t, "zombie.iso.Vector2", "getDirection", &[v])?;
            let degrees = (180.0f32 / std::f32::consts::PI) * float_of(&a) + 180.0f32;
            let name = if degrees > 45.0 && degrees < 135.0 {
                "N"
            } else if (135.0..225.0).contains(&degrees) {
                "E"
            } else if (225.0..315.0).contains(&degrees) {
                "S"
            } else {
                "W"
            };
            let v = s.field("zombie.iso.IsoDirections", name);
            ret(cf, v)
        },
        "getLastHourSleeped" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            let u = this::<IsoPlayerObject>(cf)?;
            let v = as_player(&u)?.player.borrow().character.last_hour_sleeped;
            ret_int(cf, v)
        },
        "getSleepingTabletEffect" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            let u = this::<IsoPlayerObject>(cf)?;
            let v = as_player(&u)?
                .player
                .borrow()
                .character
                .sleeping_tablet_effect;
            ret_float(cf, v)
        },
        // getGrapplingTarget: only the menu's throw through a window asks (NOT PORTED); IsoPlayer.role is a server's
        "getGrapplingTarget" | "getRole" => |_, _, cf, _| {
            this::<IsoPlayerObject>(cf)?;
            ret(cf, Object::Nil)
        },
        _ => return None,
    })
}

/// `getVisual()` of an item, its `blood` or its `dirt`: the byte of a BloodBodyPartType
pub(super) fn part_byte(bytes: Option<&[i8; 18]>, part: usize) -> f32 {
    bytes.map_or(0.0, |b| f32::from(b[part] as u8) / 255.0f32)
}

/// The BloodBodyPartType at argument `i`; an index past the parts throws in the original.
pub(super) fn part_arg(cf: &FrameRef, i: i32) -> Result<usize, Fail> {
    let o = cf.get(i);
    match &o {
        Object::Userdata(u) if u.class().name == BLOOD_PART => {
            let e = u.as_any().downcast_ref::<JavaEnum>().ok_or_else(npe)?;
            usize::try_from(e.ordinal)
                .ok()
                .filter(|i| *i < 18)
                .ok_or_else(npe)
        }
        _ => Err(type_error(BLOOD_PART, &o)),
    }
}

pub(super) const BLOOD_PART: &str = "zombie.characterTextures.BloodBodyPartType";
/// The BloodBodyPartType constants but MAX, by index
pub(super) const BLOOD_PARTS: [&str; 18] = [
    "Hand_L",
    "Hand_R",
    "ForeArm_L",
    "ForeArm_R",
    "UpperArm_L",
    "UpperArm_R",
    "Torso_Upper",
    "Torso_Lower",
    "Head",
    "Neck",
    "Groin",
    "UpperLeg_L",
    "UpperLeg_R",
    "LowerLeg_L",
    "LowerLeg_R",
    "Foot_L",
    "Foot_R",
    "Back",
];

/// InventoryItem.hasBlood (`dirt` false) and hasDirt: over the parts its BloodLocation covers
fn stained(s: &Rc<JavaStatics>, cf: &FrameRef, dirt: bool) -> Result<bool, Fail> {
    use super::exposed_inventory_item::{blood_parts, item_arg};
    use crate::zombie::inventory::inventory_item::ItemKind;
    super::container_items::with_script_and_all(s, &item_arg(cf, 0)?, |i, script, _| {
        match (&i.kind, dirt) {
            (ItemKind::Weapon(w), false) => return Ok(w.blood_level > 0.0),
            (ItemKind::Clothing(..), _) | (ItemKind::Container(_), _) => {}
            _ => return Ok(false),
        }
        let parts = blood_parts(script)?.unwrap_or_default();
        let bytes = i.visual.as_ref().and_then(|v| {
            if dirt {
                v.dirt.as_ref()
            } else {
                v.blood.as_ref()
            }
        });
        Ok(parts.iter().any(|p| part_byte(bytes, *p) > 0.0))
    })?
}

/// InventoryItem.getBlood and getDirt of a part
fn stain_of(cf: &FrameRef, n: i32, dirt: bool) -> Ret {
    want_args(n, true, 1)?;
    let part = part_arg(cf, 1)?;
    let u = super::exposed_inventory_item::item_arg(cf, 0)?;
    let v = super::item_place::read_item(&u, |i| {
        let bytes = i.visual.as_ref().and_then(|v| {
            if dirt {
                v.dirt.as_ref()
            } else {
                v.blood.as_ref()
            }
        });
        Ok(part_byte(bytes, part))
    })?;
    ret_float(cf, v)
}

fn item_method(name: &str) -> Option<Imp> {
    use super::container_items::with_script_and_all;
    use super::exposed_inventory_item::item_arg;
    use crate::zombie::inventory::item_picker_roll::script_bool;
    Some(match name {
        "getIcon" => |s, t, cf, n| {
            want_args(n, true, 0)?;
            let u = item_arg(cf, 0)?;
            let class = u.class().name;
            let v = call(s, t, class, "getTexture", &[Object::Userdata(u)])?;
            ret(cf, v)
        },
        // InventoryItem.canStoreWater: `hasComponent(ComponentType.FluidContainer)`
        "canStoreWater" => |s, t, cf, n| {
            want_args(n, true, 0)?;
            let u = item_arg(cf, 0)?;
            let class = u.class().name;
            let v = call(s, t, class, "getFluidContainer", &[Object::Userdata(u)])?;
            ret_bool(cf, !v.is_nil())
        },
        "isFishingLure" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let u = item_arg(cf, 0)?;
            let b = with_script_and_all(s, &u, |_, i, _| script_bool(i, "fishingLure"))?;
            ret_bool(cf, b)
        },
        "hasBlood" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let b = stained(s, cf, false)?;
            ret_bool(cf, b)
        },
        "hasDirt" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let b = stained(s, cf, true)?;
            ret_bool(cf, b)
        },
        "getBlood" => |_, _, cf, n| stain_of(cf, n, false),
        "getDirt" => |_, _, cf, n| stain_of(cf, n, true),
        "getBloodLevelAdjustedHigh" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let v = with_script_and_all(s, &item_arg(cf, 0)?, |i, _, _| {
                let v = super::transfer::blood_level(i)?;
                let cloth = matches!(
                    i.kind,
                    crate::zombie::inventory::inventory_item::ItemKind::Clothing(..)
                );
                Ok::<_, Fail>(if cloth { v } else { v * 100.0f32 })
            })??;
            ret_float(cf, v)
        },
        _ => return None,
    })
}

/// The receiver of an ItemContainer method
fn container(cf: &FrameRef) -> Result<Rc<dyn Userdata>, Fail> {
    match cf.get(0) {
        Object::Userdata(u) => Ok(u),
        _ => Err(npe()),
    }
}

fn container_method(name: &str) -> Option<Imp> {
    const CLASS: &str = "zombie.inventory.ItemContainer";
    /// `type` of the receiver
    fn kind(s: &Rc<JavaStatics>, t: &mut KahluaThread, cf: &FrameRef) -> Result<String, Fail> {
        let v = call(s, t, CLASS, "getType", &[cf.get(0)])?;
        Ok(v.java_to_string())
    }
    Some(match name {
        "isStove" => |s, t, cf, n| {
            want_args(n, true, 0)?;
            let k = kind(s, t, cf)?;
            ret_bool(cf, matches!(&*k, "stove" | "toaster" | "coffeemaker"))
        },
        "isMicrowave" => |s, t, cf, n| {
            want_args(n, true, 0)?;
            let k = kind(s, t, cf)?;
            ret_bool(cf, k == "microwave")
        },
        // ItemContainer.getSquare: the outermost container's. NOT PORTED: a bag on the ground
        "getSquare" => |s, t, cf, n| {
            want_args(n, true, 0)?;
            let outer = call(s, t, CLASS, "getOutermostContainer", &[cf.get(0)])?;
            let v = call(s, t, CLASS, "getSourceGrid", &[outer])?;
            ret(cf, v)
        },
        // ItemContainer.getSoapList(result, includeLiquidSoap)
        "getSoapList" => |s, t, cf, n| {
            want_args(n, true, 2)?;
            let result = match cf.get(1) {
                Object::Nil => Object::Userdata(Rc::new(ArrayListObject::default())),
                o => o,
            };
            let Object::Userdata(l) = &result else {
                return Err(type_error("List", &result));
            };
            let l = l
                .as_any()
                .downcast_ref::<ArrayListObject>()
                .ok_or_else(npe)?;
            soaps(s, t, &container(cf)?, is_true(&cf.get(2)), l)?;
            ret(cf, result.clone())
        },
        _ => return None,
    })
}

/// zombie.inventory.ItemContainer.getSoapList: the soaps of a container and of the bags worn or held in it
fn soaps(
    s: &Rc<JavaStatics>,
    t: &mut KahluaThread,
    c: &Rc<dyn Userdata>,
    liquid: bool,
    result: &ArrayListObject,
) -> Result<(), Fail> {
    for item in super::item_place::values_of(c)? {
        let class = item.class().name;
        let me = Object::Userdata(item.clone());
        let full = super::item_place::read_item(&item, |i| Ok(i.full_type.clone()))?;
        if full == "Base.Soap2" {
            result.0.borrow_mut().push(me.clone());
        } else if liquid {
            let fc = call(s, t, class, "getFluidContainer", std::slice::from_ref(&me))?;
            if !fc.is_nil() {
                let cleaning = super::fluid_container::static_field(s, "CleaningLiquid");
                let ratio = call(s, t, FLUIDS, "getRatioForFluid", &[fc.clone(), cleaning])?;
                let amount = call(s, t, FLUIDS, "getAmount", &[fc])?;
                let globals = s.field("zombie.ZomboidGlobals", "cleanStainCleaningFluidAmount");
                if float_of(&ratio) >= 0.499f32 && float_of(&amount) >= float_of(&globals) {
                    result.0.borrow_mut().push(me.clone());
                }
            }
        }
        if class == "zombie.inventory.types.InventoryContainer"
            && is_true(&call(s, t, class, "isEquipped", std::slice::from_ref(&me))?)
        {
            if let Object::Userdata(bag) = call(s, t, class, "getInventory", &[me])? {
                soaps(s, t, &bag, liquid, result)?;
            }
        }
    }
    Ok(())
}

/// zombie.core.skinnedmodel.visual.HumanVisual.getBlood and getDirt of the player
fn body_stain(cf: &FrameRef, n: i32, dirt: bool) -> Ret {
    use super::exposed_creation::HumanVisualObject;
    want_args(n, true, 1)?;
    let part = part_arg(cf, 1)?;
    let u = this::<HumanVisualObject>(cf)?;
    let v = u.as_any().downcast_ref::<HumanVisualObject>();
    let owner = v.ok_or_else(npe)?.owner.clone();
    let p = as_player(&owner)?.player.borrow();
    let v = &p.character.visual;
    let bytes = if dirt { &v.dirt } else { &v.blood };
    ret_float(cf, part_byte(Some(bytes), part))
}

pub fn instance_method(class: &str, name: &str) -> Option<Imp> {
    match class {
        "zombie.iso.IsoGridSquare" => square_method(name),
        "zombie.characters.IsoPlayer" => player_method(name),
        BUILDING | BUILDING_DEF => building_method(class, name),
        "zombie.inventory.ItemContainer" => container_method(name),
        "zombie.inventory.InventoryItem" => item_method(name),
        "zombie.core.skinnedmodel.visual.HumanVisual" => Some(match name {
            "getBlood" => |_, _, cf, n| body_stain(cf, n, false),
            "getDirt" => |_, _, cf, n| body_stain(cf, n, true),
            _ => return None,
        }),
        // Enum.ordinal() under the class's own name
        GRID => grid_method(name),
        SPRITE if name == "getSpriteGrid" => Some(|s, _, cf, n| {
            want_args(n, true, 0)?;
            let v = sprite_grid(s, super::exposed_sprites::sprite_ref(&cf.get(0))?)?;
            ret(cf, v)
        }),
        BLOOD_PART | "zombie.iso.SpriteDetails.IsoObjectType" if name == "index" => {
            Some(|_, _, cf, n| {
                want_args(n, true, 0)?;
                let u = this::<JavaEnum>(cf)?;
                let e = u.as_any().downcast_ref::<JavaEnum>().ok_or_else(npe)?;
                ret_int(cf, e.ordinal)
            })
        }
        "zombie.core.textures.Texture" if name == "splitIcon" => Some(|s, _, cf, n| {
            use super::exposed_game::{texture_object, TextureObject};
            want_args(n, true, 0)?;
            let u = this::<TextureObject>(cf)?;
            let t = u.as_any().downcast_ref::<TextureObject>();
            let client = s.state.client.borrow().clone().ok_or_else(npe)?;
            let icon = client
                .textures
                .borrow_mut()
                .split_icon(&t.ok_or_else(npe)?.0);
            ret(cf, texture_object(s, &icon))
        }),
        // IsoDirections.Rot180
        "zombie.iso.IsoDirections" if name == "Rot180" => Some(|s, _, cf, n| {
            want_args(n, true, 0)?;
            let u = this::<JavaEnum>(cf)?;
            let e = u.as_any().downcast_ref::<JavaEnum>().ok_or_else(npe)?;
            let v = s.field(class_named("zombie.iso.IsoDirections").name, {
                let d = D::from_index(e.ordinal).rot180();
                &format!("{d:?}")
            });
            ret(cf, v)
        }),
        "zombie.iso.IsoObject" => object_method(class, name),
        _ if class.starts_with("zombie.iso.objects.") => object_method(class, name),
        _ if class.starts_with("zombie.inventory.types.") => item_method(name),
        _ => None,
    }
}

/// zombie.iso.areas.SafeHouse and DesignationZoneAnimal: a single player has neither (safe houses are a server's).
/// PLACEHOLDER: the animal zones, which the session does not load, are none.
pub fn static_method(class: &str, name: &str) -> Option<Imp> {
    Some(match (class, name) {
        // Translator.getMoveableDisplayName(String) and (IsoObject): null for an object without a CustomName
        ("zombie.core.Translator", "getMoveableDisplayName") => |s, _, cf, n| {
            want_args(n, false, 1)?;
            let name = match cf.get(0) {
                Object::Userdata(u) => {
                    let o = map_object(&u)?;
                    let own = o.property(s, "CustomName")?.filter(|v| !v.is_empty());
                    let Some(own) = own else {
                        return ret(cf, Object::Nil);
                    };
                    match o.property(s, "GroupName")?.filter(|v| !v.is_empty()) {
                        Some(group) => format!("{group} {own}"),
                        None => own,
                    }
                }
                _ => string_arg(cf, 0)?.ok_or_else(npe)?,
            };
            let v = moveable_display_name(s, &name)?;
            ret_str(cf, Some(&v))
        },
        // BloodBodyPartType.FromIndex: MAX outside
        (BLOOD_PART, "FromIndex") => |s, _, cf, n| {
            want_args(n, false, 1)?;
            let i = usize::try_from(int_arg(cf, 0)?).unwrap_or(usize::MAX);
            let v = s.field(BLOOD_PART, BLOOD_PARTS.get(i).copied().unwrap_or("MAX"));
            ret(cf, v)
        },
        ("zombie.iso.areas.SafeHouse", "getSafeHouse" | "canBeSafehouse")
        | ("zombie.iso.areas.DesignationZoneAnimal", "getZone") => {
            |_, _, cf, _| ret(cf, Object::Nil)
        }
        ("zombie.iso.areas.SafeHouse", "isSafehouseAllowInteract" | "isSafehouseAllowLoot") => {
            |_, _, cf, _| ret_bool(cf, true)
        }
        ("zombie.iso.areas.SafeHouse", "isSafehouseAllowClaimWar") => {
            |_, _, cf, _| ret_bool(cf, false)
        }
        _ => return None,
    })
}
