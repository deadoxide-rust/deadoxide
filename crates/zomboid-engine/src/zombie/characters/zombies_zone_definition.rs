//! zombie.characters.ZombiesZoneDefinition: which outfits the zombies of each zone type wear, from the Lua table
//! `ZombiesZoneDefinition`. NOT PORTED: picking and dressing (`pickDefinition`, `ApplyCustomOutfit`...).
use crate::java;
use crate::se::krka::kahlua::j2se::kahlua_table_impl::KahluaTableImpl;
use crate::se::krka::kahlua::vm::object::{Object, TableRef, Throwable, R};
use crate::zombie::persistent_outfits::{Outfitter, PersistentOutfits};
use crate::zombie::util::string_utils;

/// zombie.characters.ZombiesZoneDefinition.StringChance
#[derive(Clone, Debug, PartialEq)]
pub struct StringChance {
    pub str: String,
    pub chance: f32,
}

/// zombie.characters.ZombiesZoneDefinition.ZZDOutfit
#[derive(Clone, Debug, PartialEq)]
pub struct ZzdOutfit {
    /// `"ZZD." + zone + "." + name`
    pub custom_name: String,
    pub name: Option<String>,
    pub chance: f32,
    pub gender: Option<String>,
    pub to_spawn: i32,
    pub mandatory: Option<String>,
    pub room: Option<String>,
    pub female_hair_styles: Option<Vec<StringChance>>,
    pub male_hair_styles: Option<Vec<StringChance>>,
    pub beard_styles: Option<Vec<StringChance>>,
}

/// zombie.characters.ZombiesZoneDefinition.ZZDZone
#[derive(Clone, Debug, PartialEq)]
pub struct ZzdZone {
    pub name: String,
    pub female_chance: i32,
    pub male_chance: i32,
    pub chance_to_spawn: i32,
    pub to_spawn: i32,
    pub outfits: Vec<ZzdOutfit>,
}

/// zombie.characters.ZombiesZoneDefinition.s_zoneList
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ZombiesZoneDefinition {
    pub zone_list: Vec<ZzdZone>,
}

/// `String.split(c)` for a plain character: trailing empty parts dropped.
fn split(s: &str, c: char) -> Vec<&str> {
    let mut parts = java::split_char(s, c);
    while parts.last().is_some_and(|p| p.is_empty()) {
        parts.pop();
    }
    parts
}

/// zombie.characters.ZombiesZoneDefinition.initStringChance: "style:chance;style:chance", or null when blank.
fn init_string_chance(styles: Option<String>) -> R<Option<Vec<StringChance>>> {
    let Some(styles) = styles.filter(|s| !string_utils::is_null_or_whitespace(Some(s))) else {
        return Ok(None);
    };
    let mut result = Vec::new();
    for style in split(&styles, ';') {
        let parts = split(style, ':');
        let part = |i: usize| {
            parts.get(i).copied().ok_or_else(|| Throwable::Java {
                class: "java.lang.ArrayIndexOutOfBoundsException",
                message: Some(format!(
                    "Index {i} out of bounds for length {}",
                    parts.len()
                )),
            })
        };
        let str = part(0)?.to_string();
        let chance = part(1)?;
        result.push(StringChance {
            str,
            chance: java::parse_float(chance).ok_or_else(|| Throwable::Java {
                class: "java.lang.NumberFormatException",
                message: Some(format!("For input string: \"{chance}\"")),
            })?,
        });
    }
    Ok(Some(result))
}

/// zombie.characters.ZombiesZoneDefinition.initOutfit, with the custom name initZone gives it.
fn init_outfit(zone: &str, t: &TableRef) -> R<ZzdOutfit> {
    let str_of = |key| KahluaTableImpl::rawget_str(t, key);
    let name = str_of("name")?;
    Ok(ZzdOutfit {
        custom_name: format!("ZZD.{zone}.{}", name.as_deref().unwrap_or("null")),
        name,
        chance: KahluaTableImpl::rawget_float(t, "chance")?,
        gender: str_of("gender")?,
        to_spawn: KahluaTableImpl::rawget_int_of(t, "toSpawn")?,
        mandatory: str_of("mandatory")?,
        room: str_of("room")?,
        female_hair_styles: init_string_chance(str_of("femaleHairStyles")?)?,
        male_hair_styles: init_string_chance(str_of("maleHairStyles")?)?,
        beard_styles: init_string_chance(str_of("beardStyles")?)?,
    })
}

impl ZombiesZoneDefinition {
    /// zombie.characters.ZombiesZoneDefinition.init over the Lua global `ZombiesZoneDefinition` (anything but a table
    /// leaves no zones).
    pub fn init(global: &Object) -> R<Self> {
        let mut zones = Vec::new();
        if let Object::Table(global) = global {
            for (key, value) in KahluaTableImpl::iterate_snapshot(global) {
                if let Object::Table(t) = value {
                    zones.push(Self::init_zone(key.java_to_string(), &t)?);
                }
            }
        }
        Ok(ZombiesZoneDefinition { zone_list: zones })
    }

    /// zombie.characters.ZombiesZoneDefinition.initZone
    fn init_zone(name: String, t: &TableRef) -> R<ZzdZone> {
        let int = |key| KahluaTableImpl::rawget_int_of(t, key);
        let (female_chance, male_chance) = (int("femaleChance")?, int("maleChance")?);
        let (chance_to_spawn, to_spawn) = (int("chanceToSpawn")?, int("toSpawn")?);
        let mut outfits = Vec::new();
        for (_, value) in KahluaTableImpl::iterate_snapshot(t) {
            if let Object::Table(outfit) = value {
                outfits.push(init_outfit(&name, &outfit)?);
            }
        }
        Ok(ZzdZone {
            name,
            female_chance,
            male_chance,
            chance_to_spawn,
            to_spawn,
            outfits,
        })
    }

    /// zombie.characters.ZombiesZoneDefinition.registerCustomOutfits (`s_customOutfitMap` is found by `custom_name`)
    pub fn register_custom_outfits(&self, persistent_outfits: &mut PersistentOutfits) {
        for zone in &self.zone_list {
            for outfit in &zone.outfits {
                persistent_outfits.register_outfitter(
                    &outfit.custom_name,
                    true,
                    Outfitter::CustomOutfit,
                );
            }
        }
    }
}
