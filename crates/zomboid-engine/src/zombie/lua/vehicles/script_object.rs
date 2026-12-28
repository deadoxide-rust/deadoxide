//! zombie.scripting.objects.VehicleScript and its nested classes (Area, Part, Passenger, Position, Wheel, Model,
//! PhysicsShape) as Lua reads them. NOT PORTED: the setters of the vehicle editor.
use std::cell::RefCell;
use std::rc::Rc;

use crate::org::joml::vector3f::Vector3f;
use crate::se::krka::kahlua::vm::coroutine::FrameRef;
use crate::se::krka::kahlua::vm::object::{JavaClass, Userdata};
use crate::zombie::lua::exposed_client::Vector3fObject;
use crate::zombie::lua::exposed_methods::{
    int_arg, npe, ret_bool, ret_float, ret_int, ret_opt, ret_str, string_arg, this, want_args,
};
use crate::zombie::lua::exposer::{class_named, Fail, Imp, Ret};
use crate::zombie::scripting::objects::vehicle_script::{Part, Passenger, VehicleScript};

/// A VehicleScript as a Lua value.
pub struct ScriptObject(pub Rc<VehicleScript>);

impl ScriptObject {
    pub fn new(script: Rc<VehicleScript>) -> Rc<Self> {
        Rc::new(ScriptObject(script))
    }
}

/// Which nested object of a script
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PieceAt {
    Area(usize),
    Part(usize),
    Passenger(usize),
    Position(usize, usize),
    Wheel(usize),
    Model(usize),
    PartModel(usize, usize),
    Shape(usize),
}

pub struct ScriptPiece {
    pub script: Rc<VehicleScript>,
    pub at: PieceAt,
}

impl Userdata for ScriptObject {
    fn class(&self) -> &'static JavaClass {
        class_named("zombie.scripting.objects.VehicleScript")
    }
    fn java_to_string(&self) -> String {
        super::java_name("zombie.scripting.objects.VehicleScript", &*self.0)
    }
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
}

impl Userdata for ScriptPiece {
    fn class(&self) -> &'static JavaClass {
        class_named(match self.at {
            PieceAt::Area(_) => "zombie.scripting.objects.VehicleScript$Area",
            PieceAt::Part(_) => "zombie.scripting.objects.VehicleScript$Part",
            PieceAt::Passenger(_) => "zombie.scripting.objects.VehicleScript$Passenger",
            PieceAt::Position(..) => "zombie.scripting.objects.VehicleScript$Position",
            PieceAt::Wheel(_) => "zombie.scripting.objects.VehicleScript$Wheel",
            PieceAt::Model(_) | PieceAt::PartModel(..) => {
                "zombie.scripting.objects.VehicleScript$Model"
            }
            PieceAt::Shape(_) => "zombie.scripting.objects.VehicleScript$PhysicsShape",
        })
    }
    fn java_to_string(&self) -> String {
        super::java_name(self.class().name, self)
    }
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
}

impl ScriptPiece {
    fn part(&self) -> Option<&Part> {
        match self.at {
            PieceAt::Part(i) => self.script.parts.get(i),
            _ => None,
        }
    }
    fn passenger(&self) -> Option<&Passenger> {
        match self.at {
            PieceAt::Passenger(i) => self.script.passengers.get(i),
            _ => None,
        }
    }
    /// `offset` of a position, wheel, model or shape
    pub fn offset(&self) -> Option<Vector3f> {
        let s = &self.script;
        match self.at {
            PieceAt::Position(p, i) => Some(s.passengers.get(p)?.positions.get(i)?.offset),
            PieceAt::Wheel(i) => Some(s.wheels.get(i)?.offset),
            PieceAt::Model(i) => Some(s.models.get(i)?.offset),
            PieceAt::PartModel(p, i) => Some(s.parts.get(p)?.models.as_ref()?.get(i)?.offset),
            PieceAt::Shape(i) => Some(s.physics_shapes.get(i)?.offset),
            _ => None,
        }
    }
    fn rotate(&self) -> Option<Vector3f> {
        let s = &self.script;
        match self.at {
            PieceAt::Position(p, i) => Some(s.passengers.get(p)?.positions.get(i)?.rotate),
            PieceAt::Model(i) => Some(s.models.get(i)?.rotate),
            PieceAt::PartModel(p, i) => Some(s.parts.get(p)?.models.as_ref()?.get(i)?.rotate),
            PieceAt::Shape(i) => Some(s.physics_shapes.get(i)?.rotate),
            _ => None,
        }
    }
    fn id(&self) -> Option<String> {
        let s = &self.script;
        match self.at {
            PieceAt::Area(i) => s.areas.get(i)?.id.clone(),
            PieceAt::Part(i) => s.parts.get(i)?.id.clone(),
            PieceAt::Passenger(i) => s.passengers.get(i)?.id.clone(),
            PieceAt::Position(p, i) => s.passengers.get(p)?.positions.get(i)?.id.clone(),
            PieceAt::Wheel(i) => s.wheels.get(i)?.id.clone(),
            PieceAt::Model(i) => s.models.get(i)?.id.clone(),
            PieceAt::PartModel(p, i) => s.parts.get(p)?.models.as_ref()?.get(i)?.id.clone(),
            PieceAt::Shape(_) => None,
        }
    }
}

fn piece(cf: &FrameRef, s: &Rc<VehicleScript>, at: Option<PieceAt>) -> Ret {
    let o = at.map(|at| {
        Rc::new(ScriptPiece {
            script: s.clone(),
            at,
        })
    });
    ret_opt(cf, o)
}
fn vector(cf: &FrameRef, v: Vector3f) -> Ret {
    ret_opt(cf, Some(Rc::new(Vector3fObject(RefCell::new(v)))))
}
/// List.get(index): out of the list is an IndexOutOfBoundsException
fn index(cf: &FrameRef, len: usize) -> Result<usize, Fail> {
    let i = int_arg(cf, 1)?;
    if i < 0 || i as usize >= len {
        return Err(npe());
    }
    Ok(i as usize)
}

macro_rules! s {
    ($count:literal, |$s:ident, $cf:ident| $e:expr) => {{
        let f: Imp = |_, _, $cf, n| {
            want_args(n, true, $count)?;
            let u = this::<ScriptObject>($cf)?;
            let $s = &u.as_any().downcast_ref::<ScriptObject>().ok_or_else(npe)?.0;
            $e
        };
        f
    }};
}
macro_rules! p {
    ($count:literal, |$p:ident, $cf:ident| $e:expr) => {{
        let f: Imp = |_, _, $cf, n| {
            want_args(n, true, $count)?;
            let u = this::<ScriptPiece>($cf)?;
            let $p = u.as_any().downcast_ref::<ScriptPiece>().ok_or_else(npe)?;
            $e
        };
        f
    }};
}

fn script_method(name: &str) -> Option<Imp> {
    Some(match name {
        "getName" => s!(0, |s, cf| ret_str(cf, s.name.as_deref())),
        "getFullName" | "getFullType" => s!(0, |s, cf| ret_str(cf, Some(&s.get_full_name()))),
        "getScriptObjectFullType" => {
            s!(0, |s, cf| ret_str(
                cf,
                Some(&s.get_script_object_full_type())
            ))
        }
        "getFileName" => s!(0, |s, cf| ret_str(cf, s.file_name.as_deref())),
        "getCarModelName" => s!(0, |s, cf| ret_str(cf, s.car_model_name.as_deref())),
        "getCarMechanicsOverlay" => s!(0, |s, cf| ret_str(cf, s.car_mechanics_overlay.as_deref())),
        "getMechanicType" => s!(0, |s, cf| ret_int(cf, s.mechanic_type)),
        "getEngineRepairLevel" => s!(0, |s, cf| ret_int(cf, s.engine_repair_level)),
        "getHeadlightConfigLevel" => s!(0, |_s, cf| ret_int(cf, 2)),
        "getEngineForce" => s!(0, |s, cf| ret_float(cf, s.engine_force)),
        "getEngineIdleSpeed" => s!(0, |s, cf| ret_float(cf, s.engine_idle_speed)),
        "getEngineQuality" => s!(0, |s, cf| ret_int(cf, s.engine_quality)),
        "getEngineLoudness" => s!(0, |s, cf| ret_int(cf, s.engine_loudness)),
        "getEngineRPMType" => s!(0, |s, cf| ret_str(cf, Some(&s.engine_rpm_type))),
        "getGearRatioCount" => s!(0, |s, cf| ret_int(cf, s.gear_ratio_count)),
        "getMass" => s!(0, |s, cf| ret_float(cf, s.mass)),
        "getSeats" => s!(0, |s, cf| ret_int(cf, s.seats)),
        "getStorageCapacity" => s!(0, |s, cf| ret_int(cf, s.storage_capacity)),
        "getModelScale" => s!(0, |s, cf| ret_float(cf, s.get_model_scale())),
        "getOffroadEfficiency" => s!(0, |s, cf| ret_float(cf, s.offroad_efficiency)),
        "getExtents" => s!(0, |s, cf| vector(cf, s.extents)),
        "getCenterOfMassOffset" => s!(0, |s, cf| vector(cf, s.center_of_mass_offset)),
        "getPhysicsChassisShape" => s!(0, |s, cf| vector(cf, s.physics_chassis_shape)),
        "getModel" => {
            s!(0, |s, cf| piece(
                cf,
                s,
                (!s.models.is_empty()).then_some(PieceAt::Model(0))
            ))
        }
        "getAreaCount" => s!(0, |s, cf| ret_int(cf, s.areas.len() as i32)),
        "getArea" => {
            s!(1, |s, cf| piece(
                cf,
                s,
                Some(PieceAt::Area(index(cf, s.areas.len())?))
            ))
        }
        "getAreaById" => s!(1, |s, cf| {
            let id = string_arg(cf, 1)?;
            let i = s.areas.iter().position(|a| a.id.is_some() && a.id == id);
            piece(cf, s, i.map(PieceAt::Area))
        }),
        "getPartCount" => s!(0, |s, cf| ret_int(cf, s.parts.len() as i32)),
        "getPart" => {
            s!(1, |s, cf| piece(
                cf,
                s,
                Some(PieceAt::Part(index(cf, s.parts.len())?))
            ))
        }
        "getPartById" => s!(1, |s, cf| {
            let id = string_arg(cf, 1)?;
            piece(
                cf,
                s,
                s.get_index_of_part_by_id(id.as_deref()).map(PieceAt::Part),
            )
        }),
        "getPassengerCount" => s!(0, |s, cf| ret_int(cf, s.passengers.len() as i32)),
        "getPassenger" => s!(1, |s, cf| {
            let i = index(cf, s.passengers.len())?;
            piece(cf, s, Some(PieceAt::Passenger(i)))
        }),
        "getWheelCount" => s!(0, |s, cf| ret_int(cf, s.wheels.len() as i32)),
        "getWheel" => {
            s!(1, |s, cf| piece(
                cf,
                s,
                Some(PieceAt::Wheel(index(cf, s.wheels.len())?))
            ))
        }
        "getSkinCount" => s!(0, |s, cf| ret_int(cf, s.skins.len() as i32)),
        "getPhysicsShapeCount" => s!(0, |s, cf| ret_int(cf, s.physics_shapes.len() as i32)),
        "getPhysicsShape" => s!(1, |s, cf| {
            let i = index(cf, s.physics_shapes.len())?;
            piece(cf, s, Some(PieceAt::Shape(i)))
        }),
        _ => return None,
    })
}

fn area_method(name: &str) -> Option<Imp> {
    macro_rules! area {
        ($f:ident) => {
            p!(0, |p, cf| {
                let PieceAt::Area(i) = p.at else {
                    return Err(npe());
                };
                ret_float(cf, p.script.areas[i].$f)
            })
        };
    }
    Some(match name {
        "getX" => area!(x),
        "getY" => area!(y),
        "getW" => area!(w),
        "getH" => area!(h),
        _ => return None,
    })
}

fn part_method(name: &str) -> Option<Imp> {
    Some(match name {
        "isMechanicRequireKey" => {
            p!(0, |p, cf| ret_bool(
                cf,
                p.part().ok_or_else(npe)?.mechanic_require_key
            ))
        }
        "isRepairMechanic" => {
            p!(0, |p, cf| ret_bool(
                cf,
                p.part().ok_or_else(npe)?.repair_mechanic
            ))
        }
        "getMechanicArea" => {
            p!(0, |p, cf| ret_str(
                cf,
                p.part().ok_or_else(npe)?.mechanic_area.as_deref()
            ))
        }
        "getDurability" => p!(0, |p, cf| ret_float(
            cf,
            p.part().ok_or_else(npe)?.durability
        )),
        "getModelCount" => p!(0, |p, cf| {
            let models = p.part().ok_or_else(npe)?.models.as_ref();
            ret_int(cf, models.map_or(0, |m| m.len() as i32))
        }),
        "getModel" => p!(1, |p, cf| {
            let models = p.part().ok_or_else(npe)?.models.as_ref();
            let i = index(cf, models.map_or(0, Vec::len))?;
            let PieceAt::Part(part) = p.at else {
                return Err(npe());
            };
            piece(cf, &p.script, Some(PieceAt::PartModel(part, i)))
        }),
        _ => return None,
    })
}

fn passenger_method(name: &str) -> Option<Imp> {
    Some(match name {
        "getPositionCount" => {
            p!(0, |p, cf| ret_int(
                cf,
                p.passenger().ok_or_else(npe)?.positions.len() as i32
            ))
        }
        "getPosition" => p!(1, |p, cf| {
            let i = index(cf, p.passenger().ok_or_else(npe)?.positions.len())?;
            let PieceAt::Passenger(q) = p.at else {
                return Err(npe());
            };
            piece(cf, &p.script, Some(PieceAt::Position(q, i)))
        }),
        "getPositionById" => p!(1, |p, cf| {
            let id = string_arg(cf, 1)?;
            let all = &p.passenger().ok_or_else(npe)?.positions;
            let i = all.iter().position(|a| a.id.is_some() && a.id == id);
            let PieceAt::Passenger(q) = p.at else {
                return Err(npe());
            };
            piece(cf, &p.script, i.map(|i| PieceAt::Position(q, i)))
        }),
        _ => return None,
    })
}

pub fn method(class: &str, name: &str) -> Option<Imp> {
    let nested = class.strip_prefix("zombie.scripting.objects.VehicleScript")?;
    if nested.is_empty() {
        return script_method(name);
    }
    match name {
        "getId" => return Some(p!(0, |p, cf| ret_str(cf, p.id().as_deref()))),
        "getOffset" => return Some(p!(0, |p, cf| vector(cf, p.offset().ok_or_else(npe)?))),
        "getRotate" => return Some(p!(0, |p, cf| vector(cf, p.rotate().ok_or_else(npe)?))),
        "getArea" if nested == "$Position" => {
            return Some(p!(0, |p, cf| {
                let PieceAt::Position(q, i) = p.at else {
                    return Err(npe());
                };
                ret_str(cf, p.script.passengers[q].positions[i].area.as_deref())
            }))
        }
        _ => {}
    }
    match nested {
        "$Area" => area_method(name),
        "$Part" => part_method(name),
        "$Passenger" => passenger_method(name),
        _ => None,
    }
}
