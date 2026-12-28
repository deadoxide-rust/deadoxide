//! zombie.ai.states.SmashWindowState on a car's window: the scene's player swings, and tells when the blow lands.
use std::rc::Rc;

use super::exposed::part_arg;
use super::Cx;
use crate::se::krka::kahlua::vm::coroutine::FrameRef;
use crate::se::krka::kahlua::vm::kahlua_thread::KahluaThread;
use crate::zombie::iso::vector2::Vector2;
use crate::zombie::lua::exposed_methods::npe;
use crate::zombie::lua::exposed_player::IsoPlayerObject;
use crate::zombie::lua::exposer::{Fail, JavaStatics};

/// IsoGameCharacter.smashCarWindow: keeps the part for the blow, and gives where the player turns (faceThisObject of
/// the vehicle). None when there is no whole window: the state ends at once.
/// shortcut: the state turns to the car every frame, here once; a car that rolls away is still hit.
pub(in crate::zombie::lua) fn ask(
    s: &Rc<JavaStatics>,
    t: &mut KahluaThread,
    cf: &FrameRef,
    p: &IsoPlayerObject,
) -> Result<Option<(f32, f32)>, Fail> {
    let part = part_arg(cf, 1)?.ok_or_else(npe)?;
    if part.window.borrow().is_none() || part.condition.get() == 0 {
        return Ok(None);
    }
    let (x, y) = {
        let m = &p.player.borrow().character.moving;
        (m.x, m.y)
    };
    let to = part.owner()?.get_facing_position(&Cx { s, t }, x, y)?;
    let mut v = Vector2::new(to.x - x, to.y - y);
    v.normalize();
    *s.state.player_extra.smashing.borrow_mut() = Some(part);
    Ok(Some((v.x, v.y)))
}

/// animEvent AttackCollisionCheck: `window.hit(owner)`
pub(in crate::zombie::lua) fn blow(s: &Rc<JavaStatics>, t: &mut KahluaThread) -> Result<(), Fail> {
    let part = s.state.player_extra.smashing.borrow_mut().take();
    match part {
        Some(part) => part.hit_window(&mut Cx { s, t }),
        None => Ok(()),
    }
}
