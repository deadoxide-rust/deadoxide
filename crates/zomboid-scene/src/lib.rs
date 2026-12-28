//! Window-free scene building and simulation, shared by the desktop client and the browser build.
#[cfg(not(target_arch = "wasm32"))]
pub mod async_stream;
pub mod cutaway_view;
#[cfg(not(target_arch = "wasm32"))]
pub mod new_chunk_loot;
pub mod object_alpha;
pub mod scene;
pub mod sim;
pub mod ui_raster;
pub mod vehicle_ground;
pub mod world_inventory;
