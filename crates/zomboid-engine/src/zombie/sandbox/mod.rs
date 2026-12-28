//! `zombie.sandbox`: custom mod sandbox option definitions and parser
//! (`sandbox-options.txt`, `VERSION = 1`).
use crate::zombie::scripting::script_parser::{self, Block};
use crate::zombie::util::string_utils;

/// Common header fields shared by all `CustomSandboxOption` subclasses.
/// zombie.sandbox.CustomSandboxOption
#[derive(Clone, Debug, PartialEq)]
pub struct CustomSandboxOptionHeader {
    pub id: String,
    pub page: Option<String>,
    pub translation: Option<String>,
}

impl CustomSandboxOptionHeader {
    /// zombie.sandbox.CustomSandboxOption.CustomSandboxOption
    pub fn new(id: String) -> Self {
        Self {
            id,
            page: None,
            translation: None,
        }
    }

    /// zombie.sandbox.CustomSandboxOption.getValueDouble
    pub fn get_value_double(block: &Block, key: &str, default_value: f64) -> f64 {
        block
            .get_value(key)
            .and_then(|v| v.get_value().trim().parse::<f64>().ok())
            .unwrap_or(default_value)
    }

    /// zombie.sandbox.CustomSandboxOption.getValueFloat
    pub fn get_value_float(block: &Block, key: &str, default_value: f32) -> f32 {
        block
            .get_value(key)
            .and_then(|v| v.get_value().trim().parse::<f32>().ok())
            .unwrap_or(default_value)
    }

    /// zombie.sandbox.CustomSandboxOption.getValueInt
    pub fn get_value_int(block: &Block, key: &str, default_value: i32) -> i32 {
        block
            .get_value(key)
            .and_then(|v| v.get_value().trim().parse::<i32>().ok())
            .unwrap_or(default_value)
    }

    /// zombie.sandbox.CustomSandboxOption.parseCommon
    pub fn parse_common(&mut self, block: &Block) -> bool {
        if let Some(v) = block.get_value("page") {
            self.page =
                string_utils::discard_null_or_whitespace(Some(v.get_value().trim().to_owned()));
        }
        if let Some(v) = block.get_value("translation") {
            self.translation =
                string_utils::discard_null_or_whitespace(Some(v.get_value().trim().to_owned()));
        }
        true
    }
}

/// zombie.sandbox.CustomBooleanSandboxOption
#[derive(Clone, Debug, PartialEq)]
pub struct CustomBooleanSandboxOption {
    pub common: CustomSandboxOptionHeader,
    pub default_value: bool,
}

impl CustomBooleanSandboxOption {
    /// zombie.sandbox.CustomBooleanSandboxOption.parse
    pub fn parse(block: &Block) -> Option<Self> {
        let v = block.get_value("default")?;
        let default_value = v.get_value().trim().eq_ignore_ascii_case("true");
        let mut common = CustomSandboxOptionHeader::new(block.id.clone()?);
        if !common.parse_common(block) {
            return None;
        }
        Some(Self {
            common,
            default_value,
        })
    }
}

/// zombie.sandbox.CustomDoubleSandboxOption
#[derive(Clone, Debug, PartialEq)]
pub struct CustomDoubleSandboxOption {
    pub common: CustomSandboxOptionHeader,
    pub min: f64,
    pub max: f64,
    pub default_value: f64,
}

impl CustomDoubleSandboxOption {
    /// zombie.sandbox.CustomDoubleSandboxOption.parse
    pub fn parse(block: &Block) -> Option<Self> {
        let min = CustomSandboxOptionHeader::get_value_double(block, "min", f64::NAN);
        let max = CustomSandboxOptionHeader::get_value_double(block, "max", f64::NAN);
        let default_value = CustomSandboxOptionHeader::get_value_double(block, "default", f64::NAN);
        if min.is_nan() || max.is_nan() || default_value.is_nan() {
            return None;
        }
        let mut common = CustomSandboxOptionHeader::new(block.id.clone()?);
        if !common.parse_common(block) {
            return None;
        }
        Some(Self {
            common,
            min,
            max,
            default_value,
        })
    }
}

/// zombie.sandbox.CustomEnumSandboxOption
#[derive(Clone, Debug, PartialEq)]
pub struct CustomEnumSandboxOption {
    pub common: CustomSandboxOptionHeader,
    pub num_values: i32,
    pub default_value: i32,
    pub value_translation: Option<String>,
}

impl CustomEnumSandboxOption {
    /// zombie.sandbox.CustomEnumSandboxOption.parse
    pub fn parse(block: &Block) -> Option<Self> {
        let num_values = CustomSandboxOptionHeader::get_value_int(block, "numValues", -1);
        let default_value = CustomSandboxOptionHeader::get_value_int(block, "default", -1);
        if num_values <= 0 || default_value <= 0 {
            return None;
        }
        let mut common = CustomSandboxOptionHeader::new(block.id.clone()?);
        if !common.parse_common(block) {
            return None;
        }
        let value_translation = block.get_value("valueTranslation").and_then(|v| {
            string_utils::discard_null_or_whitespace(Some(v.get_value().trim().to_owned()))
        });
        Some(Self {
            common,
            num_values,
            default_value,
            value_translation,
        })
    }
}

/// zombie.sandbox.CustomIntegerSandboxOption
#[derive(Clone, Debug, PartialEq)]
pub struct CustomIntegerSandboxOption {
    pub common: CustomSandboxOptionHeader,
    pub min: i32,
    pub max: i32,
    pub default_value: i32,
}

impl CustomIntegerSandboxOption {
    /// zombie.sandbox.CustomIntegerSandboxOption.parse
    pub fn parse(block: &Block) -> Option<Self> {
        let min = CustomSandboxOptionHeader::get_value_int(block, "min", i32::MIN);
        let max = CustomSandboxOptionHeader::get_value_int(block, "max", i32::MIN);
        let default_value = CustomSandboxOptionHeader::get_value_int(block, "default", i32::MIN);
        if min == i32::MIN || max == i32::MIN || default_value == i32::MIN {
            return None;
        }
        let mut common = CustomSandboxOptionHeader::new(block.id.clone()?);
        if !common.parse_common(block) {
            return None;
        }
        Some(Self {
            common,
            min,
            max,
            default_value,
        })
    }
}

/// zombie.sandbox.CustomStringSandboxOption
#[derive(Clone, Debug, PartialEq)]
pub struct CustomStringSandboxOption {
    pub common: CustomSandboxOptionHeader,
    pub default_value: String,
}

impl CustomStringSandboxOption {
    /// zombie.sandbox.CustomStringSandboxOption.parse
    pub fn parse(block: &Block) -> Option<Self> {
        let v = block.get_value("default")?;
        let mut common = CustomSandboxOptionHeader::new(block.id.clone()?);
        if !common.parse_common(block) {
            return None;
        }
        Some(Self {
            common,
            default_value: v.get_value().trim().to_owned(),
        })
    }
}

/// Tagged union of all parsed `CustomSandboxOption` subclasses.
#[derive(Clone, Debug, PartialEq)]
pub enum CustomSandboxOption {
    Boolean(CustomBooleanSandboxOption),
    Double(CustomDoubleSandboxOption),
    Enum(CustomEnumSandboxOption),
    Integer(CustomIntegerSandboxOption),
    String(CustomStringSandboxOption),
}

/// zombie.sandbox.CustomSandboxOptions
#[derive(Clone, Debug, Default, PartialEq)]
pub struct CustomSandboxOptions {
    pub options: Vec<CustomSandboxOption>,
}

impl CustomSandboxOptions {
    /// zombie.sandbox.CustomSandboxOptions.Reset
    pub fn reset(&mut self) {
        self.options.clear();
    }

    /// zombie.sandbox.CustomSandboxOptions.parse
    pub fn parse(&mut self, contents: &str) -> Result<(), String> {
        let stripped = script_parser::strip_comments(contents);
        let block = script_parser::parse(&stripped);
        let version = block
            .get_value("VERSION")
            .and_then(|v| v.get_value().trim().parse::<i32>().ok())
            .unwrap_or(-1);
        if version != 1 {
            return Err("invalid or missing VERSION".into());
        }
        for child in &block.children {
            if !child.r#type.eq_ignore_ascii_case("option") {
                return Err(format!("unknown block type \"{}\"", child.r#type));
            }
            if let Some(opt) = self.parse_option(child) {
                self.options.push(opt);
            }
        }
        Ok(())
    }

    /// zombie.sandbox.CustomSandboxOptions.parseOption
    pub fn parse_option(&self, block: &Block) -> Option<CustomSandboxOption> {
        let id = block.id.as_deref()?;
        if id.trim().is_empty() {
            return None;
        }
        let ty = block.get_value("type")?.get_value().trim();
        if ty.is_empty() {
            return None;
        }
        match ty {
            "boolean" => CustomBooleanSandboxOption::parse(block).map(CustomSandboxOption::Boolean),
            "double" => CustomDoubleSandboxOption::parse(block).map(CustomSandboxOption::Double),
            "enum" => CustomEnumSandboxOption::parse(block).map(CustomSandboxOption::Enum),
            "integer" => CustomIntegerSandboxOption::parse(block).map(CustomSandboxOption::Integer),
            "string" => CustomStringSandboxOption::parse(block).map(CustomSandboxOption::String),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_all_five_custom_sandbox_option_types() {
        let src = r#"
VERSION = 1,
option MyMod.Flag {
    type = boolean,
    default = true,
    page = MyPage,
    translation = MyMod_Flag,
}
option MyMod.Rate {
    type = double,
    min = 0.1,
    max = 5.0,
    default = 1.5,
}
option MyMod.Mode {
    type = enum,
    numValues = 3,
    default = 2,
    valueTranslation = MyMod_Mode,
}
option MyMod.Count {
    type = integer,
    min = 0,
    max = 100,
    default = 10,
}
option MyMod.Label {
    type = string,
    default = hello,
}
"#;
        let mut opts = CustomSandboxOptions::default();
        opts.parse(src).unwrap();
        assert_eq!(opts.options.len(), 5);
        assert!(
            matches!(&opts.options[0], CustomSandboxOption::Boolean(b) if b.default_value && b.common.page.as_deref() == Some("MyPage"))
        );
        assert!(
            matches!(&opts.options[1], CustomSandboxOption::Double(d) if (d.default_value - 1.5).abs() < 1e-9)
        );
        assert!(
            matches!(&opts.options[2], CustomSandboxOption::Enum(e) if e.num_values == 3 && e.value_translation.as_deref() == Some("MyMod_Mode"))
        );
        assert!(
            matches!(&opts.options[3], CustomSandboxOption::Integer(i) if i.min == 0 && i.max == 100 && i.default_value == 10)
        );
        assert!(
            matches!(&opts.options[4], CustomSandboxOption::String(s) if s.default_value == "hello")
        );
        opts.reset();
        assert!(opts.options.is_empty());
    }
}
