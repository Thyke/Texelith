use super::{ImportedMesh, MAX_INPUT, MeshError, MeshFormat, decode_mesh_bytes, error};
use std::{fs::File, io::Read, path::Path};

/// Opens a linked UV0 map as raw linear RGB channels and checks its exact size.
pub fn decode_mesh_map_path(
    path: &Path,
    extent: texelith_core::Extent,
) -> Result<texelith_core::MeshMapImage, MeshError> {
    let image = crate::decode_path(path, crate::ColorIntent::LinearHeight)
        .map_err(|e| error(e.to_string()))?;
    if image.width != extent.width || image.height != extent.height {
        return Err(error(
            "Imported mesh map must match the model texture extent",
        ));
    }
    texelith_core::MeshMapImage::new(extent, image.rgba8).map_err(|e| error(e.to_string()))
}

fn read(path: &Path, limit: usize) -> Result<Vec<u8>, MeshError> {
    let file = File::open(path).map_err(|e| error(e.to_string()))?;
    if file.metadata().map_err(|e| error(e.to_string()))?.len() > limit as u64 {
        return Err(error("Mesh input exceeds 64 MiB"));
    }
    let mut bytes = Vec::new();
    file.take(limit as u64 + 1)
        .read_to_end(&mut bytes)
        .map_err(|e| error(e.to_string()))?;
    if bytes.len() > limit {
        return Err(error("Mesh input exceeds 64 MiB"));
    }
    Ok(bytes)
}

/// Loads a bounded static mesh and only local glTF geometry buffers. Buffer
/// paths are canonicalized before opening, including symlink targets.
pub fn decode_mesh_path(path: &Path) -> Result<ImportedMesh, MeshError> {
    let format = match path
        .extension()
        .and_then(|s| s.to_str())
        .unwrap_or("")
        .to_ascii_lowercase()
        .as_str()
    {
        "obj" => MeshFormat::Obj,
        "fbx" => MeshFormat::Fbx,
        "gltf" => MeshFormat::Gltf,
        "glb" => MeshFormat::Glb,
        _ => return Err(error("Supported mesh formats are OBJ, FBX, glTF and GLB")),
    };
    let bytes = read(path, MAX_INPUT)?;
    let mut local = Vec::<(String, Vec<u8>)>::new();
    if format == MeshFormat::Gltf {
        let json: serde_json::Value =
            serde_json::from_slice(&bytes).map_err(|e| error(e.to_string()))?;
        let root = path
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .unwrap_or(Path::new("."))
            .canonicalize()
            .map_err(|e| error(e.to_string()))?;
        let mut remaining = MAX_INPUT - bytes.len();
        for buffer in json["buffers"].as_array().into_iter().flatten() {
            if let Some(uri) = buffer["uri"].as_str() {
                if uri.contains([':', '%', '\\']) || Path::new(uri).is_absolute() {
                    return Err(error("Only bounded local geometry buffers are supported"));
                }
                let target = root
                    .join(uri)
                    .canonicalize()
                    .map_err(|e| error(e.to_string()))?;
                if !target.starts_with(&root) {
                    return Err(error("Mesh buffer escapes its local folder"));
                }
                let data = read(&target, remaining)?;
                remaining -= data.len();
                local.push((uri.into(), data));
            }
        }
    }
    let refs: Vec<_> = local
        .iter()
        .map(|(name, data)| (name.as_str(), data.as_slice()))
        .collect();
    decode_mesh_bytes(&bytes, format, &refs)
}
