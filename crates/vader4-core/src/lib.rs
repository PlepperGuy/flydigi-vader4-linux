//! Core library for configuring Flydigi Vader 4 Pro onboard memory over wired USB.

pub mod error;
pub mod model;
pub mod profile;
pub mod protocol;
pub mod transport;

pub use error::{Error, Result};
pub use model::{ConnectionMode, DeviceInfo, Profile, Slot};
