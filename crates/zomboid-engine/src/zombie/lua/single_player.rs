//! The global functions that only speak to a server or to its clients: in single player (`GameClient.client` and
//! `GameServer.server` false) they send nothing and answer what the original answers there.
use std::rc::Rc;

use super::exposed_methods::{int_arg, npe, ret, ret_bool, ret_int, ret_str, want_args};
use super::exposer::{Fail, Imp, JavaStatics, Ret};
use super::object_state::method;
use crate::se::krka::kahlua::vm::coroutine::FrameRef;
use crate::se::krka::kahlua::vm::kahlua_thread::KahluaThread;
use crate::se::krka::kahlua::vm::object::Object;

/// `!target.isRemote() && !requester.isRemote()`: always so in single player; the event with the two players
fn medical_check(
    s: &Rc<JavaStatics>,
    t: &mut KahluaThread,
    cf: &FrameRef,
    n: i32,
    event: &str,
) -> Ret {
    want_args(n, false, 2)?;
    let players = [cf.get(0), cf.get(1)];
    if players.iter().any(Object::is_nil) {
        return Err(npe());
    }
    s.events
        .trigger_event(event, &s.env()?, t, &players)
        .map_err(Fail::Lua)?;
    Ok(0)
}

pub fn global(name: &str) -> Option<Imp> {
    /// `if (GameClient.client)`, `if (GameServer.server)`, INetworkPacket.send: nothing
    macro_rules! nothing {
        ($count:literal) => {
            |_, _, _, n| {
                want_args(n, false, $count)?;
                Ok(0)
            }
        };
    }
    macro_rules! answer {
        ($count:literal, $ret:ident, $v:expr) => {
            |_, _, cf, n| {
                want_args(n, false, $count)?;
                $ret(cf, $v)
            }
        };
    }
    Some(match name {
        "requestUserlog"
        | "sendAnimalGenome"
        | "sendPlayerEffects"
        | "sendPlayerExtraInfo"
        | "sendPlayerStatsChange" => nothing!(1),
        "requestTrading"
        | "rejectMedicalCheck"
        | "sendAddObjectToMap"
        | "sendForageRequestZone"
        | "sendForageSpot" => nothing!(2),
        "acceptTrading"
        | "sendAddAnimalFromHandsInTrailer"
        | "sendAttachedItem"
        | "sendFeedAnimalFromHand"
        | "sendForagePool"
        | "sendHutchRemoveAnimalAction"
        | "sendPickupAnimal"
        | "sendPickupAnimalFromTrap"
        | "sendRemoveAnimalFromTrailer"
        | "tradingUISendUpdateState" => nothing!(3),
        "sendRemoveAndGrabAnimalFromTrailer" | "transmitBigWaterSplash" => nothing!(4),
        "requestMedicalCheck" => |s, t, cf, n| medical_check(s, t, cf, n, "RequestMedicalCheck"),
        "acceptMedicalCheck" => |s, t, cf, n| medical_check(s, t, cf, n, "AcceptedMedicalCheck"),
        "getServerName" | "getServerIP" | "getServerPort" => answer!(0, ret_str, Some("")),
        "getPlayerByOnlineID" => |_, _, cf, n| {
            want_args(n, false, 1)?;
            int_arg(cf, 0)?;
            ret(cf, Object::Nil)
        },
        "checkPermissions" => answer!(2, ret_bool, true),
        "getSLSoundManager" => answer!(0, ret, Object::Nil),
        "createItemTransaction" | "startFishingAction" => answer!(4, ret_int, 0),
        "isItemTransactionConsistent" => answer!(5, ret_bool, true),
        "isItemTransactionDone" | "isItemTransactionRejected" => |_, _, cf, n| {
            want_args(n, false, 1)?;
            int_arg(cf, 0)?;
            ret_bool(cf, true)
        },
        "getItemTransactionDuration" => |_, _, cf, n| {
            want_args(n, false, 1)?;
            int_arg(cf, 0)?;
            ret_int(cf, -1)
        },
        // `GameClient.connection.`: null
        "getAccessLevel" | "getMaxPlayers" => |_, _, _, n| {
            want_args(n, false, 0)?;
            Err(npe())
        },
        "getMinUsernameLength" => answer!(0, ret_int, 2),
        "getMaxUsernameLength" => answer!(0, ret_int, 32),
        // no controller is connected, and the port does not run under Steam
        "getControllerName" => |_, _, cf, n| {
            want_args(n, false, 1)?;
            int_arg(cf, 0)?;
            ret_str(cf, Some("???"))
        },
        "reloadControllerConfigFiles" => nothing!(0),
        "getRemotePlayModeActive" | "isFloatingGamepadTextInputVisible" => {
            answer!(0, ret_bool, false)
        }
        "showSteamFloatingGamepadTextInput" => answer!(5, ret_bool, false),
        // `if (UIManager.getSpeedControls() != null)`
        "stepForward" => |s, t, _, n| {
            want_args(n, false, 0)?;
            let c = super::exposed_ui::ui_manager(s)
                .borrow()
                .speed_controls
                .clone();
            if let Some(c) = c {
                method(s, t, &c, "stepForward", &[])?;
            }
            Ok(0)
        },
        _ => return None,
    })
}
