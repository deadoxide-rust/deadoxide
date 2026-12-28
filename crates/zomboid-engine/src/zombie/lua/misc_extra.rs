//! Functions the scripts call that no other module of the port holds: the globals about item types, animals and hutches
//! by their numbers, the timed actions' items, a controller that is not there; the sandbox presets; the roof over a
//! square and the basement's walls; a player's look and how often it built a recipe; a weapon's type.
use std::cell::Cell;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use super::container_items::with_script_and_all;
use super::exposed_boot::ColorObject;
use super::exposed_doors::map_object;
use super::exposed_inventory_item::item_arg;
use super::exposed_methods::{
    bool_arg, float_arg, int_arg, npe, ret, ret_bool, ret_float, ret_int, ret_str, string_arg,
    string_arg_nn, this, translator_get_text, ud, want_args, ArrayListObject, SandboxOptionsObject,
};
use super::exposed_player::{player_receiver, with_tables, IsoPlayerObject, MapObjectObject};
use super::exposed_sprites::with_sprites;
use super::exposer::{class_named, Fail, Imp, JavaStatics};
use super::item_place::{not_ported, read_item};
use super::new_game_player::learn_recipe_named;
use super::object_state::method;
use super::vehicles::vehicle::VehicleObject;
use super::world_object::BLOOD_PART;
use crate::java;
use crate::se::krka::kahlua::j2se::kahlua_table_impl::KahluaTableImpl;
use crate::se::krka::kahlua::vm::coroutine::FrameRef;
use crate::se::krka::kahlua::vm::object::{JavaClass, Object, TableRef, Throwable, Userdata};
use crate::zombie::characters::iso_zombie_thump::recalc_all_with_neighbours;
use crate::zombie::characters::stats::CharacterStat;
use crate::zombie::core::color::Color;
use crate::zombie::core::math::pz_math;
use crate::zombie::core::properties::iso_property_type::CUSTOM_NAME;
use crate::zombie::inventory::inventory_item::{ItemKind, ItemType};
use crate::zombie::inventory::item_picker_java::LootModifiers;
use crate::zombie::inventory::item_picker_roll::{
    script_bool, script_float, script_int, script_item_type, script_str, LootRoller,
};
use crate::zombie::iso::chunk_save::ClassSave;
use crate::zombie::iso::iso_grid_square::GetSquare;
use crate::zombie::iso::sprite_details::iso_flag_type::IsoFlagType;
use crate::zombie::iso::vector2::Vector2;
use crate::zombie::sandbox_options::SandboxOptions;

type Js = Rc<JavaStatics>;
type Held = Rc<dyn Userdata>;

const PLAYER: &str = "zombie.characters.IsoPlayer";
const HISTORY: &str = "zombie.characters.PlayerCraftHistory";
const ATTACHED: &str = "zombie.characters.AttachedItems.AttachedItems";
const WEAPON_TYPE: &str = "zombie.inventory.types.WeaponType";
const SANDBOX: &str = "zombie.SandboxOptions";
const POSITION: &str = "zombie.characters.Position3D";
const MATH: &str = "java.lang.Math";

/// zombie.characters.PlayerCraftHistory: the player's own
struct CraftHistoryObject(Rc<IsoPlayerObject>);

/// zombie.characters.Position3D
struct Position(Cell<[f32; 3]>);

/// zombie.scripting.objects.ChamberRoundType: what `tostring` gives, its id
struct ChamberRound(String);

/// zombie.characters.AttachedItems.AttachedItems of a player: what hangs on the belt and the back, as `actions` keeps it
struct AttachedItemsObject(Rc<IsoPlayerObject>);

impl Userdata for AttachedItemsObject {
    fn class(&self) -> &'static JavaClass {
        class_named(ATTACHED)
    }
    fn java_to_string(&self) -> String {
        let at = (Rc::as_ptr(&self.0) as usize >> 4) & 0x7fff_ffff;
        format!("{ATTACHED}@{at:x}")
    }
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
}

fn attached_items(cf: &FrameRef) -> Result<Vec<Held>, Fail> {
    let u = this::<AttachedItemsObject>(cf)?;
    let u = u.as_any().downcast_ref::<AttachedItemsObject>();
    let all = u.ok_or_else(npe)?.0.actions.attached.borrow();
    Ok(all.iter().map(|(_, i)| i.clone()).collect())
}

impl Userdata for CraftHistoryObject {
    fn class(&self) -> &'static JavaClass {
        class_named(HISTORY)
    }
    fn java_to_string(&self) -> String {
        let at = (Rc::as_ptr(&self.0) as usize >> 4) & 0x7fff_ffff;
        format!("{HISTORY}@{at:x}")
    }
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
}

impl Userdata for Position {
    fn class(&self) -> &'static JavaClass {
        class_named(POSITION)
    }
    fn java_to_string(&self) -> String {
        let at = (std::ptr::from_ref(self) as usize >> 4) & 0x7fff_ffff;
        format!("{POSITION}@{at:x}")
    }
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
}

impl Userdata for ChamberRound {
    fn class(&self) -> &'static JavaClass {
        class_named("zombie.scripting.objects.ChamberRoundType")
    }
    fn java_to_string(&self) -> String {
        self.0.clone()
    }
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
}

fn list(v: Vec<Object>) -> Object {
    ud(Rc::new(ArrayListObject(std::cell::RefCell::new(v))))
}

/// The scripts' items: ScriptManager.instance.getAllItems()
fn all_items(s: &Js) -> Result<Object, Fail> {
    let client = s.state.client.borrow().clone().ok_or_else(npe)?;
    let shared = client.shared.get().ok_or_else(npe)?;
    let all = 0..shared.scripts.items.len();
    Ok(list(
        all.map(|i| super::exposed_game::item_object(s, i))
            .collect(),
    ))
}

/// `getItem(itemType)`: its index among the scripts' items
fn item_type_arg(s: &Js, cf: &FrameRef) -> Result<Option<usize>, Fail> {
    let name = string_arg(cf, 0)?.ok_or_else(npe)?;
    let client = s.state.client.borrow().clone();
    Ok(client.and_then(|c| c.find_item(&name)))
}

/// An int field of the item type's script, 0 without the item
fn script_field(s: &Js, cf: &FrameRef, field: &str) -> Result<i32, Fail> {
    let Some(i) = item_type_arg(s, cf)? else {
        return Ok(0);
    };
    let client = s.state.client.borrow().clone().ok_or_else(npe)?;
    let shared = client.shared.get().ok_or_else(npe)?;
    Ok(script_int(&shared.scripts.items[i], field))
}

/// LuaManager.GlobalObject.findBestSplitPoint, on UTF-16 units
fn best_split_point(input: &[u16], max: usize) -> Option<usize> {
    let at = |i: usize| input.get(i).and_then(|c| char::from_u32(u32::from(*c)));
    // Character.isWhitespace leaves the no-break spaces out
    let white = |c: char| {
        (c.is_whitespace() && !matches!(c, '\u{a0}' | '\u{2007}' | '\u{202f}' | '\u{85}'))
            || ('\u{1c}'..='\u{1f}').contains(&c)
    };
    let mut all = (1..=max).rev();
    all.find(|i| at(*i).is_some_and(white)).or_else(|| {
        let mut all = (1..=max).rev();
        let found = all.find(|i| at(*i).is_some_and(|c| ".,!?;:".contains(c)));
        found.map(|i| i + 1)
    })
}

/// LuaManager.GlobalObject.splitString
fn split_string(input: Option<&str>, max: usize) -> (String, String) {
    let Some(input) = input else {
        return Default::default();
    };
    let units: Vec<u16> = input.encode_utf16().collect();
    if units.len() <= max {
        return (input.to_string(), String::new());
    }
    let at = best_split_point(&units, max).unwrap_or(max);
    let text = |u: &[u16]| String::from_utf16_lossy(u);
    let first = java::trim(&text(&units[..at])).to_string();
    let second = text(&units[at..]);
    let mut second: Vec<u16> = java::trim(&second).encode_utf16().collect();
    second.truncate(max);
    (first, text(&second))
}

/// LuaManager.GlobalObject.getTwoLetters
fn two_letters(input: &str) -> String {
    let space = |c: char| matches!(c, ' ' | '\t' | '\n' | '\x0b' | '\x0c' | '\r');
    let kept = input
        .chars()
        .filter(|c| c.is_ascii_alphabetic() || space(*c));
    let cleaned: String = kept.collect();
    // String.split("\\s+"): a leading space gives an empty first word
    let mut words = Vec::new();
    let mut rest = cleaned.as_str();
    while let Some(i) = rest.find(space) {
        words.push(&rest[..i]);
        rest = rest[i..].trim_start_matches(space);
    }
    words.push(rest);
    let letter = |i: usize, or: char| words.get(i).and_then(|w| w.chars().next()).unwrap_or(or);
    let (a, b) = (letter(0, '-'), letter(1, ' '));
    format!("{a}{b}").to_uppercase()
}

fn same(a: &Object, b: &Held) -> bool {
    matches!(a, Object::Userdata(u) if Rc::ptr_eq(u, b))
}

/// zombie.core.ActionManager.replaceObjectInTableRecurse of an old item that is there
fn replace_in_table(table: &TableRef, old: &Held, new: &Object, seen: &mut Vec<TableRef>) {
    for (key, value) in KahluaTableImpl::iterate_snapshot(table) {
        if let Object::Table(sub) = &value {
            if !seen.iter().any(|t| Rc::ptr_eq(t, sub)) {
                seen.push(sub.clone());
                replace_in_table(sub, old, new, seen);
            }
        } else if same(&value, old) {
            KahluaTableImpl::rawset(table, key, new.clone());
        }
    }
}

/// zombie.core.ActionManager.replaceObjectInQueuedActions: the item in every action of the player's queue. NOT PORTED:
/// a null old item (the same id), which only a server's packet asks for.
fn replace_in_queue(s: &Js, player: Object, old: &Held, new: &Object) -> Result<(), Fail> {
    let get = |t: &TableRef, key: Object| match KahluaTableImpl::rawget(t, &key) {
        Ok(Object::Table(t)) => Ok(Some(t)),
        Ok(_) => Ok(None),
        Err(e) => Err(Fail::Lua(e)),
    };
    let env = s.env()?;
    let queues = get(&env, Object::str("ISTimedActionQueue"))?.ok_or_else(npe)?;
    let queues = get(&queues, Object::str("queues"))?.ok_or_else(npe)?;
    let Some(queue) = get(&queues, player)? else {
        return Ok(());
    };
    if let Some(actions) = get(&queue, Object::str("queue"))? {
        let mut seen = Vec::new();
        for (_, action) in KahluaTableImpl::iterate_snapshot(&actions) {
            let Object::Table(action) = action else {
                return Err(npe());
            };
            replace_in_table(&action, old, new, &mut seen);
        }
    }
    Ok(())
}

pub fn global(name: &str) -> Option<Imp> {
    Some(match name {
        // GlobalObject.getAnimal: AnimalInstanceManager.get((short) id), by the online ids. Two animals can share one in
        // single player, where the original's map keeps the last put; here the last of the live ones.
        "getAnimal" => |s, _, cf, n| {
            want_args(n, false, 1)?;
            let id = int_arg(cf, 0)? as i16;
            let key = super::animals::on_all(s, |live| animal_with(live, id))?;
            ret(cf, super::animals::object_or_nil(s, key))
        },
        // GlobalObject.removeAnimal: IsoAnimal.remove; the synchronization of a missing one is a server's
        "removeAnimal" => |s, _, cf, n| {
            want_args(n, false, 1)?;
            let id = int_arg(cf, 0)? as i16;
            super::animals::on_all(s, |live| {
                if let Some(key) = animal_with(live, id) {
                    live.remove(key);
                }
            })?;
            Ok(0)
        },
        // IsoHutch.getHutch(x, y, z): the first hutch among the square's special objects
        "getHutch" => |s, _, cf, n| {
            want_args(n, false, 3)?;
            let at = (int_arg(cf, 0)?, int_arg(cf, 1)?, int_arg(cf, 2)?);
            let v = super::animals::hutch::first_hutch(s, at)?;
            ret(cf, v.map_or(Object::Nil, Object::Userdata))
        },
        "fastfloor" => |_, _, cf, n| {
            want_args(n, false, 1)?;
            ret_float(cf, pz_math::fastfloor(float_arg(cf, 0)?) as f32)
        },
        "splitString" => |s, _, cf, n| {
            want_args(n, false, 2)?;
            let input = string_arg(cf, 0)?;
            let max = usize::try_from(int_arg(cf, 1)?).unwrap_or(0);
            let (first, second) = split_string(input.as_deref(), max);
            let table = s.platform.new_table();
            KahluaTableImpl::rawset_int(&table, 0, Object::str(&first));
            KahluaTableImpl::rawset_int(&table, 1, Object::str(&second));
            ret(cf, Object::Table(table))
        },
        "getTwoLetters" => |_, _, cf, n| {
            want_args(n, false, 1)?;
            let v = two_letters(&string_arg_nn(cf, 0)?);
            ret_str(cf, Some(&v))
        },
        // System.currentTimeMillis(), as getTimestampMs
        "getTimeInMillis" => return super::exposed_boot::global("getTimestampMs"),
        "getAllItems" => |s, _, cf, n| {
            want_args(n, false, 0)?;
            ret(cf, all_items(s)?)
        },
        // DebugOptions.asset.checkItemTexAndNames is never on
        "getItemCount" => |s, _, cf, n| {
            want_args(n, false, 1)?;
            ret_int(cf, script_field(s, cf, "count")?)
        },
        "getItemActualWeight" => |s, t, cf, n| {
            want_args(n, false, 1)?;
            let Some(i) = item_type_arg(s, cf)? else {
                return ret_float(cf, 0.0);
            };
            let Object::Userdata(item) = super::exposed_game::item_object(s, i) else {
                return Err(npe());
            };
            let v = method(s, t, &item, "getActualWeight", &[])?;
            ret(cf, v)
        },
        "getItemConditionMax" => |s, _, cf, n| {
            want_args(n, false, 1)?;
            ret_int(cf, script_field(s, cf, "conditionMax")?)
        },
        "getAllDecalNamesForItem" => |s, t, cf, n| {
            want_args(n, false, 1)?;
            let mut names = Vec::new();
            if let Object::Userdata(item) = cf.get(0) {
                if let Object::Userdata(asset) = method(s, t, &item, "getClothingItem", &[])? {
                    if let Object::String(group) = method(s, t, &asset, "getDecalGroup", &[])? {
                        let group = String::from_utf16_lossy(&group);
                        let assets = s.state.menu_clothing_assets.borrow();
                        let decals = assets.as_ref().and_then(|a| a.1.as_ref());
                        let fail = |e: String| Fail::Lua(Throwable::runtime(e));
                        if let Some(d) = decals {
                            if let Some(g) = d.find_group(&group).map_err(fail)? {
                                d.get_decals(g, &mut names).map_err(fail)?;
                            }
                        }
                    }
                }
            }
            ret(cf, list(names.iter().map(|v| Object::str(v)).collect()))
        },
        // GlobalObject.replaceItemInContainer: the parent of the container is a player (a ClassCastException otherwise)
        "replaceItemInContainer" => |s, t, cf, n| {
            want_args(n, false, 3)?;
            let Object::Userdata(container) = cf.get(0) else {
                return Err(npe());
            };
            let parent = method(s, t, &container, "getParent", &[])?;
            let Object::Userdata(parent) = parent else {
                return Ok(0);
            };
            super::exposed_doors::as_player(&parent)?;
            let Object::Userdata(old) = cf.get(1) else {
                return Err(not_ported("replaceItemInContainer without the old item"));
            };
            replace_in_queue(s, Object::Userdata(parent.clone()), &old, &cf.get(2))?;
            Ok(0)
        },
        // `if (GameServer.server)`, `if (GameClient.client)`: nothing in single player
        "sendCorpse" | "stopFire" => |_, _, _, n| {
            want_args(n, false, 1)?;
            Ok(0)
        },
        "sendClientCommandV" => |_, _, cf, n| {
            if n < 3 {
                want_args(n, false, 3)?;
            }
            string_arg(cf, 1)?;
            string_arg(cf, 2)?;
            Ok(0)
        },
        // GameServer.server ? ... : null
        "getPickedUpFish" => |_, _, cf, n| {
            want_args(n, false, 1)?;
            ret(cf, Object::Nil)
        },
        // `GameClient.client && transactionId != 0 ? ... : true`, and -1 for the duration
        "isActionDone" | "isActionRejected" => |_, _, cf, n| {
            want_args(n, false, 2)?;
            int_arg(cf, 1)?;
            ret_bool(cf, true)
        },
        "getActionDuration" => |_, _, cf, n| {
            want_args(n, false, 2)?;
            int_arg(cf, 1)?;
            ret_int(cf, -1)
        },
        // The port has no game controller: GameInput.getController is null and no Joypad is in JoypadManager
        "getControllerPovX"
        | "getControllerPovY"
        | "getJoypadAimingAxisX"
        | "getJoypadAimingAxisY"
        | "getJoypadMovementAxisX"
        | "getJoypadMovementAxisY" => |_, _, cf, n| {
            want_args(n, false, 1)?;
            int_arg(cf, 0)?;
            ret_float(cf, 0.0)
        },
        "getControllerDeadZone" => |_, _, cf, n| {
            want_args(n, false, 2)?;
            int_arg(cf, 0)?;
            int_arg(cf, 1)?;
            ret_float(cf, 0.0)
        },
        "isJoypadDown"
        | "isJoypadUp"
        | "isJoypadLeft"
        | "isJoypadRight"
        | "isJoypadLTPressed"
        | "isJoypadRTPressed"
        | "isJoypadLBPressed"
        | "isJoypadRBPressed"
        | "isJoypadLeftStickButtonPressed"
        | "isPlaystationController" => |_, _, cf, n| {
            want_args(n, false, 1)?;
            int_arg(cf, 0)?;
            ret_bool(cf, false)
        },
        // LuaManager.GlobalObject.deleteSandboxPreset: a name FileRoot refuses, or a file that is not there, is nothing
        "deleteSandboxPreset" => |s, _, cf, n| {
            want_args(n, false, 1)?;
            // `name + ".cfg"`: "null.cfg" for a null
            let name = string_arg(cf, 0)?.unwrap_or_else(|| "null".into());
            if is_plain_folder_name(&format!("{name}.cfg")) {
                // File.delete tells its failure by what it returns, which nobody reads
                let _ = std::fs::remove_file(preset_path(s, &name)?);
            }
            Ok(0)
        },
        _ => return None,
    })
}

/// The last live animal with an online id
fn animal_with(
    live: &crate::zombie::characters::animals::live::LiveAnimals,
    id: i16,
) -> Option<crate::zombie::characters::animals::live::ground::Key> {
    live.iter()
        .filter(|(_, a)| a.animal.online_id == id)
        .last()
        .map(|(k, _)| k)
}

// ---- the sandbox presets ----

/// ZomboidFileSystem.isPlainFolderName: processStringToValidFileName is null for a name of blanks and dots alone
fn is_plain_folder_name(name: &str) -> bool {
    !name.contains('/')
        && !name.contains('\\')
        && !name.contains("..")
        && !name.contains("\0.\0.")
        && !java::trim(name).trim_end_matches('.').is_empty()
}

/// zombie.SandboxOptions.isValidPresetName
fn is_valid_preset_name(name: &str) -> bool {
    is_plain_folder_name(name) && !name.contains([':', ';', '"', '.'])
}

/// java.awt.Color.RGBtoHSB
fn rgb_to_hsb([r, g, b]: [i32; 3]) -> [f32; 3] {
    let (max, min) = (r.max(g).max(b), r.min(g).min(b));
    let brightness = max as f32 / 255.0;
    let saturation = if max != 0 {
        (max - min) as f32 / max as f32
    } else {
        0.0
    };
    if saturation == 0.0 {
        return [0.0, saturation, brightness];
    }
    let c = |v: i32| (max - v) as f32 / (max - min) as f32;
    let mut hue = if r == max {
        c(b) - c(g)
    } else if g == max {
        2.0 + c(r) - c(b)
    } else {
        4.0 + c(g) - c(r)
    };
    hue /= 6.0;
    if hue < 0.0 {
        hue += 1.0;
    }
    [hue, saturation, brightness]
}

/// FileRoot.SANDBOX_PRESETS.resolveName(presetName + ".cfg")
fn preset_path(s: &Js, name: &str) -> Result<PathBuf, Fail> {
    let file = format!("{name}.cfg");
    if !is_plain_folder_name(&file) {
        return Err(Fail::Lua(Throwable::runtime(format!(
            "zombie.FileRoot$Refused: SANDBOX_PRESETS {file}"
        ))));
    }
    let dir = Path::new(&s.cache_dir()?).join("Sandbox Presets");
    if !dir.exists() {
        // LuaManager.getSandboxCacheDir: mkdir, its answer not looked at
        let _ = std::fs::create_dir(&dir);
    }
    Ok(dir.join(file))
}

/// zombie.config.ConfigFile.write of zombie.SandboxOptions.writeTextFile(fileName, 6): no tooltips there
fn preset_text(options: &SandboxOptions) -> String {
    let eol = if cfg!(windows) { "\r\n" } else { "\n" };
    let all = options.defs().iter().enumerate();
    let all: Vec<String> = all
        .map(|(i, d)| format!("{}={}", d.name, options.value_as_string(i)))
        .collect();
    format!("Version=6{eol}{}", all.join(eol))
}

/// zombie.SandboxOptions.readTextFile(fileName, true): the options in the file. NOT PORTED: the changes of names and
/// values for files of a version below 6 (older games).
fn read_preset(options: &mut SandboxOptions, text: &str) -> Result<(), Fail> {
    let mut version = 0;
    let mut found = Vec::new();
    for line in text.lines() {
        let line = java::trim(line);
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        // a line without `=` is logged and left out
        let Some((name, value)) = line.split_once('=') else {
            continue;
        };
        if name == "Version" {
            version = java::parse_int(value).unwrap_or(version);
        } else {
            found.push((name, value));
        }
    }
    if version < 6 {
        return Err(not_ported("a sandbox preset of an older game"));
    }
    for (name, value) in found {
        if let Some(i) = options.get_option_by_name(name) {
            options.parse(i, value);
        }
    }
    Ok(())
}

/// zombie.iso.sprite.IsoSprite.getSheetGridIdFromName: the number after the last underscore
fn sheet_grid_id(name: &str) -> Result<i32, Fail> {
    match name.rfind('_') {
        Some(i) if i > 0 && i + 1 < name.len() => {
            java::parse_int(&name[i + 1..]).ok_or_else(|| {
                Fail::Java(Throwable::Java {
                    class: "java.lang.NumberFormatException",
                    message: Some(format!("For input string: \"{}\"", &name[i + 1..])),
                })
            })
        }
        _ => Ok(-1),
    }
}

/// Position3D.x, y, z
fn coordinate(cf: &FrameRef, n: i32, i: usize) -> super::exposer::Ret {
    want_args(n, true, 0)?;
    let u = this::<Position>(cf)?;
    let p = u.as_any().downcast_ref::<Position>().ok_or_else(npe)?;
    ret_float(cf, p.0.get()[i])
}

// ---- the world ----

/// zombie.iso.IsoCell.checkHaveRoof
fn check_have_roof(s: &Js, x: i32, y: i32) -> Result<(), Fail> {
    let grid = s.state.world_grid.borrow().clone().ok_or_else(npe)?;
    let tables = s.state.world_tables.borrow().clone().ok_or_else(npe)?;
    let mut grid = grid.borrow_mut();
    let tables = tables.borrow();
    let Some(Ok(t)) = tables.as_ref() else {
        return Err(npe());
    };
    let mut have_roof = false;
    for z in (0..=31).rev() {
        let Some(q) = grid.square_mut((x, y, z)) else {
            continue;
        };
        let changed = q.have_roof != have_roof;
        q.have_roof = have_roof;
        if changed {
            // `solidFloorCached = false`, RecalcPropertiesIfNeeded, then the neighbours
            recalc_all_with_neighbours(&mut *grid, (x, y, z), &t.sprites, &t.alias);
        }
        let Some(q) = grid.square_mut((x, y, z)) else {
            continue;
        };
        if q.has_rain_blocking_tile() {
            have_roof = true;
        }
    }
    Ok(())
}

/// zombie.iso.IsoCell.isBasementWallAdjacentToTheVoid
fn wall_at_the_void(s: &Js, cf: &FrameRef, wall: IsoFlagType, north: bool) -> Result<bool, Fail> {
    let Object::Userdata(u) = cf.get(0) else {
        return Ok(false);
    };
    let o = map_object(&u)?;
    let is_wall = o.with(s, |obj, t| {
        let has = |f| obj.has_property(&t.sprites, f);
        Ok(has(wall) || has(IsoFlagType::WallNW))
    })?;
    if !is_wall {
        return Ok(false);
    }
    let (x, y, z) = o.at;
    with_tables(s, |g, t| {
        let Some(q) = g.get_grid_square(x, y, z).filter(|_| z < 0) else {
            return Ok(false);
        };
        if q.get_floor(&t.sprites).is_none() {
            return Ok(true);
        }
        let (dx, dy) = if north { (0, -1) } else { (-1, 0) };
        let next = g.get_grid_square(x + dx, y + dy, z);
        Ok(next.is_none_or(|q| q.get_floor(&t.sprites).is_none()))
    })
}

/// zombie.inventory.types.WeaponType.getWeaponType(HandWeapon): the constant's name
fn weapon_type(swing: &str, ranged: bool, two_hand: bool, chainsaw: bool) -> &'static str {
    let is = |v: &str| java::equals_ignore_case(swing, v);
    if is("Stab") {
        "KNIFE"
    } else if is("Heavy") {
        "HEAVY"
    } else if is("Throw") {
        "THROWING"
    } else if ranged {
        if two_hand {
            "FIREARM"
        } else {
            "HANDGUN"
        }
    } else if !two_hand {
        "ONE_HANDED"
    } else if is("Spear") {
        "SPEAR"
    } else if chainsaw {
        "CHAINSAW"
    } else {
        "TWO_HANDED"
    }
}

pub fn static_method(class: &str, name: &str) -> Option<Imp> {
    Some(match (class, name) {
        // valueOf, and null for a name that is none
        ("zombie.ui.UIFont", "FromString") => |s, _, cf, n| {
            want_args(n, false, 1)?;
            let v = string_arg(cf, 0)?;
            ret(
                cf,
                v.map_or(Object::Nil, |v| s.field("zombie.ui.UIFont", &v)),
            )
        },
        // Mouse.isButtonDown(1), as the global isMouseButtonDown reads it
        ("zombie.input.Mouse", "isRightDown") => |s, _, cf, n| {
            want_args(n, false, 0)?;
            let ui = s.state.ui_runtime.borrow();
            let down = if ui.viewport.is_some() {
                ui.buttons.get(1).copied().unwrap_or(false)
            } else {
                s.state.mouse.borrow().is_button_down(1)
            };
            ret_bool(cf, down)
        },
        (SANDBOX, "isValidPresetName") => |_, _, cf, n| {
            want_args(n, false, 1)?;
            let name = string_arg(cf, 0)?;
            ret_bool(cf, name.is_some_and(|v| is_valid_preset_name(&v)))
        },
        ("zombie.iso.IsoCell", "isBasementWallAdjacentToTheVoid_North") => |s, _, cf, n| {
            want_args(n, false, 1)?;
            let v = wall_at_the_void(s, cf, IsoFlagType::WallN, true)?;
            ret_bool(cf, v)
        },
        ("zombie.iso.IsoCell", "isBasementWallAdjacentToTheVoid_West") => |s, _, cf, n| {
            want_args(n, false, 1)?;
            let v = wall_at_the_void(s, cf, IsoFlagType::WallW, false)?;
            ret_bool(cf, v)
        },
        ("zombie.iso.objects.IsoMannequin", "isMannequinSprite") => |s, _, cf, n| {
            want_args(n, false, 1)?;
            if cf.get(0).is_nil() {
                return ret_bool(cf, false);
            }
            let r = super::exposed_sprites::sprite_ref(&cf.get(0))?;
            let v = with_sprites(s, |t| {
                let p = &t.sprites.sprite(r).properties;
                Ok(p.get(&t.alias, CUSTOM_NAME) == Some("Mannequin"))
            })?;
            ret_bool(cf, v)
        },
        // the weapon alone. NOT PORTED: the overload with a character (no script asks for it)
        (WEAPON_TYPE, "getWeaponType") => |s, _, cf, n| {
            want_args(n, false, 1)?;
            let item = item_arg(cf, 0)?;
            let v = super::container_items::with_script_and_all(s, &item, |i, script, _| {
                if !matches!(i.kind, ItemKind::Weapon(_)) {
                    return None;
                }
                Some(weapon_type(
                    script_str(script, "swingAnim")?,
                    script_bool(script, "ranged"),
                    script_bool(script, "twoHandWeapon"),
                    i.full_type.rsplit('.').next() == Some("Chainsaw"),
                ))
            })?;
            ret(cf, s.field(WEAPON_TYPE, v.ok_or_else(npe)?))
        },
        // the script's arguments are doubles. Math.round(double): floor(a + 1/2) without the addition's own rounding
        (MATH, "round") => |_, _, cf, n| {
            want_args(n, false, 1)?;
            let Object::Number(v) = cf.get(0) else {
                return Err(npe());
            };
            let down = v.floor();
            let v = if v - down >= 0.5 { down + 1.0 } else { down };
            // `as i64` saturates and makes NaN a 0, as `long` does
            ret(cf, Object::Number(v as i64 as f64))
        },
        (MATH, "ceil") => |_, _, cf, n| {
            want_args(n, false, 1)?;
            let Object::Number(v) = cf.get(0) else {
                return Err(npe());
            };
            ret(cf, Object::Number(v.ceil()))
        },
        (POSITION, "new") => |_, _, cf, n| {
            let at = if n == 0 {
                [0.0; 3]
            } else {
                want_args(n, false, 3)?;
                [float_arg(cf, 0)?, float_arg(cf, 1)?, float_arg(cf, 2)?]
            };
            ret(cf, ud(Rc::new(Position(Cell::new(at)))))
        },
        ("zombie.iso.sprite.IsoSprite", "getSheetGridIdFromName") => |_, _, cf, n| {
            want_args(n, false, 1)?;
            let name = string_arg(cf, 0)?;
            ret_int(cf, name.map_or(Ok(-1), |v| sheet_grid_id(&v))?)
        },
        ("zombie.radio.media.RecordedMedia", "toAscii") => |_, _, cf, n| {
            want_args(n, false, 1)?;
            let v = super::to_ascii::to_ascii(&string_arg_nn(cf, 0)?);
            ret_str(cf, Some(&v))
        },
        ("zombie.inventory.ItemPickerJava", "getLootModifier") => |s, t, cf, n| {
            if n != 2 {
                want_args(n, false, 1)?;
            }
            let name = string_arg_nn(cf, 0)?;
            let options = super::exposed_methods::sandbox_options_instance(s, t);
            let options = options.map_err(Fail::Lua)?;
            let options = options.0.borrow();
            let client = s.state.client.borrow().clone().ok_or_else(npe)?;
            let mut modifiers = LootModifiers::default();
            modifiers.init(&options);
            let v =
                LootRoller::<java::Random>::loot_modifier_of(&client, &modifiers, &options, &name);
            let v = v.map_err(|e| Fail::Lua(Throwable::runtime(e)))?;
            // getLootModifier(itemName, isJunk)
            let junk = n == 2 && bool_arg(cf, 1)? && v > 0.0;
            ret_float(cf, if junk { 1.0 } else { v })
        },
        // `valueOf(str.trim().toUpperCase())`
        ("zombie.iso.IsoDirections", "fromString") => |s, _, cf, n| {
            want_args(n, false, 1)?;
            let name = java::trim(&string_arg_nn(cf, 0)?).to_uppercase();
            let v = s.field("zombie.iso.IsoDirections", &name);
            if v.is_nil() {
                return Err(Fail::Java(Throwable::Java {
                    class: "java.lang.IllegalArgumentException",
                    message: Some(format!("No enum constant zombie.iso.IsoDirections.{name}")),
                }));
            }
            ret(cf, v)
        },
        _ => return None,
    })
}

fn player_method(name: &str) -> Option<Imp> {
    Some(match name {
        // IsoGameCharacter.getDotWithForwardDirection(x, y). The look angle is the forward direction's: the angle of
        // the drawn body is the scene's
        "getDotWithForwardDirection" => |s, t, cf, n| {
            want_args(n, true, 2)?;
            let p = player_receiver(cf)?;
            let (x, y) = {
                let p = p.player.borrow();
                (p.character.moving.x, p.character.moving.y)
            };
            let mut to = Vector2::new(float_arg(cf, 1)? - x, float_arg(cf, 2)? - y);
            to.normalize();
            let me: Held = p;
            let Object::Userdata(v) = method(s, t, &me, "getForwardDirection", &[])? else {
                return Err(npe());
            };
            let v = v
                .as_any()
                .downcast_ref::<super::exposed_methods::Vector2Object>();
            let angle = v.ok_or_else(npe)?.0.borrow().get_direction();
            let mut look = Vector2::new(0.0, 0.0);
            look.set_length_and_direction(angle, 1.0);
            look.normalize();
            ret_float(cf, to.x * look.x + to.y * look.y)
        },
        // IsoMovingObject.DistToProper: PZMath.sqrt(DistToSquared) of a moving object, IsoUtils.DistanceTo of another
        "DistToProper" => |s, _, cf, n| {
            want_args(n, true, 1)?;
            let (x, y) = {
                let p = player_receiver(cf)?;
                let p = p.player.borrow();
                (p.character.moving.x, p.character.moving.y)
            };
            let Object::Userdata(to) = cf.get(1) else {
                return Err(npe());
            };
            let o = to.as_any().downcast_ref::<MapObjectObject>();
            // IsoObject.getX: the square's own; a body has its place
            let (ox, oy) = match o.filter(|o| o.corpse.is_none()) {
                Some(o) => (o.at.0 as f32, o.at.1 as f32),
                None => super::animals::animal::place_of(s, cf, 1)?,
            };
            let (dx, dy) = (ox - x, oy - y);
            ret_float(cf, f64::from(dx * dx + dy * dy).sqrt() as f32)
        },
        "getPlayerCraftHistory" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            ret(cf, ud(Rc::new(CraftHistoryObject(player_receiver(cf)?))))
        },
        // IsoGameCharacter.canSprint. `isAllowSprint()` is true: no script and no ported code changes it
        "canSprint" => |s, t, cf, n| {
            want_args(n, true, 0)?;
            let me: Held = player_receiver(cf)?;
            for hand in ["getPrimaryHandItem", "getSecondaryHandItem"] {
                if let Object::Userdata(item) = method(s, t, &me, hand, &[])? {
                    let no_sprint = |_: &_, i: &_, _: &_| script_bool(i, "equippedNoSprint");
                    if super::container_items::with_script_and_all(s, &item, no_sprint)? {
                        return ret_bool(cf, false);
                    }
                }
            }
            let Object::Userdata(moodles) = method(s, t, &me, "getMoodles", &[])? else {
                return ret_bool(cf, true);
            };
            let endurance = s.field("zombie.scripting.objects.MoodleType", "ENDURANCE");
            let level = method(s, t, &moodles, "getMoodleLevel", &[endurance])?;
            ret_bool(cf, matches!(level, Object::Number(v) if v < 2.0))
        },
        // IsoGameCharacter.canClimbDownSheetRope(IsoGridSquare)
        "canClimbDownSheetRope" => |s, _, cf, n| {
            want_args(n, true, 1)?;
            if cf.get(1).is_nil() {
                return ret_bool(cf, false);
            }
            let (x, y, start) = super::fire::at_of(&super::exposed_player::square_arg(cf, 1)?)?;
            let v = with_tables(s, |g, t| {
                let mut z = start;
                while let Some(q) = g.get_grid_square(x, y, z) {
                    if !super::world_object::rope_here(q) || !super::world_object::can_climb_here(q)
                    {
                        return Ok(false);
                    }
                    if q.treat_as_solid_floor(&t.alias) {
                        return Ok(z < start);
                    }
                    z -= 1;
                }
                Ok(false)
            })?;
            ret_bool(cf, v)
        },
        // IsoGameCharacter.burnCorpse: IsoFireManager.StartFire(cell, corpse.getSquare(), true, 100, 700)
        "burnCorpse" => |s, t, cf, n| {
            want_args(n, true, 1)?;
            let Object::Userdata(corpse) = cf.get(1) else {
                return Err(npe());
            };
            if let Object::Userdata(q) = method(s, t, &corpse, "getSquare", &[])? {
                let at = super::fire::at_of(&q)?;
                super::fire::start_fire(s, t, at, true, 100, 700)?;
            }
            Ok(0)
        },
        // IsoGameCharacter.getAnimationTimeDelta: `animationTimeScale` stays 1 for a player who is seen
        // (allowsInvisibleAnimationSkips is what skips frames)
        "getAnimationTimeDelta" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            player_receiver(cf)?;
            let mut v = 0.0;
            super::exposed_game_time::with_game_time(s, |g| v = g.get_time_delta());
            ret_float(cf, v)
        },
        // IsoGameCharacter.ReadLiterature. Literature.alreadyRead, which would make its changes 0, is set by nothing
        "ReadLiterature" => |s, t, cf, n| {
            want_args(n, true, 1)?;
            let p = player_receiver(cf)?;
            let item = match cf.get(1) {
                Object::Nil => return Ok(0),
                Object::Userdata(u) => u,
                _ => return Err(npe()),
            };
            let changes = with_script_and_all(s, &item, |_, i, _| {
                ["stressChange", "boredomChange", "unhappyChange"].map(|k| script_float(i, k))
            })?;
            {
                let stats = &mut p.player.borrow_mut().character.stats;
                stats.add(CharacterStat::Stress, changes[0] / 100.0f32);
                // BodyDamage.JustReadSomething
                stats.add(CharacterStat::Boredom, changes[1]);
                stats.add(CharacterStat::Unhappiness, changes[2]);
            }
            let learned = with_script_and_all(s, &item, |i, script, _| match &i.kind {
                ItemKind::Literature(l) => Ok(super::item_tooltip::learned_recipes(i, l, script)),
                _ => Err(npe()),
            })??;
            for recipe in learned.unwrap_or_default() {
                learn_recipe_named(s, &p, &recipe)?;
            }
            let tag = s.field("zombie.scripting.objects.ItemTag", "CONSUME_ON_READ");
            if matches!(
                method(s, t, &item, "hasTag", &[tag])?,
                Object::Boolean(true)
            ) {
                super::item_uses::use_item(s, t, &item)?;
            }
            Ok(0)
        },
        // IsoGameCharacter.getAttachedItems
        "getAttachedItems" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            let p = player_receiver(cf)?;
            ret(cf, ud(Rc::new(AttachedItemsObject(p))))
        },
        // IsoGameCharacter.setFireMode does nothing in the original
        "setFireMode" => |_, _, cf, n| {
            want_args(n, true, 1)?;
            player_receiver(cf)?;
            string_arg(cf, 1)?;
            Ok(0)
        },
        // IsoGameCharacter.updateEquippedRadioFreq: `invRadioFreq` is only sent to a server and printed
        "updateEquippedRadioFreq" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            player_receiver(cf)?;
            Ok(0)
        },
        // IsoGameCharacter.autoWalk. PLACEHOLDER: kept for the scripts, the walking body (the client's) does not read it
        "isAutoWalk" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            player_receiver(cf)?;
            ret_bool(cf, s.state.player_extra.auto_walk.get())
        },
        "setAutoWalk" => |s, _, cf, n| {
            want_args(n, true, 1)?;
            player_receiver(cf)?;
            s.state.player_extra.auto_walk.set(bool_arg(cf, 1)?);
            Ok(0)
        },
        _ => return None,
    })
}

pub fn instance_method(class: &str, name: &str) -> Option<Imp> {
    if class == PLAYER {
        return player_method(name);
    }
    Some(match (class, name) {
        (ATTACHED, "size") => |_, _, cf, n| {
            want_args(n, true, 0)?;
            ret_int(cf, attached_items(cf)?.len() as i32)
        },
        (ATTACHED, "getItemByIndex") => |_, _, cf, n| {
            want_args(n, true, 1)?;
            let i = usize::try_from(int_arg(cf, 1)?).ok();
            let v = i.and_then(|i| attached_items(cf).ok()?.get(i).cloned());
            ret(cf, v.map_or(Object::Nil, Object::Userdata))
        },
        ("zombie.core.Color", "changeHSBValue") => |_, _, cf, n| {
            want_args(n, true, 3)?;
            let by = [float_arg(cf, 1)?, float_arg(cf, 2)?, float_arg(cf, 3)?];
            let u = this::<ColorObject>(cf)?;
            let c = u.as_any().downcast_ref::<ColorObject>();
            let mut c = c.ok_or_else(npe)?.0.borrow_mut();
            // getRedByte: `(int)(r * 255.0F)`
            let [h, sat, b] = rgb_to_hsb([c.r, c.g, c.b].map(|v| (v * 255.0) as i32));
            let v = Color::hsb_to_rgb(h * by[0], sat * by[1], b * by[2]);
            // HSBtoRGB packs the three in an int: more than 255 goes into the next one
            let [r, g, b] = [v.r, v.g, v.b].map(|v| (v * 255.0).round() as i32);
            let packed = r << 16 | g << 8 | b;
            let byte = |shift: i32| (packed >> shift & 0xFF) as f32 / 255.0;
            (c.r, c.g, c.b) = (byte(16), byte(8), byte(0));
            Ok(0)
        },
        (HISTORY, "addCraftHistoryCraftedEvent") => |s, t, cf, n| {
            want_args(n, true, 1)?;
            let recipe = string_arg_nn(cf, 1)?;
            let u = this::<CraftHistoryObject>(cf)?;
            let h = u.as_any().downcast_ref::<CraftHistoryObject>();
            let p = h.ok_or_else(npe)?.0.clone();
            let me: Held = p.clone();
            let Object::Number(hours) = method(s, t, &me, "getHoursSurvived", &[])? else {
                return Err(npe());
            };
            let history = &mut p.player.borrow_mut().craft_history;
            history.add_crafted_event(&recipe, hours);
            Ok(0)
        },
        (POSITION, "x") => |_, _, cf, n| coordinate(cf, n, 0),
        (POSITION, "y") => |_, _, cf, n| coordinate(cf, n, 1),
        (POSITION, "z") => |_, _, cf, n| coordinate(cf, n, 2),
        (POSITION, "set") => |_, _, cf, n| {
            want_args(n, true, 3)?;
            let u = this::<Position>(cf)?;
            let p = u.as_any().downcast_ref::<Position>().ok_or_else(npe)?;
            p.0.set([float_arg(cf, 1)?, float_arg(cf, 2)?, float_arg(cf, 3)?]);
            ret(cf, cf.get(0))
        },
        ("zombie.iso.sprite.IsoSprite", "getSheetGridIdFromName") => |s, t, cf, n| {
            want_args(n, true, 0)?;
            let Object::Userdata(sprite) = cf.get(0) else {
                return Err(npe());
            };
            let v = match method(s, t, &sprite, "getName", &[])? {
                Object::String(v) => sheet_grid_id(&String::from_utf16_lossy(&v))?,
                _ => -1,
            };
            ret_int(cf, v)
        },
        ("zombie.vehicles.BaseVehicle", "damageFromHitChr") => |s, t, cf, n| {
            want_args(n, true, 2)?;
            let u = this::<VehicleObject>(cf)?;
            let v = u.as_any().downcast_ref::<VehicleObject>().ok_or_else(npe)?;
            let (front, back) = (int_arg(cf, 1)?, int_arg(cf, 2)?);
            let cx = &mut super::vehicles::Cx { s, t };
            if front > 0 {
                v.add_damage_front_hit_a_chr(cx, front)?;
            }
            if back > 0 {
                v.add_damage_rear_hit_a_chr(cx, back)?;
            }
            Ok(0)
        },
        // InventoryItem.doBuildingStash, in single player
        ("zombie.inventory.InventoryItem", "doBuildingStash") => |s, _, cf, n| {
            want_args(n, true, 0)?;
            if let Some(name) = read_item(&item_arg(cf, 0)?, |i| Ok(i.stash_map.clone()))? {
                let world = &mut s.state.world_state.borrow_mut();
                world.stash.prepare_building_stash(&name);
            }
            Ok(0)
        },
        ("zombie.inventory.types.DrainableComboItem", "updateWeight") => |s, _, cf, n| {
            want_args(n, true, 0)?;
            super::item_uses::update_weight(s, &item_arg(cf, 0)?)?;
            Ok(0)
        },
        // the game's scripts have no `recipe` block (they are `craftRecipe`s). NOT PORTED: one of a mod
        ("zombie.scripting.ScriptManager", "getRecipe") => |_, _, cf, n| {
            want_args(n, true, 1)?;
            string_arg(cf, 1)?;
            ret(cf, Object::Nil)
        },
        ("zombie.scripting.ScriptManager", "isDrainableItemType") => |s, _, cf, n| {
            want_args(n, true, 1)?;
            let name = string_arg_nn(cf, 1)?;
            let client = s.state.client.borrow().clone().ok_or_else(npe)?;
            let shared = client.shared.get().ok_or_else(npe)?;
            let Some(i) = client.find_item(&name) else {
                return ret_bool(cf, false);
            };
            let kind = script_item_type(&shared.scripts.items[i]);
            let v = kind.map_err(|e| Fail::Lua(Throwable::runtime(e)))? == ItemType::Drainable;
            ret_bool(cf, v)
        },
        (SANDBOX, "loadPresetFile") => |s, _, cf, n| {
            want_args(n, true, 1)?;
            let u = this::<SandboxOptionsObject>(cf)?;
            let options = u.as_any().downcast_ref::<SandboxOptionsObject>();
            let options = options.ok_or_else(npe)?;
            let path = preset_path(s, &string_arg_nn(cf, 1)?)?;
            // ConfigFile.read: false for a missing file and for one that cannot be read
            let Ok(text) = std::fs::read(&path) else {
                return ret_bool(cf, false);
            };
            read_preset(&mut options.0.borrow_mut(), &String::from_utf8_lossy(&text))?;
            ret_bool(cf, true)
        },
        (SANDBOX, "savePresetFile") => |s, _, cf, n| {
            want_args(n, true, 1)?;
            let u = this::<SandboxOptionsObject>(cf)?;
            let options = u.as_any().downcast_ref::<SandboxOptionsObject>();
            let options = options.ok_or_else(npe)?;
            let name = string_arg_nn(cf, 1)?;
            // the path first: it throws for a name that is not a file's
            let path = preset_path(s, &name)?;
            if !is_valid_preset_name(&name) {
                return ret_bool(cf, false);
            }
            let text = preset_text(&options.0.borrow());
            // ConfigFile.write logs a failure and answers false
            ret_bool(cf, std::fs::write(&path, text).is_ok())
        },
        ("zombie.scripting.ScriptManager", "getAllItems") => |s, _, cf, n| {
            want_args(n, true, 0)?;
            ret(cf, all_items(s)?)
        },
        ("zombie.iso.IsoCell", "checkHaveRoof") => |s, _, cf, n| {
            want_args(n, true, 2)?;
            check_have_roof(s, int_arg(cf, 1)?, int_arg(cf, 2)?)?;
            Ok(0)
        },
        // IsoMetaGrid.isValidChunk
        ("zombie.iso.IsoMetaGrid", "isValidChunk") => |s, _, cf, n| {
            want_args(n, true, 2)?;
            let x = int_arg(cf, 1)?.wrapping_mul(8);
            let y = int_arg(cf, 2)?.wrapping_mul(8);
            let [min_x, min_y, max_x, max_y] = super::exposed_world::meta_grid_bounds(s);
            let inside = |v: i32, min: i32, max: i32| {
                v >= min.wrapping_mul(256) && v < max.wrapping_add(1).wrapping_mul(256)
            };
            ret_bool(cf, inside(x, min_x, max_x) && inside(y, min_y, max_y))
        },
        ("zombie.iso.objects.IsoFire", "isPermanent") => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let u = super::exposed_doors::receiver(cf)?;
            let v = map_object(&u)?.with(s, |o, _| {
                Ok(match o.save.as_deref().map(|v| &v.class) {
                    Some(ClassSave::Fire(f)) => f.perm,
                    _ => false,
                })
            })?;
            ret_bool(cf, v)
        },
        (BLOOD_PART, "getDisplayName") => |s, _, cf, n| {
            want_args(n, true, 0)?;
            // MAX (18) is not a part, but it has a name
            let keys = [
                "Left_Hand",
                "Right_Hand",
                "Left_Forearm",
                "Right_Forearm",
                "Left_Upper_Arm",
                "Right_Upper_Arm",
                "Upper_Torso",
                "Lower_Torso",
                "Head",
                "Neck",
                "Groin",
                "Left_Thigh",
                "Right_Thigh",
                "Left_Shin",
                "Right_Shin",
                "Left_Foot",
                "Right_Foot",
                "Back",
            ];
            let i = super::world_object::part_arg(cf, 0).ok();
            let key = i.map_or("Unknown_Body_Part", |i| keys[i]);
            let v = translator_get_text(s, &format!("IGUI_health_{key}"), &[])?;
            ret_str(cf, Some(&v))
        },
        // InventoryContainer.getDirtiness: the dirt of each covered part, added up
        ("zombie.inventory.types.InventoryContainer", "getDirtiness") => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let item = item_arg(cf, 0)?;
            let parts = super::container_items::with_script_and_all(s, &item, |_, i, _| {
                super::exposed_inventory_item::blood_parts(i)
            })??;
            let parts = parts.unwrap_or_default();
            let v = read_item(&item, |i| {
                let dirt = i.visual.as_ref().and_then(|v| v.dirt.as_ref());
                Ok(parts.iter().fold(0.0f32, |sum, part| {
                    sum + super::world_object::part_byte(dirt, *part)
                }))
            })?;
            ret_float(cf, v)
        },
        // ChamberRoundType.fromValue: NONE, whose id is empty, for an unknown or missing text
        ("zombie.inventory.types.HandWeapon", "getChamberRoundType") => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let v =
                super::container_items::with_script_and_all(s, &item_arg(cf, 0)?, |_, i, _| {
                    let v = script_str(i, "chamberRoundtype").unwrap_or_default();
                    let known = super::item_fields::CHAMBER_ROUND_TYPES.contains(&v);
                    if known { v } else { "" }.to_string()
                })?;
            ret(cf, ud(Rc::new(ChamberRound(v))))
        },
        // Literature.pageToWrite: the script's
        ("zombie.inventory.types.Literature", "getPageToWrite") => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let v =
                super::container_items::with_script_and_all(s, &item_arg(cf, 0)?, |_, i, _| {
                    script_int(i, "pageToWrite")
                })?;
            ret_int(cf, v)
        },
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_text_is_split_at_the_last_space_that_fits() {
        let split = |v: &str, max| split_string(Some(v), max);
        let pair = |a: &str, b: &str| (a.to_string(), b.to_string());
        assert_eq!(split("short", 10), pair("short", ""));
        assert_eq!(split("hello brave world", 12), pair("hello brave", "world"));
        assert_eq!(split("hello,world", 7), pair("hello,", "world"));
        assert_eq!(split("abcdefghij", 4), pair("abcd", "efgh"));
        assert_eq!(split_string(None, 4), pair("", ""));
    }

    #[test]
    fn a_preset_name_is_a_plain_file_name() {
        assert!(is_valid_preset_name("My preset"));
        for bad in ["", "  ", "a/b", "a\\b", "a.b", "..", "a:b", "a;b", "a\"b"] {
            assert!(!is_valid_preset_name(bad), "{bad}");
        }
    }

    #[test]
    fn two_letters_of_a_server_name() {
        assert_eq!(two_letters("my server"), "MS");
        assert_eq!(two_letters("one"), "O ");
        assert_eq!(two_letters("123"), "- ");
    }
}
