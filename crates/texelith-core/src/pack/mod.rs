//! Pack & optimize: portable settings for standardising texture sets that
//! already exist on disk. No pixels, paths on disk or encoders live here; IO
//! groups files into [`PackSet`]s and the frontend runs the export.
mod profile;
mod set;
mod vram;

pub use profile::*;
pub use set::*;
pub use vram::*;
