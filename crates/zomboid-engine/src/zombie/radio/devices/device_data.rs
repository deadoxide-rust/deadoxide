//! zombie.radio.devices.DeviceData: the radio/television state of a device (world object or item), as a save stores it.
use crate::java_nio::{read_string, write_string, ByteBuffer, ByteBufferWriter};

/// zombie.radio.devices.DevicePresets, the saved fields: (name, frequency) entries up to `max_presets`.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct DevicePresets {
    pub max_presets: i32,
    pub presets: Vec<(String, i32)>,
}

impl DevicePresets {
    /// zombie.radio.devices.DevicePresets.load: entries past `maxPresets` are read and dropped.
    pub fn load(b: &mut ByteBuffer) -> Result<Self, String> {
        let mut p = DevicePresets {
            max_presets: b.get_int()?,
            presets: Vec::new(),
        };
        let entries = b.get_int()?;
        for _ in 0..entries {
            let name = read_string(b)?;
            let freq = b.get_int()?;
            if (p.presets.len() as i64) < i64::from(p.max_presets) {
                p.presets.push((name, freq));
            }
        }
        Ok(p)
    }

    /// zombie.radio.devices.DevicePresets.save (ByteBuffer, boolean)
    pub fn save(&self, w: &mut ByteBufferWriter) {
        w.put_int(self.max_presets);
        w.put_int(self.presets.len() as i32);
        for (name, freq) in &self.presets {
            write_string(w, Some(name));
            w.put_int(*freq);
        }
    }
}

/// zombie.radio.devices.DeviceData, the saved fields.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct DeviceData {
    pub device_name: String,
    pub two_way: bool,
    pub transmit_range: i32,
    pub mic_range: i32,
    pub mic_is_muted: bool,
    pub base_volume_range: f32,
    pub device_volume: f32,
    pub is_portable: bool,
    pub is_television: bool,
    pub is_high_tier: bool,
    pub is_turned_on: bool,
    pub channel: i32,
    pub min_channel_range: i32,
    pub max_channel_range: i32,
    pub is_battery_powered: bool,
    pub has_battery: bool,
    pub power_delta: f32,
    pub use_delta: f32,
    pub headphone_type: i32,
    /// `None` where the save has no presets (the object keeps a fresh `DevicePresets`).
    pub presets: Option<DevicePresets>,
    pub media_index: i16,
    pub media_type: i8,
    pub media_item: Option<String>,
    pub no_transmit: bool,
}

impl DeviceData {
    /// zombie.radio.devices.DeviceData(): the field initialisers.
    pub fn new() -> Self {
        DeviceData {
            device_name: "WaveSignalDevice".to_string(),
            transmit_range: 1000,
            mic_range: 5,
            base_volume_range: 15.0,
            device_volume: 1.0,
            channel: 88000,
            min_channel_range: 200,
            max_channel_range: 1_000_000,
            is_battery_powered: true,
            has_battery: true,
            power_delta: 1.0,
            use_delta: 0.001,
            headphone_type: -1,
            presets: Some(DevicePresets {
                max_presets: 10,
                presets: Vec::new(),
            }),
            media_index: -1,
            media_type: -1,
            ..DeviceData::default()
        }
    }

    /// zombie.radio.devices.DeviceData.load (ByteBuffer, int, boolean)
    pub fn load(b: &mut ByteBuffer) -> Result<Self, String> {
        let mut d = DeviceData {
            device_name: read_string(b)?,
            ..DeviceData::default()
        };
        d.two_way = b.get()? != 0;
        d.transmit_range = b.get_int()?;
        d.mic_range = b.get_int()?;
        d.mic_is_muted = b.get()? != 0;
        d.base_volume_range = b.get_float()?;
        d.device_volume = b.get_float()?;
        d.is_portable = b.get()? != 0;
        d.is_television = b.get()? != 0;
        d.is_high_tier = b.get()? != 0;
        d.is_turned_on = b.get()? != 0;
        d.channel = b.get_int()?;
        d.min_channel_range = b.get_int()?;
        d.max_channel_range = b.get_int()?;
        d.is_battery_powered = b.get()? != 0;
        d.has_battery = b.get()? != 0;
        d.power_delta = b.get_float()?;
        d.use_delta = b.get_float()?;
        d.headphone_type = b.get_int()?;
        if b.get()? != 0 {
            d.presets = Some(DevicePresets::load(b)?);
        }
        d.media_index = b.get_short()?;
        d.media_type = b.get()?;
        if b.get()? != 0 {
            d.media_item = Some(read_string(b)?);
        }
        d.no_transmit = b.get()? != 0;
        Ok(d)
    }

    /// zombie.radio.devices.DeviceData.save (ByteBuffer, boolean)
    pub fn save(&self, w: &mut ByteBufferWriter) {
        write_string(w, Some(&self.device_name));
        w.put(i8::from(self.two_way));
        w.put_int(self.transmit_range);
        w.put_int(self.mic_range);
        w.put(i8::from(self.mic_is_muted));
        w.put_float(self.base_volume_range);
        w.put_float(self.device_volume);
        w.put(i8::from(self.is_portable));
        w.put(i8::from(self.is_television));
        w.put(i8::from(self.is_high_tier));
        w.put(i8::from(self.is_turned_on));
        w.put_int(self.channel);
        w.put_int(self.min_channel_range);
        w.put_int(self.max_channel_range);
        w.put(i8::from(self.is_battery_powered));
        w.put(i8::from(self.has_battery));
        w.put_float(self.power_delta);
        w.put_float(self.use_delta);
        w.put_int(self.headphone_type);
        if let Some(p) = &self.presets {
            w.put(1);
            p.save(w);
        } else {
            w.put(0);
        }
        w.put_short(self.media_index);
        w.put(self.media_type);
        if let Some(item) = &self.media_item {
            w.put(1);
            write_string(w, Some(item));
        } else {
            w.put(0);
        }
        w.put(i8::from(self.no_transmit));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn device_data_save_load_roundtrip() {
        let orig = DeviceData {
            device_name: "ValuTech Radio".to_string(),
            two_way: true,
            transmit_range: 2000,
            mic_range: 5,
            mic_is_muted: false,
            base_volume_range: 10.0,
            device_volume: 0.4,
            is_portable: true,
            is_television: false,
            is_high_tier: true,
            is_turned_on: true,
            channel: 91200,
            min_channel_range: 88000,
            max_channel_range: 108000,
            is_battery_powered: true,
            has_battery: true,
            power_delta: 0.85,
            use_delta: 0.007,
            headphone_type: -1,
            presets: Some(DevicePresets {
                max_presets: 10,
                presets: vec![
                    ("Automated Emergency Broadcast".to_string(), 91200),
                    ("KnoxTalk Radio".to_string(), 93200),
                ],
            }),
            media_index: -1,
            media_type: -1,
            media_item: Some("Base.VHS_Retail".to_string()),
            no_transmit: false,
        };
        let mut w = ByteBufferWriter::new();
        orig.save(&mut w);
        let bytes1 = w.bytes().to_vec();
        let mut buf = ByteBuffer::wrap(&bytes1);
        let loaded = DeviceData::load(&mut buf).expect("load device data");
        assert_eq!(loaded, orig);
        let mut w2 = ByteBufferWriter::new();
        loaded.save(&mut w2);
        assert_eq!(w2.bytes(), bytes1.as_slice());
    }
}
