//! Images for the terminal and the model.
//!
//! * Display: protocol detection ([`detect`]), cell geometry ([`placement`]),
//!   payloads cut from an image scaled to its cell box ([`graphic`]: sixel,
//!   iTerm2, kitty with Unicode placeholders) and the half-block fallback
//!   ([`inline`]).
//! * Model: [`prepare`] (decode, strip, downscale, cap) and the
//!   content-addressed [`store`].

pub mod detect;
pub mod graphic;
pub mod halfblocks;
pub mod inline;
pub mod iterm2;
pub mod kitty;
pub mod placement;
pub mod prepare;
pub mod sixel;
pub mod store;

pub use detect::{GraphicsProtocol, detect, detect_from};
pub use graphic::{BoxImage, ImageError, MAX_FILE_SIZE, MAX_IMAGE_HEIGHT, MAX_IMAGE_WIDTH};
pub use halfblocks::{PreviewCell, halfblocks_exact};
pub use inline::{InlineImage, render_inline};
pub use iterm2::encode_iterm2;
pub use placement::{CellPx, fit_cells};
pub use prepare::{MAX_IMAGES, PrepareError, Prepared, prepare};
pub use sixel::encode_sixel_rgba;
