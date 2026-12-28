//! zombie.characters.Role as the Lua reaches it (`Role.new`, `getRoles()`, `IsoPlayer.getRole` and `setRole`).
//!
//! zombie.characters.Roles is filled by a server only (`Roles.init` from GameServer and ServerWorldDatabase, `setRoles`
//! from its packets), so in singleplayer its list is empty, every default is null and so is `IsoPlayer.role`.
//! NOT PORTED: `send` and `parse` (network).
use std::cell::{Cell, RefCell};
use std::collections::HashSet;
use std::rc::Rc;

use super::exposed_boot::ColorObject;
use super::exposed_methods::{
    hash, int_arg, npe, ret, ret_bool, ret_int, ret_str, string_arg, string_arg_nn, type_error, ud,
    want_args, with_this, ArrayListObject,
};
use super::exposed_player::IsoPlayerObject;
use super::exposer::{class_named, Fail, Imp, JavaEnum, JavaStatics};
use super::instance_item::HashSetObject;
use crate::se::krka::kahlua::vm::coroutine::FrameRef;
use crate::se::krka::kahlua::vm::object::{JavaClass, Object, Userdata};
use crate::zombie::core::color::Color;

const ROLE: &str = "zombie.characters.Role";
const CAPABILITY: &str = "zombie.characters.Capability";

/// zombie.characters.Role
pub struct RoleObject {
    id: Cell<i32>,
    name: RefCell<Option<String>>,
    description: RefCell<String>,
    /// one object, as the field is
    color: Rc<ColorObject>,
    is_read_only: Cell<bool>,
    position: Cell<i32>,
    /// the capabilities by constant name; the original's set takes a null too
    pub capabilities: RefCell<HashSet<Option<&'static str>>>,
}

impl RoleObject {
    /// Role.<init>
    fn new(name: Option<String>) -> RoleObject {
        RoleObject {
            id: Cell::new(-1),
            name: RefCell::new(name),
            description: RefCell::new(String::new()),
            color: Rc::new(ColorObject(RefCell::new(Color {
                r: 1.0,
                g: 1.0,
                b: 1.0,
                a: 1.0,
            }))),
            is_read_only: Cell::new(false),
            position: Cell::new(-1),
            capabilities: RefCell::new(HashSet::new()),
        }
    }

    /// Role.hasCapability(Capability)
    fn has_capability(&self, s: &JavaStatics, capability: Option<&'static str>) -> bool {
        is_using_debug_mode(s) || self.capabilities.borrow().contains(&capability)
    }

    /// Role.hasAdminTool
    fn has_admin_tool(&self, s: &JavaStatics) -> bool {
        self.has_admin_power(s)
            || self.has_capability(s, Some("CanSeePlayersStats"))
            || self.has_capability(s, Some("AddItem"))
            || self.has_capability(s, Some("SeePublicServerOptions"))
            || self.has_capability(s, Some("CanSetupNonPVPZone"))
            || self.has_capability(s, Some("FactionCheat"))
            || self.has_capability(s, Some("RolesRead"))
            || self.has_capability(s, Some("SeeNetworkUsers"))
            || self.has_capability(s, Some("CanSetupSafehouses"))
            || self.has_capability(s, Some("AnswerTickets"))
            || self.has_capability(s, Some("SeePlayersConnected"))
            || self.has_capability(s, Some("GetStatistic"))
            || self.has_capability(s, Some("SandboxOptions"))
            || self.has_capability(s, Some("GetStatistic"))
            || self.has_capability(s, Some("PVPLogTool"))
    }

    /// Role.hasAdminPower
    fn has_admin_power(&self, s: &JavaStatics) -> bool {
        self.has_capability(s, Some("ToggleInvisibleHimself"))
            || self.has_capability(s, Some("ToggleGodModHimself"))
            || self.has_capability(s, Some("ToggleNoclipHimself"))
            || self.has_capability(s, Some("UseFastMoveCheat"))
            || self.has_capability(s, Some("UseTimedActionInstantCheat"))
            || self.has_capability(s, Some("ToggleUnlimitedCarry"))
            || self.has_capability(s, Some("ToggleUnlimitedEndurance"))
            || self.has_capability(s, Some("ToggleUnlimitedAmmo"))
            || self.has_capability(s, Some("ToggleKnowAllRecipes"))
            || self.has_capability(s, Some("UseBuildCheat"))
            || self.has_capability(s, Some("UseFarmingCheat"))
            || self.has_capability(s, Some("UseFishingCheat"))
            || self.has_capability(s, Some("UseHealthCheat"))
            || self.has_capability(s, Some("UseMechanicsCheat"))
            || self.has_capability(s, Some("UseMovablesCheat"))
            || self.has_capability(s, Some("CanSeeAll"))
            || self.has_capability(s, Some("CanHearAll"))
            || self.has_capability(s, Some("ManipulateZombie"))
            || self.has_capability(s, Some("UseBrushToolManager"))
            || self.has_capability(s, Some("UseLootZed"))
            || self.has_capability(s, Some("UseLootLog"))
            || self.has_capability(s, Some("AnimalCheats"))
            || self.has_capability(s, Some("ClimateManager"))
    }
}

impl Userdata for RoleObject {
    fn class(&self) -> &'static JavaClass {
        class_named(ROLE)
    }
    fn java_to_string(&self) -> String {
        format!("{ROLE}@{:x}", hash(self))
    }
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
}

/// Role.isUsingDebugMode: `Core.debug`, not a client or a server
fn is_using_debug_mode(s: &JavaStatics) -> bool {
    s.debug
}

/// A Capability parameter, null for nil.
fn capability_arg(cf: &FrameRef, i: i32) -> Result<Option<&'static str>, Fail> {
    match cf.get(i) {
        Object::Nil => Ok(None),
        Object::Userdata(u) => match u.as_any().downcast_ref::<JavaEnum>() {
            Some(e) if e.class.name == CAPABILITY => Ok(Some(e.name)),
            _ => Err(type_error("Capability", &Object::Userdata(u))),
        },
        o => Err(type_error("Capability", &o)),
    }
}

/// `v.substring(0, Math.min(v.length(), max))`, in UTF-16 units
fn cut(v: &str, max: usize) -> String {
    let units: Vec<u16> = v.encode_utf16().take(max).collect();
    String::from_utf16_lossy(&units)
}

pub fn global(name: &str) -> Option<Imp> {
    Some(match name {
        // LuaManager.GlobalObject.getRoles: `Roles.roles` (one list), empty in singleplayer
        "getRoles" => |s, _, cf, _| {
            let list = s.singleton("zombie.characters.Roles.roles", || {
                ud(Rc::new(ArrayListObject(RefCell::new(Vec::new()))))
            });
            ret(cf, list)
        },
        _ => return None,
    })
}

pub fn static_method(class: &str, name: &str) -> Option<Imp> {
    if class != ROLE {
        return None;
    }
    Some(match name {
        "new" => |_, _, cf, n| {
            want_args(n, false, 1)?;
            ret(cf, ud(Rc::new(RoleObject::new(string_arg(cf, 0)?))))
        },
        // Role.hasCapability(IsoMovingObject, Capability): a player's role, null in singleplayer
        "hasCapability" => |s, _, cf, n| {
            want_args(n, false, 2)?;
            capability_arg(cf, 1)?;
            match cf.get(0) {
                Object::Nil => {}
                Object::Userdata(u) if u.as_any().is::<IsoPlayerObject>() => {}
                o => return Err(type_error("IsoMovingObject", &o)),
            }
            ret_bool(cf, is_using_debug_mode(s))
        },
        "isUsingDebugMode" => |s, _, cf, _| ret_bool(cf, is_using_debug_mode(s)),
        _ => return None,
    })
}

/// IsoPlayer's members over its role.
fn player_method(name: &str) -> Option<Imp> {
    Some(match name {
        // IsoPlayer.getAccessLevel: "none" without a role
        "getAccessLevel" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            ret_str(cf, Some("none"))
        },
        // IsoPlayer.isAccessLevel(level): getAccessLevel().equalsIgnoreCase(level)
        "isAccessLevel" => |_, _, cf, n| {
            want_args(n, true, 1)?;
            let level = string_arg(cf, 1)?;
            ret_bool(cf, level.is_some_and(|l| l.eq_ignore_ascii_case("none")))
        },
        // IsoPlayer.setRole(String): a client's only; setRole(Role): `this.role.getCapabilities()` of the null role
        "setRole" => |_, _, cf, n| {
            want_args(n, true, 1)?;
            match cf.get(1) {
                Object::String(_) => Ok(0),
                Object::Userdata(u) if u.as_any().is::<RoleObject>() => Err(npe()),
                o => Err(type_error("Role", &o)),
            }
        },
        _ => return None,
    })
}

pub fn instance_method(class: &str, name: &str) -> Option<Imp> {
    if class == "zombie.characters.IsoPlayer" {
        return player_method(name);
    }
    if class != ROLE {
        return None;
    }
    Some(match name {
        "getId" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            with_this!(cf, RoleObject, r, ret_int(cf, r.id.get()))
        },
        "setId" => |_, _, cf, n| {
            want_args(n, true, 1)?;
            let v = int_arg(cf, 1)?;
            with_this!(cf, RoleObject, r, r.id.set(v));
            Ok(0)
        },
        "getName" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            with_this!(cf, RoleObject, r, ret_str(cf, r.name.borrow().as_deref()))
        },
        // at most 64 characters
        "setName" => |_, _, cf, n| {
            want_args(n, true, 1)?;
            let v = string_arg_nn(cf, 1)?;
            with_this!(cf, RoleObject, r, *r.name.borrow_mut() = Some(cut(&v, 64)));
            Ok(0)
        },
        "getDescription" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            with_this!(
                cf,
                RoleObject,
                r,
                ret_str(cf, Some(&r.description.borrow()))
            )
        },
        // at most 512 characters
        "setDescription" => |_, _, cf, n| {
            want_args(n, true, 1)?;
            let v = string_arg_nn(cf, 1)?;
            with_this!(
                cf,
                RoleObject,
                r,
                *r.description.borrow_mut() = cut(&v, 512)
            );
            Ok(0)
        },
        "getColor" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            let c = with_this!(cf, RoleObject, r, r.color.clone());
            ret(cf, ud(c))
        },
        "setColor" => |_, _, cf, n| {
            want_args(n, true, 1)?;
            let v = match cf.get(1) {
                Object::Nil => return Err(npe()),
                Object::Userdata(u) => match u.as_any().downcast_ref::<ColorObject>() {
                    Some(c) => *c.0.borrow(),
                    None => return Err(type_error("Color", &Object::Userdata(u.clone()))),
                },
                o => return Err(type_error("Color", &o)),
            };
            with_this!(cf, RoleObject, r, *r.color.0.borrow_mut() = v);
            Ok(0)
        },
        "isReadOnly" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            with_this!(cf, RoleObject, r, ret_bool(cf, r.is_read_only.get()))
        },
        "setReadOnly" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            with_this!(cf, RoleObject, r, r.is_read_only.set(true));
            Ok(0)
        },
        "getPosition" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            with_this!(cf, RoleObject, r, ret_int(cf, r.position.get()))
        },
        "setPosition" => |_, _, cf, n| {
            want_args(n, true, 1)?;
            let v = int_arg(cf, 1)?;
            with_this!(cf, RoleObject, r, r.position.set(v));
            Ok(0)
        },
        // Role.getDefaults: the names of the Roles defaults this role is; all of them are null in singleplayer
        "getDefaults" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            ret(cf, ud(Rc::new(ArrayListObject(RefCell::new(Vec::new())))))
        },
        "addCapability" => |_, _, cf, n| {
            want_args(n, true, 1)?;
            let c = capability_arg(cf, 1)?;
            let added = with_this!(
                cf,
                RoleObject,
                r,
                !r.is_read_only.get() && r.capabilities.borrow_mut().insert(c)
            );
            ret_bool(cf, added)
        },
        "removeCapability" => |_, _, cf, n| {
            want_args(n, true, 1)?;
            let c = capability_arg(cf, 1)?;
            let removed = with_this!(
                cf,
                RoleObject,
                r,
                !r.is_read_only.get() && r.capabilities.borrow_mut().remove(&c)
            );
            ret_bool(cf, removed)
        },
        "cleanCapability" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            with_this!(cf, RoleObject, r, {
                if !r.is_read_only.get() {
                    r.capabilities.borrow_mut().clear();
                }
            });
            Ok(0)
        },
        "getCapabilities" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            let me = super::exposed_methods::this::<RoleObject>(cf)?;
            ret(cf, ud(Rc::new(HashSetObject::Capabilities(me))))
        },
        "hasCapability" => |s, _, cf, n| {
            want_args(n, true, 1)?;
            let c = capability_arg(cf, 1)?;
            with_this!(cf, RoleObject, r, ret_bool(cf, r.has_capability(s, c)))
        },
        "hasAdminTool" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            with_this!(cf, RoleObject, r, ret_bool(cf, r.has_admin_tool(s)))
        },
        "hasAdminPower" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            with_this!(cf, RoleObject, r, ret_bool(cf, r.has_admin_power(s)))
        },
        _ => return None,
    })
}
