use std::{
    io::Read,
    path::{Path, PathBuf},
    sync::Arc,
};
use texelith_core::{Extent, MeshData};
use texelith_gpu::ibl::{Environment, EnvironmentPreset};
use texelith_io::mesh::MeshError;
#[derive(Clone)]
pub(crate) enum Load {
    Mesh(PathBuf),
    Hdr(PathBuf),
    Sky,
    Preset(EnvironmentPreset),
}
pub(crate) enum Loaded {
    Mesh(Arc<MeshData>),
    Hdr(Arc<Environment>, String),
}
#[derive(Debug)]
pub(crate) enum LoadError {
    MissingUvSetZero,
    Detail(String),
}
impl From<String> for LoadError {
    fn from(detail: String) -> Self {
        Self::Detail(detail)
    }
}
pub(crate) struct Assets {
    send: crossbeam_channel::Sender<(u64, Load)>,
    pub recv: crossbeam_channel::Receiver<(u64, Result<Loaded, LoadError>)>,
}
impl Assets {
    pub fn new() -> Self {
        let (send, receive) = crossbeam_channel::bounded::<(u64, Load)>(1);
        let (events, recv) = crossbeam_channel::bounded(1);
        std::thread::Builder::new()
            .name("texelith-viewport-io".into())
            .spawn(move || {
                while let Ok((id, load)) = receive.recv() {
                    if events.send((id, decode(load))).is_err() {
                        break;
                    }
                }
            })
            .expect("viewport IO thread");
        Self { send, recv }
    }
    pub fn request(&self, id: u64, load: Load) -> Result<(), Load> {
        self.send.try_send((id, load)).map_err(|e| e.into_inner().1)
    }
}
fn read(path: &Path, limit: u64) -> Result<Vec<u8>, String> {
    let file = std::fs::File::open(path).map_err(|e| e.to_string())?;
    if file.metadata().map_err(|e| e.to_string())?.len() > limit {
        return Err("Viewport asset exceeds input limit".into());
    }
    let mut bytes = Vec::new();
    file.take(limit + 1)
        .read_to_end(&mut bytes)
        .map_err(|e| e.to_string())?;
    if bytes.len() as u64 > limit {
        return Err("Viewport asset exceeds input limit".into());
    }
    Ok(bytes)
}
pub(crate) fn decode(load: Load) -> Result<Loaded, LoadError> {
    match load {
        Load::Sky => Ok(Loaded::Hdr(
            Arc::new(Environment::procedural()),
            super::labels::text("sky"),
        )),
        Load::Preset(preset) => Ok(Loaded::Hdr(
            Arc::new(Environment::preset(preset)),
            super::labels::text(super::display_settings::preset_label(preset)),
        )),
        Load::Hdr(path) => {
            let bytes = read(&path, 128 * 1024 * 1024)?;
            let image = texelith_io::decode_environment_bytes(&bytes).map_err(|e| e.to_string())?;
            Ok(Loaded::Hdr(
                Arc::new(
                    Environment::new(
                        Extent::new(image.width, image.height).map_err(|e| e.to_string())?,
                        &image.rgb,
                    )
                    .map_err(|e| e.to_string())?,
                ),
                path.file_name()
                    .unwrap_or_default()
                    .to_string_lossy()
                    .into_owned(),
            ))
        }
        Load::Mesh(path) => {
            let mesh = texelith_io::mesh::decode_mesh_path(&path)
                .map_err(|error| match error {
                    MeshError::MissingUvSetZero => LoadError::MissingUvSetZero,
                    MeshError::Invalid(detail) => LoadError::Detail(detail),
                })?
                .into_model_geometry()
                .mesh;
            texelith_gpu::compare::validate_mesh(&mesh).map_err(|e| e.to_string())?;
            Ok(Loaded::Mesh(Arc::new(mesh)))
        }
    }
}

#[cfg(test)]
mod sky_tests {
    use super::*;

    #[test]
    fn default_and_reloaded_sky_share_blue_atmosphere_and_warm_sun() {
        let default = Environment::procedural();
        let Loaded::Hdr(reloaded, _) = decode(Load::Sky).unwrap() else {
            panic!("sky environment");
        };
        assert_eq!(default.key(), reloaded.key());
        let pixel = |x: usize, y: usize| default.pixels()[y * 256 + x];
        let upper = pixel(128, 58);
        let horizon = pixel(128, 92);
        assert!(upper[2] > upper[0] * 1.3, "blue upper backdrop: {upper:?}");
        assert!(
            horizon[0] > upper[0] * 1.5,
            "soft bright horizon: {horizon:?}"
        );
        let sun = default
            .pixels()
            .iter()
            .max_by(|a, b| a[0].total_cmp(&b[0]))
            .unwrap();
        assert!(sun[0] > 1. && sun[0] > sun[1] && sun[1] > sun[2]);
        assert!(
            default
                .pixels()
                .iter()
                .flatten()
                .all(|v| v.is_finite() && *v >= 0.)
        );
    }
}
