use super::{
    Brush, CommandError, CommandRequest, CoreError, DispatchState, Session, StrokePaint,
    StrokeStart,
};

impl Session {
    pub(super) fn dispatch_paint(
        &mut self,
        request: CommandRequest,
        _state: &mut DispatchState,
    ) -> Result<bool, CommandError> {
        Ok(match request {
            CommandRequest::BeginPaintStroke {
                node,
                stroke_id,
                brush,
                paint,
                erase,
                clone,
                sample,
            } => self.begin_stroke(
                node,
                stroke_id,
                brush,
                StrokeStart::Uv(sample),
                Some(StrokePaint {
                    values: paint,
                    erase,
                    clone,
                }),
            )?,
            CommandRequest::BeginStroke {
                node,
                stroke_id,
                brush,
                sample,
            } => self.begin_stroke(node, stroke_id, brush, StrokeStart::Uv(sample), None)?,
            CommandRequest::BeginMaskStroke {
                node,
                item,
                stroke_id,
                brush,
                erase,
                sample,
            } => self.begin_mask_stroke(
                node,
                item,
                stroke_id,
                brush,
                erase,
                StrokeStart::Uv(sample),
            )?,
            CommandRequest::BeginProjectedStroke {
                node,
                item,
                stroke_id,
                brush,
                paint,
                erase,
                footprint,
            } => {
                let binding = self.model_binding().ok_or(CoreError::InvalidMaterial(
                    "projected paint requires a model",
                ))?;
                let fill = matches!(*footprint, crate::ProjectedFootprint::Fill { .. });
                let start = StrokeStart::Projected(crate::ProjectedStroke {
                    mesh_hash: binding.mesh.content_hash,
                    footprint: *footprint,
                });
                let brush = if fill {
                    Brush {
                        opacity: 1.0,
                        ..brush
                    }
                } else {
                    brush
                };
                if let Some(item) = item {
                    self.begin_mask_stroke(node, item, stroke_id, brush, erase, start)?
                } else {
                    self.begin_stroke(
                        node,
                        stroke_id,
                        brush,
                        start,
                        Some(StrokePaint {
                            values: paint,
                            erase,
                            clone: None,
                        }),
                    )?
                }
            }
            CommandRequest::AppendStroke { stroke_id, samples } => {
                self.append_stroke(stroke_id, &samples)?
            }
            CommandRequest::CommitStroke { stroke_id } => {
                self.match_stroke(stroke_id)?;
                self.commit_stroke();
                false
            }
            CommandRequest::CancelStroke { stroke_id } => {
                let diff = self.stroke_diff(self.match_stroke(stroke_id)?);
                let changed = self.change_diff(&diff, false)?;
                self.stroke = None;
                changed
            }
            _ => unreachable!("paint command routed to the wrong handler"),
        })
    }
}
