//! zombie.core.Colors as Lua sees it: its static Color fields and the colours its lookups return are the same
//! `ColorObject`s (one per colour instance of the original's tables), its ColNfo objects, and the static methods the
//! scripts call. Same conventions as `exposed_methods`.
//!
//! The tables are a `Colors` value (zombie::core::colors). The exposer reads the Color fields in LuaManager.init,
//! before initShared; there the original's XuiManager.ParseScripts sets game colours in place and adds new ones to the
//! same static tables. The port runs ParseScripts on ScriptManager's own `Colors`, so `init_shared` takes that value
//! and gives its colours to the objects already handed out (and makes objects for the added ones).
use std::cell::{RefCell, RefMut};
use std::collections::HashMap;
use std::rc::Rc;

use super::exposed_boot::ColorObject;
use super::exposed_core::index_out_of_bounds;
use super::exposed_methods::{
    hash, int_arg, ret, ret_bool, ret_float, ret_int, ret_str, string_arg, string_arg_nn, ud,
    want_args, with_this,
};
use super::exposer::{class_named, Imp, JavaEnum, JavaStatics};
use crate::se::krka::kahlua::vm::object::{JavaClass, Object, Userdata};
use crate::zombie::core::colors::{ColNfo, Colors};

const COLORS: &str = "zombie.core.Colors";
const COL_NFO: &str = "zombie.core.Colors$ColNfo";
const COLOR_SET: &str = "zombie.core.Colors$ColorSet";

/// Colors' static tables and the Lua objects of their colours.
pub struct ColorsState {
    pub colors: Colors,
    /// The Color object of each colour instance, by index in the pool.
    objects: Vec<Rc<ColorObject>>,
    /// The ColNfo objects handed to Lua, by their colour's index in the pool (one ColNfo per instance).
    infos: HashMap<usize, Rc<ColNfoObject>>,
}

impl ColorsState {
    fn new(colors: Colors) -> ColorsState {
        let objects = (0..colors.pool_len())
            .map(|i| Rc::new(ColorObject(RefCell::new(colors.color_at(i)))))
            .collect();
        ColorsState {
            colors,
            objects,
            infos: HashMap::new(),
        }
    }

    /// The Color object of a colour instance.
    pub fn object(&self, index: usize) -> Object {
        ud(self.objects[index].clone())
    }

    fn info(&mut self, nfo: &ColNfo) -> Object {
        let color = self.objects[nfo.color].clone();
        ud(self
            .infos
            .entry(nfo.color)
            .or_insert_with(|| {
                Rc::new(ColNfoObject {
                    nfo: nfo.clone(),
                    color,
                })
            })
            .clone())
    }
}

/// Colors' tables, made by its static initialiser on first use (`Colors.<clinit>`).
pub fn state(s: &Rc<JavaStatics>) -> RefMut<'_, ColorsState> {
    RefMut::map(s.state.colors.borrow_mut(), |c| {
        c.get_or_insert_with(|| ColorsState::new(Colors::new()))
    })
}

/// The statics initShared leaves (see the module doc): ScriptManager's tables after XuiManager.ParseScripts.
pub fn init_shared(s: &Rc<JavaStatics>, colors: &Colors) {
    let mut st = state(s);
    for i in 0..colors.pool_len() {
        let c = colors.color_at(i);
        match st.objects.get(i) {
            Some(o) => *o.0.borrow_mut() = c,
            None => st.objects.push(Rc::new(ColorObject(RefCell::new(c)))),
        }
    }
    st.colors = colors.clone();
}

/// A static Color field of Colors (`id` is the name its initialiser passes to AddGameColor/addColor/addColorCB):
/// the colour instance the tables hold. `Fuchsia` and `Aqua` are the Magenta and Cyan instances.
pub fn static_field(s: &Rc<JavaStatics>, field: &str, id: &str) -> Option<Object> {
    let st = state(s);
    let index = match field {
        "Fuchsia" => st.colors.get_color_info("Magenta")?.color,
        "Aqua" => st.colors.get_color_info("Cyan")?.color,
        f if f.starts_with("CB_") => st.colors.cb_info(id)?.color,
        _ => st.colors.get_color_info(id)?.color,
    };
    Some(st.object(index))
}

/// zombie.core.Colors.ColNfo as a Lua value.
pub struct ColNfoObject {
    nfo: ColNfo,
    /// `ColNfo.color`, the shared instance.
    color: Rc<ColorObject>,
}

impl Userdata for ColNfoObject {
    fn class(&self) -> &'static JavaClass {
        class_named(COL_NFO)
    }
    fn java_to_string(&self) -> String {
        format!("{COL_NFO}@{:x}", hash(self))
    }
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
}

/// A colour of the tables as the method returns it: the shared object, or null.
fn color_or_nil(s: &Rc<JavaStatics>, index: Option<usize>) -> Object {
    index.map_or(Object::Nil, |i| state(s).object(i))
}

/// The static methods this module owns.
pub fn static_method(class: &str, name: &str) -> Option<Imp> {
    if class != COLORS {
        return None;
    }
    Some(match name {
        // zombie.core.Colors.GetColorByName: `colorMap.get(name.toLowerCase())`
        "GetColorByName" => |s, _, cf, n| {
            want_args(n, false, 1)?;
            let name = string_arg_nn(cf, 0)?;
            let i = state(s).colors.get_color_index_by_name(&name);
            ret(cf, color_or_nil(s, i))
        },
        // zombie.core.Colors.CB_GetColorByName: `CB_colorMap.get(name.toLowerCase())`
        "CB_GetColorByName" => |s, _, cf, n| {
            want_args(n, false, 1)?;
            let name = string_arg_nn(cf, 0)?;
            let i = state(s).colors.cb_get_color_index_by_name(&name);
            ret(cf, color_or_nil(s, i))
        },
        // zombie.core.Colors.GetColorInfo: `infoMap.get(name)` (null for a null name)
        "GetColorInfo" => |s, _, cf, n| {
            want_args(n, false, 1)?;
            let Some(name) = string_arg(cf, 0)? else {
                return ret(cf, Object::Nil);
            };
            let mut st = state(s);
            let o = match st.colors.get_color_info(&name).cloned() {
                Some(nfo) => st.info(&nfo),
                None => Object::Nil,
            };
            drop(st);
            ret(cf, o)
        },
        // zombie.core.Colors.ColorExists: `colorSet.contains(name.toLowerCase())`
        "ColorExists" => |s, _, cf, n| {
            want_args(n, false, 1)?;
            let name = string_arg_nn(cf, 0)?;
            let b = state(s).colors.color_exists(&name);
            ret_bool(cf, b)
        },
        // zombie.core.Colors.CB_ColorExists: `CB_colorSet.contains(name.toLowerCase())`
        "CB_ColorExists" => |s, _, cf, n| {
            want_args(n, false, 1)?;
            let name = string_arg_nn(cf, 0)?;
            let b = state(s).colors.cb_color_exists(&name);
            ret_bool(cf, b)
        },
        // zombie.core.Colors.GetColorsCount: `colors.size()`
        "GetColorsCount" => |s, _, cf, n| {
            want_args(n, false, 0)?;
            let c = state(s).colors.get_colors_count();
            ret_int(cf, c as i32)
        },
        // zombie.core.Colors.CB_GetColorsCount: `CB_colors.size()`
        "CB_GetColorsCount" => |s, _, cf, n| {
            want_args(n, false, 0)?;
            let c = state(s).colors.cb_get_colors_count();
            ret_int(cf, c as i32)
        },
        // zombie.core.Colors.GetColorFromIndex: `colors.get(index)`
        "GetColorFromIndex" => |s, _, cf, n| {
            want_args(n, false, 1)?;
            let index = int_arg(cf, 0)?;
            let st = state(s);
            let o = match st.colors.get_color_from_index(index) {
                Some(i) => st.object(i),
                None => {
                    return Err(index_out_of_bounds(index, st.colors.get_colors_count()));
                }
            };
            drop(st);
            ret(cf, o)
        },
        // zombie.core.Colors.CB_GetColorFromIndex: `CB_colors.get(index)`
        "CB_GetColorFromIndex" => |s, _, cf, n| {
            want_args(n, false, 1)?;
            let index = int_arg(cf, 0)?;
            let st = state(s);
            let o = match st.colors.cb_get_color_from_index(index) {
                Some(i) => st.object(i),
                None => {
                    return Err(index_out_of_bounds(index, st.colors.cb_get_colors_count()));
                }
            };
            drop(st);
            ret(cf, o)
        },
        // zombie.core.Colors.GetColorNameFromIndex: `colorNames.get(index)`
        "GetColorNameFromIndex" => |s, _, cf, n| {
            want_args(n, false, 1)?;
            let index = int_arg(cf, 0)?;
            let st = state(s);
            let name = match st.colors.get_color_name_from_index(index) {
                Some(n) => n.to_string(),
                None => {
                    let len = st.colors.get_color_names().len();
                    return Err(index_out_of_bounds(index, len));
                }
            };
            drop(st);
            ret_str(cf, Some(&name))
        },
        // zombie.core.Colors.CB_GetColorNameFromIndex: `CB_colorNames.get(index)`
        "CB_GetColorNameFromIndex" => |s, _, cf, n| {
            want_args(n, false, 1)?;
            let index = int_arg(cf, 0)?;
            let st = state(s);
            let name = match st.colors.cb_get_color_name_from_index(index) {
                Some(n) => n.to_string(),
                None => {
                    let len = st.colors.cb_get_color_names().len();
                    return Err(index_out_of_bounds(index, len));
                }
            };
            drop(st);
            ret_str(cf, Some(&name))
        },
        _ => return None,
    })
}

/// The instance methods this module owns.
pub fn instance_method(class: &str, name: &str) -> Option<Imp> {
    Some(match (class, name) {
        // zombie.core.Colors.ColNfo.getColorSet
        (COL_NFO, "getColorSet") => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let set = with_this!(cf, ColNfoObject, c, c.nfo.color_set);
            ret(cf, s.field(COLOR_SET, set.name()))
        },
        // zombie.core.Colors.ColNfo.getColorSetIndex: `colorSet.index`
        (COL_NFO, "getColorSetIndex") => |_, _, cf, n| {
            want_args(n, true, 0)?;
            with_this!(
                cf,
                ColNfoObject,
                c,
                ret_int(cf, c.nfo.color_set.get_index())
            )
        },
        // zombie.core.Colors.ColNfo.getName
        (COL_NFO, "getName") => |_, _, cf, n| {
            want_args(n, true, 0)?;
            with_this!(cf, ColNfoObject, c, ret_str(cf, Some(&c.nfo.name)))
        },
        // zombie.core.Colors.ColNfo.getHex
        (COL_NFO, "getHex") => |_, _, cf, n| {
            want_args(n, true, 0)?;
            with_this!(cf, ColNfoObject, c, ret_str(cf, Some(&c.nfo.hex)))
        },
        // zombie.core.Colors.ColNfo.getColor: the shared instance
        (COL_NFO, "getColor") => |_, _, cf, n| {
            want_args(n, true, 0)?;
            let o = with_this!(cf, ColNfoObject, c, ud(c.color.clone()));
            ret(cf, o)
        },
        // zombie.core.Colors.ColNfo.getR/getG/getB: the copies made by the constructor
        (COL_NFO, "getR") => |_, _, cf, n| {
            want_args(n, true, 0)?;
            with_this!(cf, ColNfoObject, c, ret_float(cf, c.nfo.r))
        },
        (COL_NFO, "getG") => |_, _, cf, n| {
            want_args(n, true, 0)?;
            with_this!(cf, ColNfoObject, c, ret_float(cf, c.nfo.g))
        },
        (COL_NFO, "getB") => |_, _, cf, n| {
            want_args(n, true, 0)?;
            with_this!(cf, ColNfoObject, c, ret_float(cf, c.nfo.b))
        },
        // zombie.core.Colors.ColNfo.getRInt/getGInt/getBInt
        (COL_NFO, "getRInt") => |_, _, cf, n| {
            want_args(n, true, 0)?;
            with_this!(cf, ColNfoObject, c, ret_int(cf, c.nfo.r_int))
        },
        (COL_NFO, "getGInt") => |_, _, cf, n| {
            want_args(n, true, 0)?;
            with_this!(cf, ColNfoObject, c, ret_int(cf, c.nfo.g_int))
        },
        (COL_NFO, "getBInt") => |_, _, cf, n| {
            want_args(n, true, 0)?;
            with_this!(cf, ColNfoObject, c, ret_int(cf, c.nfo.b_int))
        },
        // zombie.core.Colors.ColorSet.getIndex: `index` (0, 1, 2: the ordinal)
        (COLOR_SET, "getIndex") => |_, _, cf, n| {
            want_args(n, true, 0)?;
            with_this!(cf, JavaEnum, e, ret_int(cf, e.ordinal))
        },
        _ => return None,
    })
}
