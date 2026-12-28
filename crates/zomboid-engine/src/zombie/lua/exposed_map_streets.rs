//! zombie.worldMap.streets.WorldMapStreetsV1 (UIWorldMapV3.getStreetsAPI) and WorldMapStreetV1 as Lua values, over
//! zombie::world_map::streets. NOT PORTED: getEditorAPI (EditStreetsV1), and the methods returning the unexposed
//! WorldMapStreets and WorldMapStreet (getStreetDataByIndex, getStreetDataByRelativeFileName, getMouseOverStreet).
use std::cell::RefCell;
use std::rc::{Rc, Weak};

use super::exposed_methods::{
    float_arg, hash, npe, ret, ret_bool, ret_float, ret_int, ret_str, string_arg,
    translator_get_text, ud, want_args, with_this,
};
use super::exposer::{class_named, Fail, Imp, JavaStatics, Ret};
use crate::se::krka::kahlua::vm::coroutine::FrameRef;
use crate::se::krka::kahlua::vm::object::{JavaClass, Object, Userdata};
use crate::zombie::world_map::streets::world_map_street::StreetRef;
use crate::zombie::world_map::streets::world_map_streets::can_pick_street;
use crate::zombie::world_map::ui_world_map::UIWorldMapObject;

const STREETS: &str = "zombie.worldMap.streets.WorldMapStreetsV1";
const STREET: &str = "zombie.worldMap.streets.WorldMapStreetV1";

/// zombie.worldMap.streets.WorldMapStreetsV1
pub struct StreetsObject {
    ui: Weak<UIWorldMapObject>,
    /// `streetV1map`
    objects: RefCell<Vec<Rc<StreetObject>>>,
}

/// zombie.worldMap.streets.WorldMapStreetV1
pub struct StreetObject {
    street: StreetRef,
}

macro_rules! userdata {
    ($t:ty, $class:expr) => {
        impl Userdata for $t {
            fn class(&self) -> &'static JavaClass {
                class_named($class)
            }
            fn java_to_string(&self) -> String {
                format!("{}@{:x}", $class, hash(self))
            }
            fn as_any(&self) -> &dyn std::any::Any {
                self
            }
        }
    };
}
userdata!(StreetsObject, STREETS);
userdata!(StreetObject, STREET);

/// zombie.worldMap.UIWorldMapV3.getStreetsAPI: the one object of the map
pub fn streets_api(ui: &Rc<UIWorldMapObject>) -> Object {
    let mut data = ui.streets.borrow_mut();
    let api = data.lua_api.get_or_insert_with(|| {
        Rc::new(StreetsObject {
            ui: Rc::downgrade(ui),
            objects: RefCell::default(),
        })
    });
    Object::Userdata(api.clone())
}

fn map_of(cf: &FrameRef) -> Result<Rc<UIWorldMapObject>, Fail> {
    with_this!(cf, StreetsObject, s, s.ui.upgrade().ok_or_else(npe))
}

/// `Translator.getText(key)`
fn translate(s: &Rc<JavaStatics>) -> impl Fn(&str) -> String + '_ {
    |key| translator_get_text(s, key, &[]).unwrap_or_else(|_| key.to_owned())
}

fn add_street_data(s: &Rc<JavaStatics>, cf: &FrameRef, n: i32) -> Ret {
    want_args(n, true, 1)?;
    let name = string_arg(cf, 1)?;
    let ui = map_of(cf)?;
    // without a client startup the game knows no file
    let client = s.state.client.borrow().clone();
    if let (Some(name), Some(client)) = (name, client) {
        // IsoLot.MapFiles: only there while a world's meta grid is
        let zones = s.state.map_zones.borrow();
        let map_files = zones.grid.as_ref().map_or(&[][..], |g| &g.map_files[..]);
        ui.streets
            .borrow_mut()
            .add_street_data(&name, &client.fs, map_files, &translate(s))?;
    }
    Ok(0)
}

fn pick_street(cf: &FrameRef, n: i32) -> Ret {
    want_args(n, true, 2)?;
    let (x, y) = (float_arg(cf, 1)?, float_arg(cf, 2)?);
    let o = with_this!(cf, StreetsObject, api, {
        let ui = api.ui.upgrade().ok_or_else(npe)?;
        let map = ui.map.borrow();
        let combined = ui.streets.borrow().combined_streets.clone();
        // the map editor's intersection lines have no editor to show them: not collected
        let street = combined.borrow_mut().pick_street(&map, x, y, 20.0, None);
        street.map_or(Object::Nil, |street| {
            let mut objects = api.objects.borrow_mut();
            let known = objects.iter().find(|o| Rc::ptr_eq(&o.street, &street));
            match known.cloned() {
                Some(o) => ud(o),
                None => {
                    let o = Rc::new(StreetObject { street });
                    objects.push(o.clone());
                    ud(o)
                }
            }
        })
    });
    ret(cf, o)
}

fn set_mouse_over_street(cf: &FrameRef, n: i32) -> Ret {
    want_args(n, true, 3)?;
    let street = match cf.get(1) {
        Object::Nil => None,
        Object::Userdata(u) => Some(
            u.as_any()
                .downcast_ref::<StreetObject>()
                .ok_or_else(npe)?
                .street
                .clone(),
        ),
        o => return Err(super::exposed_methods::type_error("WorldMapStreetV1", &o)),
    };
    let (x, y) = (float_arg(cf, 2)?, float_arg(cf, 3)?);
    let ui = map_of(cf)?;
    let mut data = ui.streets.borrow_mut();
    data.mouse_over_street = street;
    data.mouse_over_street_world_x = x;
    data.mouse_over_street_world_y = y;
    Ok(0)
}

/// The instance methods this module owns.
pub fn instance_method(class: &str, name: &str) -> Option<Imp> {
    Some(match (class, name) {
        (STREETS, "addStreetData") => |s, _, cf, n| add_street_data(s, cf, n),
        (STREETS, "getStreetDataCount") => |_, _, cf, n| {
            want_args(n, true, 0)?;
            let count = map_of(cf)?.streets.borrow().get_street_data_count();
            ret_int(cf, count as i32)
        },
        (STREETS, "clearStreetData") => |_, _, cf, n| {
            want_args(n, true, 0)?;
            map_of(cf)?.streets.borrow_mut().clear_street_data();
            Ok(0)
        },
        (STREETS, "setMouseOverStreet") => |_, _, cf, n| set_mouse_over_street(cf, n),
        (STREETS, "canPickStreet") => |s, _, cf, n| {
            want_args(n, true, 2)?;
            let (x, y) = (float_arg(cf, 1)?, float_arg(cf, 2)?);
            let ui = map_of(cf)?;
            let visited = s.state.map_visited.borrow().instance.clone();
            let map = ui.map.borrow();
            let v = match &visited {
                Some(v) => can_pick_street(&map, Some(&v.0.borrow()), x, y),
                None => can_pick_street(&map, None, x, y),
            };
            ret_bool(cf, v)
        },
        (STREETS, "pickStreet") => |_, _, cf, n| pick_street(cf, n),
        (STREETS, "getMouseOverStreetWorldX") => |_, _, cf, n| {
            want_args(n, true, 0)?;
            let v = map_of(cf)?.streets.borrow().mouse_over_street_world_x;
            ret_float(cf, v)
        },
        (STREETS, "getMouseOverStreetWorldY") => |_, _, cf, n| {
            want_args(n, true, 0)?;
            let v = map_of(cf)?.streets.borrow().mouse_over_street_world_y;
            ret_float(cf, v)
        },
        (STREET, "getTranslatedText") => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let text = with_this!(
                cf,
                StreetObject,
                o,
                o.street.get_translated_text(&translate(s))
            );
            ret_str(cf, Some(&text))
        },
        _ => return None,
    })
}
