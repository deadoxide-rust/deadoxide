//! zombie.worldMap.styles.WorldMapStyleV1 and WorldMapStyleV2 (UIWorldMapV1/V3.getStyleAPI) and their layers as Lua
//! values, over zombie::world_map::styles.
use std::cell::RefCell;
use std::rc::{Rc, Weak};

use super::exposed_methods::{
    bool_arg, float_arg, hash, int_arg, npe, ret, ret_bool, ret_float, ret_int, ret_str,
    string_arg, this, type_error, ud, want_args, with_this,
};
use super::exposer::{class_named, Fail, Imp, JavaEnum, JavaStatics, Ret};
use crate::se::krka::kahlua::vm::coroutine::FrameRef;
use crate::se::krka::kahlua::vm::object::{JavaClass, Object, Throwable, Userdata};
use crate::zombie::core::math::pz_math::clamp;
use crate::zombie::world_map::styles::{
    move_in, remove_from, ColorStop, FloatStop, LayerKind, Stop, StyleLayer, TextureStop,
    WorldMapStyle,
};

const V1: &str = "zombie.worldMap.styles.WorldMapStyleV1";
const V2: &str = "zombie.worldMap.styles.WorldMapStyleV2";

/// WorldMapStyleV1 or WorldMapStyleV2
pub struct StyleObject {
    class: &'static str,
    style: Rc<WorldMapStyle>,
    /// `layers`: one object per layer, while Lua holds it
    objects: RefCell<Vec<Weak<LayerObject>>>,
}

/// WorldMapStyleV1.WorldMapStyleLayerV1 and its subclasses
pub struct LayerObject {
    class: &'static str,
    layer: Rc<StyleLayer>,
}

impl StyleObject {
    /// WorldMapStyleV1.<init> of the V1 API, WorldMapStyleV2.<init> of the V3 one
    pub fn new(v2: bool, style: Rc<WorldMapStyle>) -> StyleObject {
        StyleObject {
            class: if v2 { V2 } else { V1 },
            style,
            objects: RefCell::new(Vec::new()),
        }
    }

    /// The Listener's onAdd: the object of a layer. A V1's knows neither a text nor a pyramid.
    fn object(&self, layer: &Rc<StyleLayer>) -> Object {
        let mut objects = self.objects.borrow_mut();
        objects.retain(|o| o.strong_count() > 0);
        let mut known = objects.iter().filter_map(Weak::upgrade);
        if let Some(o) = known.find(|o| Rc::ptr_eq(&o.layer, layer)) {
            return Object::Userdata(o);
        }
        let class = match layer.kind {
            LayerKind::Line => "zombie.worldMap.styles.WorldMapStyleV1$WorldMapLineStyleLayerV1",
            LayerKind::Polygon => {
                "zombie.worldMap.styles.WorldMapStyleV1$WorldMapPolygonStyleLayerV1"
            }
            LayerKind::Texture => {
                "zombie.worldMap.styles.WorldMapStyleV1$WorldMapTextureStyleLayerV1"
            }
            LayerKind::Pyramid if self.class == V2 => {
                "zombie.worldMap.styles.WorldMapStyleV2$WorldMapPyramidStyleLayerV1"
            }
            LayerKind::Text if self.class == V2 => {
                "zombie.worldMap.styles.WorldMapStyleV2$WorldMapTextStyleLayerV1"
            }
            _ => "zombie.worldMap.styles.WorldMapStyleV1$WorldMapStyleLayerV1",
        };
        let o = Rc::new(LayerObject {
            class,
            layer: layer.clone(),
        });
        objects.push(Rc::downgrade(&o));
        Object::Userdata(o)
    }
}

macro_rules! userdata {
    ($t:ty) => {
        impl Userdata for $t {
            fn class(&self) -> &'static JavaClass {
                class_named(self.class)
            }
            fn java_to_string(&self) -> String {
                format!("{}@{:x}", self.class, hash(self))
            }
            fn as_any(&self) -> &dyn std::any::Any {
                self
            }
        }
    };
}
userdata!(StyleObject);
userdata!(LayerObject);

/// `ArrayList.get`, `remove` and `add` past the end
fn out_of_bounds(index: i32) -> Fail {
    Fail::Java(Throwable::Java {
        class: "java.lang.IndexOutOfBoundsException",
        message: Some(format!("Index {index} out of bounds")),
    })
}

fn stop_at<T>(list: &mut [T], index: i32) -> Result<&mut T, Fail> {
    let at = usize::try_from(index).ok();
    at.and_then(|at| list.get_mut(at))
        .ok_or_else(|| out_of_bounds(index))
}

fn layer_of(cf: &FrameRef) -> Result<Rc<StyleLayer>, Fail> {
    with_this!(cf, LayerObject, l, Ok(l.layer.clone()))
}

fn new_layer(cf: &FrameRef, n: i32, kind: LayerKind) -> Ret {
    want_args(n, true, 1)?;
    let id = string_arg(cf, 1)?;
    let o = with_this!(cf, StyleObject, s, {
        s.object(&s.style.add_layer(StyleLayer::new(kind, id)))
    });
    ret(cf, o)
}

fn style_method(name: &str) -> Option<Imp> {
    Some(match name {
        "newLineLayer" => |_, _, cf, n| new_layer(cf, n, LayerKind::Line),
        "newPolygonLayer" => |_, _, cf, n| new_layer(cf, n, LayerKind::Polygon),
        "newTextureLayer" => |_, _, cf, n| new_layer(cf, n, LayerKind::Texture),
        "newPyramidLayer" => |_, _, cf, n| new_layer(cf, n, LayerKind::Pyramid),
        "newTextLayer" => |_, _, cf, n| new_layer(cf, n, LayerKind::Text),
        "getLayerCount" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            let v = with_this!(cf, StyleObject, s, s.style.layers.borrow().len());
            ret_int(cf, v as i32)
        },
        "getLayerByIndex" => |_, _, cf, n| {
            want_args(n, true, 1)?;
            let i = int_arg(cf, 1)?;
            let o = with_this!(cf, StyleObject, s, {
                let layer = stop_at(&mut s.style.layers.borrow_mut(), i)?.clone();
                s.object(&layer)
            });
            ret(cf, o)
        },
        "getLayerByName" => |_, _, cf, n| {
            want_args(n, true, 1)?;
            let id = string_arg(cf, 1)?;
            let o = with_this!(cf, StyleObject, s, {
                let at = s.style.index_of(id.as_deref()).ok_or_else(npe)?;
                let layer = at.map(|at| s.style.layers.borrow()[at].clone());
                layer.map_or(Object::Nil, |l| s.object(&l))
            });
            ret(cf, o)
        },
        "indexOfLayer" => |_, _, cf, n| {
            want_args(n, true, 1)?;
            let id = string_arg(cf, 1)?;
            let at = with_this!(cf, StyleObject, s, s.style.index_of(id.as_deref()));
            ret_int(cf, at.ok_or_else(npe)?.map_or(-1, |at| at as i32))
        },
        "moveLayer" => |_, _, cf, n| {
            want_args(n, true, 2)?;
            let (from, to) = (int_arg(cf, 1)?, int_arg(cf, 2)?);
            with_this!(cf, StyleObject, s, {
                move_in(&mut s.style.layers.borrow_mut(), from, to)
            })
            .ok_or_else(|| out_of_bounds(from))?;
            Ok(0)
        },
        "removeLayerById" => |_, _, cf, n| {
            want_args(n, true, 1)?;
            let id = string_arg(cf, 1)?;
            with_this!(cf, StyleObject, s, {
                if let Some(at) = s.style.index_of(id.as_deref()).ok_or_else(npe)? {
                    s.style.layers.borrow_mut().remove(at);
                }
            });
            Ok(0)
        },
        "removeLayerByIndex" => |_, _, cf, n| {
            want_args(n, true, 1)?;
            let i = int_arg(cf, 1)?;
            with_this!(cf, StyleObject, s, {
                remove_from(&mut s.style.layers.borrow_mut(), i)
            })
            .ok_or_else(|| out_of_bounds(i))?;
            Ok(0)
        },
        "clear" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            with_this!(cf, StyleObject, s, s.style.layers.borrow_mut().clear());
            Ok(0)
        },
        _ => return None,
    })
}

/// The stops of a layer: `fill`, `texture` and a polygon's `scale` have the same methods.
macro_rules! stops {
    (len $list:ident) => {
        |_, _, cf, n| {
            want_args(n, true, 0)?;
            let v = layer_of(cf)?.$list.borrow().len();
            ret_int(cf, v as i32)
        }
    };
    (remove $list:ident) => {
        |_, _, cf, n| {
            want_args(n, true, 1)?;
            let i = int_arg(cf, 1)?;
            remove_from(&mut layer_of(cf)?.$list.borrow_mut(), i)
                .ok_or_else(|| out_of_bounds(i))?;
            Ok(0)
        }
    };
    (clear $list:ident) => {
        |_, _, cf, n| {
            want_args(n, true, 0)?;
            layer_of(cf)?.$list.borrow_mut().clear();
            Ok(0)
        }
    };
    (shift $list:ident) => {
        |_, _, cf, n| {
            want_args(n, true, 2)?;
            let (from, to) = (int_arg(cf, 1)?, int_arg(cf, 2)?);
            move_in(&mut layer_of(cf)?.$list.borrow_mut(), from, to)
                .ok_or_else(|| out_of_bounds(from))?;
            Ok(0)
        }
    };
    (set_zoom $list:ident) => {
        |_, _, cf, n| {
            want_args(n, true, 2)?;
            let (i, zoom) = (int_arg(cf, 1)?, float_arg(cf, 2)?);
            stop_at(&mut layer_of(cf)?.$list.borrow_mut(), i)?.set_zoom(zoom);
            Ok(0)
        }
    };
    (zoom $list:ident) => {
        |_, _, cf, n| {
            want_args(n, true, 1)?;
            let i = int_arg(cf, 1)?;
            let v = stop_at(&mut layer_of(cf)?.$list.borrow_mut(), i)?.zoom;
            ret_float(cf, v)
        }
    };
    (channel $k:literal) => {
        |_, _, cf, n| {
            want_args(n, true, 1)?;
            let i = int_arg(cf, 1)?;
            let v = stop_at(&mut layer_of(cf)?.fill.borrow_mut(), i)?.rgba[$k];
            ret_int(cf, v)
        }
    };
}

/// A TextureStop's texture path at `index`
fn texture_path(cf: &FrameRef, n: i32) -> Result<Option<String>, Fail> {
    want_args(n, true, 1)?;
    let i = int_arg(cf, 1)?;
    let layer = layer_of(cf)?;
    let mut list = layer.texture.borrow_mut();
    Ok(stop_at(&mut list, i)?.texture_path.clone())
}

/// `TextureScaling.valueOf(scalingStr)`
fn scaling(v: Option<String>) -> Result<&'static str, Fail> {
    match v.as_deref() {
        Some("IsoGridSquare") => Ok("IsoGridSquare"),
        Some("ScreenPixel") => Ok("ScreenPixel"),
        None => Err(npe()),
        Some(v) => Err(Fail::Java(Throwable::Java {
            class: "java.lang.IllegalArgumentException",
            message: Some(format!(
                "No enum constant zombie.worldMap.styles.WorldMapStyleLayer.TextureScaling.{v}"
            )),
        })),
    }
}

fn world(cf: &FrameRef, n: i32, f: fn([i32; 4]) -> i32) -> Ret {
    want_args(n, true, 0)?;
    ret_int(cf, f(layer_of(cf)?.world.get()))
}

/// The methods of the layer classes; which class has which is the exposed table's.
fn layer_method(name: &str) -> Option<Imp> {
    Some(match name {
        "getTypeString" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            ret_str(cf, Some(layer_of(cf)?.kind.type_string()))
        },
        "getId" | "getID" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            ret_str(cf, layer_of(cf)?.id.borrow().as_deref())
        },
        "setId" => |_, _, cf, n| {
            want_args(n, true, 1)?;
            let v = string_arg(cf, 1)?;
            *layer_of(cf)?.id.borrow_mut() = v;
            Ok(0)
        },
        "getMinZoom" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            ret_float(cf, layer_of(cf)?.min_zoom.get())
        },
        "setMinZoom" => |_, _, cf, n| {
            want_args(n, true, 1)?;
            let v = float_arg(cf, 1)?;
            layer_of(cf)?.min_zoom.set(v);
            Ok(0)
        },
        "setFilter" => |_, _, cf, n| {
            want_args(n, true, 2)?;
            let v = (string_arg(cf, 1)?, string_arg(cf, 2)?);
            *layer_of(cf)?.filter.borrow_mut() = v;
            Ok(0)
        },
        "getFilterKey" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            ret_str(cf, layer_of(cf)?.filter.borrow().0.as_deref())
        },
        "getFilterValue" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            ret_str(cf, layer_of(cf)?.filter.borrow().1.as_deref())
        },
        "addFill" => |_, _, cf, n| {
            want_args(n, true, 5)?;
            let zoom = float_arg(cf, 1)?;
            let rgba = [
                int_arg(cf, 2)?,
                int_arg(cf, 3)?,
                int_arg(cf, 4)?,
                int_arg(cf, 5)?,
            ];
            layer_of(cf)?
                .fill
                .borrow_mut()
                .push(ColorStop { zoom, rgba });
            Ok(0)
        },
        "addLineWidth" | "addScale" => |_, _, cf, n| {
            want_args(n, true, 2)?;
            let (zoom, f) = (float_arg(cf, 1)?, float_arg(cf, 2)?);
            layer_of(cf)?
                .floats
                .borrow_mut()
                .push(FloatStop { zoom, f });
            Ok(0)
        },
        // addTexture(zoom, path), and a polygon's (zoom, path, scaling)
        "addTexture" => |_, _, cf, n| {
            if n != 4 || layer_of(cf)?.kind != LayerKind::Polygon {
                want_args(n, true, 2)?;
            }
            let (zoom, texture_path) = (float_arg(cf, 1)?, string_arg(cf, 2)?);
            // Texture.getTexture(null) throws: no stop is added
            if texture_path.is_none() {
                return Err(npe());
            }
            let scaling = if n == 4 {
                scaling(string_arg(cf, 3)?)?
            } else {
                "IsoGridSquare"
            };
            layer_of(cf)?.texture.borrow_mut().push(TextureStop {
                zoom,
                texture_path,
                scaling,
            });
            Ok(0)
        },
        "getFillStops" => stops!(len fill),
        "removeFill" => stops!(remove fill),
        "removeAllFill" => stops!(clear fill),
        "moveFill" => stops!(shift fill),
        "setFillZoom" => stops!(set_zoom fill),
        "getFillZoom" => stops!(zoom fill),
        "getFillRed" => stops!(channel 0),
        "getFillGreen" => stops!(channel 1),
        "getFillBlue" => stops!(channel 2),
        "getFillAlpha" => stops!(channel 3),
        "setFillRGBA" => |_, _, cf, n| {
            want_args(n, true, 5)?;
            let i = int_arg(cf, 1)?;
            let rgba = [
                int_arg(cf, 2)?,
                int_arg(cf, 3)?,
                int_arg(cf, 4)?,
                int_arg(cf, 5)?,
            ];
            stop_at(&mut layer_of(cf)?.fill.borrow_mut(), i)?.rgba = rgba;
            Ok(0)
        },
        "getScaleStops" => stops!(len floats),
        "removeScale" => stops!(remove floats),
        "moveScale" => stops!(shift floats),
        "setScaleZoom" => stops!(set_zoom floats),
        "setScaleValue" => |_, _, cf, n| {
            want_args(n, true, 2)?;
            let (i, v) = (int_arg(cf, 1)?, int_arg(cf, 2)?);
            stop_at(&mut layer_of(cf)?.floats.borrow_mut(), i)?.f = clamp(v as f32, 0.0, f32::MAX);
            Ok(0)
        },
        "getTextureStops" => stops!(len texture),
        "removeTexture" => stops!(remove texture),
        "removeAllTexture" => stops!(clear texture),
        "moveTexture" => stops!(shift texture),
        "setTextureZoom" => stops!(set_zoom texture),
        "getTextureZoom" => stops!(zoom texture),
        "getTexturePath" => |_, _, cf, n| {
            let v = texture_path(cf, n)?;
            ret_str(cf, v.as_deref())
        },
        "setTexturePath" => |_, _, cf, n| {
            want_args(n, true, 2)?;
            let (i, v) = (int_arg(cf, 1)?, string_arg(cf, 2)?);
            let null = v.is_none();
            stop_at(&mut layer_of(cf)?.texture.borrow_mut(), i)?.texture_path = v;
            // Texture.getTexture(null) throws, with the path already set
            if null {
                return Err(npe());
            }
            Ok(0)
        },
        // PLACEHOLDER: the texture is looked up when asked, not when the path was set, and through getSharedTexture
        "getTexture" => |s, _, cf, n| {
            let texture = match texture_path(cf, n)? {
                Some(path) => super::instance_item::shared_texture(s, &path)?,
                None => None,
            };
            ret(cf, super::instance_item::texture_value(s, texture.as_ref()))
        },
        "getTextureScaling" => |_, _, cf, n| {
            want_args(n, true, 1)?;
            let i = int_arg(cf, 1)?;
            let v = stop_at(&mut layer_of(cf)?.texture.borrow_mut(), i)?.scaling;
            ret_str(cf, Some(v))
        },
        "setTextureScaling" => |_, _, cf, n| {
            want_args(n, true, 2)?;
            let (i, v) = (int_arg(cf, 1)?, string_arg(cf, 2)?);
            let layer = layer_of(cf)?;
            let mut list = layer.texture.borrow_mut();
            stop_at(&mut list, i)?.scaling = scaling(v)?;
            Ok(0)
        },
        "setBoundsInSquares" => |_, _, cf, n| {
            want_args(n, true, 4)?;
            layer_of(cf)?.world.set([
                int_arg(cf, 1)?,
                int_arg(cf, 2)?,
                int_arg(cf, 3)?,
                int_arg(cf, 4)?,
            ]);
            Ok(0)
        },
        "getMinXInSquares" => |_, _, cf, n| world(cf, n, |w| w[0]),
        "getMinYInSquares" => |_, _, cf, n| world(cf, n, |w| w[1]),
        "getMaxXInSquares" => |_, _, cf, n| world(cf, n, |w| w[2]),
        "getMaxYInSquares" => |_, _, cf, n| world(cf, n, |w| w[3]),
        "getWidthInSquares" => |_, _, cf, n| world(cf, n, |w| w[2].wrapping_sub(w[0])),
        "getHeightInSquares" => |_, _, cf, n| world(cf, n, |w| w[3].wrapping_sub(w[1])),
        "setTile" => |_, _, cf, n| {
            want_args(n, true, 1)?;
            layer_of(cf)?.tile.set(bool_arg(cf, 1)?);
            Ok(0)
        },
        "isTile" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            ret_bool(cf, layer_of(cf)?.tile.get())
        },
        "setUseWorldBounds" => |_, _, cf, n| {
            want_args(n, true, 1)?;
            layer_of(cf)?.use_world_bounds.set(bool_arg(cf, 1)?);
            Ok(0)
        },
        "isUseWorldBounds" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            ret_bool(cf, layer_of(cf)?.use_world_bounds.get())
        },
        "getPyramidFileName" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            ret_str(cf, layer_of(cf)?.file_name.borrow().as_deref())
        },
        "setPyramidFileName" => |_, _, cf, n| {
            want_args(n, true, 1)?;
            let v = string_arg(cf, 1)?;
            *layer_of(cf)?.file_name.borrow_mut() = v;
            Ok(0)
        },
        "getFont" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let font = *layer_of(cf)?.font.borrow();
            ret(cf, font_object(s, font))
        },
        // WorldMapTextStyleLayerV1.setFont. NOT PORTED: the symbols' layout it invalidates (the map has none here)
        "setFont" => |_, _, cf, n| {
            want_args(n, true, 1)?;
            let v = match cf.get(1) {
                Object::Nil => None,
                Object::Userdata(u) => match u.as_any().downcast_ref::<JavaEnum>() {
                    Some(e) if e.class.name == "zombie.ui.UIFont" => Some(e.name),
                    _ => return Err(type_error("UIFont", &Object::Userdata(u.clone()))),
                },
                o => return Err(type_error("UIFont", &o)),
            };
            *layer_of(cf)?.font.borrow_mut() = v;
            Ok(0)
        },
        "getLineHeight" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            ret_int(cf, layer_of(cf)?.line_height.get())
        },
        "setLineHeight" => |_, _, cf, n| {
            want_args(n, true, 1)?;
            layer_of(cf)?.line_height.set(int_arg(cf, 1)?);
            Ok(0)
        },
        _ => return None,
    })
}

fn font_object(s: &JavaStatics, font: Option<&'static str>) -> Object {
    font.map_or(Object::Nil, |f| s.field("zombie.ui.UIFont", f))
}

/// zombie.worldMap.UIWorldMapV1.getStyleAPI, and V3's: the one object of each API object
pub(super) fn style_api(cf: &FrameRef, n: i32) -> Ret {
    use crate::zombie::world_map::ui_world_map::UIWorldMapApi;
    want_args(n, true, 0)?;
    let u = this::<UIWorldMapApi>(cf)?;
    let api = u.as_any().downcast_ref::<UIWorldMapApi>();
    let api = api.ok_or_else(npe)?;
    let ui = api.ui.upgrade().ok_or_else(npe)?;
    let style = api
        .style
        .get_or_init(|| Rc::new(StyleObject::new(api.version == 3, ui.style.clone())));
    ret(cf, ud(style.clone()))
}

pub fn instance_method(class: &str, name: &str) -> Option<Imp> {
    match class {
        V1 | V2 => style_method(name),
        _ if class.starts_with("zombie.worldMap.styles.WorldMapStyleV") => layer_method(name),
        _ => None,
    }
}
