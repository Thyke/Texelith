//! Layer data read from the session: paint, decal and material layers.
use super::*;

pub(super) const PAINT_CHANNELS: [(OutputPort, &str); 4] = [
    (OutputPort::Albedo, "C"),
    (OutputPort::Roughness, "R"),
    (OutputPort::Metallic, "M"),
    (OutputPort::Height, "H"),
];

/// Paint toolbar eligibility comes from the authored layer kind.
pub(crate) fn paint_layer(
    session: &texelith_core::Session,
    node: NodeId,
) -> Option<&texelith_core::Layer> {
    let layer = session.layer_document()?.layers.layer(LayerId(node.0))?;
    matches!(layer.kind, LayerKind::Paint { .. }).then_some(layer)
}

pub(super) struct PaintRow {
    pub(super) ordinal: u32,
    pub(super) opacity: f32,
    pub(super) visible: bool,
    pub(super) blend: LayerBlend,
    pub(super) painted_channels: [bool; 4],
}

impl PaintRow {
    pub(super) fn read(
        document: &texelith_core::MaterialDocument,
        layer: &texelith_core::Layer,
        strokes: &[PaintStroke],
    ) -> Self {
        let available =
            PAINT_CHANNELS.map(|(port, _)| document.base.outputs.contains_key(&port.map_kind()));
        let active_mesh = document
            .model
            .as_ref()
            .map(|binding| binding.mesh.content_hash);
        let mut painted = [false; 4];
        for stroke in strokes.iter().filter(|stroke| {
            !stroke.erase
                && stroke
                    .stroke
                    .projected
                    .as_ref()
                    .is_none_or(|p| Some(p.mesh_hash) == active_mesh)
        }) {
            if stroke.clone.is_some() {
                painted = available;
                break;
            }
            let values = stroke.paint;
            let channels = [
                values.color.is_some(),
                values.roughness.is_some(),
                values.metallic.is_some(),
                values.height.is_some(),
            ];
            for (index, lit) in painted.iter_mut().enumerate() {
                *lit |= channels[index] && available[index];
            }
            if painted == available {
                break;
            }
        }
        Self {
            ordinal: layer.ordinal,
            opacity: layer.opacity,
            visible: layer.visible,
            blend: layer.blend,
            painted_channels: painted,
        }
    }
}

#[derive(Clone)]
pub(crate) struct Decal {
    pub ordinal: u32,
    pub opacity: f32,
    pub visible: bool,
    pub blend: LayerBlend,
    pub extent: Extent,
    pub center: [f32; 2],
    pub size: [f32; 2],
    pub rotation: f32,
    pub wrap: bool,
    pub channels: [Option<f32>; 3],
    pub image: SourceDescriptor,
}

impl Decal {
    pub(super) fn read(layer: &texelith_core::Layer) -> Option<Self> {
        let LayerKind::Decal {
            image,
            center,
            size,
            rotation,
            wrap,
            roughness,
            metallic,
            height,
        } = &layer.kind
        else {
            return None;
        };
        Some(Self {
            ordinal: layer.ordinal,
            opacity: layer.opacity,
            visible: layer.visible,
            blend: layer.blend,
            extent: layer.extent,
            center: *center,
            size: *size,
            rotation: *rotation,
            wrap: *wrap,
            channels: [*roughness, *metallic, *height],
            image: image.source.clone(),
        })
    }
}

pub(crate) fn decal(session: &texelith_core::Session, node: NodeId) -> Option<Decal> {
    Decal::read(session.layer_document()?.layers.layer(LayerId(node.0))?)
}

pub(super) fn has_layer_mask(session: &texelith_core::Session, node: NodeId) -> bool {
    session
        .layer_document()
        .and_then(|doc| doc.layers.layer(LayerId(node.0)))
        .is_some_and(|layer| layer.mask.is_some())
}

pub(crate) enum MaterialPropertiesSource {
    Photo(SourceDescriptor),
    Set(Box<SurfaceMaps<SourceDescriptor>>),
    Solid(SolidValues),
    Noise(texelith_core::NoiseSurface),
    Liquid(texelith_core::LiquidSurface),
}

impl MaterialPropertiesSource {
    pub(super) fn label(&self) -> &'static str {
        match self {
            Self::Photo(_) => "material-source-photo",
            Self::Set(maps) if maps.opacity.is_some() => "atlas-type",
            Self::Set(_) => "material-source-set",
            Self::Solid(_) => "material-source-solid",
            Self::Noise(_) => "material-source-noise",
            Self::Liquid(_) => "material-source-liquid",
        }
    }
}

pub(crate) struct MaterialLayer {
    pub blend: LayerBlend,
    pub placement: Placement,
    pub channels: LayerChannels,
    pub ordinal: u32,
    pub opacity: f32,
    pub visible: bool,
    pub height_blend: bool,
    pub offset: f32,
    pub softness: f32,
    pub height_scale: f32,
    pub cover_from_above: bool,
    pub wrap: f32,
    pub preserve_details: f32,
    pub blur_underlying: f32,
    pub frequency_radius: f32,
    pub frequency_low: f32,
    pub frequency_high: f32,
    pub source: MaterialPropertiesSource,
}

pub(crate) fn material_layer(
    session: &texelith_core::Session,
    node: NodeId,
) -> Option<MaterialLayer> {
    let layer = session.layer_document()?.layers.layer(LayerId(node.0))?;
    let LayerKind::Material {
        source,
        height_blend,
    } = &layer.kind
    else {
        return None;
    };
    let source = match source {
        SurfaceSource::Generated { photo, .. } => {
            MaterialPropertiesSource::Photo(photo.source.clone())
        }
        SurfaceSource::Imported(maps) => MaterialPropertiesSource::Set(Box::new(
            maps.try_map(|_, image| Ok::<_, std::convert::Infallible>(image.source.clone()))
                .unwrap(),
        )),
        SurfaceSource::Solid(values) => MaterialPropertiesSource::Solid(*values),
        SurfaceSource::Noise(v) => MaterialPropertiesSource::Noise(*v),
        SurfaceSource::Liquid(v) => MaterialPropertiesSource::Liquid(*v),
    };
    Some(MaterialLayer {
        blend: layer.blend,
        placement: layer.placement,
        channels: layer.channels,
        ordinal: layer.ordinal,
        opacity: layer.opacity,
        visible: layer.visible,
        height_blend: height_blend.enabled,
        offset: height_blend.offset,
        softness: height_blend.softness,
        height_scale: height_blend.scale,
        cover_from_above: height_blend.cover_from_above,
        wrap: height_blend.wrap,
        preserve_details: height_blend.preserve_details,
        blur_underlying: height_blend.blur_underlying,
        frequency_radius: height_blend.frequency_radius,
        frequency_low: height_blend.frequency_low,
        frequency_high: height_blend.frequency_high,
        source,
    })
}

impl Controls {
    pub(crate) fn selected_material_layer(&self) -> bool {
        let Some(node) = self.session.view_state().selected_layer else {
            return false;
        };
        material_layer(&self.session, node).is_some()
    }
}

pub(crate) fn decal_float_range(parameter: ParameterId) -> std::ops::RangeInclusive<f32> {
    let ParameterSchema::Float {
        min,
        max,
        min_exclusive,
        ..
    } = parameter.material_descriptor().value_schema
    else {
        unreachable!("decal numeric control requires a float parameter");
    };
    let min = if min_exclusive { min.next_up() } else { min };
    min..=max
}

#[cfg(test)]
pub(crate) fn paint_channels(session: &texelith_core::Session, node: NodeId) -> Option<[bool; 4]> {
    match LayerRow::read(session, node)? {
        LayerRow::Paint(row) => Some(row.painted_channels),
        _ => None,
    }
}

pub(crate) fn diameter_px(radius: f32, extent: Extent) -> u32 {
    let max = max_diameter_px(extent);
    (radius * max as f32).round().clamp(1., max as f32) as u32
}

pub(crate) fn radius_uv(diameter: u32, extent: Extent) -> f32 {
    diameter as f32 / max_diameter_px(extent) as f32
}

pub(crate) fn max_diameter_px(extent: Extent) -> u32 {
    2 * extent.width.max(extent.height)
}

impl Controls {
    pub(crate) fn paint_status(&self) -> Option<String> {
        let tool = self.active_paint_tool()?;
        let node = self.session.view_state().selected_layer?;
        let mut args = FluentArgs::new();
        if tool == PaintTool::Transform {
            if self.session.view_state().tiles.random_rotation {
                return Some(label("transform-random-rotation"));
            }
            args.set(
                "layer",
                self.display_layer_name(
                    node,
                    decal(&self.session, node)?.ordinal,
                    "decal-layer-name",
                ),
            );
            return Some(labels::format("transform-status", Some(&args)));
        }
        args.set(
            "layer",
            self.display_layer_name(
                node,
                paint_layer(&self.session, node)?.ordinal,
                "paint-layer-name",
            ),
        );
        if tool == PaintTool::Clone {
            let status = match self.inspectors.clone.mode {
                CloneMode::Clone => "cloning-status",
                CloneMode::Heal => "healing-status",
            };
            return Some(labels::format(status, Some(&args)));
        }
        if tool == PaintTool::Eraser {
            return Some(labels::format("erasing-status", Some(&args)));
        }
        let paint = self.inspectors.paint.values();
        let channels: Vec<_> = [
            (MapKind::Albedo, paint.color.is_some()),
            (MapKind::Roughness, paint.roughness.is_some()),
            (MapKind::Metallic, paint.metallic.is_some()),
            (MapKind::Height, paint.height.is_some()),
        ]
        .into_iter()
        .filter(|(_, enabled)| *enabled)
        .map(|(map, _)| material_ui::labels::text(material_ui::map_label(map)))
        .collect();
        args.set(
            "channels",
            if channels.is_empty() {
                label("no-paint-channels")
            } else {
                channels.join(" + ")
            },
        );
        Some(labels::format("painting-status", Some(&args)))
    }
}
