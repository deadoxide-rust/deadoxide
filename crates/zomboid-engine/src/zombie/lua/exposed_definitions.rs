//! zombie.characters.traits.CharacterTraitDefinition and zombie.characters.professions.CharacterProfessionDefinition
//! as Lua values (the definitions ScriptManager.Load made, `Shared.traits` / `Shared.professions`; one value per
//! definition, found again by its index), with the HashMap<Perk, Integer> of their XP boosts, java.lang.Integer and
//! LuaManager.GlobalObject.transformIntoKahluaTable. Same conventions as `exposed_methods`.
use std::cell::RefCell;
use std::rc::Rc;

use super::exposed_client::static_args;
use super::exposed_methods::{
    hash, npe, ret, ret_bool, ret_int, ret_str, string_arg, type_error, ud, want_args, with_this,
    ArrayListObject,
};
use super::exposer::{class_named, Fail, Imp, JavaObject, JavaStatics, Static};
use crate::se::krka::kahlua::j2se::kahlua_table_impl::KahluaTableImpl;
use crate::se::krka::kahlua::vm::coroutine::FrameRef;
use crate::se::krka::kahlua::vm::object::{JavaClass, Object, Userdata};
use crate::zombie::characters::traits::character_trait_definition::TraitRef;
use crate::zombie::game_window::Shared;
use crate::zombie::scripting::objects::resource_location::ResourceLocation;

const TRAIT_DEF: &str = "zombie.characters.traits.CharacterTraitDefinition";
const PROF_DEF: &str = "zombie.characters.professions.CharacterProfessionDefinition";
const TRAIT: &str = "zombie.scripting.objects.CharacterTrait";
const PROFESSION: &str = "zombie.scripting.objects.CharacterProfession";

/// A definition of `Shared.traits` (`profession` false) or `Shared.professions` as a Lua value.
pub struct DefinitionObject {
    pub profession: bool,
    pub index: usize,
}

impl Userdata for DefinitionObject {
    fn class(&self) -> &'static JavaClass {
        class_named(if self.profession { PROF_DEF } else { TRAIT_DEF })
    }
    fn java_to_string(&self) -> String {
        format!("{}@{:x}", self.class().name, hash(self))
    }
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
}

/// java.util.HashMap as a Lua value: its entries in iteration order. Only getXpBoosts makes one.
pub struct HashMapObject(pub RefCell<Vec<(Object, Object)>>);

impl Userdata for HashMapObject {
    fn class(&self) -> &'static JavaClass {
        class_named("java.util.HashMap")
    }
    fn java_to_string(&self) -> String {
        format!("java.util.HashMap@{:x}", hash(self))
    }
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
}

/// A java.lang.Integer the Lua state holds unconverted (a HashMap value put into a table by rawset).
pub struct IntegerObject(pub i32);

impl Userdata for IntegerObject {
    fn class(&self) -> &'static JavaClass {
        class_named("java.lang.Integer")
    }
    /// Integer.toString
    fn java_to_string(&self) -> String {
        self.0.to_string()
    }
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
}

fn with_shared<T>(s: &Rc<JavaStatics>, f: impl FnOnce(&Shared) -> T) -> Option<T> {
    let c = s.state.client.borrow().clone()?;
    c.shared.get().map(f)
}

/// The one Lua value of definition `index`.
fn definition(s: &Rc<JavaStatics>, profession: bool, index: usize) -> Object {
    let mut m = s.state.definition_objects.borrow_mut();
    ud(m.entry((profession, index))
        .or_insert_with(|| Rc::new(DefinitionObject { profession, index }))
        .clone())
}

/// The registry constant of `class` at location `l`, the object the exposer published for its static field.
pub(super) fn registry_constant(s: &Rc<JavaStatics>, class: &str, l: &ResourceLocation) -> Object {
    use super::exposed_table::{CLASSES, JAVA_CLASSES};
    for e in CLASSES.iter() {
        if JAVA_CLASSES[usize::from(e.class)].name != class {
            continue;
        }
        for (field, st) in e.statics {
            if let Static::Object(_, id) = st {
                if ResourceLocation::of(id).ok().as_ref() == Some(l) {
                    return s.field(class, field);
                }
            }
        }
    }
    Object::Nil
}

/// The registry location of a CharacterTrait / CharacterProfession argument (null: `None`).
pub(super) fn registry_arg(
    cf: &FrameRef,
    i: i32,
    class: &str,
) -> Result<Option<ResourceLocation>, Fail> {
    match cf.get(i) {
        Object::Nil => Ok(None),
        Object::Userdata(u) if u.class().name == class => {
            let o = u.as_any().downcast_ref::<JavaObject>().ok_or_else(npe)?;
            Ok(ResourceLocation::of(o.id).ok())
        }
        o => Err(type_error(class.rsplit('.').next().unwrap_or(class), &o)),
    }
}

/// The XP boosts of a CharacterProfessionDefinition argument (null: a NullPointerException).
pub(super) fn profession_xp_boosts(
    s: &Rc<JavaStatics>,
    o: &Object,
) -> Result<Vec<(&'static str, i32)>, Fail> {
    let index = match o {
        Object::Nil => return Err(npe()),
        Object::Userdata(u) => match u.as_any().downcast_ref::<DefinitionObject>() {
            Some(d) if d.profession => d.index,
            _ => return Err(type_error("CharacterProfessionDefinition", o)),
        },
        o => return Err(type_error("CharacterProfessionDefinition", o)),
    };
    with_shared(s, |sh| {
        sh.professions
            .definitions
            .get(index)
            .map(|d| d.xp_boosts.clone())
    })
    .flatten()
    .ok_or_else(npe)
}

/// The XP boosts of the definition of a CharacterTrait argument, none without one.
pub(super) fn trait_xp_boosts(
    s: &Rc<JavaStatics>,
    o: &Object,
) -> Result<Vec<(&'static str, i32)>, Fail> {
    let Object::Userdata(u) = o else {
        return Err(npe());
    };
    if let Some(d) = u.as_any().downcast_ref::<DefinitionObject>() {
        return with_shared(s, |sh| {
            let d = sh.traits.definitions.get(d.index);
            d.map(|d| d.xp_boosts.clone())
        })
        .flatten()
        .ok_or_else(npe);
    }
    let id = u.as_any().downcast_ref::<super::exposer::JavaObject>();
    let id = id.ok_or_else(|| type_error("CharacterTrait", o))?.id;
    let id = ResourceLocation::of(id).map_err(|_| npe())?;
    let boosts = with_shared(s, |sh| {
        let mut all = sh.traits.definitions.iter();
        all.find(|d| d.character_trait_type == id)
            .map(|d| d.xp_boosts.clone())
    });
    Ok(boosts.flatten().unwrap_or_default())
}

/// `new ArrayList<>(list)` of trait constants (a null stays null).
fn trait_list(s: &Rc<JavaStatics>, l: &[TraitRef]) -> Object {
    let v = l
        .iter()
        .map(|t| {
            t.as_ref()
                .map_or(Object::Nil, |t| registry_constant(s, TRAIT, t))
        })
        .collect();
    ud(Rc::new(ArrayListObject(RefCell::new(v))))
}

/// IListBoxItem.getRightLabel of both definitions: "" for cost 0, else "-cost" for a positive cost, "+|cost|".
fn right_label(cost: i32) -> String {
    if cost == 0 {
        return String::new();
    }
    let before = if cost > 0 { "-" } else { "+" };
    format!("{before}{}", cost.wrapping_abs())
}

/// The receiver definition: (profession, index).
fn this_def(cf: &FrameRef) -> Result<(bool, usize), Fail> {
    Ok(with_this!(cf, DefinitionObject, d, (d.profession, d.index)))
}

/// What a getter reads of either definition.
struct View {
    type_: (&'static str, ResourceLocation),
    display_name: String,
    cost: i32,
    description: Option<String>,
    granted_traits: Vec<TraitRef>,
    xp_boosts: Vec<(&'static str, i32)>,
}

fn view(s: &Rc<JavaStatics>, cf: &FrameRef) -> Result<View, Fail> {
    let (profession, index) = this_def(cf)?;
    with_shared(s, |sh| {
        if profession {
            sh.professions.definitions.get(index).map(|d| View {
                type_: (PROFESSION, d.character_profession_type.clone()),
                display_name: d.display_name.clone(),
                cost: d.cost,
                description: Some(d.description.borrow().clone()),
                granted_traits: d.granted_traits.clone(),
                xp_boosts: d.xp_boosts.clone(),
            })
        } else {
            sh.traits.definitions.get(index).map(|d| View {
                type_: (TRAIT, d.character_trait_type.clone()),
                display_name: d.display_name.clone(),
                cost: d.cost,
                description: d.description.borrow().clone(),
                granted_traits: d.granted_traits.clone(),
                xp_boosts: d.xp_boosts.clone(),
            })
        }
    })
    .flatten()
    .ok_or_else(npe)
}

/// The static methods this module owns.
pub fn static_method(class: &str, name: &str) -> Option<Imp> {
    Some(match (class, name) {
        // getTraits / getProfessions: `new ArrayList<>(characterTraitDefinitions.values())`, the map in insertion
        // order (empty for a Lua state without the client's startup)
        (TRAIT_DEF, "getTraits") => |s, _, cf, n| {
            static_args(n, 0)?;
            let len = with_shared(s, |sh| sh.traits.definitions.len()).unwrap_or(0);
            let v = (0..len).map(|i| definition(s, false, i)).collect();
            ret(cf, ud(Rc::new(ArrayListObject(RefCell::new(v)))))
        },
        (PROF_DEF, "getProfessions") => |s, _, cf, n| {
            static_args(n, 0)?;
            let len = with_shared(s, |sh| sh.professions.definitions.len()).unwrap_or(0);
            let v = (0..len).map(|i| definition(s, true, i)).collect();
            ret(cf, ud(Rc::new(ArrayListObject(RefCell::new(v)))))
        },
        // getCharacterTraitDefinition / getCharacterProfessionDefinition: `map.get(key)`, null when absent
        (TRAIT_DEF, "getCharacterTraitDefinition") => |s, _, cf, n| {
            static_args(n, 1)?;
            let l = registry_arg(cf, 0, TRAIT)?;
            let i = l.and_then(|l| with_shared(s, |sh| sh.traits.get(&l)).flatten());
            ret(cf, i.map_or(Object::Nil, |i| definition(s, false, i)))
        },
        (PROF_DEF, "getCharacterProfessionDefinition") => |s, _, cf, n| {
            static_args(n, 1)?;
            let l = registry_arg(cf, 0, PROFESSION)?;
            let i = l
                .and_then(|l| {
                    with_shared(s, |sh| {
                        sh.professions
                            .definitions
                            .iter()
                            .position(|d| d.character_profession_type == l)
                    })
                })
                .flatten();
            ret(cf, i.map_or(Object::Nil, |i| definition(s, true, i)))
        },
        _ => return None,
    })
}

/// LuaManager.GlobalObject's functions this module owns.
pub fn global(name: &str) -> Option<Imp> {
    Some(match name {
        // transformIntoKahluaTable(HashMap): a new table with each entry rawset (keys and values unconverted)
        "transformIntoKahluaTable" => |s, _, cf, n| {
            static_args(n, 1)?;
            let entries = match cf.get(0) {
                Object::Nil => return Err(npe()),
                Object::Userdata(u) if u.as_any().is::<HashMapObject>() => u
                    .as_any()
                    .downcast_ref::<HashMapObject>()
                    .map(|m| m.0.borrow().clone())
                    .unwrap_or_default(),
                o => return Err(type_error("HashMap", &o)),
            };
            let t = s.platform.new_table();
            for (k, v) in entries {
                KahluaTableImpl::rawset(&t, k, v);
            }
            ret(cf, Object::Table(t))
        },
        _ => return None,
    })
}

/// The instance methods this module owns.
pub fn instance_method(class: &str, name: &str) -> Option<Imp> {
    if (class, name) == ("zombie.characters.SurvivorDesc", "getCharacterProfession") {
        // zombie.characters.SurvivorDesc.getCharacterProfession: a new descriptor is unemployed.
        return Some(|s, _, cf, n| {
            want_args(n, true, 0)?;
            let profession = super::exposed_boot::with_desc(cf, |d| d.profession.clone())?;
            let profession = if profession.is_empty() {
                s.field(PROFESSION, "UNEMPLOYED")
            } else {
                ResourceLocation::of(&profession)
                    .ok()
                    .map_or(Object::Nil, |location| {
                        registry_constant(s, PROFESSION, &location)
                    })
            };
            ret(cf, profession)
        });
    }
    if class == "java.lang.Integer" {
        return match name {
            "intValue" => Some(|_, _, cf, n| {
                want_args(n, true, 0)?;
                let v = with_this!(cf, IntegerObject, i, i.0);
                ret_int(cf, v)
            }),
            _ => None,
        };
    }
    if class != TRAIT_DEF && class != PROF_DEF {
        return None;
    }
    Some(match name {
        "getType" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let (c, l) = view(s, cf)?.type_;
            ret(cf, registry_constant(s, c, &l))
        },
        "getUIName" | "getLabel" | "getLeftLabel" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            ret_str(cf, Some(&view(s, cf)?.display_name))
        },
        // CharacterProfessionDefinition.getTexture: what the constructor set, Texture.trygetTexture of a non-empty
        // icon path (else null). CharacterTraitDefinition.getTexture: getSharedTexture of
        // `media/ui/Traits/trait_<the trait's registry path, lower case>.png`, else of trait_generic.png. Looked up
        // here rather than at load (the port's definitions keep no texture); setTexture is not ported
        "getTexture" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let (profession, index) = this_def(cf)?;
            let key = with_shared(s, |sh| {
                if profession {
                    sh.professions
                        .definitions
                        .get(index)
                        .map(|d| d.icon_path_name.clone())
                } else {
                    sh.traits
                        .definitions
                        .get(index)
                        .map(|d| Some(crate::java::to_lower_case(&d.character_trait_type.path)))
                }
            })
            .flatten()
            .ok_or_else(npe)?;
            let Some(client) = s.state.client.borrow().clone() else {
                return ret(cf, Object::Nil);
            };
            let mut textures = client.textures.borrow_mut();
            let t = match key {
                Some(icon) if profession && !icon.is_empty() => {
                    textures.try_get_texture(&client.fs, &icon)
                }
                _ if profession => None,
                Some(name) => textures
                    .get_shared_texture(
                        &client.fs,
                        Some(&format!("media/ui/Traits/trait_{name}.png")),
                    )
                    .or_else(|| {
                        textures.get_shared_texture(
                            &client.fs,
                            Some("media/ui/Traits/trait_generic.png"),
                        )
                    }),
                None => None,
            };
            drop(textures);
            ret(
                cf,
                t.map_or(Object::Nil, |t| super::exposed_game::texture_object(s, &t)),
            )
        },
        "getCost" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            ret_int(cf, view(s, cf)?.cost)
        },
        "getRightLabel" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            ret_str(cf, Some(&right_label(view(s, cf)?.cost)))
        },
        "getDescription" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            ret_str(cf, view(s, cf)?.description.as_deref())
        },
        "setDescription" => |s, _, cf, n| {
            want_args(n, true, 1)?;
            let d = string_arg(cf, 1)?;
            let (profession, index) = this_def(cf)?;
            with_shared(s, |sh| {
                if profession {
                    // the port's profession description is not nullable
                    let d = d.ok_or(())?;
                    *sh.professions
                        .definitions
                        .get(index)
                        .ok_or(())?
                        .description
                        .borrow_mut() = d;
                } else {
                    *sh.traits
                        .definitions
                        .get(index)
                        .ok_or(())?
                        .description
                        .borrow_mut() = d;
                }
                Ok::<(), ()>(())
            })
            .and_then(Result::ok)
            .ok_or_else(npe)?;
            Ok(0)
        },
        // getXpBoosts: the definition's HashMap<Perk, Integer> (a new map object each call: the port keeps no
        // Java-side identity for it)
        "getXpBoosts" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let v = view(s, cf)?
                .xp_boosts
                .iter()
                .map(|&(perk, level)| {
                    (
                        s.field("zombie.characters.skills.PerkFactory$Perks", perk),
                        ud(Rc::new(IntegerObject(level))),
                    )
                })
                .collect();
            ret(cf, ud(Rc::new(HashMapObject(RefCell::new(v)))))
        },
        // getGrantedTraits: `new ArrayList<>(grantedTraits)`
        "getGrantedTraits" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let l = view(s, cf)?.granted_traits;
            ret(cf, trait_list(s, &l))
        },
        // CharacterTraitDefinition only (the profession's class does not expose these)
        "isFree" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let (_, index) = this_def(cf)?;
            let v = with_shared(s, |sh| {
                sh.traits
                    .definitions
                    .get(index)
                    .map(|d| d.is_profession_trait)
            })
            .flatten()
            .ok_or_else(npe)?;
            ret_bool(cf, v)
        },
        "getMutuallyExclusiveTraits" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let (_, index) = this_def(cf)?;
            let l = with_shared(s, |sh| {
                sh.traits
                    .definitions
                    .get(index)
                    .map(|d| d.mutually_exclusive_traits.clone())
            })
            .flatten()
            .ok_or_else(npe)?;
            ret(cf, trait_list(s, &l))
        },
        "isMutuallyExclusive" => |s, _, cf, n| {
            want_args(n, true, 1)?;
            let (_, a) = this_def(cf)?;
            let b = match cf.get(1) {
                Object::Userdata(u) => match u.as_any().downcast_ref::<DefinitionObject>() {
                    Some(d) if !d.profession => d.index,
                    _ => return Err(type_error("CharacterTraitDefinition", &cf.get(1))),
                },
                Object::Nil => return Err(npe()),
                o => return Err(type_error("CharacterTraitDefinition", &o)),
            };
            let v = with_shared(s, |sh| sh.traits.is_mutually_exclusive(a, b)).ok_or_else(npe)?;
            ret_bool(cf, v)
        },
        _ => return None,
    })
}
