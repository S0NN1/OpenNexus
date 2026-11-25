//! Nothing here touches the device or runs an action: the [`Controller`] returns [`Effect`]s for
//! the daemon to execute, which keeps all behaviour unit-testable.

#![forbid(unsafe_code)]

pub mod config;
pub mod controller;
pub mod gesture;
pub mod keys;
pub mod layout;
pub mod paths;
pub mod references;

pub use config::{
    Action, AppConfig, Appearance, Auth, AutoSwitchRule, Background, Color, Connection, ConnectionKind,
    DEFAULT_POLL, Direction, Element, ElementKind, HttpMethod, IconSpec, Library, LiveState, MediaKey,
    ObsCommand, Profile, ReduceMotion, Screen, TextSize, TextSpec, Watch,
};
pub use controller::{Controller, Effect, ViewState};
pub use gesture::{Gesture, GestureKind, GestureRecognizer};
pub use keys::{Key, key_names, parse_chord, parse_key};
pub use layout::{Placement, SLOT_SPACING, SLOT_WIDTH, place};
pub use references::{ConnectionSettings, Reference, Retarget, Uses, uses};
