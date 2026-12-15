//! A material node: its parameters, input edges and per-node validation.

use super::{InputEdge, InputPort, MaskInput, MaskKernel, MaterialNodeParams, OutputPort, invalid};
use crate::{CoreError, InputInterpretation, NodeId};
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MaterialNode {
    pub id: NodeId,
    /// Canonical order: required semantic input first, optional mask second.
    /// No mask edge means constant one. Explicit references are never defaulted.
    pub inputs: Vec<InputEdge>,
    pub params: MaterialNodeParams,
}

impl MaterialNode {
    /// Detail outputs with an incoming channel alias that input until a
    /// visible material layer contributes its own map.
    pub fn detail_passthrough(&self, port: OutputPort) -> bool {
        crate::layers::is_layer(self)
            && crate::layers::DETAIL_CHANNELS.contains(&port)
            && self
                .inputs
                .iter()
                .any(|e| Some(e.port) == port.stack_input())
            && (!self
                .inputs
                .iter()
                .any(|e| e.port == InputPort::LayerChannel(port))
                || matches!(self.params, MaterialNodeParams::MaterialLayer { channels, .. } if !channels.contributes(port))
                || matches!(
                    self.params,
                    MaterialNodeParams::GroupLayer { visible: false, .. }
                        | MaterialNodeParams::GroupLayer { opacity: 0.0, .. }
                        | MaterialNodeParams::MaterialLayer { visible: false, .. }
                        | MaterialNodeParams::MaterialLayer {
                            opacity: 0.0,
                            full_coverage: false,
                            ..
                        }
                ))
    }

    pub fn mask_input(&self) -> Result<Option<MaskInput>, CoreError> {
        self.validate()?;
        if crate::layers::supports_mask(self) {
            return Ok(Some(
                self.inputs
                    .last()
                    .filter(|e| e.port == InputPort::Mask)
                    .map_or(MaskInput::ConstantOne, |e| MaskInput::Output(e.source)),
            ));
        }
        if !matches!(
            self.params,
            MaterialNodeParams::Roughness { .. } | MaterialNodeParams::Metallic { .. }
        ) {
            return Ok(None);
        }
        Ok(Some(
            self.inputs.get(1).map_or(MaskInput::ConstantOne, |edge| {
                MaskInput::Output(edge.source)
            }),
        ))
    }

    pub fn primary_output(&self) -> OutputPort {
        match &self.params {
            _ if crate::layers::is_layer(self) => self
                .inputs
                .first()
                .map_or(OutputPort::Albedo, |edge| edge.source.port),
            MaterialNodeParams::ColorSource(_)
            | MaterialNodeParams::BalancedColorSource { .. }
            | MaterialNodeParams::SolidSource { .. } => OutputPort::Albedo,
            MaterialNodeParams::ScalarSource { channel, .. } => *channel,
            MaterialNodeParams::NormalSource { .. }
            | MaterialNodeParams::NormalFromHeight { .. } => OutputPort::Normal,
            MaterialNodeParams::HorizonAo { .. } => OutputPort::Ao,
            MaterialNodeParams::Curvature { .. } => OutputPort::Curvature,
            MaterialNodeParams::Roughness { .. } => OutputPort::Roughness,
            MaterialNodeParams::Metallic { .. } => OutputPort::Metallic,
            MaterialNodeParams::PaintMask { .. }
            | MaterialNodeParams::SmartMask { .. }
            | MaterialNodeParams::MaskStage { .. } => OutputPort::Mask,
            MaterialNodeParams::Seamless { .. }
                if self
                    .inputs
                    .first()
                    .is_some_and(|input| input.port == InputPort::Color) =>
            {
                OutputPort::Albedo
            }
            _ => OutputPort::Height,
        }
    }

    pub fn has_output(&self, port: OutputPort) -> bool {
        if matches!(self.params, MaterialNodeParams::SolidSource { .. }) {
            return crate::layers::CHANNELS.contains(&port);
        }
        if crate::layers::is_layer(self) {
            if port == OutputPort::BlendMask {
                return true;
            }
            return crate::layers::STACK_CHANNELS.contains(&port)
                && self.inputs.iter().any(|edge| {
                    (Some(edge.port) == port.stack_input()
                        || (crate::layers::DETAIL_CHANNELS.contains(&port)
                            && edge.port == InputPort::LayerChannel(port)))
                        && edge.source.port == port
                });
        }
        self.primary_output() == port
            || (matches!(self.params, MaterialNodeParams::Curvature { .. })
                && matches!(port, OutputPort::Edge | OutputPort::Cavity))
    }

    /// Per-node validation also used by the cache boundary. Parent references and
    /// extents require the full graph and are checked during DTO conversion.
    pub fn validate(&self) -> Result<(), CoreError> {
        self.params.validate()?;
        use MaterialNodeParams as P;
        let layer_inputs = match self.inputs.split_last() {
            Some((mask, rest))
                if mask.port == InputPort::Mask && mask.source.port == OutputPort::Mask =>
            {
                rest
            }
            _ => &self.inputs,
        };
        let layer_inputs = match layer_inputs.split_last() {
            Some((clip, rest))
                if clip.port == InputPort::Clip && clip.source.port == OutputPort::BlendMask =>
            {
                rest
            }
            _ => layer_inputs,
        };
        let (required, optional_mask) = match self.params {
            P::GroupLayer { ref children, .. } => {
                let mut edges = layer_inputs.iter().peekable();
                let mut incoming = Vec::new();
                for port in crate::layers::STACK_CHANNELS {
                    if edges
                        .next_if(|e| Some(e.port) == port.stack_input() && e.source.port == port)
                        .is_some()
                    {
                        incoming.push(port);
                    }
                }
                if incoming.is_empty() {
                    return Err(invalid("group requires incoming channels"));
                }
                for port in crate::layers::STACK_CHANNELS {
                    if edges
                        .next_if(|e| {
                            e.port == InputPort::LayerChannel(port) && e.source.port == port
                        })
                        .is_none()
                        && incoming.contains(&port)
                    {
                        return Err(invalid("group requires matching result channels"));
                    }
                }
                for (i, id) in children.iter().enumerate() {
                    if edges
                        .next_if(|e| {
                            e.port == InputPort::ChildCoverage(i as u32)
                                && e.source.node == *id
                                && e.source.port == OutputPort::BlendMask
                        })
                        .is_none()
                    {
                        return Err(invalid("incorrect group child coverage"));
                    }
                }
                return if edges.next().is_none() {
                    Ok(())
                } else {
                    Err(invalid("incorrect group inputs"))
                };
            }
            P::MaskStage { ref kernel, .. } => {
                use crate::{CurvatureMode, MaskComponent as C};
                let matches_input = |i: usize, port, source| {
                    self.inputs
                        .get(i)
                        .is_some_and(|e| e.port == port && e.source.port == source)
                };
                let valid = match kernel {
                    MaskKernel::Generate(source) => {
                        let input = match *source {
                            C::Height => Some((InputPort::Height, OutputPort::Height)),
                            C::NormalDirection { .. } if !self.inputs.is_empty() => {
                                Some((InputPort::Normal, OutputPort::Normal))
                            }
                            C::Curvature { mode, .. } => Some((
                                InputPort::Mask,
                                if mode == CurvatureMode::Edges {
                                    OutputPort::Edge
                                } else {
                                    OutputPort::Cavity
                                },
                            )),
                            C::AmbientOcclusion { .. } => Some((InputPort::Mask, OutputPort::Ao)),
                            C::Paint { .. } => Some((InputPort::Mask, OutputPort::Mask)),
                            C::Layer { channel, .. } | C::BaseMap { channel, .. } => {
                                Some((InputPort::Mask, channel.port()))
                            }
                            C::TextureMap { ref image, .. } => Some((
                                InputPort::DecalImage,
                                if image.source.interpretation == InputInterpretation::SrgbPhoto {
                                    OutputPort::Albedo
                                } else {
                                    OutputPort::Height
                                },
                            )),
                            _ => None,
                        };
                        match input {
                            Some((p, o)) => self.inputs.len() == 1 && matches_input(0, p, o),
                            None => self.inputs.is_empty(),
                        }
                    }
                    MaskKernel::Modify(_) | MaskKernel::Normalize => {
                        self.inputs.len() == 1
                            && matches_input(0, InputPort::Mask, OutputPort::Mask)
                    }
                    MaskKernel::Mesh { .. } => self.inputs.is_empty(),
                    MaskKernel::Combine { .. } => {
                        self.inputs.len() == 2
                            && matches_input(0, InputPort::Mask, OutputPort::Mask)
                            && matches_input(1, InputPort::MaskField, OutputPort::Mask)
                    }
                };
                return if valid {
                    Ok(())
                } else {
                    Err(invalid("incorrect mask stage inputs"))
                };
            }
            P::SmartMask { source, .. } => {
                let valid = match (source.input(), self.inputs.as_slice()) {
                    (None, []) => true,
                    (Some(port), [edge]) => {
                        edge.source.port == port
                            && edge.port == port.input_port().unwrap_or(InputPort::Mask)
                    }
                    _ => false,
                };
                return if valid {
                    Ok(())
                } else {
                    Err(invalid("incorrect smart mask input"))
                };
            }
            P::MaterialLayer { surface, .. } => {
                let (stack, material) = layer_inputs.split_at(
                    layer_inputs
                        .iter()
                        .position(|e| matches!(e.port, InputPort::LayerChannel(_)))
                        .unwrap_or(layer_inputs.len()),
                );
                let mut channels = stack.iter().peekable();
                for port in crate::layers::STACK_CHANNELS {
                    let present = channels.next_if(|edge| {
                        Some(edge.port) == port.stack_input() && edge.source.port == port
                    });
                    if port == OutputPort::Height && present.is_none() {
                        return Err(invalid("material layers require stack height"));
                    }
                }
                let mut private = material.iter().peekable();
                for port in crate::layers::STACK_CHANNELS {
                    let present = private
                        .next_if(|e| {
                            e.port == InputPort::LayerChannel(port) && e.source.port == port
                        })
                        .is_some();
                    if surface.is_generated() && present != crate::layers::CHANNELS.contains(&port)
                    {
                        return Err(invalid("incorrect generated layer channels"));
                    }
                }
                if matches!(surface, crate::SurfaceBinding::Imported { .. }) {
                    private.next_if(|e| {
                        e.port == InputPort::LayerChannel(OutputPort::BlendMask)
                            && e.source.port == OutputPort::Height
                    });
                    private.next_if(|e| {
                        e.port == InputPort::LayerChannel(OutputPort::Mask)
                            && matches!(e.source.port, OutputPort::Height | OutputPort::Albedo)
                    });
                }
                if channels.next().is_some()
                    || private.next().is_some()
                    || (matches!(
                        surface,
                        crate::SurfaceBinding::Solid(_)
                            | crate::SurfaceBinding::Noise(_)
                            | crate::SurfaceBinding::Liquid(_)
                    ) && !material.is_empty())
                {
                    return Err(invalid("incorrect material layer channels or order"));
                }
                return Ok(());
            }
            P::DecalLayer {
                roughness,
                metallic,
                height,
                ..
            } => {
                let Some((image, channels)) = layer_inputs.split_last() else {
                    return Err(invalid("decal requires an image"));
                };
                if image.port != InputPort::DecalImage
                    || image.source.port != OutputPort::Albedo
                    || channels.is_empty()
                {
                    return Err(invalid("incorrect decal image or missing channel inputs"));
                }
                let mut edges = channels.iter().peekable();
                for port in crate::layers::STACK_CHANNELS {
                    let present = edges
                        .next_if(|edge| {
                            edge.source.port == port && Some(edge.port) == port.stack_input()
                        })
                        .is_some();
                    let enabled = match port {
                        OutputPort::Roughness => roughness.is_some(),
                        OutputPort::Metallic => metallic.is_some(),
                        OutputPort::Height => height.is_some(),
                        _ => false,
                    };
                    if enabled && !present {
                        return Err(invalid("enabled decal channel has no input"));
                    }
                }
                if edges.next().is_some() {
                    return Err(invalid("incorrect decal channel semantics or order"));
                }
                return Ok(());
            }
            P::PaintLayer { ref strokes, .. } => {
                if self
                    .inputs
                    .last()
                    .is_some_and(|e| e.port == InputPort::Mask)
                {
                    return Err(invalid("paint layers do not support authored masks"));
                }
                let mut inputs = layer_inputs.iter().peekable();
                for port in crate::layers::STACK_CHANNELS {
                    if inputs
                        .next_if(|edge| {
                            edge.source.port == port && Some(edge.port) == port.stack_input()
                        })
                        .is_none()
                        && strokes.iter().any(|s| s.paint.channel(port).is_some())
                    {
                        return Err(invalid("painted channel has no input"));
                    }
                }
                if layer_inputs.is_empty() || inputs.next().is_some() {
                    return Err(invalid("incorrect paint layer input semantics or order"));
                }
                return Ok(());
            }
            P::SolidSource { .. }
            | P::LegacySource(_)
            | P::ColorSource(_)
            | P::BalancedColorSource { .. }
            | P::HeightSource(_)
            | P::ScalarSource { .. }
            | P::NormalSource { .. }
            | P::PaintMask { .. } => (None, false),
            P::HeightFromAlbedo { .. } => (Some(InputPort::Color), false),
            // The final Normal and AO maps: the height they derive from, then
            // the stack detail channel they combine with, if the base has one.
            P::NormalFromHeight { .. } | P::HorizonAo { .. } => {
                let detail = match self.params {
                    P::NormalFromHeight { .. } => OutputPort::Normal,
                    _ => OutputPort::Ao,
                };
                let height = |edge: &InputEdge| {
                    edge.port == InputPort::Height && edge.source.port == OutputPort::Height
                };
                let valid = match self.inputs.as_slice() {
                    [h] => height(h),
                    [h, d] => {
                        height(h) && Some(d.port) == detail.stack_input() && d.source.port == detail
                    }
                    _ => return Err(invalid("incorrect material input arity")),
                };
                return if valid {
                    Ok(())
                } else {
                    Err(invalid("incorrect material input semantic or port order"))
                };
            }
            P::NormalizeHeight {} | P::Levels { .. } | P::Blur { .. } => {
                (Some(InputPort::Height), false)
            }
            P::HeightFromNormal { .. } | P::Curvature { .. } => (Some(InputPort::Normal), false),
            P::Roughness { .. } | P::Metallic { .. } => (Some(InputPort::Color), true),
            P::Seamless { .. } => {
                let port = self
                    .inputs
                    .first()
                    .map(|edge| edge.port)
                    .ok_or(CoreError::MissingInput(self.id))?;
                if !matches!(port, InputPort::Color | InputPort::Height) {
                    return Err(invalid("seamless requires color or height"));
                }
                (Some(port), false)
            }
        };
        let minimum = usize::from(required.is_some());
        if self.inputs.len() < minimum || self.inputs.len() > minimum + usize::from(optional_mask) {
            return Err(invalid("incorrect material input arity"));
        }
        for (index, edge) in self.inputs.iter().enumerate() {
            let expected = if index == 0 {
                required
            } else {
                Some(InputPort::Mask)
            };
            if Some(edge.port) != expected || edge.source.port.input_port() != Some(edge.port) {
                return Err(invalid("incorrect material input semantic or port order"));
            }
        }
        Ok(())
    }
}
