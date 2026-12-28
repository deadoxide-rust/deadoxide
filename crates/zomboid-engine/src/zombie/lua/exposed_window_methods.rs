//! Java methods the in-game windows' Lua calls and no other module owns: the character window (HairStyles, HumanVisual,
//! IsoPlayer.getTimeSurvived, Clock), the death screen (GameTime's texts, TextManager.DrawStringCentre), the progress
//! bars (UIElement.DrawTexturePercentage), the speed keys, the emote and firearm wheels, and what the open map asks of
//! the player and the world.
use std::cell::Cell;
use std::rc::Rc;

use super::exposed_creation::{list_styles, string_list, StyleList};
use super::exposed_doors::{request, WorldRequest};
use super::exposed_game_time::with_game_time;
use super::exposed_methods::{
    bool_arg, float_arg, hash, npe, registry_id, ret, ret_bool, ret_float, ret_str,
    translator_get_text, ud, want_args, with_this,
};
use super::exposed_player::{IsoPlayerObject, StackObject};
use super::exposed_ui::{double_arg, text_arg, texture_arg, with_text_manager};
use super::exposer::{class_named, Fail, Imp, JavaStatics, Ret};
use crate::java_formatter::FormatArg;
use crate::se::krka::kahlua::vm::coroutine::FrameRef;
use crate::se::krka::kahlua::vm::object::{JavaClass, Object, Throwable, Userdata};
use crate::zombie::core::math::pz_math::clamp;
use crate::zombie::ui::ui_element::{self as ue, ui_element};

const CLOCK: &str = "zombie.ui.Clock";
const PLAYER: &str = "zombie.characters.IsoPlayer";
const GAME_TIME: &str = "zombie.GameTime";
const HAIR_STYLES: &str = "zombie.core.skinnedmodel.population.HairStyles";
const HAIR_STYLE: &str = "zombie.core.skinnedmodel.population.HairStyle";
const BEARD_STYLES: &str = "zombie.core.skinnedmodel.population.BeardStyles";
const BEARD_STYLE: &str = "zombie.core.skinnedmodel.population.BeardStyle";
const BROCHURE: &str = "zombie.scripting.objects.Brochure";
const FLIER: &str = "zombie.scripting.objects.Flier";

/// UIManager.clock as a Lua value. The client draws the clock (`ui::clock`) and says here what Clock.resize set.
#[derive(Default)]
pub struct ClockObject {
    pub visible: Cell<bool>,
    pub digital: Cell<bool>,
}

impl Userdata for ClockObject {
    fn class(&self) -> &'static JavaClass {
        class_named(CLOCK)
    }
    fn java_to_string(&self) -> String {
        format!("{CLOCK}@{:x}", hash(self))
    }
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
}

/// The receiver player.
fn player(cf: &FrameRef) -> Result<Rc<IsoPlayerObject>, Fail> {
    with_this!(cf, IsoPlayerObject, p, p.inventory.owner.upgrade()).ok_or_else(npe)
}

/// An Integer as the argument of Translator.getText.
fn integer(i: i32) -> FormatArg {
    FormatArg::Object {
        class: "java.lang.Integer".into(),
        string: i.to_string(),
        hash_code: i,
    }
}

/// `Translator.getTextOrNull(desc, args)`
fn text_or_null(
    s: &Rc<JavaStatics>,
    desc: &str,
    args: &[FormatArg],
) -> Result<Option<String>, Fail> {
    let Some(client) = s.state.client.borrow().clone() else {
        return Ok(None);
    };
    let text = client.translator.borrow_mut().get_text_or_null(desc, args);
    text.map_err(|m| Fail::Lua(Throwable::runtime(m)))
}

/// The years, months, days and hours that are not zero, as both getTimeSurvived join them.
fn join_time(s: &Rc<JavaStatics>, [years, months, days, hours]: [i32; 4]) -> Result<String, Fail> {
    let mut total = String::new();
    for (n, one, many) in [
        (years, "year", "years"),
        (months, "month", "months"),
        (days, "day", "days"),
        (hours, "hour", "hours"),
    ] {
        if n != 0 {
            let key = if n > 1 { many } else { one };
            let name = translator_get_text(s, &format!("IGUI_Gametime_{key}"), &[])?;
            if !total.is_empty() {
                total += ", ";
            }
            total += &format!("{n} {name}");
        }
    }
    Ok(total)
}

/// `[years, months, days, hours]` of a number of hours: months of 30 days, years of 12 months
fn split_hours(hours: i32) -> [i32; 4] {
    let (days, hours) = (hours / 24, hours % 24);
    let (months, days) = (days / 30, days % 30);
    [months / 12, months % 12, days, hours]
}

/// zombie.GameTime.getTimeSurvived(IsoPlayer): by `getHoursSurvived()`; under one hour, the minutes and seconds
fn game_time_survived(s: &Rc<JavaStatics>, hours: f64) -> Result<String, Fail> {
    let hours = hours as f32;
    let total = join_time(s, split_hours(hours as i32))?;
    if !crate::java::trim(&total).is_empty() {
        return Ok(total);
    }
    let minutes = (hours * 60.0) as i32;
    let seconds = ((hours * 60.0 * 60.0) as i32).wrapping_sub(minutes.wrapping_mul(60));
    let m = translator_get_text(s, "IGUI_Gametime_minutes", &[])?;
    let sec = translator_get_text(s, "IGUI_Gametime_secondes", &[])?;
    Ok(format!("{minutes} {m}, {seconds} {sec}"))
}

/// zombie.characters.IsoPlayer.getTimeSurvived: by `hoursSurvived`; under one hour, its minutes
fn player_time_survived(s: &Rc<JavaStatics>, hours: f64) -> Result<String, Fail> {
    let total = join_time(s, split_hours(hours as i32))?;
    if !total.is_empty() {
        return Ok(total);
    }
    let minutes = (hours * 60.0) as i32;
    let m = translator_get_text(s, "IGUI_Gametime_minutes", &[])?;
    Ok(format!("{minutes} {m}"))
}

/// The IsoPlayer argument `i`.
fn player_arg(cf: &FrameRef, i: i32) -> Result<Rc<IsoPlayerObject>, Fail> {
    let Object::Userdata(u) = cf.get(i) else {
        return Err(npe());
    };
    let p = u.as_any().downcast_ref::<IsoPlayerObject>();
    p.and_then(|p| p.inventory.owner.upgrade()).ok_or_else(npe)
}

/// Which way a percentage texture grows.
#[derive(Clone, Copy, PartialEq)]
enum Grow {
    Right,
    Up,
}

/// zombie.ui.UIElement.DrawTexturePercentage (grows to the right) and DrawTexturePercentageBottomUp:
/// (Texture, double ratio, x, y, width, height, r, g, b, alpha), the covered part of the texture over the covered part
/// of the rectangle
fn draw_texture_percentage(s: &Rc<JavaStatics>, cf: &FrameRef, n: i32, grow: Grow) -> Ret {
    want_args(n, true, 10)?;
    let tex = texture_arg(cf, 1)?;
    let mut v = [0.0f64; 9];
    for (i, v) in v.iter_mut().enumerate() {
        *v = double_arg(cf, i as i32 + 2)?;
    }
    let [ratio, x, y, mut width, height, r, g, b, alpha] = v;
    let Object::Userdata(u) = cf.get(0) else {
        return Err(npe());
    };
    let e = ui_element(&u).ok_or_else(npe)?;
    let Some(tex) = tex.filter(|_| e.0.borrow().visible) else {
        return Ok(0);
    };
    let (tw, th, [xs, xe, ys, ye]) = {
        let client = s.state.client.borrow().clone().ok_or_else(npe)?;
        let mut textures = client.textures.borrow_mut();
        let root = textures.root().to_path_buf();
        let mut t = tex.borrow_mut();
        let tw = t.get_width(&root, &mut textures.png_size);
        let th = t.get_height(&root, &mut textures.png_size);
        (tw, th, [t.x_start, t.x_end, t.y_start, t.y_end])
    };
    let mut dx = x + ue::get_absolute_x(e);
    let mut dy = y + ue::get_absolute_y(e);
    let (sub_y, sub_w, sub_h, h);
    if grow == Grow::Right {
        width = f64::from((width * ratio) as i32);
        (sub_y, sub_w, sub_h, h) = (0.0, f64::from(tw) * ratio, f64::from(th), height);
    } else {
        dy += height - f64::from((height * ratio) as i32);
        // the drawn height too is the texture's covered part
        let covered = f64::from((f64::from(th) * ratio) as i32);
        (sub_y, sub_w, sub_h, h) = (f64::from(th) - covered, f64::from(tw), covered, covered);
    }
    {
        let m = e.0.borrow();
        dx += m.x_scroll;
        dy += m.y_scroll;
    }
    dx = f64::from(dx as i32);
    dy = f64::from(dy as i32);
    if dy + h < 0.0 || dy > 4096.0 {
        return Ok(0);
    }
    let (tw, th) = (tw as f32, th as f32);
    let fsub_x = clamp(0.0, 0.0, tw);
    let fsub_y = clamp(sub_y as f32, 0.0, th);
    let fsub_w = clamp((f64::from(fsub_x) + sub_w) as f32, 0.0, tw) - fsub_x;
    let fsub_h = clamp((f64::from(fsub_y) + sub_h) as f32, 0.0, th) - fsub_y;
    let (u_span, v_span) = (xe - xs, ye - ys);
    let u0 = xs + fsub_x / tw * u_span;
    let u1 = xs + (fsub_x + fsub_w) / tw * u_span;
    let v0 = ys + fsub_y / th * v_span;
    let v1 = ys + (fsub_y + fsub_h) / th * v_span;
    s.state
        .sprite_renderer
        .borrow_mut()
        .populating
        .get_active_state()
        .render_uv(
            Some(&tex),
            dx as f32,
            dy as f32,
            width as f32,
            h as f32,
            r as f32,
            g as f32,
            b as f32,
            alpha as f32,
            [u0, v0, u1, v0, u1, v1, u0, v1],
        );
    Ok(0)
}

/// `Rand.Next(3)`
fn rand3(s: &Rc<JavaStatics>) -> Result<i32, Fail> {
    let client = s.state.client.borrow().clone().ok_or_else(npe)?;
    let v = client.rand_standard.borrow_mut().next_range(0, 3);
    Ok(v)
}

/// zombie.characters.IsoGameCharacter.Callout(): the words by Rand, the voice and the noise by what the hands hold
/// (a megaphone, a whistle), then SayShout
fn callout(s: &Rc<JavaStatics>, p: &Rc<IsoPlayerObject>) -> Result<(), Fail> {
    use super::item_place::hand;
    let primary = hand(p, true)?;
    let megaphone = match &primary {
        Some(i) => super::container_search::item_has_tag(s, i, "base:megaphone")?,
        None => false,
    };
    let mut radius = if megaphone { 90 } else { 30 };
    let text = |key: &str| translator_get_text(s, &format!("IGUI_PlayerText_{key}"), &[]);
    let (mut said, mut voice, mut sound) = (String::new(), None, None);
    if s.state.game.borrow().game_mode == "Tutorial" {
        said = text("CalloutTutorial")?;
        voice = Some("ShoutHey");
    } else if p.player.borrow().character.sneaking {
        radius = if megaphone { 18 } else { 6 };
        let i = rand3(s)?;
        said = text(&format!("Callout{}Sneak", i + 1))?;
        voice = Some(match (i, megaphone) {
            (2, true) => "WhisperMegaphoneHey",
            (2, false) => "WhisperHey",
            (_, true) => "WhisperMegaphonePsst",
            (_, false) => "WhisperPsst",
        });
    } else {
        let mut shout = None;
        let mut held: Vec<_> = primary.into_iter().chain(hand(p, false)?).collect();
        held.extend(super::item_wear::worn_values(p)?.into_iter().map(|w| w.1));
        for item in &held {
            shout = shout_of(s, item)?;
            if shout.is_some() {
                break;
            }
        }
        if let Some((kind, multiplier)) = shout {
            radius = (radius as f32 * multiplier) as i32;
            sound = Some(kind);
        } else {
            said = text(&format!("Callout{}New", rand3(s)? + 1))?;
            voice = Some(if megaphone {
                "ShoutMegaphoneHey"
            } else {
                "ShoutHey"
            });
        }
    }
    request(
        s,
        WorldRequest::Callout {
            voice: voice.map(str::to_string),
            sound,
            radius,
        },
    );
    super::overhead_text::say(s, &said, "shout")
}

/// InventoryItem.getShoutType and getShoutMultiplier, None for an item that does not shout
fn shout_of(s: &Rc<JavaStatics>, u: &Rc<dyn Userdata>) -> Result<Option<(String, f32)>, Fail> {
    use crate::zombie::inventory::item_picker_roll::{script_float, script_str};
    let client = s.state.client.borrow().clone();
    let shared = client.as_ref().and_then(|c| c.shared.get());
    let scripts = &shared.ok_or_else(npe)?.scripts;
    super::item_place::read_item(u, |i| {
        Ok(scripts.item(&i.full_type).and_then(|script| {
            let kind = script_str(script, "shouttype")?.to_string();
            // Item.shoutMultiplier starts at 1
            let set = script_str(script, "shoutmultiplier").is_some();
            let by = if set {
                script_float(script, "shoutmultiplier")
            } else {
                1.0
            };
            Some((kind, by))
        }))
    })
}

/// zombie.characters.IsoGameCharacter.isCurrentlyBusy of a player. `isReading` is only set by a server's packet:
/// NOT PORTED, false here.
fn is_currently_busy(p: &IsoPlayerObject) -> bool {
    let player = p.player.borrow();
    if player.character.asleep {
        return true;
    }
    let actions: &StackObject = &p.character_actions;
    let first = actions.0.borrow().first().cloned();
    let walking = |o: &Object| match o {
        Object::Userdata(u) => super::timed_action::is_pathfinding(u),
        _ => false,
    };
    if first.is_some_and(|a| !walking(&a)) {
        return true;
    }
    let stats = &player.character.stats;
    stats.last_very_close_zombies > 0 || stats.last_num_chasing_zombies >= 3
}

pub fn static_method(class: &str, name: &str) -> Option<Imp> {
    Some(match (class, name) {
        // UIManager.getClock: `clock`, null until UIManager.init with a player
        ("zombie.ui.UIManager", "getClock") => |s, _, cf, _| {
            let clock = s.state.clock.borrow().clone();
            ret(cf, clock.map_or(Object::Nil, ud))
        },
        // Brochure.get / Flier.get(ResourceLocation): the registered one, null when absent
        (BROCHURE, "get") => |s, _, cf, _| super::exposed_boot::registry_get(s, cf, BROCHURE),
        (FLIER, "get") => |s, _, cf, _| super::exposed_boot::registry_get(s, cf, FLIER),
        _ => return None,
    })
}

pub fn instance_method(class: &str, name: &str) -> Option<Imp> {
    Some(match (class, name) {
        // Clock.isDateVisible: `visible && digital`
        (CLOCK, "isDateVisible") => |_, _, cf, n| {
            want_args(n, true, 0)?;
            let v = with_this!(cf, ClockObject, c, c.visible.get() && c.digital.get());
            ret_bool(cf, v)
        },
        // ---- the strings of a print medium, made from its id in the constructor ----
        (BROCHURE | FLIER, "getTranslationKey") => |_, _, cf, n| {
            want_args(n, true, 0)?;
            ret_str(cf, Some(&format!("Print_Media_{}_title", registry_id(cf)?)))
        },
        (BROCHURE | FLIER, "getTranslationInfoKey") => |_, _, cf, n| {
            want_args(n, true, 0)?;
            ret_str(cf, Some(&format!("Print_Media_{}_info", registry_id(cf)?)))
        },
        (BROCHURE | FLIER, "getTranslationTextKey") => |_, _, cf, n| {
            want_args(n, true, 0)?;
            ret_str(cf, Some(&format!("Print_Text_{}_info", registry_id(cf)?)))
        },
        // ---- GameTime ----
        (GAME_TIME, "setMultiplier") => |s, _, cf, n| {
            want_args(n, true, 1)?;
            let m = float_arg(cf, 1)?;
            with_game_time(s, |g| g.multiplier = m);
            Ok(0)
        },
        (GAME_TIME, "getTimeSurvived") => |s, _, cf, n| {
            want_args(n, true, 1)?;
            let hours = player_arg(cf, 1)?.player.borrow().hours_survived;
            let t = game_time_survived(s, hours)?;
            ret_str(cf, Some(&t))
        },
        // GameTime.getDeathString(IsoPlayer)
        (GAME_TIME, "getDeathString") => |s, _, cf, n| {
            want_args(n, true, 1)?;
            let hours = player_arg(cf, 1)?.player.borrow().hours_survived;
            let t = game_time_survived(s, hours)?;
            let t = translator_get_text(s, "IGUI_Gametime_SurvivedFor", &[FormatArg::Str(t)])?;
            ret_str(cf, Some(&t))
        },
        // GameTime.getZombieKilledText(IsoPlayer): null for a negative count
        (GAME_TIME, "getZombieKilledText") => |s, _, cf, n| {
            want_args(n, true, 1)?;
            let kills = player_arg(cf, 1)?.player.borrow().zombie_kills;
            let key = match kills {
                1 => "IGUI_Gametime_zombieCount",
                k if k == 0 || k > 1 => "IGUI_Gametime_zombiesCount",
                _ => return ret(cf, Object::Nil),
            };
            let t = translator_get_text(s, key, &[integer(kills)])?;
            ret_str(cf, Some(&t))
        },
        // GameTime.getGameModeText (Core.debug is false here)
        (GAME_TIME, "getGameModeText") => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let (mode, challenge) = {
                let g = s.state.game.borrow();
                (g.game_mode.clone(), g.challenge_id.clone())
            };
            let key = match challenge.filter(|c| !c.is_empty()) {
                Some(c) => format!("Challenge_{c}_name"),
                None => format!("UI_NewGame_{mode}"),
            };
            let title = text_or_null(s, &key, &[])?;
            let arg = title.clone().map_or(FormatArg::Null, FormatArg::Str);
            let t = text_or_null(s, "IGUI_Gametime_GameMode", &[arg])?
                .unwrap_or_else(|| format!("Game mode: {}", title.as_deref().unwrap_or("null")));
            ret_str(cf, Some(&t))
        },
        // ---- the character's hair ----
        (HAIR_STYLES, "getAllMaleStyles") => |s, _, cf, n| {
            want_args(n, true, 0)?;
            ret(cf, list_styles(s, StyleList::MaleHair)?)
        },
        (HAIR_STYLES, "getAllFemaleStyles") => |s, _, cf, n| {
            want_args(n, true, 0)?;
            ret(cf, list_styles(s, StyleList::FemaleHair)?)
        },
        (BEARD_STYLES, "getAllStyles") => |s, _, cf, n| {
            want_args(n, true, 0)?;
            ret(cf, list_styles(s, StyleList::Beard)?)
        },
        (HAIR_STYLE | BEARD_STYLE, "getTrimChoices") => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let hair =
                |h: &crate::zombie::core::skinnedmodel::population::hair_styles::HairStyle| {
                    h.trim_choices.clone()
                };
            let v = super::exposed_creation::with_style(s, cf, hair, |b| b.trim_choices.clone())?;
            ret(cf, string_list(v))
        },
        // ---- drawing ----
        // TextManager.DrawStringCentre(double x, y, String, double r, g, b, a) in `font`, or with a UIFont first
        ("zombie.ui.TextManager", "DrawStringCentre") => |s, _, cf, n| {
            let (font, at) = if n == 9 {
                (super::exposed_game::font_arg(cf, 1)?, 2)
            } else {
                want_args(n, true, 7)?;
                (None, 1)
            };
            let (x, y) = (double_arg(cf, at)?, double_arg(cf, at + 1)?);
            let text = text_arg(cf, at + 2)?;
            let mut c = [0.0; 4];
            for (i, c) in c.iter_mut().enumerate() {
                *c = double_arg(cf, at + 3 + i as i32)?;
            }
            with_text_manager(s, |tm, sr| {
                tm.draw_string_centre(sr, font, (x, y), text.as_deref(), c)
            })?;
            Ok(0)
        },
        (PLAYER, _) => return player_method(name),
        (_, "DrawTexturePercentage") => {
            |s, _, cf, n| draw_texture_percentage(s, cf, n, Grow::Right)
        }
        (_, "DrawTexturePercentageBottomUp") => {
            |s, _, cf, n| draw_texture_percentage(s, cf, n, Grow::Up)
        }
        ("zombie.inventory.types.HandWeapon", "getBestMagazine") => |s, t, cf, n| {
            want_args(n, true, 1)?;
            let Object::Userdata(weapon) = cf.get(0) else {
                return Err(npe());
            };
            let p = player_arg(cf, 1)?;
            super::container_search::best_magazine(s, t, cf, &weapon, &p)
        },
        // IsoWorld.setDrawWorld: `drawWorld`. The scene under the open map is still drawn (IsoWorld.render skips it):
        // only time is lost, the map covers it
        ("zombie.iso.IsoWorld", "setDrawWorld") => |s, _, cf, n| {
            want_args(n, true, 1)?;
            s.state.draw_world.set(bool_arg(cf, 1)?);
            Ok(0)
        },
        _ => return None,
    })
}

fn player_method(name: &str) -> Option<Imp> {
    Some(match name {
        "getTimeSurvived" => |s, _, cf, n| {
            want_args(n, true, 0)?;
            let field = player(cf)?.player.borrow().hours_survived;
            let t = player_time_survived(s, field)?;
            ret_str(cf, Some(&t))
        },
        // IsoPlayer.setBlockMovement: `blockMovement`, the simulated player's
        "setBlockMovement" => |s, _, cf, n| {
            want_args(n, true, 1)?;
            player(cf)?;
            request(s, WorldRequest::BlockMovement(bool_arg(cf, 1)?));
            Ok(0)
        },
        // IsoGameCharacter.getReadPrintMedia: `readPrintMedia`
        "getReadPrintMedia" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            let p = player(cf)?;
            ret(
                cf,
                ud(Rc::new(
                    super::instance_item::HashSetObject::ReadPrintMedia(p),
                )),
            )
        },
        // IsoGameCharacter.getReduceInfectionPower: `reduceInfectionPower`
        "getReduceInfectionPower" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            let v = player(cf)?.player.borrow().character.reduce_infection_power;
            ret_float(cf, v)
        },
        // getWornItem(ItemBodyLocation.HAT) / (ItemBodyLocation.HANDS)
        "getClothingItem_Head" => |_, _, cf, n| worn(cf, n, "base:hat"),
        "getClothingItem_Hands" => |_, _, cf, n| worn(cf, n, "base:hands"),
        // setJoypadIgnoreAimUntilCentered: the joypad's, and the port binds none
        "setJoypadIgnoreAimUntilCentered" => |_, _, cf, n| {
            want_args(n, true, 1)?;
            bool_arg(cf, 1)?;
            player(cf)?;
            Ok(0)
        },
        // IsoPlayer.isLookingWhileInVehicle: `getVehicle() != null && ...`; the port seats no one
        "isLookingWhileInVehicle" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            player(cf)?;
            ret_bool(cf, false)
        },
        "isCurrentlyBusy" => |_, _, cf, n| {
            want_args(n, true, 0)?;
            let busy = is_currently_busy(&*player(cf)?);
            ret_bool(cf, busy)
        },
        // IsoGameCharacter.Callout() and Callout(boolean doAnim); `canShout` is true here (only the Lua of the
        // original's tutorial clears it)
        "Callout" => |s, _, cf, n| {
            let p = player(cf)?;
            let anim = if n == 2 { bool_arg(cf, 1)? } else { false };
            callout(s, &p)?;
            if anim {
                super::timed_action::play_emote(&p, Some("shout"));
            }
            Ok(0)
        },
        _ => return None,
    })
}

fn worn(cf: &FrameRef, n: i32, at: &str) -> Ret {
    want_args(n, true, 0)?;
    let at = crate::zombie::scripting::objects::resource_location::ResourceLocation::of(at)
        .map_err(|_| npe())?;
    let v = super::item_wear::worn_at(&player(cf)?, Some(&at))?;
    ret(cf, v.map_or(Object::Nil, Object::Userdata))
}

/// zombie.core.skinnedmodel.visual.HumanVisual.getNonAttachedHair / setNonAttachedHair are in
/// `exposed_creation::human_visual_method`, with the visual's other fields.
#[cfg(test)]
mod tests {
    use super::split_hours;

    #[test]
    fn hours_split_into_months_of_thirty_days() {
        assert_eq!(split_hours(0), [0, 0, 0, 0]);
        assert_eq!(split_hours(25), [0, 0, 1, 1]);
        // 13 months, 2 days and 3 hours
        assert_eq!(split_hours((13 * 30 + 2) * 24 + 3), [1, 1, 2, 3]);
    }
}
