//! Undo and redo: the recorded history diffs, grouped parameter gestures, and replay.

use super::Session;
use super::import::ImportPurpose;
use super::model::ModelState;
use super::stroke::{StrokeEdit, StrokeGesture, StrokePaint};
use crate::document::LayerDiff;
use crate::stroke::StrokeBuilder;
use crate::{
    BrushStroke, CommandError, CommandId, CoreError, EvaluationSnapshot, ExportPlan, GestureId,
    Graph, HistoryState, LayerId, MapKind, MapView, MaterialNode, MaterialNodeParams, NodeId,
    PaintStroke, ParameterAddress, ParameterDiff, ParameterValue, SourceDescriptor,
};

#[derive(Clone, Debug)]
pub(super) struct StrokeDiff<T> {
    pub(super) node: NodeId,
    pub(super) index: usize,
    pub(super) stroke: T,
    pub(super) before_digest: [u8; 32],
    pub(super) after_digest: [u8; 32],
}

#[derive(Clone, Debug)]
pub(super) enum HistoryDiff {
    /// A layer inserted, removed, moved, or changed in place (its mask).
    Layer(Box<LayerDiff>),
    Tag {
        node: LayerId,
        before: Option<crate::TagColour>,
        after: Option<crate::TagColour>,
    },
    Name {
        node: LayerId,
        before: Option<String>,
        after: Option<String>,
    },
    Arrangement {
        start: usize,
        before: Box<Arrangement>,
        after: Box<Arrangement>,
    },
    MaterialOptions {
        before: (bool, bool),
        after: (bool, bool),
    },
    Intent {
        before: crate::MaterialIntent,
        after: crate::MaterialIntent,
        previous_size: Option<crate::SizePolicy>,
        previous_tiles: crate::Tiles,
        previous_pom: crate::Pom,
    },
    ModelBinding {
        before: Box<ModelState>,
        after: Box<ModelState>,
    },
    ExportSettings {
        before: Option<ExportPlan>,
        after: Option<ExportPlan>,
    },
    Parameter(ParameterDiff),
    Parameters(Vec<ParameterDiff>),
    LayerImage {
        layer: NodeId,
        before: SourceDescriptor,
        after: SourceDescriptor,
    },
    Stroke(StrokeDiff<BrushStroke>),
    PaintStroke(StrokeDiff<PaintStroke>),
    Map {
        map: MapKind,
        before: MapView,
        after: MapView,
    },
}

#[derive(Clone, Debug)]
pub(super) struct Arrangement {
    pub(super) layers: Vec<crate::Layer>,
    pub(super) output: crate::OutputRef,
    pub(super) selected: Option<NodeId>,
    pub(super) export: Option<ExportPlan>,
}

impl From<ParameterDiff> for HistoryDiff {
    fn from(diff: ParameterDiff) -> Self {
        Self::Parameter(diff)
    }
}

impl HistoryDiff {
    pub(super) fn byte_count(&self) -> usize {
        size_of::<Self>()
            + match self {
                Self::MaterialOptions { .. } | Self::Intent { .. } | Self::Tag { .. } => 0,
                Self::ModelBinding { before, after } => before.byte_count() + after.byte_count(),
                Self::Name { before, after, .. } => {
                    before.iter().chain(after).map(String::capacity).sum()
                }
                Self::Layer(diff) => diff.byte_count(),
                Self::Arrangement { before, after, .. } => {
                    2 * size_of::<Arrangement>()
                        + before
                            .layers
                            .iter()
                            .chain(&after.layers)
                            .map(crate::Layer::owned_bytes)
                            .sum::<usize>()
                        + before
                            .export
                            .iter()
                            .chain(&after.export)
                            .map(ExportPlan::owned_bytes)
                            .sum::<usize>()
                }
                Self::Parameter(diff) => diff.byte_count() - size_of::<ParameterDiff>(),
                Self::Parameters(diffs) => diffs.iter().map(ParameterDiff::byte_count).sum(),
                Self::LayerImage { .. } => 0,
                Self::Stroke(diff) => diff.stroke.owned_bytes(),
                Self::PaintStroke(diff) => diff.stroke.stroke.owned_bytes(),
                Self::Map { .. } => 0,
                Self::ExportSettings { before, after } => before
                    .iter()
                    .chain(after)
                    .map(ExportPlan::owned_bytes)
                    .sum(),
            }
    }
}

#[derive(Debug)]
pub(super) struct Gesture {
    pub(super) id: GestureId,
    pub(super) grouped: bool,
    pub(super) diffs: Vec<ParameterDiff>,
    /// An item gesture has a local ID. A legacy slider on an authored stack
    /// captures the same layer diff, with its parameter address in `diffs`.
    pub(super) item: Option<(Option<u64>, Box<LayerDiff>)>,
}

impl Gesture {
    pub(super) fn changed(&self) -> bool {
        if let Some((_, diff)) = &self.item {
            return diff
                .changed
                .as_deref()
                .is_some_and(|after| after != &diff.layer);
        }
        self.diffs.iter().any(|diff| diff.before != diff.after)
    }

    pub(super) fn history_diff(&self) -> HistoryDiff {
        if let Some((_, diff)) = &self.item {
            return HistoryDiff::Layer(diff.clone());
        }
        let mut diffs = self.diffs.iter().filter(|diff| diff.before != diff.after);
        let first = diffs.next().expect("changed gesture");
        if let Some(second) = diffs.next() {
            HistoryDiff::Parameters([first, second].into_iter().chain(diffs).cloned().collect())
        } else {
            HistoryDiff::Parameter(first.clone())
        }
    }
}

pub(super) fn groups_parameters(node: Option<&MaterialNode>) -> bool {
    // Later layer kinds can opt in here after their parameters support grouped replay.
    node.is_some_and(|node| {
        matches!(
            node.params,
            MaterialNodeParams::DecalLayer { .. }
                | MaterialNodeParams::MaterialLayer { .. }
                | MaterialNodeParams::SmartMask { .. }
        )
    })
}

pub(super) fn history_address(mut address: ParameterAddress) -> ParameterAddress {
    // A channel's enable switch and scalar both edit the same stored value.
    if let Some((enabled, _)) = address.parameter.decal_channel_ids() {
        address.parameter = enabled;
    }
    address
}

pub(super) fn restore_address(
    mut address: ParameterAddress,
    value: &ParameterValue,
) -> ParameterAddress {
    if let Some((enabled, scalar)) = address.parameter.decal_channel_ids() {
        address.parameter = if matches!(value, ParameterValue::Bool(_)) {
            enabled
        } else {
            scalar
        };
    }
    address
}

impl Session {
    pub fn history(&self) -> HistoryState {
        HistoryState {
            undo_entries: self.undo.len(),
            redo_entries: self.redo.len(),
            byte_count: self.undo_bytes
                + self.redo_bytes
                + self.gesture.as_ref().map_or(0, |gesture| {
                    gesture
                        .diffs
                        .iter()
                        .map(ParameterDiff::byte_count)
                        .sum::<usize>()
                        + gesture.item.as_ref().map_or(0, |(_, d)| d.byte_count())
                })
                + self.stroke.as_ref().map_or(0, |stroke| {
                    size_of::<StrokeGesture>() - size_of::<StrokeBuilder>()
                        + stroke.builder.byte_count()
                }),
            active_gesture: self.gesture.as_ref().map(|gesture| gesture.id),
            active_stroke: self.stroke.as_ref().map(|stroke| stroke.builder.stroke.id),
        }
    }

    pub(super) fn match_gesture(&self, id: GestureId) -> Result<&Gesture, CommandError> {
        self.gesture
            .as_ref()
            .filter(|gesture| gesture.id == id)
            .ok_or(CommandError::StaleGesture(id))
    }

    pub(super) fn commit_diff(&mut self, diff: impl Into<HistoryDiff>) {
        let diff = diff.into();
        if !matches!(&diff, HistoryDiff::Parameter(diff) if diff.before == diff.after) {
            self.undo_bytes += diff.byte_count();
            self.undo.push(diff);
            self.redo.clear();
            self.redo_bytes = 0;
        }
    }

    pub(super) fn commit_gesture(&mut self) {
        if let Some(gesture) = self.gesture.take().filter(Gesture::changed) {
            self.commit_diff(gesture.history_diff());
        }
    }

    pub(super) fn replay(&mut self, redo: bool) -> Result<(bool, bool, bool), CommandError> {
        let id = if redo {
            CommandId::Redo
        } else {
            CommandId::Undo
        };
        if !self.enabled(id) {
            return Err(CommandError::Disabled(id));
        }
        // Determine the post-commit target without consuming the gesture. A redo
        // after a nonempty gesture is disabled because commit clears its branch.
        let diff = if redo {
            self.redo.last().cloned()
        } else {
            self.gesture
                .as_ref()
                .filter(|gesture| gesture.changed())
                .map(Gesture::history_diff)
                .or_else(|| self.stroke.as_ref().map(|stroke| self.stroke_diff(stroke)))
                .or_else(|| self.undo.last().cloned())
        }
        .expect("enabled history command");
        let is_map = matches!(diff, HistoryDiff::Map { .. });
        let metadata_only = matches!(
            diff,
            HistoryDiff::ExportSettings { .. } | HistoryDiff::Tag { .. } | HistoryDiff::Name { .. }
        );
        let changed = self.change_diff(&diff, redo)?;
        self.commit_gesture();
        // The graph may already have been undone; use the captured diff instead
        // of reading its after value back from the now changed document.
        if self.stroke.take().is_some() {
            self.commit_diff(diff.clone());
        }
        let bytes = diff.byte_count();
        if redo {
            self.redo.pop();
            self.redo_bytes -= bytes;
            self.undo.push(diff);
            self.undo_bytes += bytes;
        } else {
            self.undo.pop();
            self.undo_bytes -= bytes;
            self.redo.push(diff);
            self.redo_bytes += bytes;
        }
        Ok((changed, is_map, metadata_only))
    }

    pub(super) fn change_diff(
        &mut self,
        diff: &HistoryDiff,
        redo: bool,
    ) -> Result<bool, CommandError> {
        match diff {
            HistoryDiff::Name {
                node,
                before,
                after,
            } => {
                self.material
                    .as_mut()
                    .and_then(|doc| doc.layers.layer_mut(*node))
                    .ok_or(CoreError::MissingNode(node.node()))?
                    .name = if redo { after } else { before }.clone();
                Ok(true)
            }
            HistoryDiff::Tag {
                node,
                before,
                after,
            } => {
                self.material
                    .as_mut()
                    .and_then(|doc| doc.layers.layer_mut(*node))
                    .ok_or(CoreError::MissingNode(node.node()))?
                    .tag = if redo { *after } else { *before };
                Ok(true)
            }
            HistoryDiff::Arrangement {
                start,
                before,
                after,
            } => {
                let (old, next) = if redo {
                    (before, after)
                } else {
                    (after, before)
                };
                let mut doc = self
                    .material
                    .as_ref()
                    .ok_or(CommandError::NoDocument)?
                    .clone();
                let range = *start..start + old.layers.len();
                if doc.layers.layers.get(range.clone()) != Some(&old.layers) {
                    return Err(CoreError::InvalidMaterial("incorrect layer arrangement").into());
                }
                doc.layers.layers.splice(range, next.layers.iter().cloned());
                doc.base.selected_output = next.output;
                let graph = Graph::try_from(doc.compile()?)?;
                let generation = self.next_generation()?;
                if matches!(self.pending_import, Some((_, ImportPurpose::Layer { replace: Some(target), .. } | ImportPurpose::Map { node: target, .. } | ImportPurpose::Update { node: target, .. })) if doc.layers.layer(LayerId(target.0)).is_none())
                {
                    self.pending_import = None;
                }
                self.document = Some(EvaluationSnapshot { generation, graph });
                self.material = Some(doc);
                self.export_settings = next.export.clone();
                self.view.selected_layer = next.selected;
                Ok(true)
            }
            HistoryDiff::Layer(diff) => {
                self.change_layers(diff, redo)?;
                Ok(true)
            }
            HistoryDiff::MaterialOptions { before, after } => {
                let (seamless, painted_mask) = if redo { *after } else { *before };
                let material = self.material.as_ref().ok_or(CoreError::InvalidMaterial(
                    "material configuration requires a material graph",
                ))?;
                let material = crate::document::configure(material, seamless, painted_mask)?;
                self.install_material(material)?;
                Ok(true)
            }
            HistoryDiff::Intent {
                before,
                after,
                previous_size,
                previous_tiles,
                previous_pom,
            } => {
                let intent = if redo { *after } else { *before };
                let mut doc = self.material.clone().ok_or(CommandError::NoDocument)?;
                doc.layers.intent = intent;
                self.install_material_intent(doc, if redo { None } else { *previous_size })?;
                if !redo && intent != crate::MaterialIntent::UvTexture {
                    self.view.tiles = *previous_tiles;
                    self.view.pom = *previous_pom;
                }
                Ok(true)
            }
            HistoryDiff::ModelBinding { before, after } => {
                self.apply_model_state(if redo { after } else { before })?;
                Ok(true)
            }
            HistoryDiff::ExportSettings { before, after } => {
                self.export_settings = if redo { after.clone() } else { before.clone() };
                Ok(true)
            }
            HistoryDiff::Map { map, before, after } => {
                self.view
                    .maps
                    .insert(*map, if redo { *after } else { *before });
                Ok(true)
            }
            HistoryDiff::Parameter(diff) => self.restore_parameter(
                diff.address,
                if redo {
                    diff.after.clone()
                } else {
                    diff.before.clone()
                },
            ),
            HistoryDiff::Parameters(diffs) => {
                self.require_document()?;
                // Expand a smart mask's interval before contracting the other end.
                // A drag can cross both old endpoints in either replay direction.
                let mut ordered: Vec<_> = diffs.iter().collect();
                ordered.sort_by_key(|diff| {
                    let (from, to) = if redo {
                        (&diff.before, &diff.after)
                    } else {
                        (&diff.after, &diff.before)
                    };
                    let (ParameterValue::Float(from), ParameterValue::Float(to)) = (from, to)
                    else {
                        return true;
                    };
                    match diff.address.parameter {
                        crate::ParameterId::MaskLow => to >= from,
                        crate::ParameterId::MaskHigh => to <= from,
                        _ => true,
                    }
                });
                let generation = self.next_generation()?;
                if self.material.is_some() {
                    // All or nothing, without copying the document.
                    let mut previous = Vec::new();
                    for diff in ordered {
                        let value = if redo { &diff.after } else { &diff.before };
                        let address = restore_address(diff.address, value);
                        match self.write_material_parameter(address, value.clone()) {
                            Ok(changed) => previous.extend(changed),
                            Err(error) => {
                                self.restore_material_params(previous);
                                return Err(error);
                            }
                        }
                    }
                } else {
                    let mut graph = self.require_document()?.graph.clone();
                    for diff in ordered {
                        let value = if redo { &diff.after } else { &diff.before };
                        let address = restore_address(diff.address, value);
                        graph.set_parameter(address.node, address.parameter, value.clone())?;
                    }
                    self.document.as_mut().expect("document").graph = graph;
                }
                self.document.as_mut().expect("document").generation = generation;
                Ok(true)
            }
            HistoryDiff::LayerImage {
                layer,
                before,
                after,
            } => {
                let descriptor = if redo { after } else { before }.clone();
                let generation = self.next_generation()?;
                let material = self.material.as_mut().ok_or(CoreError::InvalidMaterial(
                    "layer photos require a material",
                ))?;
                let previous = crate::document::set_image(material, *layer, descriptor)?;
                match material.compile().and_then(Graph::try_from) {
                    Ok(graph) => {
                        self.document = Some(EvaluationSnapshot { generation, graph });
                        Ok(true)
                    }
                    Err(error) => {
                        crate::document::set_image(material, *layer, previous)
                            .expect("restore layer image");
                        Err(error.into())
                    }
                }
            }
            HistoryDiff::Stroke(diff) => self.change_stroke(
                diff.node,
                diff.index,
                &diff.stroke,
                None,
                if redo {
                    StrokeEdit::Insert
                } else {
                    StrokeEdit::Remove
                },
                Some(if redo {
                    diff.after_digest
                } else {
                    diff.before_digest
                }),
            ),
            HistoryDiff::PaintStroke(diff) => self.change_stroke(
                diff.node,
                diff.index,
                &diff.stroke.stroke,
                Some(StrokePaint {
                    values: diff.stroke.paint,
                    erase: diff.stroke.erase,
                    clone: diff.stroke.clone,
                }),
                if redo {
                    StrokeEdit::Insert
                } else {
                    StrokeEdit::Remove
                },
                Some(if redo {
                    diff.after_digest
                } else {
                    diff.before_digest
                }),
            ),
        }
    }
}
