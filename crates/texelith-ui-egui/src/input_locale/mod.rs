//! Global input is translated to the same typed commands used by the panels.
#[doc(hidden)]
#[cfg(any(test, feature = "harness"))]
pub mod contract;
pub mod labels;
#[cfg(any(test, feature = "harness"))]
pub mod smoke;
#[cfg(any(test, feature = "harness"))]
pub(crate) mod snapshots;

use crate::inspectors::PaintTool;
use std::path::PathBuf;
use texelith_core::{CommandRequest, Extent};

#[derive(Clone, Debug, PartialEq)]
pub enum InputAction {
    Request(CommandRequest),
    Palette,
    NewMix,
    NewMaterial,
    OpenProject,
    SaveProject {
        save_as: bool,
    },
    SelectPaintTool(PaintTool),
    SelectMixTool,
    AdjustBrush {
        increase: bool,
        hardness: bool,
    },
    ToggleInterface,
    /// Show or hide the Mix library (L); other workspaces have none.
    ToggleLibrary,
    GroupLayers {
        ungroup: bool,
    },
    DuplicateLayer,
    /// Add a paint component to the selected layer's mask in Mix: white (N)
    /// starts revealed, black (Alt+N) starts hidden.
    AddPaintMask {
        white: bool,
    },
}

pub fn shortcut(
    key: egui::Key,
    modifiers: egui::Modifiers,
    editing: bool,
    palette: bool,
) -> Option<InputAction> {
    shortcut_with_physical_key(key, None, modifiers, editing, palette)
}

pub(crate) fn shortcut_with_physical_key(
    key: egui::Key,
    physical_key: Option<egui::Key>,
    modifiers: egui::Modifiers,
    editing: bool,
    palette: bool,
) -> Option<InputAction> {
    use egui::Key;
    let command = modifiers.command || modifiers.ctrl || modifiers.mac_cmd;
    if modifiers.alt {
        // AltGr reports Ctrl+Alt on Windows; it types characters, not shortcuts.
        let plain = !command && !modifiers.shift && !editing && !palette;
        return (plain && key == Key::N).then_some(InputAction::AddPaintMask { white: false });
    }
    if command {
        return match key {
            Key::N if modifiers.shift && !editing && !palette => Some(InputAction::NewMix),
            Key::N if !editing && !palette => Some(InputAction::NewMaterial),
            Key::M if modifiers.shift && !editing && !palette => {
                Some(InputAction::Request(CommandRequest::SendToMix {}))
            }
            Key::K if !modifiers.shift => Some(InputAction::Palette),
            Key::O if !modifiers.shift && !palette => Some(InputAction::OpenProject),
            Key::S if !palette => Some(InputAction::SaveProject {
                save_as: modifiers.shift,
            }),
            Key::Z if !editing && !palette => Some(InputAction::Request(if modifiers.shift {
                CommandRequest::Redo
            } else {
                CommandRequest::Undo
            })),
            Key::Y if !editing && !palette && !modifiers.shift => {
                Some(InputAction::Request(CommandRequest::Redo))
            }
            Key::G if !editing && !palette => Some(InputAction::GroupLayers {
                ungroup: modifiers.shift,
            }),
            Key::D if !editing && !palette && !modifiers.shift => Some(InputAction::DuplicateLayer),
            _ => None,
        };
    }
    if editing || palette {
        return None;
    }
    let bracket = physical_key.unwrap_or(key);
    if matches!(bracket, Key::OpenBracket | Key::CloseBracket) {
        return Some(InputAction::AdjustBrush {
            increase: bracket == Key::CloseBracket,
            hardness: modifiers.shift,
        });
    }
    if modifiers.shift {
        return None;
    }
    match key {
        Key::B => return Some(InputAction::SelectPaintTool(PaintTool::Brush)),
        Key::E => return Some(InputAction::SelectPaintTool(PaintTool::Eraser)),
        Key::S => return Some(InputAction::SelectPaintTool(PaintTool::Clone)),
        Key::V => return Some(InputAction::SelectPaintTool(PaintTool::Transform)),
        Key::F => return Some(InputAction::SelectPaintTool(PaintTool::Fill)),
        Key::A => return Some(InputAction::SelectMixTool),
        Key::Tab => return Some(InputAction::ToggleInterface),
        Key::L => return Some(InputAction::ToggleLibrary),
        Key::N => return Some(InputAction::AddPaintMask { white: true }),
        _ => {}
    }
    [
        Key::Num1,
        Key::Num2,
        Key::Num3,
        Key::Num4,
        Key::Num5,
        Key::Num6,
        Key::Num7,
    ]
    .into_iter()
    .zip(crate::material_ui::MAPS)
    .find(|(candidate, _)| *candidate == key)
    .map(|(_, map)| InputAction::Request(CommandRequest::SelectMap { map }))
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DropIntent {
    NewMix,
    Image(PathBuf),
    Project(PathBuf),
    Batch(Vec<PathBuf>),
    Environment(PathBuf),
    Mesh(PathBuf),
}

/// Classify names only; decoding and filesystem access stay on the IO worker.
/// Mixed lists are rejected as a whole instead of silently using the first file.
pub fn classify_drop(paths: &[PathBuf]) -> Result<DropIntent, &'static str> {
    let image = |path: &std::path::Path| {
        path.extension().and_then(|s| s.to_str()).is_some_and(|s| {
            ["png", "jpg", "jpeg"]
                .iter()
                .any(|ext| s.eq_ignore_ascii_case(ext))
        })
    };
    if paths.len() > 1 && paths.iter().all(|path| image(path)) {
        return Ok(DropIntent::Batch(paths.to_vec()));
    }
    let [path] = paths else {
        return Err("drop-unsupported");
    };
    if crate::library::is_project_file(path) {
        return Ok(DropIntent::Project(path.clone()));
    }
    if image(path) {
        return Ok(DropIntent::Image(path.clone()));
    }
    match path
        .extension()
        .and_then(|s| s.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase()
        .as_str()
    {
        "hdr" | "exr" => Ok(DropIntent::Environment(path.clone())),
        "obj" | "gltf" | "glb" | "fbx" => Ok(DropIntent::Mesh(path.clone())),
        _ => Err("drop-unsupported"),
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DirtyChoice {
    Save,
    Discard,
    Cancel,
}

/// The New Mix dialog's fields while it is open.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct NewMixDraft {
    pub name: String,
    pub extent: u32,
    pub aspect: u32,
    pub tall: bool,
    /// Select the name for typing on the next frame.
    pub focus: bool,
}

impl NewMixDraft {
    pub(crate) fn canvas_extent(&self) -> Extent {
        let short_side = self.extent / self.aspect;
        let (width, height) = if self.tall {
            (short_side, self.extent)
        } else {
            (self.extent, short_side)
        };
        Extent { width, height }
    }
}

#[derive(Default)]
pub(crate) struct InputState {
    pub new_mix: Option<NewMixDraft>,
    /// The name and canvas extent kept while an unsaved-changes prompt is open.
    pub pending_mix: Option<(String, Extent)>,
    pub image_choice: Option<PathBuf>,
    pub preferred_intent: Option<texelith_core::MaterialIntent>,
    pub import_intent: Option<(texelith_core::ImportToken, texelith_core::MaterialIntent)>,
    pub pending: Option<CapturedIntent>,
    pub batch: Vec<PathBuf>,
    pub feedback: Option<&'static str>,
    pub project_picker: bool,
    pub project_path: String,
    pub last_frame: Option<u64>,
    pub palette_focus: bool,
}

pub(crate) struct CapturedIntent {
    pub intent: DropIntent,
    pub import_kind: crate::material_ui::ImportKind,
    pub convention: texelith_core::NormalConvention,
    pub linear_height: bool,
}
