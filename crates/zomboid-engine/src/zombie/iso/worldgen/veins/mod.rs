//! Package `zombie.iso.worldgen.veins`: the ore veins the worldgen places.
pub mod long_map;
pub mod ore_vein;
pub mod ore_vein_config;
#[allow(clippy::module_inception)] // mirrors the Java class of the same name in this package
pub mod veins;
