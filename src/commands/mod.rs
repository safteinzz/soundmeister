//! One file per command: each exposes a `run`, and `main` does nothing but
//! parse the arguments and call one of them.

pub mod default;
pub mod list;
pub mod move_app;
pub mod mute;
pub mod preset;
pub mod rebalance;
pub mod selfcmd;
pub mod set;
pub mod wait;
