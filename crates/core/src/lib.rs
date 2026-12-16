pub mod cue;
pub mod db;
pub mod effects;
pub mod encoding;
pub mod enrich;
pub mod error;
pub mod files;
pub mod library;
pub mod lyrics;
pub mod names;
pub mod playback;
pub mod scan;
pub mod tags;
pub mod types;
pub mod watch;

pub use error::{Error, Result};
pub use library::Library;
pub use types::*;
