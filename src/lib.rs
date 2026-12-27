//! The parts of LaneLog that work anywhere: reading swims, numbers, coach, workouts, and the talk with the goggles.
pub mod analysis;
pub mod api;
pub mod coach;
pub mod fit;
pub mod proto;
pub mod screens;
pub mod store;
pub mod talk;
pub mod to_goggles;
#[cfg(target_arch = "wasm32")]
mod phone;
pub mod workouts;
