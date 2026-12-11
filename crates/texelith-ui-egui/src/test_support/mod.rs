#[path = "../../../test_support.rs"]
mod directories;

pub(crate) use directories::unique_directory;
#[cfg(test)]
pub(crate) use directories::{TempDir, unique_temp_dir};

#[cfg(test)]
pub(crate) mod layers;
#[cfg(test)]
mod ui;
#[cfg(test)]
pub(crate) use ui::Studio;

use crate::controls::Controls;
use texelith_core::{Effect, Extent, InputInterpretation, SourceDescriptor};

pub(crate) fn photo_controls(hash: u8, extent: Extent) -> Result<Controls, String> {
    let mut controls = Controls::new_material();
    controls.open_image("fixture.png".into());
    let Some(Effect::LoadImage { token, .. }) = controls.take_effects().into_iter().next() else {
        return Err("missing fixture load effect".into());
    };
    controls.complete_import(
        token,
        SourceDescriptor {
            content_hash: [hash; 32],
            extent,
            interpretation: InputInterpretation::SrgbPhoto,
        },
    )?;
    Ok(controls)
}

/// Covers worker progress under concurrent GPU and filesystem test load.
#[cfg(test)]
pub(crate) const POLL_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(30);
