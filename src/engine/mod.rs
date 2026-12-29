//! The simulation: how pets behave and how toys move. Knows nothing about drawing or the OS.

mod behavior;
mod buddies;
pub mod alarms;
pub mod assistant;
pub mod battery;
pub mod breaks;
pub mod calendar;
pub mod focus;
pub mod greet;
mod interaction;
pub mod laser;
pub mod news;
mod perch;
mod play;
mod props_physics;
pub mod quick_add;
pub mod rhythm;
pub mod seasons;
pub mod tasks;
pub mod tricks;
pub mod weather;
pub mod workday;
mod world;

pub use behavior::picked_up_line;
pub use world::{World, TYPING_PAUSE};
