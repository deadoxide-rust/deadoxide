//! zombie.worldMap.WorldMapSettings: what the map windows keep in the save's `InGameMap.ini`, with the
//! BooleanConfigOption and DoubleConfigOption it is made of.
use std::path::Path;

use crate::java;
use crate::zombie::config::config_file::ConfigFile;

/// `WorldMapSettings.VERSION`
const VERSION: i32 = 1;

/// The value of a BooleanConfigOption, or of a DoubleConfigOption with its `min` and `max`
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum SettingValue {
    Boolean(bool),
    Double { value: f64, min: f64, max: f64 },
}

impl SettingValue {
    /// BooleanConfigOption.getValueAsString, DoubleConfigOption.getValueAsString (and their getTooltip)
    fn value_as_string(self) -> String {
        match self {
            SettingValue::Boolean(v) => v.to_string(),
            SettingValue::Double { value, .. } => java::double_to_string(value),
        }
    }

    /// zombie.config.DoubleConfigOption.setValue: a value out of the range is logged and refused
    fn set_double(&mut self, v: f64) {
        if let SettingValue::Double { value, min, max } = self {
            // NaN passes both of the original's tests
            if !(v < *min || v > *max) {
                *value = v;
            }
        }
    }

    /// BooleanConfigOption.parse, DoubleConfigOption.parse: a text that is not a value is logged and ignored
    fn parse(&mut self, s: &str) {
        match self {
            SettingValue::Boolean(value) => {
                let is = |t: &str| s.eq_ignore_ascii_case(t);
                if is("true") || is("1") {
                    *value = true;
                } else if is("false") || is("0") {
                    *value = false;
                }
            }
            SettingValue::Double { .. } => {
                if let Some(v) = java::parse_double(s) {
                    self.set_double(v);
                }
            }
        }
    }
}

/// zombie.worldMap.WorldMapSettings
#[derive(Clone, Debug, PartialEq)]
pub struct WorldMapSettings {
    pub options: Vec<(&'static str, SettingValue)>,
    read_version: i32,
}

impl Default for WorldMapSettings {
    /// zombie.worldMap.WorldMapSettings.<init>: `mWorldMap`, then `mMiniMap`, each option in declaration order
    fn default() -> Self {
        let b = SettingValue::Boolean;
        let d = |min, max, value| SettingValue::Double { value, min, max };
        WorldMapSettings {
            options: vec![
                ("WorldMap.CenterX", d(-f64::MAX, f64::MAX, 0.0)),
                ("WorldMap.CenterY", d(-f64::MAX, f64::MAX, 0.0)),
                ("WorldMap.HighlightStreet", b(true)),
                ("WorldMap.Isometric", b(true)),
                ("WorldMap.LargeStreetLabel", b(true)),
                ("WorldMap.PlaceNames", b(true)),
                ("WorldMap.Players", b(true)),
                ("WorldMap.ShowPrintMedia", b(false)),
                ("WorldMap.ShowStreetNames", b(true)),
                ("WorldMap.ShowSymbolsUI", b(true)),
                ("WorldMap.Symbols", b(true)),
                ("WorldMap.TerrainImage", b(false)),
                ("WorldMap.Zoom", d(0.0, 24.0, 0.0)),
                ("MiniMap.Zoom", d(0.0, 24.0, 19.0)),
                ("MiniMap.Isometric", b(true)),
                ("MiniMap.ShowSymbols", b(false)),
                ("MiniMap.StartVisible", b(true)),
                ("MiniMap.TerrainImage", b(false)),
            ],
            read_version: 0,
        }
    }
}

impl WorldMapSettings {
    /// zombie.worldMap.WorldMapSettings.getOptionByName
    fn option_mut(&mut self, name: &str) -> Option<&mut SettingValue> {
        let o = self.options.iter_mut().find(|o| o.0 == name);
        o.map(|o| &mut o.1)
    }

    fn option(&self, name: &str) -> Option<SettingValue> {
        self.options.iter().find(|o| o.0 == name).map(|o| o.1)
    }

    /// zombie.worldMap.WorldMapSettings.setBoolean
    pub fn set_boolean(&mut self, name: &str, value: bool) {
        if let Some(SettingValue::Boolean(v)) = self.option_mut(name) {
            *v = value;
        }
    }

    /// zombie.worldMap.WorldMapSettings.getBoolean
    pub fn get_boolean(&self, name: &str) -> bool {
        self.option(name) == Some(SettingValue::Boolean(true))
    }

    /// zombie.worldMap.WorldMapSettings.setDouble
    pub fn set_double(&mut self, name: &str, value: f64) {
        if let Some(o) = self.option_mut(name) {
            o.set_double(value);
        }
    }

    /// zombie.worldMap.WorldMapSettings.getDouble
    pub fn get_double(&self, name: &str, default: f64) -> f64 {
        match self.option(name) {
            Some(SettingValue::Double { value, .. }) => value,
            _ => default,
        }
    }

    /// zombie.worldMap.WorldMapSettings.getFileVersion
    pub fn get_file_version(&self) -> i32 {
        self.read_version
    }

    /// zombie.config.ConfigFile.write as `save` calls it: with the tooltips, which here are the values
    fn text(&self) -> String {
        let nl = java::line_separator();
        let options = self.options.iter().map(|(name, value)| {
            let v = value.value_as_string();
            format!("# {v}{nl}{name}={v}")
        });
        let options: Vec<String> = options.collect();
        format!(
            "Version={VERSION}{nl}{}",
            options.join(&format!("{nl}{nl}"))
        )
    }

    /// zombie.worldMap.WorldMapSettings.save to `file`; what ConfigFile.write catches comes back
    pub fn save(&mut self, file: &Path) -> std::io::Result<()> {
        let written = std::fs::write(file, self.text());
        self.read_version = VERSION;
        written
    }

    /// zombie.worldMap.WorldMapSettings.load from `file`
    pub fn load(&mut self, file: &Path) {
        self.read_version = 0;
        let mut config = ConfigFile::default();
        if config.read(&file.to_string_lossy()) {
            self.read_version = config.get_version();
            if self.read_version == VERSION {
                for read in config.get_options() {
                    if let Some(o) = self.option_mut(read.get_name()) {
                        o.parse(read.get_value_as_string());
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_saved_comes_back() {
        let dir = std::env::temp_dir().join(format!("pz-mapsettings-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("temp folder");
        let file = dir.join("InGameMap.ini");
        let mut s = WorldMapSettings::default();
        s.load(&file);
        assert_eq!(s.get_file_version(), 0);
        s.set_double("WorldMap.CenterX", 10_629.5);
        s.set_double("MiniMap.Zoom", 25.0);
        s.set_boolean("MiniMap.StartVisible", false);
        s.set_boolean("WorldMap.Zoom", true);
        s.save(&file).expect("save");
        let text = std::fs::read_to_string(&file).expect("read");
        let nl = java::line_separator();
        assert!(text.starts_with(&format!(
            "Version=1{nl}# 10629.5{nl}WorldMap.CenterX=10629.5{nl}{nl}# 0.0{nl}"
        )));
        assert!(text.ends_with("MiniMap.TerrainImage=false"));
        let mut t = WorldMapSettings::default();
        t.load(&file);
        assert_eq!(t.get_file_version(), 1);
        assert_eq!(t.get_double("WorldMap.CenterX", 0.0), 10_629.5);
        assert_eq!(t.get_double("MiniMap.Zoom", 0.0), 19.0);
        assert!(!t.get_boolean("MiniMap.StartVisible"));
        assert_eq!(t.get_double("nothing", 3.0), 3.0);
        std::fs::remove_dir_all(&dir).expect("clean up");
    }
}
