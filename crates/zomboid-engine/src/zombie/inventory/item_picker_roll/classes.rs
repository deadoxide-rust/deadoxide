//! The item classes the loot rolls create beyond the plain ones: what `Item.InstanceItem` draws for a `Key` (a padlock's
//! key id), `Radio` (the device's channel), `Moveable`, `AlarmClock` / `AlarmClockClothing` (the alarm) and `MapItem`
//! (the map id), and what `ItemPickerJava` does with a key it spawned.
use super::*;

/// What an `IAlarmClock` keeps that the oracle reads: `alarmHour`, `alarmMinutes` and `alarmSet`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct AlarmState {
    pub hour: i32,
    pub minute: i32,
    pub set: bool,
}

impl<R: JavaRandom> LootRoller<'_, R> {
    /// `AlarmClock.randomizeAlarm`: `Rand.Next(0, 23)` hours, `Rand.Next(0, 59) / 10 * 10` minutes and
    /// `Rand.Next(6) == 1` for the alarm being set.
    pub(super) fn randomize_alarm_clock(&mut self) -> AlarmState {
        let hour = self.rand.next_range(0, 23);
        let minute = self.rand.next_range(0, 59) / 10 * 10;
        let set = self.rand.next(6) == 1;
        AlarmState { hour, minute, set }
    }

    /// `AlarmClockClothing.randomizeAlarm`: nothing outside `Core.lastStand` unless `isDigital()` (a full type with
    /// "Classic" in it is not); then the hours, minutes and `Rand.Next(15) == 1`.
    pub(super) fn randomize_alarm_clock_clothing(&mut self, full_type: &str) -> AlarmState {
        if full_type.contains("Classic") {
            // `alarmHour` and `alarmMinutes` start at -1, `alarmSet` false
            return AlarmState {
                hour: -1,
                minute: -1,
                set: false,
            };
        }
        let hour = self.rand.next_range(0, 23);
        let minute = self.rand.next_range(0, 59) / 10 * 10;
        let set = self.rand.next(15) == 1;
        AlarmState { hour, minute, set }
    }

    /// `Item.InstanceItem` for an `ItemType.MAP` script without a `Map` parameter:
    /// `MapDefinitions.getInstance().pickRandom()` is `PZArrayUtil.pickRandom` of the `LootMaps.Init` keys (a draw), or
    /// "Default" without a draw when the Lua environment defines none (the client Lua that defines `LootMaps` is not
    /// loaded headless).
    pub(super) fn map_pick_random(&mut self, script: &Item) {
        if script_str(script, "map").is_none_or(|m| java::trim(m).is_empty())
            && !self.stash.map_definitions.is_empty()
        {
            self.rand.next(self.stash.map_definitions.len() as i32);
        }
    }
}
