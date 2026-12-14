//! Brush stroke gestures on paint layers and mask paint nodes, and their replay.

use super::Session;
use super::history::{HistoryDiff, StrokeDiff};
use crate::stroke::StrokeBuilder;
use crate::{
    Brush, BrushSample, BrushStroke, CommandError, CoreError, Graph, LayerId, LayerKind,
    MaterialNodeParams, NodeId, PaintStroke, PaintValues, StrokeId,
};
use std::borrow::Cow;

#[derive(Clone, Copy)]
pub(super) enum StrokeEdit {
    Insert,
    Replace,
    Remove,
}

impl StrokeEdit {
    pub(super) fn apply<T>(self, strokes: &mut Vec<T>, index: usize, value: impl FnOnce() -> T) {
        match self {
            Self::Insert => strokes.insert(index, value()),
            Self::Replace => strokes[index] = value(),
            Self::Remove => {
                strokes.remove(index);
            }
        }
    }
}

#[derive(Debug)]
pub(super) struct StrokeGesture {
    pub(super) node: NodeId,
    pub(super) index: usize,
    pub(super) before_digest: [u8; 32],
    pub(super) builder: StrokeBuilder,
    pub(super) paint: Option<StrokePaint>,
}

#[derive(Clone, Copy, Debug)]
pub(super) struct StrokePaint {
    pub(super) values: PaintValues,
    pub(super) erase: bool,
    pub(super) clone: Option<crate::CloneSource>,
}

pub(super) enum StrokeStart {
    Uv(BrushSample),
    Projected(crate::ProjectedStroke),
}

impl Session {
    pub(super) fn match_stroke(&self, id: StrokeId) -> Result<&StrokeGesture, CommandError> {
        self.stroke
            .as_ref()
            .filter(|stroke| stroke.builder.stroke.id == id)
            .ok_or(CommandError::StaleStroke(id))
    }

    /// The layer index and parameters of a mask Paint component's stroke node.
    fn mask_paint(&self, node: NodeId) -> Option<(usize, &MaterialNodeParams)> {
        let layers = &self.material.as_ref()?.layers;
        layers.walk().enumerate().find_map(|(index, layer)| {
            let stack = layer.mask.as_ref()?;
            stack
                .items
                .iter()
                .filter_map(|item| stack.paint_node(item.id))
                .find(|(paint, _)| paint.id == node)
                .map(|(paint, _)| (index, &paint.params))
        })
    }

    /// A stroke target's parameters. A mask paint node is read from the
    /// document: it is not compiled while its item is disabled.
    fn stroke_params(&self, node: NodeId) -> Result<Cow<'_, MaterialNodeParams>, CommandError> {
        if let Some((_, params)) = self.mask_paint(node) {
            return Ok(Cow::Borrowed(params));
        }
        if let Some(layer) = self
            .material
            .as_ref()
            .and_then(|doc| doc.layers.layer(LayerId(node.0)))
            && matches!(layer.kind, LayerKind::Paint { .. })
            && self.model_binding().is_some()
        {
            return Ok(Cow::Owned(layer.node_params()));
        }
        Ok(Cow::Borrowed(
            &self
                .require_document()?
                .graph
                .material_node(node)
                .ok_or(CoreError::MissingNode(node))?
                .params,
        ))
    }

    pub(super) fn stroke_diff(&self, gesture: &StrokeGesture) -> HistoryDiff {
        let node = gesture.node;
        let index = gesture.index;
        let before_digest = gesture.before_digest;
        match self
            .stroke_params(node)
            .expect("active stroke node")
            .as_ref()
        {
            MaterialNodeParams::PaintLayer {
                strokes,
                stroke_digest,
                ..
            } => HistoryDiff::PaintStroke(StrokeDiff {
                node,
                index,
                before_digest,
                after_digest: *stroke_digest,
                stroke: strokes[index].clone(),
            }),
            MaterialNodeParams::PaintMask {
                strokes,
                stroke_digest,
                ..
            } => HistoryDiff::Stroke(StrokeDiff {
                node,
                index,
                before_digest,
                after_digest: *stroke_digest,
                stroke: strokes[index].clone(),
            }),
            _ => unreachable!("validated stroke target"),
        }
    }

    pub(super) fn commit_stroke(&mut self) {
        if let Some(gesture) = self.stroke.take() {
            let diff = self.stroke_diff(&gesture);
            self.commit_diff(diff);
        }
    }

    pub(super) fn begin_mask_stroke(
        &mut self,
        node: NodeId,
        item: u64,
        id: StrokeId,
        brush: Brush,
        erase: bool,
        start: StrokeStart,
    ) -> Result<bool, CommandError> {
        let (paint, white) = self
            .material
            .as_ref()
            .and_then(|m| m.layers.layer(LayerId(node.0)))
            .and_then(|layer| layer.mask.as_ref())
            .and_then(|stack| stack.paint_node(item))
            .map(|(paint, white)| (paint.id, white))
            .ok_or(CoreError::InvalidMaterial("not a paint mask item"))?;
        // The raster stores distance from the component's start value.
        let mode = if erase == white {
            crate::MaskMode::Add
        } else {
            crate::MaskMode::Subtract
        };
        self.begin_stroke(paint, id, Brush { mode, ..brush }, start, None)
    }

    pub(super) fn begin_stroke(
        &mut self,
        node: NodeId,
        id: StrokeId,
        brush: Brush,
        start: StrokeStart,
        paint: Option<StrokePaint>,
    ) -> Result<bool, CommandError> {
        if self.gesture.is_some() || self.stroke.is_some() {
            return Err(CommandError::GestureAlreadyActive);
        }
        let graph = &self.require_document()?.graph;
        let params = self.stroke_params(node)?;
        let (index, before_digest, duplicate, limit) = match (params.as_ref(), paint) {
            (
                MaterialNodeParams::PaintLayer {
                    strokes,
                    stroke_digest,
                    ..
                },
                Some(StrokePaint {
                    values,
                    erase,
                    clone,
                }),
            ) => {
                values.validate_for_stroke(erase, clone)?;
                for port in crate::layers::CHANNELS {
                    let clone_channel = graph
                        .material_node(node)
                        .is_some_and(|target| target.has_output(port));
                    let affects_port = if erase {
                        strokes.iter().any(|s| {
                            (clone_channel && s.clone.is_some()) || s.paint.channel(port).is_some()
                        })
                    } else {
                        (clone_channel && clone.is_some()) || values.channel(port).is_some()
                    };
                    if affects_port && self.map_view(port.map_kind())?.locked {
                        return Err(CoreError::InvalidMaterial("map is locked").into());
                    }
                }
                (
                    strokes.len(),
                    *stroke_digest,
                    strokes.iter().any(|s| s.stroke.id == id),
                    crate::MAX_PAINT_LAYER_POINTS,
                )
            }
            (
                MaterialNodeParams::PaintMask {
                    strokes,
                    stroke_digest,
                    ..
                },
                None,
            ) => {
                self.ensure_unlocked(node)?;
                if strokes.is_empty() && *stroke_digest != [0; 32] {
                    return Err(CoreError::InvalidMaterial("digest-only legacy mask has no replay data; create a vector mask before painting").into());
                }
                (
                    strokes.len(),
                    *stroke_digest,
                    strokes.iter().any(|s| s.id == id),
                    crate::MAX_BRUSH_POINTS,
                )
            }
            _ => return Err(CoreError::InvalidMaterial("incorrect stroke target").into()),
        };
        if duplicate {
            return Err(CoreError::InvalidMaterial("stroke ID already exists").into());
        }
        let builder = match start {
            StrokeStart::Uv(sample) => StrokeBuilder::new(id, brush, sample, limit)?,
            StrokeStart::Projected(projected) => {
                StrokeBuilder::projected(id, brush, projected, limit)?
            }
        };
        let changed = self.change_stroke(
            node,
            index,
            &builder.preview()?,
            paint,
            StrokeEdit::Insert,
            None,
        )?;
        self.stroke = Some(StrokeGesture {
            node,
            index,
            before_digest,
            builder,
            paint,
        });
        Ok(changed)
    }

    pub(super) fn append_stroke(
        &mut self,
        id: StrokeId,
        samples: &[BrushSample],
    ) -> Result<bool, CommandError> {
        let active = self.match_stroke(id)?;
        let mut builder = active.builder.clone();
        builder.append(samples)?;
        let changed = self.change_stroke(
            active.node,
            active.index,
            &builder.preview()?,
            active.paint,
            StrokeEdit::Replace,
            None,
        )?;
        self.stroke.as_mut().expect("matching stroke").builder = builder;
        Ok(changed)
    }

    pub(super) fn change_stroke(
        &mut self,
        node: NodeId,
        index: usize,
        stroke: &BrushStroke,
        paint: Option<StrokePaint>,
        edit: StrokeEdit,
        expected_digest: Option<[u8; 32]>,
    ) -> Result<bool, CommandError> {
        let mut params = self.stroke_params(node)?.into_owned();
        let mask_owner = self.mask_paint(node).map(|(index, _)| index);
        let (digest, limit) = match (&mut params, paint) {
            (
                MaterialNodeParams::PaintLayer {
                    strokes,
                    stroke_digest,
                    ..
                },
                Some(StrokePaint {
                    values,
                    erase,
                    clone,
                }),
            ) => {
                if matches!(edit, StrokeEdit::Replace) && strokes[index].stroke == *stroke {
                    return Ok(false);
                }
                edit.apply(strokes, index, || PaintStroke {
                    stroke: stroke.clone(),
                    paint: values,
                    erase,
                    clone,
                });
                *stroke_digest = crate::paint_stroke_digest(strokes)?;
                (*stroke_digest, crate::MAX_PAINT_LAYER_POINTS)
            }
            (
                MaterialNodeParams::PaintMask {
                    strokes,
                    stroke_digest,
                    ..
                },
                None,
            ) => {
                if matches!(edit, StrokeEdit::Replace) && strokes[index] == *stroke {
                    return Ok(false);
                }
                edit.apply(strokes, index, || stroke.clone());
                *stroke_digest = crate::stroke_digest(strokes)?;
                (*stroke_digest, crate::MAX_BRUSH_POINTS)
            }
            _ => return Err(CoreError::InvalidMaterial("incorrect stroke target").into()),
        };
        if expected_digest.is_some_and(|expected| expected != digest) {
            return Err(CoreError::InvalidMaterial("stroke history digest mismatch").into());
        }
        let material = self.material.as_ref().expect("material stroke target");
        let count = |n: NodeId, p: &MaterialNodeParams| match (
            if n == node { &params } else { p },
            paint,
        ) {
            (MaterialNodeParams::PaintLayer { strokes, .. }, Some(_)) => strokes
                .iter()
                .map(|s| s.stroke.point_count())
                .sum::<usize>(),
            (MaterialNodeParams::PaintMask { strokes, .. }, None) => {
                strokes.iter().map(BrushStroke::point_count).sum::<usize>()
            }
            _ => 0,
        };
        // Brush masks share one budget, including the paint nodes of disabled
        // mask items, which the graph does not hold.
        let points = if paint.is_some() {
            material
                .layers
                .walk()
                .filter_map(|l| match &l.kind {
                    LayerKind::Paint { strokes, .. } if l.id.node() != node => Some(
                        strokes
                            .iter()
                            .map(|s| s.stroke.point_count())
                            .sum::<usize>(),
                    ),
                    LayerKind::Paint { .. } => Some(count(node, &params)),
                    _ => None,
                })
                .sum::<usize>()
        } else {
            let masks = material
                .layers
                .walk()
                .flat_map(|l| &l.mask)
                .flat_map(|s| &s.items)
                .flat_map(|i| &i.derived);
            material
                .base
                .graph
                .iter()
                .map(|n| count(n.id, &n.params))
                .chain(masks.map(|n| count(n.id, &n.params)))
                .sum::<usize>()
        };
        if points > limit {
            return Err(CoreError::InvalidMaterial(
                "graph brush point limit exceeded; finish and restart",
            )
            .into());
        }
        let authored = params.clone();
        let maps = self.model_binding().map(crate::ModelBinding::map_key);
        crate::document::restrict_projected_strokes(&mut params, maps)?;
        let generation = self.next_generation()?;
        let material = self.material.as_mut().expect("material stroke target");
        crate::document::write(material, node, authored)?;
        let document = self.document.as_mut().expect("validated stroke target");
        if let Some(index) = mask_owner {
            // The same graph a recompile gives: the paint node compiles
            // verbatim (when its item is evaluated) and the mask's output stage
            // records the whole stack.
            let stack = material
                .layers
                .at(index)
                .mask
                .as_ref()
                .expect("mask paint owner");
            if document.graph.material_node(node).is_some() {
                document.graph.set_material_params(node, params)?;
            }
            let output = stack.output.id;
            let mut tail = document
                .graph
                .material_node(output)
                .ok_or(CoreError::MissingNode(output))?
                .params
                .clone();
            match &mut tail {
                MaterialNodeParams::MaskStage {
                    document: Some(recorded),
                    ..
                }
                | MaterialNodeParams::SmartMask {
                    document: Some(recorded),
                    ..
                } => {
                    *recorded = crate::document::mask_document_for_mesh(stack, maps)?;
                    document.graph.set_material_params(output, tail)?;
                }
                _ => document.graph = Graph::try_from(material.compile()?)?,
            }
        } else {
            document.graph.set_material_params(node, params)?;
        }
        document.generation = generation;
        Ok(true)
    }
}
