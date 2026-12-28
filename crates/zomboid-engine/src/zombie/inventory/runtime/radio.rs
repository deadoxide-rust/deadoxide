//! zombie.inventory.types.Radio's DeviceData as zombie.scripting.objects.Item.InstanceItem makes it.
use crate::java::{int_hash_map_order, Random};
use crate::zombie::core::random::rand_abstract::RandAbstract;
use crate::zombie::inventory::item_picker_roll::{
    script_bool, script_float, script_int, script_str,
};
use crate::zombie::radio::devices::device_data::{DeviceData, DevicePresets};
use crate::zombie::radio::zomboid_radio::ChannelNames;
use crate::zombie::scripting::item::Item;

/// The RADIO branch of Item.InstanceItem: the script's settings, then generatePresets and setRandomChannel.
pub(super) fn device_data(
    script: &Item,
    channels: &ChannelNames,
    rand: &mut RandAbstract<Random>,
) -> DeviceData {
    let range = |name, other| {
        let i = script_int(script, name);
        if (200..=1_000_000).contains(&i) {
            i
        } else {
            other
        }
    };
    let mut d = DeviceData {
        device_name: script_str(script, "displayName")
            .unwrap_or("WaveSignalDevice")
            .to_string(),
        two_way: script_bool(script, "twoWay"),
        transmit_range: script_int(script, "transmitRange"),
        mic_range: script_int(script, "micRange"),
        base_volume_range: script_float(script, "baseVolumeRange"),
        device_volume: 1.0,
        is_portable: script_bool(script, "isPortable"),
        is_television: script_bool(script, "isTelevision"),
        is_high_tier: script_bool(script, "isHighTier"),
        channel: 88000,
        min_channel_range: range("minChannel", 200),
        max_channel_range: range("maxChannel", 1_000_000),
        is_battery_powered: script_bool(script, "usesBattery"),
        has_battery: true,
        power_delta: 1.0,
        // setUseDelta
        use_delta: script_float(script, "useDelta") / 60.0,
        headphone_type: -1,
        media_index: -1,
        media_type: crate::zombie::inventory::item_picker_roll::script_complex(
            script,
            "acceptmediatype",
        )
        .and_then(|v| crate::java::parse_int(crate::java::trim(v)))
        .map_or(-1, |v| v as i8),
        no_transmit: script_bool(script, "noTransmit"),
        ..DeviceData::default()
    };
    generate_presets(&mut d, channels, rand);
    // setRandomChannel
    let presets = d.presets.as_ref().map_or(&[][..], |p| &p.presets);
    d.channel = if presets.is_empty() {
        let channel = rand.next_range(d.min_channel_range, d.max_channel_range);
        channel - channel % 200
    } else {
        presets[rand.next_range(0, presets.len() as i32) as usize].1
    };
    d
}

/// zombie.radio.devices.DeviceData.generatePresets: the channels of a category in the order of its
/// `HashMap<Integer, String>` (the order they were put in decides only inside a bucket: UNKNOWN here, ascending).
fn generate_presets(d: &mut DeviceData, channels: &ChannelNames, rand: &mut RandAbstract<Random>) {
    let mut chance = if d.two_way { 100 } else { 300 };
    if d.is_high_tier {
        chance = 800;
    }
    let common = if d.two_way { 100 } else { 800 };
    let mut lists = Vec::new();
    if d.is_television {
        lists.push(("Television", None));
    } else {
        lists.push(("Emergency", Some(chance)));
        lists.push(("Radio", Some(common)));
        if d.two_way {
            lists.push(("Amateur", Some(common)));
        }
        if d.is_high_tier {
            lists.push(("Military", Some(10)));
        }
    }
    let mut presets = DevicePresets {
        max_presets: 10,
        presets: Vec::new(),
    };
    for (category, chance) in lists {
        let Some(list) = channels.categorized_channels.get(category) else {
            continue;
        };
        let mut keys: Vec<i32> = list.keys().copied().collect();
        keys.sort_unstable();
        for i in int_hash_map_order(&keys) {
            let frequency = keys[i];
            if frequency < d.min_channel_range
                || frequency > d.max_channel_range
                || chance.is_some_and(|c| rand.next(1000) >= c)
            {
                continue;
            }
            // DevicePresets.addPreset
            let name = &list[&frequency];
            let known = (presets.presets.iter()).any(|(n, f)| *f == frequency || n == name);
            if !known && presets.presets.len() < presets.max_presets as usize {
                presets.presets.push((name.clone(), frequency));
            }
        }
    }
    d.presets = Some(presets);
}
