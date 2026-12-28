//! IsoPlayer.OnDeath on the session: what the player held falls, the music, and the event that puts the death screen
//! (ISPostDeathUI) up in place of the HUD.
//! The corpse is made once the host says the player lies on the ground (`take_corpse`). NOT PORTED: the zombie it may turn
//! into. The save the original forces here is the one leaving the game writes.
use std::rc::Rc;

use super::client_boot::MenuSession;
use super::container_items::with_script_and_all;
use super::exposed_methods::{npe, ud};
use super::exposed_player::{object, square_object, with_tables, IsoPlayerObject};
use super::exposer::{Fail, JavaStatics};
use super::item_place::{hand, set_hand};
use super::session_player::SimulatedPlayerState;
use super::vehicles::vehicle::Chr;
use super::vehicles::Cx;
use super::world_object::call;
use crate::se::krka::kahlua::vm::kahlua_thread::KahluaThread;
use crate::se::krka::kahlua::vm::object::{Object, Userdata};
use crate::zombie::inventory::inventory_item::ItemKind;
use crate::zombie::inventory::item_picker_roll::has_tag;
use crate::zombie::iso::iso_grid_square::GetSquare;
use crate::zombie::iso::objects::iso_dead_body::IsoDeadBody;

/// A dead body and its square
pub type PlacedCorpse = ((i32, i32, i32), IsoDeadBody);

const PLAYER: &str = "zombie.characters.IsoPlayer";
const SQUARE: &str = "zombie.iso.IsoGridSquare";

/// zombie.characters.IsoGameCharacter.getDropOnSquare: the first solid floor at or under the player
fn drop_on_square(s: &JavaStatics, p: &IsoPlayerObject) -> Result<Option<(i32, i32, i32)>, Fail> {
    let Some((x, y, mut z)) = p.current.borrow().as_ref().map(|q| (q.x, q.y, q.z)) else {
        return Ok(None);
    };
    with_tables(s, |g, t| {
        while z >= 0 {
            let q = g.get_grid_square(x, y, z);
            if q.is_some_and(|q| q.treat_as_solid_floor(&t.alias)) {
                return Ok(Some((x, y, z)));
            }
            z -= 1;
        }
        Ok(None)
    })
}

/// zombie.inventory.InventoryItem.isHeavyItem
fn is_heavy(s: &Rc<JavaStatics>, item: &Rc<dyn Userdata>) -> Result<bool, Fail> {
    with_script_and_all(s, item, |i, script, _| {
        let short = i.full_type.rsplit('.').next().unwrap_or("");
        matches!(i.kind, ItemKind::Container(_))
            || has_tag(script, "base:heavyitem")
            || matches!(
                short,
                "CorpseMale" | "CorpseFemale" | "Animal" | "CorpseAnimal" | "Generator"
            )
    })
}

/// zombie.characters.IsoGameCharacter.tryDropHandItem of one hand, with onDroppedHandItem and performDropItemOnSquare
fn drop_hand_item(
    s: &Rc<JavaStatics>,
    t: &mut KahluaThread,
    p: &Rc<IsoPlayerObject>,
    primary: bool,
    at: (i32, i32, i32),
) -> Result<(), Fail> {
    let Some(item) = hand(p, primary)? else {
        return Ok(());
    };
    set_hand(s, t, p, primary, None)?;
    if hand(p, !primary)?.is_some_and(|o| Rc::ptr_eq(&o, &item)) {
        set_hand(s, t, p, !primary, None)?;
    }
    let it = Object::Userdata(item);
    let inventory = Object::Userdata(p.inventory.clone());
    let container = "zombie.inventory.ItemContainer";
    call(s, t, container, "DoRemoveItem", &[inventory, it.clone()])?;
    let (x, y) = {
        let client = s.state.client.borrow().clone().ok_or_else(npe)?;
        let mut rand = client.rand_standard.borrow_mut();
        (rand.next_float(0.1, 0.9), rand.next_float(0.1, 0.9))
    };
    let square = ud(square_object(&s.state, at.0, at.1, at.2));
    let (dx, dy) = (Object::Number(f64::from(x)), Object::Number(f64::from(y)));
    let args = [square.clone(), dx.clone(), dy.clone()];
    let Object::Number(z) = call(s, t, SQUARE, "getApparentZ", &args)? else {
        return Err(npe());
    };
    let dz = Object::Number(f64::from(z as f32 - at.2 as f32));
    let args = [square, it.clone(), dx, dy, dz];
    call(s, t, SQUARE, "AddWorldInventoryItem", &args)?;
    let env = s.env()?;
    for (name, args) in [
        ("OnContainerUpdate", &[][..]),
        ("onItemFall", std::slice::from_ref(&it)),
    ] {
        s.events
            .trigger_event(name, &env, t, args)
            .map_err(Fail::Lua)?;
    }
    let args = [object(p), it];
    call(s, t, PLAYER, "playDropItemSound", &args)?;
    Ok(())
}

fn trigger(m: &mut MenuSession, name: &str, args: &[Object]) -> Result<(), Fail> {
    m.fire(name, args)
        .map_err(|e| Fail::Lua(crate::se::krka::kahlua::vm::object::Throwable::runtime(e)))
}

/// zombie.characters.IsoGameCharacter.dropHeavyItems
pub(super) fn drop_heavy_items(
    s: &Rc<JavaStatics>,
    t: &mut KahluaThread,
    p: &Rc<IsoPlayerObject>,
) -> Result<(), Fail> {
    if let Some(at) = drop_on_square(s, p)? {
        for primary in [true, false] {
            if let Some(item) = hand(p, primary)? {
                if is_heavy(s, &item)? {
                    drop_hand_item(s, t, p, primary, at)?;
                }
            }
        }
    }
    Ok(())
}

/// zombie.characters.IsoGameCharacter.dropHandItems (single player)
fn drop_hand_items(m: &mut MenuSession, p: &Rc<IsoPlayerObject>) -> Result<(), Fail> {
    let s = m.lm.statics.clone();
    let t = &mut m.lm.thread;
    if s.state.game.borrow().game_mode == "Tutorial" {
        return Ok(());
    }
    // dropHeavyItems, then what is still held
    drop_heavy_items(&s, t, p)?;
    if let Some(at) = drop_on_square(&s, p)? {
        for primary in [true, false] {
            drop_hand_item(&s, t, p, primary, at)?;
        }
    }
    Ok(())
}

/// zombie.characters.IsoGameCharacter.playDeadSound of the player. NOT PORTED: a stab or a slice of another player
fn play_dead_sound(m: &mut MenuSession, p: &Rc<IsoPlayerObject>) -> Result<(), Fail> {
    let s = m.lm.statics.clone();
    let args = [object(p), Object::str("DeathAlone")];
    call(&s, &mut m.lm.thread, PLAYER, "playerVoiceSound", &args).map(|_| ())
}

/// zombie.characters.IsoPlayer.OnDeath of the local player (IsoGameCharacter.OnDeath first)
fn on_death(m: &mut MenuSession, p: &Rc<IsoPlayerObject>) -> Result<(), Fail> {
    let s = m.lm.statics.clone();
    let me = object(p);
    trigger(m, "OnCharacterDeath", std::slice::from_ref(&me))?;
    super::timed_action::stop_all_actions(&mut m.lm.thread, p)?;
    if p.player.borrow().character.asleep {
        let fps = s.state.performance_settings.borrow().lock_fps;
        let ui = super::exposed_ui::ui_manager(&s);
        // UIManager.FadeIn(getIndex(), 0.5): `(int)seconds`
        if let Some(f) = ui.borrow_mut().fades.player_fade_info.get_mut(0) {
            f.fade(0, false, fps);
        }
        p.player.borrow_mut().character.asleep = false;
    }
    if let Err(e) = drop_hand_items(m, p) {
        // an item that cannot be put down must not keep the death screen away
        m.ingame_errors.insert(format!("dropHandItems: {e:?}"));
    }
    // allPlayersDead(): the one player just died
    super::sound_host::play_music(&s, "PlayerDied")?;
    trigger(m, "OnPlayerDeath", &[me])?;
    let vehicle = s.state.vehicles.player_vehicle.borrow().clone();
    if let Some(v) = vehicle {
        let cx = &mut Cx {
            s: &s,
            t: &mut m.lm.thread,
        };
        v.exit(cx, Some(&(p.clone() as Chr)))?;
    }
    // getCell().setDrag(null, getIndex())
    let cell = ud(Rc::new(super::exposed_player::IsoCellObject));
    let args = [cell, Object::Nil, Object::Number(0.0)];
    set_drag(&s, &mut m.lm.thread, &args)
}

fn set_drag(s: &Rc<JavaStatics>, t: &mut KahluaThread, args: &[Object]) -> Result<(), Fail> {
    call(s, t, "zombie.iso.IsoCell", "setDrag", args).map(|_| ())
}

impl MenuSession {
    /// IsoGameCharacter.die's `isOnDeathDone`: OnDeath runs once, in the first frame the player is dead.
    pub(super) fn follow_death(
        &mut self,
        p: &Rc<IsoPlayerObject>,
        live: &SimulatedPlayerState,
    ) -> Result<(), String> {
        if !super::ingame_time::is_dead(p) {
            return Ok(());
        }
        // PlayerFallDownState.enter -> Kill -> DoDeath
        if !p.actions.on_death_done.replace(true) {
            on_death(self, p).map_err(|e| format!("OnDeath: {e:?}"))?;
            if !live.silent_death {
                if let Err(e) = play_dead_sound(self, p) {
                    self.ingame_errors.insert(format!("playDeadSound: {e:?}"));
                }
            }
        }
        // PlayerOnGroundState.execute -> die -> becomeCorpse
        if live.fallen && !p.actions.body_made.replace(true) {
            self.world_load.corpse = self.dead_body_of(p)?;
        }
        Ok(())
    }

    /// The dead player's corpse, once.
    pub fn take_corpse(&mut self) -> Option<PlacedCorpse> {
        self.world_load.corpse.take()
    }
}
