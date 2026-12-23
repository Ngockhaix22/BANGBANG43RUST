//! Port of the original Python battle engine (`battle_runtime.py` and friends).
//! Production Sixcube matches run through `service`; tank behavior is implemented by `kits`.

pub mod afk;
pub mod arena;
pub mod bot;
pub mod data;
pub mod entry;
pub mod geometry;
pub mod guild_combat;
pub mod handle;
pub mod heapq;
pub mod kits;
pub mod loadouts;
pub mod map_objects;
pub mod melee;
pub mod modes;
pub mod num;
pub mod persistence;
pub mod pk;
pub mod protocol;
pub mod pve;
pub mod pyrandom;
pub mod service;

#[cfg(test)]
mod tests;
