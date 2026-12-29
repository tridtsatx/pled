//! Files and pages a conversation names: `pled://file/<path>` links the agent hands files over with,
//! paths in the text, and web pages; what a click on one opens, and the web preview.
//!
//! * [`attach_chip`]: the chip of a file the user attached, in the composer and in a sent message.
//! * [`links`]: which text is a link and where it leads (pure).
//! * [`cards`]: the card a handed-over file is drawn as (pure model).
//! * [`preview`]: a screenshot of a page by the user's own browser, headless.

pub mod attach_chip;
pub mod cards;
pub mod drag;
pub mod links;
pub mod preview;
