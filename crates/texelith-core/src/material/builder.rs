//! Builders for the stock material graphs created from a source image or a solid.

use super::{
    Boundary, InputEdge, InputPort, MATERIAL_GRAPH_SCHEMA_VERSION, MaskMode, MaterialGraphDto,
    MaterialNode, MaterialNodeParams, MaterialOutputs, NormalConvention, NormalFilter, OutputPort,
    OutputRef, SeamlessMethod, invalid,
};
use crate::{CoreError, Extent, Graph, InputInterpretation, MapKind, NodeId, SourceDescriptor};

/// Builds a new Repeat material. The RGBA8 photo and legacy scalar factories are
/// deliberately separate. Imported normals default to OpenGL and integrate via
/// their own HeightFromNormal branch; edit the DTO to specify DirectX explicitly.
/// Uses raw procedural defaults; the application import factory adds its photo preset.
pub fn material_from_source(source: SourceDescriptor) -> Result<Graph, CoreError> {
    material_from_source_with_defaults(source, false)
}

pub(super) fn edge(source: OutputRef) -> InputEdge {
    InputEdge {
        port: source.port.input_port().expect("factory semantic input"),
        source,
    }
}

struct MaterialBuilder {
    pub(super) first: NodeId,
    pub(super) nodes: Vec<MaterialNode>,
    pub(super) outputs: MaterialOutputs,
}

impl MaterialBuilder {
    pub(super) fn new(first: NodeId) -> Self {
        Self {
            first,
            nodes: Vec::new(),
            outputs: MaterialOutputs::new(),
        }
    }

    fn add(
        &mut self,
        params: MaterialNodeParams,
        inputs: Vec<InputEdge>,
        ports: &[OutputPort],
    ) -> OutputRef {
        let id = NodeId(self.first.0 + self.nodes.len() as u64);
        self.nodes.push(MaterialNode { id, inputs, params });
        for &port in ports {
            self.outputs
                .insert(port.map_kind(), OutputRef { node: id, port });
        }
        OutputRef {
            node: id,
            port: ports[0],
        }
    }
}

fn photo_height(
    builder: &mut MaterialBuilder,
    source: SourceDescriptor,
    photo_defaults: bool,
    seamless: bool,
) -> (OutputRef, OutputRef) {
    let color = builder.add(
        MaterialNodeParams::ColorSource(source),
        vec![],
        &[OutputPort::Albedo],
    );
    let albedo = builder.add(
        MaterialNodeParams::Seamless {
            method: SeamlessMethod::OffsetBlend { overlap: 0.25 },
            boundary: Boundary::Repeat,
        },
        vec![edge(color)],
        &[OutputPort::Albedo],
    );
    let albedo = if seamless {
        albedo
    } else {
        builder.outputs.insert(MapKind::Albedo, color);
        color
    };
    let height = builder.add(
        MaterialNodeParams::HeightFromAlbedo {
            // Suppress pixel grain, retaining the Gaussian shape bands.
            band_weights: if photo_defaults {
                vec![0.0, 0.5, 1.0]
            } else {
                vec![1.0]
            },
            coarse_weight: 1.0,
            remove_coarse: false,
            boundary: Boundary::Repeat,
        },
        vec![edge(albedo)],
        &[OutputPort::Height],
    );
    let height = if photo_defaults {
        builder.add(
            MaterialNodeParams::NormalizeHeight {},
            vec![edge(height)],
            &[OutputPort::Height],
        )
    } else {
        height
    };
    (albedo, height)
}

fn photo_surface(builder: &mut MaterialBuilder, albedo: OutputRef, photo_defaults: bool) {
    builder.add(
        MaterialNodeParams::Roughness {
            curve: if photo_defaults {
                vec![[0.0, 0.8], [0.25, 0.6], [1.0, 0.45]]
            } else {
                vec![[0.0, 0.0], [1.0, 1.0]]
            },
            base: if photo_defaults { 0.65 } else { 0.5 },
            invert: false,
        },
        vec![edge(albedo)],
        &[OutputPort::Roughness],
    );
    builder.add(
        MaterialNodeParams::Metallic {
            picked_color: [0.5; 3],
            radius: 0.25,
            threshold: 0.5,
            feather: 0.1,
            // With the defined absent-mask value of one, subtraction is
            // exactly zero for every photo. Metal must be explicitly enabled.
            mask_mode: if photo_defaults {
                MaskMode::Subtract
            } else {
                MaskMode::Replace
            },
        },
        vec![edge(albedo)],
        &[OutputPort::Metallic],
    );
}

/// The caller reserves six consecutive IDs for the generated photo branch.
pub(crate) fn layer_photo(
    first: NodeId,
    source: SourceDescriptor,
    seamless: bool,
) -> (Vec<MaterialNode>, Vec<InputEdge>) {
    let mut builder = MaterialBuilder::new(first);
    let (albedo, _) = photo_height(&mut builder, source, true, seamless);
    photo_surface(&mut builder, albedo, true);
    let inputs = crate::layers::CHANNELS
        .into_iter()
        .map(|port| InputEdge {
            port: InputPort::LayerChannel(port),
            source: builder.outputs[&port.map_kind()],
        })
        .collect();
    (builder.nodes, inputs)
}

pub(crate) fn normal_from_height(photo: bool) -> MaterialNodeParams {
    MaterialNodeParams::NormalFromHeight {
        // Derivatives are in UV units, so photo relief needs a small scale.
        strength: if photo { 0.015 } else { 1.0 },
        filter: NormalFilter::Sobel,
        scale_weights: if photo {
            vec![0.0, 0.0, 1.0]
        } else {
            vec![1.0]
        },
        boundary: Boundary::Repeat,
        convention: NormalConvention::OpenGl,
    }
}

pub(crate) fn horizon_ao() -> MaterialNodeParams {
    MaterialNodeParams::HorizonAo {
        directions: 8,
        steps: 8,
        radius_source_px: 32.0,
        bias: 0.01,
        boundary: Boundary::Repeat,
    }
}

pub(crate) fn curvature() -> MaterialNodeParams {
    MaterialNodeParams::Curvature {
        edge_scale: 1.0,
        cavity_scale: 1.0,
        boundary: Boundary::Repeat,
    }
}

pub(crate) fn material_from_solid(
    values: crate::SolidValues,
    extent: Extent,
) -> Result<Graph, CoreError> {
    mix_material(Some(values), extent)
}

pub(crate) fn mix_material(
    base: Option<crate::SolidValues>,
    extent: Extent,
) -> Result<Graph, CoreError> {
    let mut builder = MaterialBuilder::new(NodeId(1));
    let values = base.unwrap_or(crate::SolidValues {
        albedo: [0.24; 3],
        roughness: 0.7,
        metallic: 0.0,
        height: 0.5,
    });
    builder.add(
        MaterialNodeParams::SolidSource {
            values,
            extent,
            placeholder: base.is_none(),
        },
        vec![],
        &crate::layers::CHANNELS,
    );
    let height = builder.outputs[&MapKind::Height];
    let normal = builder.add(
        normal_from_height(true),
        vec![edge(height)],
        &[OutputPort::Normal],
    );
    builder.add(horizon_ao(), vec![edge(height)], &[OutputPort::Ao]);
    builder.add(
        curvature(),
        vec![edge(normal)],
        &[OutputPort::Curvature, OutputPort::Edge, OutputPort::Cavity],
    );
    Graph::try_from(MaterialGraphDto {
        schema_version: MATERIAL_GRAPH_SCHEMA_VERSION,
        graph: builder.nodes,
        selected_output: builder.outputs[&MapKind::Albedo],
        outputs: builder.outputs,
    })
}

fn material_from_source_with_defaults(
    source: SourceDescriptor,
    photo_defaults: bool,
) -> Result<Graph, CoreError> {
    source.extent.validate()?;
    let interpretation = source.interpretation;
    let mut builder = MaterialBuilder::new(NodeId(1));
    let (height, imported_normal, albedo) = match interpretation {
        InputInterpretation::SrgbPhoto => {
            let (albedo, height) = photo_height(&mut builder, source, photo_defaults, true);
            (height, None, Some(albedo))
        }
        InputInterpretation::LinearHeight => {
            let height = builder.add(
                MaterialNodeParams::HeightSource(source),
                vec![],
                &[OutputPort::Height],
            );
            let height = builder.add(
                MaterialNodeParams::Seamless {
                    method: SeamlessMethod::OffsetBlend { overlap: 0.25 },
                    boundary: Boundary::Repeat,
                },
                vec![edge(height)],
                &[OutputPort::Height],
            );
            (height, None, None)
        }
        InputInterpretation::LinearNormal => {
            let normal = builder.add(
                MaterialNodeParams::NormalSource {
                    source,
                    convention: NormalConvention::OpenGl,
                },
                vec![],
                &[OutputPort::Normal],
            );
            let height = builder.add(
                MaterialNodeParams::HeightFromNormal {
                    boundary: Boundary::Repeat,
                    v_cycles: 8,
                    pre_smooth: 3,
                    post_smooth: 3,
                    coarsest_iterations: 32,
                    relative_tolerance: 1e-3,
                    absolute_tolerance: 1e-6,
                },
                vec![edge(normal)],
                &[OutputPort::Height],
            );
            (height, Some(normal), None)
        }
    };
    // Factory materials read no detail channel (F-6): their final Normal and
    // AO are the derived (or imported) maps exactly. A typed normal import
    // keeps its normal as the final map; its height integrates that normal, so
    // the normal is not also a detail channel. An imported PBR set with its own
    // height (F-4a) can give its normal to the final `NormalFromHeight` on
    // `InputPort::DetailNormal` and its AO to `HorizonAo` on `DetailAo`.
    let normal = if let Some(normal) = imported_normal {
        normal
    } else {
        builder.add(
            normal_from_height(photo_defaults && albedo.is_some()),
            vec![edge(height)],
            &[OutputPort::Normal],
        )
    };
    builder.add(horizon_ao(), vec![edge(height)], &[OutputPort::Ao]);
    builder.add(
        curvature(),
        vec![edge(normal)],
        &[OutputPort::Curvature, OutputPort::Edge, OutputPort::Cavity],
    );
    if let Some(albedo) = albedo {
        photo_surface(&mut builder, albedo, photo_defaults);
    }
    Graph::try_from(MaterialGraphDto {
        schema_version: MATERIAL_GRAPH_SCHEMA_VERSION,
        graph: builder.nodes,
        outputs: builder.outputs,
        selected_output: normal,
    })
}

/// Application import factory with a photo preset and editable mask. Typed height
/// and normal imports retain their original ranges and procedural defaults.
pub fn demo_material_from_source(source: SourceDescriptor) -> Result<Graph, CoreError> {
    let extent = source.extent;
    let mut dto = MaterialGraphDto::from(material_from_source_with_defaults(source, true)?);
    // Levels clamps even at (0, 1, 1). New materials must retain signed/HDR
    // height, including mean-zero normal integration, until remapping is requested.
    // Photo-derived height already has its explicit NormalizeHeight stage.
    let id = NodeId(dto.graph.len() as u64 + 1);
    dto.graph.push(MaterialNode {
        id,
        params: MaterialNodeParams::PaintMask {
            boundary: Boundary::Repeat,
            extent,
            stroke_digest: [0; 32],
            strokes: vec![],
        },
        inputs: vec![],
    });
    dto.outputs.insert(
        MapKind::Mask,
        OutputRef {
            node: id,
            port: OutputPort::Mask,
        },
    );
    Graph::try_from(dto)
}

/// Rewire optional mask links and the seamless stage atomically, retaining node edits.
pub fn configure_material(
    graph: &Graph,
    seamless: bool,
    painted_mask: bool,
) -> Result<Graph, CoreError> {
    if !graph.is_material() {
        return Err(invalid("material configuration requires a material graph"));
    }
    let document = crate::MaterialDocument::from_graph(graph).expect("material graph");
    let document = crate::document::configure(&document, seamless, painted_mask)?;
    Graph::try_from(document.compile()?)
}

/// Discover the demo's optional seam stage and painted-mask connections.
pub fn material_options(graph: &Graph) -> (bool, bool) {
    let is_seam = |id| {
        graph
            .material_node(id)
            .is_some_and(|node| matches!(node.params, MaterialNodeParams::Seamless { .. }))
    };
    let seamless = graph
        .material_outputs()
        .is_some_and(|outputs| outputs.values().any(|output| is_seam(output.node)))
        || graph
            .material_nodes()
            .iter()
            .any(|node| node.inputs.iter().any(|edge| is_seam(edge.source.node)));
    let painted_mask = graph.material_nodes().iter().any(|node| {
        matches!(
            node.params,
            MaterialNodeParams::Roughness { .. } | MaterialNodeParams::Metallic { .. }
        ) && node.inputs.iter().any(|edge| edge.port == InputPort::Mask)
    });
    (seamless, painted_mask)
}
