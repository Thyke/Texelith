//! `MaskStack` deserialization (including the legacy smart-mask form) and its operations.

use super::{
    CurvatureMode, ImageSource, LayerId, MaskComponent, MaskItem, MaskItemKind, MaskModifier,
    MaskOp, MaskStack, MaterialDocument, NoiseKind, PrivateNode, derive_detail,
};
use crate::{Boundary, CoreError, Extent, MaskSource, MaterialNodeParams as P, NodeId};
use serde::Deserialize;

impl<'de> Deserialize<'de> for MaskStack {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        #[derive(Deserialize)]
        #[serde(deny_unknown_fields)]
        struct Stack {
            items: Vec<MaskItem>,
            output: PrivateNode,
            #[serde(default)]
            world: Option<super::WorldScale>,
            #[serde(default)]
            generator: Option<super::GeneratorRecord>,
        }
        #[derive(Deserialize)]
        #[serde(deny_unknown_fields)]
        enum OldItem {
            Smart {
                mask: PrivateNode,
                derived: Vec<PrivateNode>,
            },
        }
        #[derive(Deserialize)]
        #[serde(deny_unknown_fields)]
        struct OldStack {
            items: [OldItem; 1],
        }
        #[derive(Deserialize)]
        #[serde(untagged)]
        enum Wire {
            Stack(Stack),
            Old(OldStack),
        }
        match Wire::deserialize(deserializer)? {
            Wire::Stack(Stack {
                items,
                output,
                world,
                generator,
            }) => Ok(Self {
                items,
                output,
                world,
                generator,
            }),
            Wire::Old(OldStack {
                items: [OldItem::Smart { mask, derived }],
            }) => Self::from_smart(mask, derived).map_err(serde::de::Error::custom),
        }
    }
}

impl MaskStack {
    pub fn images(&self) -> impl Iterator<Item = &ImageSource> {
        self.items.iter().filter_map(|item| match &item.kind {
            MaskItemKind::Component {
                source: MaskComponent::TextureMap { image, .. },
                ..
            } => Some(image),
            _ => None,
        })
    }

    pub(crate) fn images_mut(&mut self) -> impl Iterator<Item = &mut ImageSource> {
        self.items
            .iter_mut()
            .filter_map(|item| match &mut item.kind {
                MaskItemKind::Component {
                    source: MaskComponent::TextureMap { image, .. },
                    ..
                } => Some(image),
                _ => None,
            })
    }
    pub(crate) fn evaluated(&self) -> impl Iterator<Item = &MaskItem> {
        self.items
            .iter()
            .filter(|item| item.active())
            .skip_while(|item| matches!(item.kind, MaskItemKind::Modifier(_)))
    }
    pub(crate) fn canonical_smart(&self) -> bool {
        self.items.first().is_some_and(|i| {
            Self::from_smart(self.output.clone(), i.derived.clone()).as_ref() == Ok(self)
        })
    }
    pub fn validate(&self) -> Result<(), CoreError> {
        use crate::MaskKernel;
        if !matches!(self.output.params, P::SmartMask { document: None, .. }) {
            return Err(CoreError::InvalidMaterial("invalid mask stack"));
        }
        self.output.params.validate()?;
        if let Some(world) = &self.world {
            world.validate()?;
        }
        if let Some(record) = &self.generator {
            record.validate()?;
        }
        let mut ids = std::collections::BTreeSet::new();
        for item in &self.items {
            if !ids.insert(item.id) {
                return Err(CoreError::InvalidMaterial("duplicate mask item ID"));
            }
            let branch_valid = match item.kind {
                MaskItemKind::Component {
                    ref source,
                    op,
                    opacity,
                } => {
                    MaskKernel::Generate(source.clone()).validate()?;
                    MaskKernel::Combine { op, opacity }.validate()?;
                    match (source, item.derived.as_slice()) {
                        (MaskComponent::Curvature { .. }, [curve, normal]) => {
                            matches!(curve.params, P::Curvature { .. })
                                && matches!(normal.params, P::NormalFromHeight { .. })
                        }
                        (MaskComponent::AmbientOcclusion { .. }, [ao]) => {
                            matches!(ao.params, P::HorizonAo { .. })
                        }
                        (MaskComponent::NormalDirection { .. }, [normal]) => {
                            matches!(normal.params, P::NormalFromHeight { .. })
                        }
                        (MaskComponent::Paint { .. }, [paint]) => matches!(
                            paint.params,
                            P::PaintMask {
                                boundary: Boundary::Repeat,
                                ..
                            }
                        ),
                        (
                            MaskComponent::Curvature { .. }
                            | MaskComponent::AmbientOcclusion { .. }
                            | MaskComponent::NormalDirection { .. }
                            | MaskComponent::Paint { .. },
                            _,
                        ) => false,
                        (_, derived) => derived.is_empty(),
                    }
                }
                MaskItemKind::Modifier(ref modifier) => {
                    if *modifier != MaskModifier::Normalize {
                        MaskKernel::Modify(modifier.clone()).validate()?;
                    }
                    item.derived.is_empty()
                }
            };
            if !branch_valid {
                return Err(CoreError::InvalidMaterial(
                    "invalid private smart mask branch",
                ));
            }
            for node in &item.derived {
                node.params.validate()?;
            }
        }
        Ok(())
    }

    /// Fused base noise and breakup share a single scale and seed. A missing
    /// Levels stays in the attached document so the kernel can bypass smoothstep.
    pub(crate) fn fused(&self) -> Option<(PrivateNode, &[PrivateNode])> {
        let mut active = self.evaluated().peekable();
        let first = active.next()?;
        let MaskItemKind::Component {
            source,
            op: MaskOp::Normal,
            opacity: 1.0,
        } = first.kind.clone()
        else {
            return None;
        };
        let mut mask = self.output.clone();
        let P::SmartMask {
            source: base,
            detail,
            invert,
            low,
            high,
            breakup,
            noise_scale,
            seed,
            document,
        } = &mut mask.params
        else {
            return None;
        };
        *base = match source {
            MaskComponent::Curvature {
                mode,
                detail: value,
            } => {
                *detail = value;
                if mode == CurvatureMode::Edges {
                    MaskSource::Edges
                } else {
                    MaskSource::Cavities
                }
            }
            MaskComponent::AmbientOcclusion { detail: value } => {
                *detail = value;
                MaskSource::AmbientOcclusion
            }
            MaskComponent::Height => MaskSource::Height,
            MaskComponent::Noise {
                kind: NoiseKind::Value,
                scale,
                octaves: 3,
                seed: value,
            } => {
                (*noise_scale, *seed) = (scale, value);
                MaskSource::Noise
            }
            _ => return None,
        };
        if let Some(item) = active
            .next_if(|i| matches!(i.kind, MaskItemKind::Modifier(MaskModifier::Levels { .. })))
            && let MaskItemKind::Modifier(MaskModifier::Levels { low: l, high: h }) = item.kind
        {
            (*low, *high) = (l, h);
        }
        *invert = active
            .next_if(|i| matches!(i.kind, MaskItemKind::Modifier(MaskModifier::Invert)))
            .is_some();
        *breakup = 0.0;
        if let Some(item) = active.next() {
            let MaskItemKind::Component {
                source:
                    MaskComponent::Noise {
                        kind: NoiseKind::Value,
                        scale,
                        octaves: 3,
                        seed: value,
                    },
                op: MaskOp::Subtract,
                opacity,
            } = item.kind
            else {
                return None;
            };
            if *base == MaskSource::Noise && (scale, value) != (*noise_scale, *seed) {
                return None;
            }
            (*noise_scale, *seed, *breakup) = (scale, value, opacity);
        } else if *base != MaskSource::Noise
            && let Some((scale, value)) = self
                .items
                .iter()
                .rev()
                .take_while(|i| !i.active())
                .find_map(|i| match i.kind {
                    MaskItemKind::Component {
                        source:
                            MaskComponent::Noise {
                                kind: NoiseKind::Value,
                                scale,
                                octaves: 3,
                                seed,
                            },
                        op: MaskOp::Subtract,
                        ..
                    } if i.enabled => Some((scale, seed)),
                    _ => None,
                })
        {
            (*noise_scale, *seed) = (scale, value);
        }
        if active.next().is_some() {
            return None;
        }
        *document = None;
        if Self::from_smart(mask.clone(), first.derived.clone())
            .ok()
            .as_ref()
            != Some(self)
            && let P::SmartMask { document, .. } = &mut mask.params
        {
            *document = Some(Box::new(self.clone()));
        }
        Some((mask, &first.derived))
    }
    pub(crate) fn from_smart(
        output: PrivateNode,
        derived: Vec<PrivateNode>,
    ) -> Result<Self, CoreError> {
        let P::SmartMask {
            source,
            detail,
            invert,
            low,
            high,
            breakup,
            noise_scale,
            seed,
            document: None,
        } = output.params
        else {
            return Err(CoreError::InvalidMaterial(
                "invalid private smart mask branch",
            ));
        };
        let noise = MaskComponent::Noise {
            kind: NoiseKind::Value,
            scale: noise_scale,
            octaves: 3,
            seed,
        };
        let component = match source {
            MaskSource::Edges | MaskSource::Cavities => MaskComponent::Curvature {
                mode: if source == MaskSource::Edges {
                    CurvatureMode::Edges
                } else {
                    CurvatureMode::Cavities
                },
                detail,
            },
            MaskSource::AmbientOcclusion => MaskComponent::AmbientOcclusion { detail },
            MaskSource::Height => MaskComponent::Height,
            MaskSource::Noise => noise.clone(),
        };
        let mut first = MaskItem::new(
            1,
            MaskItemKind::Component {
                source: component,
                op: MaskOp::Normal,
                opacity: 1.0,
            },
        );
        first.derived = derived;
        let mut items = vec![
            first,
            MaskItem::new(
                2,
                MaskItemKind::Modifier(MaskModifier::Levels { low, high }),
            ),
        ];
        if invert {
            items.push(MaskItem::new(
                3,
                MaskItemKind::Modifier(MaskModifier::Invert),
            ));
        }
        if breakup > 0.0 || seed != 1 || noise_scale != 8 {
            items.push(MaskItem::new(
                4,
                MaskItemKind::Component {
                    source: noise,
                    op: MaskOp::Subtract,
                    opacity: breakup,
                },
            ));
        }
        Ok(Self {
            items,
            output,
            world: None,
            generator: None,
        })
    }

    /// The stroke node of a Paint component and whether it starts white. The
    /// node is compiled only while the item is evaluated.
    pub fn paint_node(&self, item: u64) -> Option<(&PrivateNode, bool)> {
        let item = self.items.iter().find(|i| i.id == item)?;
        match (&item.kind, item.derived.as_slice()) {
            (
                MaskItemKind::Component {
                    source: MaskComponent::Paint { white },
                    ..
                },
                [paint],
            ) => Some((paint, *white)),
            _ => None,
        }
    }

    pub(crate) fn smart(&self) -> Option<(&PrivateNode, &[PrivateNode])> {
        let first = self.items.first()?;
        Some((&self.output, &first.derived))
    }

    pub(super) fn nodes(&self) -> impl Iterator<Item = &PrivateNode> {
        std::iter::once(&self.output).chain(self.items.iter().flat_map(|i| &i.derived))
    }

    pub(super) fn nodes_mut(&mut self) -> impl Iterator<Item = &mut PrivateNode> {
        std::iter::once(&mut self.output).chain(self.items.iter_mut().flat_map(|i| &mut i.derived))
    }

    /// Layer references cannot travel between documents.
    pub fn detach_layer_targets(&mut self) {
        self.unbind_targets(LayerId(0));
    }

    fn unbind_targets(&mut self, unbound: LayerId) {
        for item in &mut self.items {
            if let MaskItemKind::Component {
                source: MaskComponent::Layer { layer, .. },
                ..
            } = &mut item.kind
            {
                item.enabled = false;
                *layer = unbound;
            }
        }
    }

    pub(crate) fn prepare_preset(
        &mut self,
        doc: &MaterialDocument,
        extent: Extent,
    ) -> Result<(), CoreError> {
        self.prepare_preset_after(doc.max_id(), extent)
    }

    /// Give every private node an ID above `last` and bind Paint rasters to
    /// `extent`; layer references cannot travel and are unbound.
    pub(crate) fn prepare_preset_after(
        &mut self,
        mut last: u64,
        extent: Extent,
    ) -> Result<(), CoreError> {
        self.validate()?;
        let mut allocate = || {
            last = last
                .checked_add(1)
                .ok_or(CoreError::InvalidMaterial("mask node IDs exhausted"))?;
            Ok::<_, CoreError>(NodeId(last))
        };
        for image in self.images_mut() {
            image.node = allocate()?;
        }
        if self.items.iter().any(|i| i.kind.layer_target().is_some()) {
            self.unbind_targets(LayerId(allocate()?.0));
        }
        for node in self.nodes_mut() {
            node.id = allocate()?;
            if let P::PaintMask {
                extent: paint_extent,
                ..
            } = &mut node.params
            {
                *paint_extent = extent;
            }
        }
        self.sync_detail();
        Ok(())
    }

    /// Re-derive the private settings that follow the mask's Detail control.
    pub(crate) fn sync_detail(&mut self) {
        for item in &mut self.items {
            if let MaskItemKind::Component {
                source:
                    MaskComponent::Curvature { detail, .. } | MaskComponent::AmbientOcclusion { detail },
                ..
            } = item.kind
            {
                for node in &mut item.derived {
                    derive_detail(detail, &mut node.params);
                }
            }
        }
    }
}
