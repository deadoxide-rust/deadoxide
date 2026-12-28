//! The character-creation classes the main menu's Lua reaches: HairStyles, HairStyle, BeardStyles, BeardStyle and the
//! LuaManager.GlobalObject functions over them (zombie::core::skinnedmodel::population). Each style is one Lua value
//! (the instance's object, found again by its list and index).
use std::cell::RefCell;
use std::rc::Rc;

use super::exposed_client::static_args;
use super::exposed_methods::{
    hash, npe, ret, ret_bool, ret_int, ret_str, string_arg, translator_get_text, ud, want_args,
    with_this, ArrayListObject,
};
use super::exposer::{class_named, Fail, Imp, JavaStatics};
use crate::se::krka::kahlua::vm::coroutine::FrameRef;
use crate::se::krka::kahlua::vm::object::{JavaClass, Object, Throwable, Userdata};
use crate::zombie::characters::hair_outfit_definitions::VisualFail;
use crate::zombie::core::immutable_color::ImmutableColor;
use crate::zombie::core::skinnedmodel::population::beard_styles::{BeardStyle, BeardStyles};
use crate::zombie::core::skinnedmodel::population::hair_styles::{HairStyle, HairStyles};
use crate::zombie::core::skinnedmodel::population::outfit_rng::OutfitRng;
use crate::zombie::core::skinnedmodel::visual::human_visual::{LiveHumanVisual, VisualRefs};
use crate::zombie::core::skinnedmodel::visual::item_visual::ItemVisual;
use crate::zombie::game_window::Shared;

/// Which list of the instance a style comes from.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum StyleList {
    MaleHair,
    FemaleHair,
    Beard,
}

/// HairStyles.instance or BeardStyles.instance as a Lua value (one each).
pub struct StylesObject(pub StyleList);

impl Userdata for StylesObject {
    fn class(&self) -> &'static JavaClass {
        class_named(match self.0 {
            StyleList::Beard => "zombie.core.skinnedmodel.population.BeardStyles",
            _ => "zombie.core.skinnedmodel.population.HairStyles",
        })
    }
    fn java_to_string(&self) -> String {
        format!("{}@{:x}", self.class().name, hash(self))
    }
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
}

/// A HairStyle or BeardStyle of the instance as a Lua value.
pub struct StyleObject {
    pub list: StyleList,
    pub index: usize,
}

impl Userdata for StyleObject {
    fn class(&self) -> &'static JavaClass {
        class_named(match self.list {
            StyleList::Beard => "zombie.core.skinnedmodel.population.BeardStyle",
            _ => "zombie.core.skinnedmodel.population.HairStyle",
        })
    }
    fn java_to_string(&self) -> String {
        format!("{}@{:x}", self.class().name, hash(self))
    }
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
}

/// The Lua objects of the styles handed out, so each is the same value every time.
#[derive(Default)]
pub struct StyleObjects {
    styles: std::collections::HashMap<(StyleList, usize), Rc<StyleObject>>,
    hair: Option<Rc<StylesObject>>,
    beard: Option<Rc<StylesObject>>,
}

fn shared(s: &Rc<JavaStatics>) -> Option<Rc<crate::zombie::game_window::ClientStartup>> {
    s.state
        .client
        .borrow()
        .clone()
        .filter(|c| c.shared.get().is_some())
}

fn with_shared<T>(s: &Rc<JavaStatics>, f: impl FnOnce(&Shared) -> T) -> Option<T> {
    let c = shared(s)?;
    c.shared.get().map(f)
}

fn style_object(s: &Rc<JavaStatics>, list: StyleList, index: usize) -> Object {
    let mut m = s.state.style_objects.borrow_mut();
    ud(m.styles
        .entry((list, index))
        .or_insert_with(|| Rc::new(StyleObject { list, index }))
        .clone())
}

fn hair_list(h: &HairStyles, list: StyleList) -> &[HairStyle] {
    match list {
        StyleList::FemaleHair => &h.female_styles,
        _ => &h.male_styles,
    }
}

/// The sort LuaManager.GlobalObject.getAllHairStyles/getAllBeardStyles run (List.sort, stable): unnamed first, else
/// the translations `<prefix><name>` by String.compareTo. Returns the names in that order.
fn sorted_names(
    s: &Rc<JavaStatics>,
    names: Vec<String>,
    prefix: &str,
) -> Result<Vec<String>, Fail> {
    let mut keys = Vec::with_capacity(names.len());
    for n in &names {
        keys.push(if n.is_empty() {
            None
        } else {
            Some(
                translator_get_text(s, &format!("{prefix}{n}"), &[])?
                    .encode_utf16()
                    .collect::<Vec<u16>>(),
            )
        });
    }
    let mut idx: Vec<usize> = (0..names.len()).collect();
    idx.sort_by(|&a, &b| match (&keys[a], &keys[b]) {
        (None, _) => std::cmp::Ordering::Less,
        (_, None) => std::cmp::Ordering::Greater,
        (Some(x), Some(y)) => x.cmp(y),
    });
    Ok(idx.into_iter().map(|i| names[i].clone()).collect())
}

pub(super) fn string_list(v: Vec<String>) -> Object {
    ud(Rc::new(ArrayListObject(RefCell::new(
        v.into_iter().map(|n| Object::str(&n)).collect(),
    ))))
}

/// LuaManager.GlobalObject's functions this module owns.
pub fn global(name: &str) -> Option<Imp> {
    Some(match name {
        // getAllHairStyles(boolean female): the gender's style names sorted by `IGUI_Hair_<name>`; empty without
        // the instance
        "getAllHairStyles" => |s, _, cf, n| {
            static_args(n, 1)?;
            let female = super::exposed_methods::bool_arg(cf, 0)?;
            let names = with_shared(s, |sh| {
                sh.hair_styles.as_ref().map(|h| {
                    let l = if female {
                        &h.female_styles
                    } else {
                        &h.male_styles
                    };
                    l.iter().map(|x| x.name.clone()).collect::<Vec<_>>()
                })
            })
            .flatten();
            let v = match names {
                Some(n) => sorted_names(s, n, "IGUI_Hair_")?,
                None => Vec::new(),
            };
            ret(cf, string_list(v))
        },
        // getAllBeardStyles: the style names sorted by `IGUI_Beard_<name>` (the unnamed "no beard" first)
        "getAllBeardStyles" => |s, _, cf, n| {
            static_args(n, 0)?;
            let names = with_shared(s, |sh| {
                sh.beard_styles
                    .as_ref()
                    .map(|b| b.styles.iter().map(|x| x.name.clone()).collect::<Vec<_>>())
            })
            .flatten();
            let v = match names {
                Some(n) => sorted_names(s, n, "IGUI_Beard_")?,
                None => Vec::new(),
            };
            ret(cf, string_list(v))
        },
        "getHairStylesInstance" => |s, _, cf, n| {
            static_args(n, 0)?;
            if with_shared(s, |sh| sh.hair_styles.is_some()) != Some(true) {
                return ret(cf, Object::Nil);
            }
            let mut m = s.state.style_objects.borrow_mut();
            let o = m
                .hair
                .get_or_insert_with(|| Rc::new(StylesObject(StyleList::FemaleHair)))
                .clone();
            ret(cf, ud(o))
        },
        "getBeardStylesInstance" => |s, _, cf, n| {
            static_args(n, 0)?;
            if with_shared(s, |sh| sh.beard_styles.is_some()) != Some(true) {
                return ret(cf, Object::Nil);
            }
            let mut m = s.state.style_objects.borrow_mut();
            let o = m
                .beard
                .get_or_insert_with(|| Rc::new(StylesObject(StyleList::Beard)))
                .clone();
            ret(cf, ud(o))
        },
        _ => return None,
    })
}

/// The receiver style's data.
pub(super) fn with_style<T>(
    s: &Rc<JavaStatics>,
    cf: &FrameRef,
    hair: impl FnOnce(&HairStyle) -> T,
    beard: impl FnOnce(&BeardStyle) -> T,
) -> Result<T, Fail> {
    let (list, index) = with_this!(cf, StyleObject, o, (o.list, o.index));
    with_shared(s, |sh| match list {
        StyleList::Beard => sh
            .beard_styles
            .as_ref()
            .and_then(|b| b.styles.get(index))
            .map(beard),
        l => sh
            .hair_styles
            .as_ref()
            .and_then(|h| hair_list(h, l).get(index))
            .map(hair),
    })
    .flatten()
    .ok_or_else(npe)
}

/// HairStyles.getAllMaleStyles / getAllFemaleStyles and BeardStyles.getAllStyles on the instance
pub(super) fn list_styles(s: &Rc<JavaStatics>, list: StyleList) -> Result<Object, Fail> {
    let len = with_shared(s, |sh| match list {
        StyleList::Beard => sh.beard_styles.as_ref().map(|b| b.styles.len()),
        l => sh.hair_styles.as_ref().map(|h| hair_list(h, l).len()),
    })
    .flatten()
    .ok_or_else(npe)?;
    let all = (0..len).map(|i| style_object(s, list, i)).collect();
    Ok(ud(Rc::new(ArrayListObject(RefCell::new(all)))))
}

/// HairStyles.FindFemaleStyle / FindMaleStyle and BeardStyles.FindStyle on the instance: the style or null.
fn find(s: &Rc<JavaStatics>, cf: &FrameRef, list: StyleList) -> super::exposer::Ret {
    let name = string_arg(cf, 1)?;
    let index = with_shared(s, |sh| match list {
        StyleList::Beard => sh.beard_styles.as_ref().and_then(|b: &BeardStyles| {
            let f = b.find_style(name.as_deref())?;
            b.styles.iter().position(|x| std::ptr::eq(x, f))
        }),
        l => sh.hair_styles.as_ref().and_then(|h| {
            let f = if l == StyleList::FemaleHair {
                h.find_female_style(name.as_deref())
            } else {
                h.find_male_style(name.as_deref())
            }?;
            hair_list(h, l).iter().position(|x| std::ptr::eq(x, f))
        }),
    })
    .flatten();
    match index {
        Some(i) => ret(cf, style_object(s, list, i)),
        None => ret(cf, Object::Nil),
    }
}

/// The instance methods this module owns.
pub fn instance_method(class: &str, name: &str) -> Option<Imp> {
    if class == "zombie.core.skinnedmodel.visual.HumanVisual" {
        return human_visual_method(name);
    }
    Some(match (class, name) {
        ("zombie.core.skinnedmodel.population.HairStyles", "FindFemaleStyle") => |s, _, cf, n| {
            want_args(n, true, 1)?;
            find(s, cf, StyleList::FemaleHair)
        },
        ("zombie.core.skinnedmodel.population.HairStyles", "FindMaleStyle") => |s, _, cf, n| {
            want_args(n, true, 1)?;
            find(s, cf, StyleList::MaleHair)
        },
        ("zombie.core.skinnedmodel.population.BeardStyles", "FindStyle") => |s, _, cf, n| {
            want_args(n, true, 1)?;
            find(s, cf, StyleList::Beard)
        },
        (
            "zombie.core.skinnedmodel.population.HairStyle"
            | "zombie.core.skinnedmodel.population.BeardStyle",
            "getName",
        ) => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let v = with_style(s, cf, |h| h.name.clone(), |b| b.name.clone())?;
            ret_str(cf, Some(&v))
        },
        (
            "zombie.core.skinnedmodel.population.HairStyle"
            | "zombie.core.skinnedmodel.population.BeardStyle",
            "getLevel",
        ) => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let v = with_style(s, cf, |h| h.level, |b| b.level)?;
            ret_int(cf, v)
        },
        // isValid: model and texture not null or whitespace
        (
            "zombie.core.skinnedmodel.population.HairStyle"
            | "zombie.core.skinnedmodel.population.BeardStyle",
            "isValid",
        ) => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let ok = |m: &Option<String>, t: &Option<String>| {
                !crate::zombie::util::string_utils::is_null_or_whitespace(m.as_deref())
                    && !crate::zombie::util::string_utils::is_null_or_whitespace(t.as_deref())
            };
            let v = with_style(
                s,
                cf,
                |h| ok(&h.model, &h.texture),
                |b| ok(&b.model, &b.texture),
            )?;
            ret_bool(cf, v)
        },
        ("zombie.core.skinnedmodel.population.HairStyle", "isNoChoose") => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let v = with_style(s, cf, |h| h.no_choose, |_| false)?;
            ret_bool(cf, v)
        },
        ("zombie.core.skinnedmodel.population.HairStyle", "isAttachedHair") => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let v = with_style(s, cf, |h| h.attached_hair, |_| false)?;
            ret_bool(cf, v)
        },
        ("zombie.core.skinnedmodel.population.HairStyle", "isGrowReference") => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let v = with_style(s, cf, |h| h.grow_reference, |_| false)?;
            ret_bool(cf, v)
        },
        _ => return None,
    })
}

/// A SurvivorDesc's zombie.core.skinnedmodel.visual.HumanVisual as a Lua value (`desc.getHumanVisual()`, one value
/// per descriptor): `owner` is the descriptor's Lua value, whose LiveHumanVisual it reads and writes.
pub struct HumanVisualObject {
    pub owner: Rc<dyn Userdata>,
}

impl Userdata for HumanVisualObject {
    fn class(&self) -> &'static JavaClass {
        class_named("zombie.core.skinnedmodel.visual.HumanVisual")
    }
    fn java_to_string(&self) -> String {
        format!(
            "zombie.core.skinnedmodel.visual.HumanVisual@{:x}",
            hash(self)
        )
    }
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
}

/// SurvivorDesc.HairCommonColors' colours.
pub fn hair_common_colors(s: &Rc<JavaStatics>) -> Vec<ImmutableColor> {
    match s.field("zombie.characters.SurvivorDesc", "HairCommonColors") {
        Object::Userdata(u) => u
            .as_any()
            .downcast_ref::<ArrayListObject>()
            .map(|l| {
                l.0.borrow()
                    .iter()
                    .filter_map(|o| match o {
                        Object::Userdata(c) => c
                            .as_any()
                            .downcast_ref::<super::exposed_boot::ImmutableColorObject>()
                            .map(|c| c.0),
                        _ => None,
                    })
                    .collect()
            })
            .unwrap_or_default(),
        _ => Vec::new(),
    }
}

/// SurvivorDesc.getHumanVisual: the descriptor's visual (the same Lua value each time).
pub fn human_visual_object(s: &Rc<JavaStatics>, owner: &Rc<dyn Userdata>) -> Object {
    let key = Rc::as_ptr(owner) as *const () as usize;
    let mut m = s.state.human_visual_objects.borrow_mut();
    ud(m.entry(key)
        .or_insert_with(|| {
            Rc::new(HumanVisualObject {
                owner: owner.clone(),
            })
        })
        .clone())
}

/// Runs `f` on the receiver HumanVisual's live fields, with its owner's gender, OutfitRNG and what its lazy getters
/// read (`VisualRefs`: no skins, see zombie::core::skinnedmodel::visual::human_visual).
fn with_visual<T>(
    s: &Rc<JavaStatics>,
    cf: &FrameRef,
    f: impl FnOnce(&mut LiveHumanVisual, bool, &mut OutfitRng, &VisualRefs) -> Result<T, VisualFail>,
) -> Result<T, Fail> {
    let owner = with_this!(cf, HumanVisualObject, v, v.owner.clone());
    let desc = owner
        .as_any()
        .downcast_ref::<super::exposed_boot::SurvivorDescObject>()
        .ok_or_else(|| {
            visual_fail(VisualFail::NotPorted(
                "not ported: this HumanVisual method of an IsoPlayer".into(),
            ))
        })?;
    let colors = hair_common_colors(s);
    let client = s.state.client.borrow().clone();
    let sh = client.as_ref().and_then(|c| c.shared.get());
    let refs = VisualRefs {
        hair_styles: sh.and_then(|x| x.hair_styles.as_ref()),
        beard_styles: sh.and_then(|x| x.beard_styles.as_ref()),
        hair_common_colors: &colors,
        female_skins: &[],
        male_skins: &[],
    };
    let mut d = desc.0.borrow_mut();
    let female = d.female;
    let r = f(
        &mut d.human_visual,
        female,
        &mut s.state.outfit_rng.borrow_mut(),
        &refs,
    );
    r.map_err(visual_fail)
}

pub fn visual_fail(e: VisualFail) -> Fail {
    match e {
        VisualFail::Java { class, message } => Fail::Java(Throwable::Java { class, message }),
        VisualFail::NotPorted(m) => Fail::Lua(Throwable::runtime(m)),
    }
}

fn ret_imm(cf: &FrameRef, c: ImmutableColor) -> super::exposer::Ret {
    ret(
        cf,
        ud(Rc::new(super::exposed_boot::ImmutableColorObject(c))),
    )
}

/// zombie.core.skinnedmodel.visual.HumanVisual.addBodyVisualFromItemType with addBodyVisualFromClothingItemName (the
/// item of the clothing asset is taken to be the one asked for), ClothingItemReference.randomize of a reference without
/// sub items and ItemVisual.synchWithOutfit: the stubble of the character creation.
fn add_body_visual(s: &Rc<JavaStatics>, cf: &FrameRef, item_type: &str) -> Result<(), Fail> {
    let index = {
        let client = s.state.client.borrow().clone().ok_or_else(npe)?;
        let shared = client.shared.get().ok_or_else(npe)?;
        shared.item_by_full_type.get(item_type).copied()
    };
    let Some(index) = index else { return Ok(()) };
    super::exposed_boot::load_clothing_assets(s)?;
    let assets = s.state.menu_clothing_assets.borrow();
    let Some((assets, decals)) = assets.as_ref() else {
        return Ok(());
    };
    let Some(asset) = assets.get(index).and_then(Option::as_ref) else {
        return Ok(());
    };
    let name = asset.mame.clone().unwrap_or_default();
    with_visual(s, cf, |v, _, rng, _| {
        if v.body_visuals.iter().any(|x| x.clothing_item_name == name) {
            return Ok(());
        }
        // `active`: a draw nothing here reads
        rng.next_float(0.0, 1.0);
        let mut visual = ItemVisual {
            full_type: item_type.into(),
            clothing_item_name: name,
            ..ItemVisual::default()
        };
        if asset.allow_random_hue {
            visual.hue = rng.next(200) as f32 / 100.0 - 1.0;
        }
        if asset.allow_random_tint {
            return Err(VisualFail::NotPorted(
                "not ported: a body visual with a random tint".into(),
            ));
        }
        visual.tint = Some([255; 3]);
        let mut pick = |all: &[String]| {
            let one = rng.pick_random(all);
            let at = one.and_then(|o| all.iter().position(|x| *x == o));
            at.map_or(-1, |i| i as i32)
        };
        visual.base_texture = pick(&asset.base_textures);
        visual.texture_choice = pick(&asset.texture_choices);
        let group = asset.decal_group.as_deref().unwrap_or("");
        if !crate::zombie::util::string_utils::is_null_or_whitespace(Some(group)) {
            let decals = decals
                .as_ref()
                .ok_or_else(|| VisualFail::NotPorted("not ported: ClothingDecals".into()))?;
            visual.decal = decals
                .get_random_decal(group, rng)
                .map_err(VisualFail::NotPorted)?;
        }
        v.body_visuals.push(visual);
        Ok(())
    })
}

/// HumanVisual's color setters assign the nullable ImmutableColor argument without another random draw.
fn set_visual_color(
    s: &Rc<JavaStatics>,
    cf: &FrameRef,
    count: i32,
    field: fn(&mut LiveHumanVisual) -> &mut Option<ImmutableColor>,
) -> super::exposer::Ret {
    want_args(count, true, 1)?;
    let argument = cf.get(1);
    let color = match &argument {
        Object::Nil => None,
        Object::Userdata(value) => Some(
            value
                .as_any()
                .downcast_ref::<super::exposed_boot::ImmutableColorObject>()
                .ok_or_else(|| super::exposed_methods::type_error("ImmutableColor", &argument))?
                .0,
        ),
        _ => {
            return Err(super::exposed_methods::type_error(
                "ImmutableColor",
                &argument,
            ))
        }
    };
    with_visual(s, cf, |visual, _, _, _| {
        *field(visual) = color;
        Ok(())
    })?;
    Ok(0)
}

/// HumanVisual's instance methods on a SurvivorDesc's visual; on an IsoPlayer's (`baseVisual`) only getHairModel and
/// getBeardModel (the others NOT PORTED: an error).
pub fn human_visual_method(name: &str) -> Option<Imp> {
    Some(match name {
        "getSkinTextureIndex" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let v = with_visual(s, cf, |v, _, _, _| Ok(v.skin_texture))?;
            ret_int(cf, v)
        },
        // clear: every field of the visual but its outfit (no blood, dirt or holes on the menu's descriptor)
        "clear" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            with_visual(s, cf, |v, _, _, _| {
                *v = LiveHumanVisual {
                    outfit: v.outfit.take(),
                    ..Default::default()
                };
                Ok(())
            })?;
            Ok(0)
        },
        "setSkinTextureIndex" => |s, _, cf, n| {
            want_args(n, true, 1)?;
            let i = super::exposed_methods::int_arg(cf, 1)?;
            with_visual(s, cf, |v, _, _, _| {
                v.skin_texture = i;
                Ok(())
            })?;
            Ok(0)
        },
        "getBodyHairIndex" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let v = with_visual(s, cf, |v, _, _, _| Ok(v.body_hair))?;
            ret_int(cf, v)
        },
        "setBodyHairIndex" => |s, _, cf, n| {
            want_args(n, true, 1)?;
            let i = super::exposed_methods::int_arg(cf, 1)?;
            with_visual(s, cf, |v, _, _, _| {
                v.body_hair = i;
                Ok(())
            })?;
            Ok(0)
        },
        // addBodyVisualFromItemType. NOT PORTED: the ItemVisual it gives back (no script reads it)
        "addBodyVisualFromItemType" => |s, _, cf, n| {
            want_args(n, true, 1)?;
            let t = string_arg(cf, 1)?.ok_or_else(npe)?;
            add_body_visual(s, cf, &t)?;
            ret(cf, Object::Nil)
        },
        // hasBodyVisualFromItemType: a body visual of that item type
        "hasBodyVisualFromItemType" => |s, _, cf, n| {
            want_args(n, true, 1)?;
            let t = string_arg(cf, 1)?.ok_or_else(npe)?;
            let v = with_visual(s, cf, |v, _, _, _| {
                Ok(v.body_visuals.iter().any(|x| x.full_type == t))
            })?;
            ret_bool(cf, v)
        },
        // removeBodyVisualFromItemType: the first one of that item type; the ItemVisual it gives back is NOT PORTED
        "removeBodyVisualFromItemType" => |s, _, cf, n| {
            want_args(n, true, 1)?;
            let t = string_arg(cf, 1)?.ok_or_else(npe)?;
            with_visual(s, cf, |v, _, _, _| {
                if let Some(i) = v.body_visuals.iter().position(|x| x.full_type == t) {
                    v.body_visuals.remove(i);
                }
                Ok(())
            })?;
            Ok(0)
        },
        "setHairColor" => |s, _, cf, n| set_visual_color(s, cf, n, |v| &mut v.hair_color),
        "setBeardColor" => |s, _, cf, n| set_visual_color(s, cf, n, |v| &mut v.beard_color),
        "setNaturalHairColor" => {
            |s, _, cf, n| set_visual_color(s, cf, n, |v| &mut v.natural_hair_color)
        }
        "setNaturalBeardColor" => {
            |s, _, cf, n| set_visual_color(s, cf, n, |v| &mut v.natural_beard_color)
        }
        "getHairColor" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let c = with_visual(s, cf, |v, _, rng, refs| v.get_hair_color(rng, refs))?;
            ret_imm(cf, c)
        },
        "getNaturalHairColor" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let c = with_visual(s, cf, |v, _, rng, refs| v.get_natural_hair_color(rng, refs))?;
            ret_imm(cf, c)
        },
        "getNaturalBeardColor" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let c = with_visual(s, cf, |v, _, rng, refs| {
                v.get_natural_beard_color(rng, refs)
            })?;
            ret_imm(cf, c)
        },
        // getBeardColor: `getHairColor()` when null
        "getBeardColor" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let c = with_visual(s, cf, |v, _, rng, refs| {
                if let Some(c) = v.beard_color {
                    return Ok(c);
                }
                let c = v.get_hair_color(rng, refs)?;
                v.beard_color = Some(c);
                Ok(c)
            })?;
            ret_imm(cf, c)
        },
        "getHairModel" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let owner = with_this!(cf, HumanVisualObject, v, v.owner.clone());
            if let Some(p) = owner
                .as_any()
                .downcast_ref::<super::exposed_player::IsoPlayerObject>()
            {
                let m = p.player.borrow().character.visual.hair_model.clone();
                return ret_str(cf, m.as_deref());
            }
            let m = with_visual(s, cf, |v, female, rng, refs| {
                v.get_hair_model(female, rng, refs)
            })?;
            ret_str(cf, m.as_deref())
        },
        "getBeardModel" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let owner = with_this!(cf, HumanVisualObject, v, v.owner.clone());
            if let Some(p) = owner
                .as_any()
                .downcast_ref::<super::exposed_player::IsoPlayerObject>()
            {
                let m = p.player.borrow().character.visual.beard_model.clone();
                return ret_str(cf, m.as_deref());
            }
            let m = with_visual(s, cf, |v, female, rng, refs| {
                v.get_beard_model(female, rng, refs)
            })?;
            ret_str(cf, m.as_deref())
        },
        "getNonAttachedHair" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let m = with_visual(s, cf, |v, _, _, _| Ok(v.non_attached_hair.clone()))?;
            ret_str(cf, m.as_deref())
        },
        // HumanVisual.setNonAttachedHair: null for a blank name
        "setNonAttachedHair" => |s, _, cf, n| {
            want_args(n, true, 1)?;
            let m = string_arg(cf, 1)?;
            with_visual(s, cf, |v, _, _, _| {
                v.non_attached_hair = m
                    .filter(|m| !crate::zombie::util::string_utils::is_null_or_whitespace(Some(m)));
                Ok(())
            })?;
            Ok(0)
        },
        "setHairModel" => |s, _, cf, n| {
            want_args(n, true, 1)?;
            let m = string_arg(cf, 1)?;
            with_visual(s, cf, |v, _, _, _| {
                v.hair_model = m;
                Ok(())
            })?;
            Ok(0)
        },
        "setBeardModel" => |s, _, cf, n| {
            want_args(n, true, 1)?;
            let m = string_arg(cf, 1)?;
            with_visual(s, cf, |v, _, _, _| {
                v.beard_model = m;
                Ok(())
            })?;
            Ok(0)
        },
        _ => return None,
    })
}
