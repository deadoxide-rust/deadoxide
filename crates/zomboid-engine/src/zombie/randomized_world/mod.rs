//! `zombie.randomizedWorld`: the building, zone, vehicle and dead survivor stories the world rolls as chunks load.
//!
//! Ported: every story class's construction (`constructors.rs`, generated from the decompiled Java by
//! `tools/gen_randomized_world.py`), the lists `IsoWorld.init` fills (`registry.rs`), the bases' `isTimeValid`,
//! `getChance`, `getMinZoneWidth/Height` (`story.rs`), RandomizedBuildingBase.initAllRBMapChance, the shared weighted
//! `getRandomStory`, the zone story selection (`zone_story.rs`), the building story selection with every class's
//! `isValid` and RBBasic's dead survivor pick (`building_story.rs`), the vehicle story selection and spawn point
//! (`vehicle_story.rs`) and the story steps of IsoChunk.doLoadGridsquare (`chunk_hooks.rs`). Proven by the oracle
//! cases `randomizedworld` and `storyselect`.
//! NOT PORTED: what a story does (`randomizeBuilding`, `randomizeZoneStory`, `randomizeVehicleStory`,
//! `randomizeDeadSurvivor` and their helpers in RandomizedWorldBase): the world traits receive those calls; and
//! randomizedRanch. See docs/COMPATIBILITY.md, randomizedWorld.
pub mod building_story;
pub mod chunk_hooks;
pub mod constructors;
pub mod registry;
pub mod story;
pub mod vehicle_story;
pub mod vehicle_story_bodies;
pub mod zone_story;
pub mod zone_story_bodies;

pub use constructors::construct;
pub use registry::{RandomizedWorldRegistry, StoryList};
pub use story::{JavaValue, RandomizedStory, StoryKind};
