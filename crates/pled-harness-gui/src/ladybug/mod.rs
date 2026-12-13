//! A ladybug that now and then crawls along the composer's border: about one and a half laps
//! in eight seconds, then gone. A decoration, so it is rare (at most once in three days, and
//! then one turn end in ten), switchable (`ui.easter_eggs`), never in the way (it walks on the
//! border line and ignores the pointer) and free at rest (frames are requested only while it
//! walks; nothing is armed otherwise).

mod art;
mod outline;
mod schedule;
mod view;

pub use schedule::{due, random, rolled};
pub use view::LadybugView;

/// Env var that makes a walk start as soon as the window is up, whatever the gates say. For
/// checking the drawing by eye; read once at start, not documented for users.
pub const DEBUG_ENV: &str = "PLED_LADYBUG_NOW";
