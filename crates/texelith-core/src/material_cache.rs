//! Explicit cache schema 2. Field order and tags are fixed by the canonical
//! encoder and golden-byte tests; schema 1 remains in `cache`.

use crate::cache::{extent_bytes, float_bytes, u32_bytes};
use crate::{
    Boundary, CacheKey, CacheRevisions, CoreError, Extent, InputInterpretation, InputPort,
    LayerBlend, MapFormat, MaskMode, MaterialNode, MaterialNodeParams, NormalConvention,
    NormalFilter, OutputPort, SeamlessBase, SeamlessMethod, SourceDescriptor,
};

pub fn material_node_cache_key(
    node: &MaterialNode,
    output: OutputPort,
    inputs: &[CacheKey],
    extent: Extent,
    source_extent: Extent,
    revisions: CacheRevisions,
) -> Result<CacheKey, CoreError> {
    validate_inputs(node, output, inputs, extent, source_extent)?;
    if let MaterialNodeParams::GroupLayer {
        opacity, visible, ..
    } = node.params
        && let Some(i) = node
            .inputs
            .iter()
            .position(|e| Some(e.port) == output.stack_input())
    {
        let result = node
            .inputs
            .iter()
            .position(|e| e.port == InputPort::LayerChannel(output));
        if !visible || opacity == 0.0 || result.is_some_and(|j| inputs[i] == inputs[j]) {
            return Ok(inputs[i]);
        }
    }
    if let MaterialNodeParams::GroupLayer {
        visible: true,
        opacity: 1.0,
        blend,
        ..
    } = node.params
        && !group_blends(blend, output)
        && !node
            .inputs
            .iter()
            .any(|e| matches!(e.port, InputPort::Mask | InputPort::Clip))
        && let Some(i) = node
            .inputs
            .iter()
            .position(|e| e.port == InputPort::LayerChannel(output))
    {
        return Ok(inputs[i]);
    }
    if node.detail_passthrough(output) {
        return Ok(inputs[channel_index(node, output)]);
    }
    if let MaterialNodeParams::PaintLayer {
        visible,
        opacity,
        strokes,
        ..
    } = &node.params
        && output != OutputPort::BlendMask
        && (!visible
            || *opacity == 0.0
            || !strokes
                .iter()
                .any(|s| s.clone.is_some() || s.paint.channel(output).is_some()))
    {
        return Ok(inputs[channel_index(node, output)]);
    }
    if let MaterialNodeParams::MaterialLayer {
        visible,
        opacity,
        full_coverage,
        channels,
        ..
    } = &node.params
        && (!visible || (!full_coverage && *opacity == 0.0) || !channels.contributes(output))
        && node
            .inputs
            .iter()
            .any(|e| Some(e.port) == output.stack_input())
    {
        return Ok(inputs[channel_index(node, output)]);
    }
    if let MaterialNodeParams::DecalLayer {
        visible,
        opacity,
        roughness,
        metallic,
        height,
        ..
    } = &node.params
    {
        let value = decal_value(output, *roughness, *metallic, *height);
        if output != OutputPort::BlendMask
            && (!visible || *opacity == 0.0 || (output != OutputPort::Albedo && value.is_none()))
        {
            return Ok(inputs[channel_index(node, output)]);
        }
    }
    let bytes = encode(node, output, inputs, extent, source_extent, revisions);
    Ok(CacheKey(*blake3::hash(&bytes).as_bytes()))
}

/// Encodes finite canonical parameters, ordered port/key pairs, source and
/// evaluation extents, and explicit revisions. Node IDs and view state are absent.
/// Callers supply parent content keys in the same order as `node.inputs`.
pub fn canonical_material_node_bytes(
    node: &MaterialNode,
    output: OutputPort,
    inputs: &[CacheKey],
    extent: Extent,
    source_extent: Extent,
    revisions: CacheRevisions,
) -> Result<Vec<u8>, CoreError> {
    validate_inputs(node, output, inputs, extent, source_extent)?;
    Ok(encode(
        node,
        output,
        inputs,
        extent,
        source_extent,
        revisions,
    ))
}

fn validate_inputs(
    node: &MaterialNode,
    output: OutputPort,
    inputs: &[CacheKey],
    extent: Extent,
    source_extent: Extent,
) -> Result<(), CoreError> {
    node.validate()?;
    extent.validate()?;
    source_extent.validate()?;
    if !node.has_output(output) {
        return Err(CoreError::InvalidMaterial("invalid cache output port"));
    }
    if inputs.len() != node.inputs.len() {
        return Err(CoreError::InvalidInputKeyCount {
            expected: node.inputs.len(),
            actual: inputs.len(),
        });
    }
    Ok(())
}

fn decal_value(
    output: OutputPort,
    roughness: Option<f32>,
    metallic: Option<f32>,
    height: Option<f32>,
) -> Option<f32> {
    match output {
        OutputPort::Roughness => roughness,
        OutputPort::Metallic => metallic,
        OutputPort::Height => height,
        _ => None,
    }
}

/// Whether a group composites `output` with a non-Normal mode, reading its
/// children's coverage to recover the group's own colour.
pub fn group_blends(blend: LayerBlend, output: OutputPort) -> bool {
    output == OutputPort::Albedo && blend != LayerBlend::Normal
}

/// The blend operation tag a material layer uses for `output`. The mix base
/// always covers with Normal.
pub fn material_layer_blend_tag(params: &MaterialNodeParams, output: OutputPort) -> u8 {
    match params {
        MaterialNodeParams::MaterialLayer {
            full_coverage: false,
            blend,
            channels,
            ..
        } => channels.blend_tag(*blend, output),
        _ => 0,
    }
}

fn channel_index(node: &MaterialNode, output: OutputPort) -> usize {
    node.inputs
        .iter()
        .position(|e| Some(e.port) == output.stack_input())
        .expect("validated layer channel")
}

fn encode(
    node: &MaterialNode,
    output: OutputPort,
    inputs: &[CacheKey],
    extent: Extent,
    source_extent: Extent,
    revisions: CacheRevisions,
) -> Vec<u8> {
    let mut bytes = Vec::with_capacity(256);
    bytes.extend_from_slice(b"texelith.node-cache\0");
    u32_bytes(&mut bytes, 2);
    u32_bytes(&mut bytes, revisions.algorithm);
    u32_bytes(&mut bytes, revisions.color_policy);
    bytes.push(node_tag(&node.params));
    bytes.push(output_tag(output));
    if let Some(i) = node.inputs.iter().position(|e| e.port == InputPort::Clip) {
        bytes.extend_from_slice(b"clip-v1");
        bytes.extend_from_slice(&inputs[i].0);
    }
    if let MaterialNodeParams::GroupLayer {
        visible,
        opacity,
        blend,
        ..
    } = node.params
    {
        bytes.push(u8::from(visible));
        float_bytes(&mut bytes, opacity);
        // Normal keeps the original group bytes.
        let blends = group_blends(blend, output);
        if blends {
            bytes.extend_from_slice(b"group-blend-v1");
            bytes.push(blend.tag());
        }
        for (edge, key) in node.inputs.iter().zip(inputs) {
            let relevant = match edge.port {
                InputPort::Mask => true,
                InputPort::ChildCoverage(_) => {
                    (output == OutputPort::BlendMask || blends) && visible && opacity > 0.0
                }
                InputPort::LayerChannel(p) => p == output,
                port => Some(port) == output.stack_input(),
            };
            if relevant {
                bytes.push(match edge.port {
                    InputPort::Mask => 1,
                    InputPort::ChildCoverage(_) => 2,
                    InputPort::LayerChannel(_) => 3,
                    _ => 4,
                });
                bytes.extend_from_slice(&key.0);
            }
        }
        extent_bytes(&mut bytes, extent);
        extent_bytes(&mut bytes, source_extent);
        return bytes;
    }
    bytes.push(match output.map_kind().format() {
        MapFormat::R32Float => 0,
        MapFormat::Rgba16Float => 1,
    });
    if let MaterialNodeParams::PaintLayer {
        boundary: mode,
        extent: layer_extent,
        opacity,
        blend,
        strokes,
        visible,
        stroke_digest,
        ..
    } = &node.params
    {
        if output == OutputPort::BlendMask {
            bytes.push(u8::from(*visible));
            bytes.extend_from_slice(stroke_digest);
            boundary(&mut bytes, *mode);
            float_bytes(&mut bytes, *opacity);
            for port in crate::layers::CHANNELS {
                bytes.push(u8::from(node.has_output(port)));
            }
            extent_bytes(&mut bytes, *layer_extent);
            extent_bytes(&mut bytes, extent);
            extent_bytes(&mut bytes, source_extent);
            return bytes;
        }
        boundary(&mut bytes, *mode);
        extent_bytes(&mut bytes, *layer_extent);
        float_bytes(&mut bytes, *opacity);
        let mut geometry = blake3::Hasher::new();
        for stroke in strokes {
            if let Some(source) = stroke.clone {
                crate::stroke::hash_geometry(&mut geometry, &stroke.stroke);
                geometry.update(&(u32::MAX - 1).to_le_bytes());
                source.hash(&mut geometry);
            } else if stroke.erase {
                crate::stroke::hash_geometry(&mut geometry, &stroke.stroke);
                // This bit pattern cannot be a validated paint value.
                geometry.update(&u32::MAX.to_le_bytes());
            } else if let Some(values) = stroke.paint.channel(output) {
                crate::stroke::hash_geometry(&mut geometry, &stroke.stroke);
                if output == OutputPort::Height && !stroke.paint.height_mode.is_set() {
                    geometry.update(&(u32::MAX - 2).to_le_bytes());
                    geometry.update(&[stroke.paint.height_mode.tag()]);
                }
                for value in values {
                    let bits = if *value == 0.0 { 0 } else { value.to_bits() };
                    geometry.update(&bits.to_le_bytes());
                }
            }
        }
        bytes.extend_from_slice(geometry.finalize().as_bytes());
        bytes.extend_from_slice(&inputs[channel_index(node, output)].0);
        extent_bytes(&mut bytes, extent);
        extent_bytes(&mut bytes, source_extent);
        // Normal retains the original schema-2 bytes.
        if *blend != LayerBlend::Normal {
            bytes.push(blend.tag());
        }
        return bytes;
    }
    if let MaterialNodeParams::DecalLayer {
        extent: tile,
        center,
        size,
        rotation,
        wrap,
        visible,
        opacity,
        blend,
        roughness,
        metallic,
        height,
        ..
    } = &node.params
    {
        if output != OutputPort::BlendMask {
            bytes.extend_from_slice(&inputs[channel_index(node, output)].0);
        }
        for (edge, key) in node.inputs.iter().zip(inputs) {
            if matches!(edge.port, InputPort::DecalImage | InputPort::Mask) {
                bytes.extend_from_slice(&key.0);
            }
        }
        extent_bytes(&mut bytes, *tile);
        floats(&mut bytes, center);
        floats(&mut bytes, size);
        float_bytes(&mut bytes, crate::material::normalized_rotation(*rotation));
        bytes.extend([u8::from(*wrap), u8::from(*visible)]);
        float_bytes(&mut bytes, *opacity);
        bytes.push(blend.tag());
        if let Some(value) = decal_value(output, *roughness, *metallic, *height) {
            float_bytes(&mut bytes, value);
        }
        extent_bytes(&mut bytes, extent);
        extent_bytes(&mut bytes, source_extent);
        return bytes;
    }
    if let MaterialNodeParams::MaterialLayer {
        extent: tile,
        height_blend,
        offset,
        softness,
        cover_from_above,
        height_scale,
        wrap,
        preserve_details,
        blur_underlying,
        frequency_radius,
        frequency_low,
        frequency_high,
        surface,
        placement,
        box_maps,
        channels,
        opacity,
        visible,
        full_coverage,
        ..
    } = &node.params
    {
        let height_blend = *height_blend && !full_coverage;
        if *full_coverage {
            bytes.extend_from_slice(b"mix-base-v1");
        }
        bytes.extend([u8::from(*visible), u8::from(height_blend)]);
        if !channels.contributes(output) {
            // A first detail writer may have no lower texture to alias.
            bytes.extend_from_slice(b"neutral-channel");
        }
        let liquid = matches!(surface, crate::SurfaceBinding::Liquid(_));
        if (height_blend || liquid || output == OutputPort::Height)
            && channels.height_contrast != 1.
        {
            bytes.extend_from_slice(b"height-contrast");
            float_bytes(&mut bytes, channels.height_contrast);
        }
        if channels.reads_below(output) {
            bytes.extend_from_slice(b"from-below-v1");
        }
        match output {
            OutputPort::Albedo if channels.albedo != Default::default() => {
                let a = channels.albedo;
                bytes.extend_from_slice(b"adjust-albedo");
                floats(&mut bytes, &a.tint);
                floats(&mut bytes, &[a.brightness, a.contrast, a.saturation, a.hue]);
            }
            OutputPort::Roughness
                if channels.roughness != [0., 1.] || channels.invert_roughness =>
            {
                bytes.extend_from_slice(b"adjust-roughness");
                floats(&mut bytes, &channels.roughness);
                bytes.push(u8::from(channels.invert_roughness));
            }
            OutputPort::Metallic if channels.metallic != [0., 1.] => {
                bytes.extend_from_slice(b"adjust-metallic");
                floats(&mut bytes, &channels.metallic);
            }
            OutputPort::Normal if channels.normal_strength != 1. => {
                bytes.extend_from_slice(b"adjust-normal");
                float_bytes(&mut bytes, channels.normal_strength);
            }
            OutputPort::Ao if channels.ao_strength != 1. => {
                bytes.extend_from_slice(b"adjust-ao");
                float_bytes(&mut bytes, channels.ao_strength);
            }
            _ => {}
        }
        if placement.resamples(*surface) {
            bytes.extend_from_slice(b"placement-v1");
            bytes.push(u8::from(placement.mode == crate::PlacementMode::Freeform));
            floats(&mut bytes, &placement.scale);
            floats(&mut bytes, &placement.offset);
            float_bytes(&mut bytes, placement.rotation);
        }
        if let crate::PlacementMode::Strip(strip) = placement.mode {
            bytes.extend_from_slice(b"strip-v1");
            for value in [strip.top, strip.height] {
                bytes.extend_from_slice(&value.to_le_bytes());
            }
            for edge in [strip.upper, strip.lower] {
                bytes.push(edge.profile.shader_tag() as u8);
                bytes.extend_from_slice(&edge.width.to_le_bytes());
                float_bytes(&mut bytes, edge.depth);
            }
        }
        if let Some(key) = box_maps
            && let crate::Projection::Box {
                scale,
                rotation,
                seam_softness,
            } = placement.projection
        {
            // v2: the soft triplanar weights changed; the hard box (softness 0)
            // renders as before and keeps its v1 key.
            bytes.extend_from_slice(if seam_softness > 0.0 {
                b"box-projection-v2"
            } else {
                b"box-projection-v1"
            });
            key.encode(&mut bytes);
            floats(&mut bytes, &[scale, seam_softness]);
            floats(&mut bytes, &rotation);
        }
        float_bytes(&mut bytes, if *full_coverage { 1.0 } else { *opacity });
        // Blend modes (B-2). Normal adds nothing, so existing keys are unchanged.
        let mode = material_layer_blend_tag(&node.params, output);
        if mode != 0 {
            bytes.extend_from_slice(b"blend-mode-v1");
            bytes.push(mode);
        }
        if height_blend {
            float_bytes(&mut bytes, *offset);
            float_bytes(&mut bytes, *softness);
            bytes.push(u8::from(*cover_from_above));
            if *blur_underlying > 0.0 {
                bytes.extend_from_slice(b"blur-underlying");
                float_bytes(&mut bytes, *blur_underlying);
            }
        }
        if !liquid
            && (height_blend || output == OutputPort::Height)
            && (*frequency_low != 1.0 || (*frequency_radius > 0.0 && *frequency_high != 1.0))
        {
            bytes.extend_from_slice(b"height-frequency");
            floats(
                &mut bytes,
                &[*frequency_radius, *frequency_low, *frequency_high],
            );
        }
        if height_blend || output == OutputPort::Height {
            float_bytes(&mut bytes, if *full_coverage { 1.0 } else { *height_scale });
        }
        // Wrap and Preserve details only reshape the height output; the blend
        // weight and every other channel are independent of them. At their
        // zero defaults nothing is added, so existing keys are unchanged.
        if !full_coverage
            && output == OutputPort::Height
            && (*wrap != 0.0 || *preserve_details != 0.0)
        {
            bytes.extend_from_slice(b"height-relief-v1");
            float_bytes(&mut bytes, *wrap);
            float_bytes(&mut bytes, *preserve_details);
        }
        // Preserve the original encoding for generated materials. Imported
        // inputs are sparse, so identify their roles as well as their keys.
        if !surface.is_generated() {
            bytes.extend_from_slice(b"surface-v1");
            if !channels.opacity_enabled
                && node
                    .inputs
                    .iter()
                    .any(|edge| edge.port == InputPort::LayerChannel(OutputPort::Mask))
            {
                bytes.extend_from_slice(b"atlas-opacity-off");
            }
            match surface {
                crate::SurfaceBinding::Imported {
                    region: Some(region),
                    ..
                } => {
                    bytes.extend_from_slice(b"atlas-region");
                    floats(&mut bytes, region);
                }
                crate::SurfaceBinding::Noise(v) => {
                    bytes.extend_from_slice(b"noise-v1");
                    bytes.push(v.kind as u8);
                    for n in [v.scale, v.octaves, v.seed] {
                        bytes.extend_from_slice(&n.to_le_bytes());
                    }
                    floats(&mut bytes, &v.colour_a);
                    floats(&mut bytes, &v.colour_b);
                    floats(
                        &mut bytes,
                        &[
                            v.contrast,
                            v.roughness_a,
                            v.roughness_b,
                            v.metallic_a,
                            v.metallic_b,
                            v.height_amount,
                        ],
                    );
                }
                crate::SurfaceBinding::Liquid(v) => {
                    bytes.extend_from_slice(b"liquid-v1");
                    floats(&mut bytes, &v.colour);
                    floats(
                        &mut bytes,
                        &[v.level, v.edge_softness, v.depth_darkening, v.roughness],
                    );
                }
                crate::SurfaceBinding::Solid(v) => {
                    floats(&mut bytes, &v.albedo);
                    floats(&mut bytes, &[v.roughness, v.metallic, v.height]);
                }
                _ => {}
            }
        }
        if let Some(i) = node
            .inputs
            .iter()
            .position(|e| Some(e.port) == output.stack_input())
        {
            bytes.extend_from_slice(&inputs[i].0);
        }
        if (height_blend || liquid) && output != OutputPort::Height {
            bytes.extend_from_slice(&inputs[channel_index(node, OutputPort::Height)].0);
        }
        let reads_channel = |port: OutputPort| {
            if port == OutputPort::Mask {
                return channels.opacity_enabled;
            }
            if output == OutputPort::BlendMask {
                // A baked group contributes original coverage in addition to its blend weight.
                !full_coverage
                    && (port == OutputPort::BlendMask
                        || (height_blend && port == OutputPort::Height))
            } else {
                port != OutputPort::BlendMask && (height_blend || port == output)
            }
        };
        for (edge, key) in node.inputs.iter().zip(inputs) {
            if (!full_coverage && edge.port == InputPort::Mask)
                || matches!(edge.port, InputPort::LayerChannel(port) if reads_channel(port))
            {
                if !surface.is_generated() {
                    bytes.push(match edge.port {
                        InputPort::LayerChannel(p) => output_tag(p),
                        _ => 255,
                    });
                }
                bytes.extend_from_slice(&key.0);
            }
        }
        extent_bytes(&mut bytes, *tile);
        extent_bytes(&mut bytes, extent);
        extent_bytes(&mut bytes, source_extent);
        return bytes;
    }
    parameters(&mut bytes, &node.params, output);
    u32_bytes(&mut bytes, inputs.len() as u32);
    for (edge, key) in node.inputs.iter().zip(inputs) {
        bytes.push(match edge.port {
            InputPort::Color => 0,
            InputPort::Height => 1,
            InputPort::Normal => 2,
            InputPort::Mask => 3,
            InputPort::Roughness => 4,
            InputPort::Metallic => 5,
            InputPort::DecalImage => 6,
            // Only a graph with a detail channel has these edges; without one
            // the final Normal/AO bytes are exactly those of schema 2.
            InputPort::DetailNormal => 7,
            InputPort::DetailAo => 8,
            InputPort::MaskField => 9,
            InputPort::LayerChannel(_) | InputPort::Clip | InputPort::ChildCoverage(_) => {
                unreachable!("layers encode channels above")
            }
        });
        bytes.push(output_tag(edge.source.port));
        bytes.extend_from_slice(&key.0);
    }
    extent_bytes(&mut bytes, extent);
    extent_bytes(&mut bytes, source_extent);
    bytes
}

fn node_tag(params: &MaterialNodeParams) -> u8 {
    match params {
        MaterialNodeParams::LegacySource(_) => 0,
        MaterialNodeParams::ColorSource(_) => 1,
        MaterialNodeParams::HeightSource(_) => 2,
        MaterialNodeParams::NormalSource { .. } => 3,
        MaterialNodeParams::HeightFromAlbedo { .. } => 4,
        MaterialNodeParams::NormalFromHeight { .. } => 5,
        MaterialNodeParams::HeightFromNormal { .. } => 6,
        MaterialNodeParams::HorizonAo { .. } => 7,
        MaterialNodeParams::Curvature { .. } => 8,
        MaterialNodeParams::Roughness { .. } => 9,
        MaterialNodeParams::Metallic { .. } => 10,
        MaterialNodeParams::PaintMask { .. } => 11,
        MaterialNodeParams::Levels { .. } => 12,
        MaterialNodeParams::Blur { .. } => 13,
        MaterialNodeParams::Seamless { .. } => 14,
        MaterialNodeParams::NormalizeHeight {} => 15,
        MaterialNodeParams::PaintLayer { .. } => 16,
        MaterialNodeParams::DecalLayer { .. } => 17,
        MaterialNodeParams::MaterialLayer { .. } => 18,
        MaterialNodeParams::SmartMask { .. } => 19,
        MaterialNodeParams::ScalarSource { .. } => 20,
        MaterialNodeParams::MaskStage { .. } => 21,
        MaterialNodeParams::GroupLayer { .. } => 22,
        MaterialNodeParams::SolidSource { .. } => 23,
        MaterialNodeParams::BalancedColorSource { .. } => 24,
    }
}

fn output_tag(output: OutputPort) -> u8 {
    match output {
        OutputPort::Albedo => 0,
        OutputPort::Height => 1,
        OutputPort::Normal => 2,
        OutputPort::Ao => 3,
        OutputPort::Curvature => 4,
        OutputPort::Edge => 5,
        OutputPort::Cavity => 6,
        OutputPort::Roughness => 7,
        OutputPort::Metallic => 8,
        OutputPort::Mask => 9,
        OutputPort::BlendMask => 10,
    }
}

fn boundary(bytes: &mut Vec<u8>, value: Boundary) {
    bytes.push(match value {
        Boundary::Clamp => 0,
        Boundary::Repeat => 1,
    });
}

fn convention(bytes: &mut Vec<u8>, value: NormalConvention) {
    bytes.push(match value {
        NormalConvention::OpenGl => 0,
        NormalConvention::DirectX => 1,
    });
}

fn floats(bytes: &mut Vec<u8>, values: &[f32]) {
    for value in values {
        float_bytes(bytes, *value);
    }
}

fn float_vector(bytes: &mut Vec<u8>, values: &[f32]) {
    u32_bytes(bytes, values.len() as u32);
    floats(bytes, values);
}

fn source(bytes: &mut Vec<u8>, value: &SourceDescriptor) {
    bytes.extend_from_slice(&value.content_hash);
    extent_bytes(bytes, value.extent);
    bytes.push(match value.interpretation {
        InputInterpretation::SrgbPhoto => 0,
        InputInterpretation::LinearHeight => 1,
        InputInterpretation::LinearNormal => 2,
    });
}

fn base(bytes: &mut Vec<u8>, value: &SeamlessBase) {
    match value {
        SeamlessBase::OffsetBlend { overlap } => {
            bytes.push(0);
            float_bytes(bytes, *overlap);
        }
        SeamlessBase::Splat {
            seed,
            grid,
            overlap,
        } => {
            bytes.push(1);
            u32_bytes(bytes, *seed);
            u32_bytes(bytes, *grid);
            float_bytes(bytes, *overlap);
        }
    }
}

fn seamless(bytes: &mut Vec<u8>, value: &SeamlessMethod) {
    match value {
        SeamlessMethod::OffsetBlend { overlap } => {
            base(bytes, &SeamlessBase::OffsetBlend { overlap: *overlap })
        }
        SeamlessMethod::Splat {
            seed,
            grid,
            overlap,
        } => base(
            bytes,
            &SeamlessBase::Splat {
                seed: *seed,
                grid: *grid,
                overlap: *overlap,
            },
        ),
        SeamlessMethod::Histogram {
            base: inner,
            strength,
        } => {
            bytes.push(2);
            base(bytes, inner);
            float_bytes(bytes, *strength);
        }
    }
}

fn parameters(bytes: &mut Vec<u8>, params: &MaterialNodeParams, output: OutputPort) {
    match params {
        MaterialNodeParams::MaskStage { kernel, .. } => {
            use crate::{MaskComponent as C, MaskKernel as K, MaskModifier as M};
            match *kernel {
                K::Mesh { ref source, maps } => {
                    bytes.push(18);
                    maps.encode(bytes);
                    mesh_component_bytes(bytes, source);
                }
                K::Generate(ref source) if source.is_mesh_component() => {
                    mesh_component_bytes(bytes, source)
                }
                K::Generate(C::Height) => bytes.push(0),
                K::Generate(C::Solid { value }) => {
                    bytes.push(1);
                    float_bytes(bytes, value);
                }
                K::Generate(C::Curvature { mode, detail }) => {
                    bytes.extend([2, mode as u8]);
                    float_bytes(bytes, detail);
                }
                K::Generate(C::AmbientOcclusion { detail }) => {
                    bytes.push(3);
                    float_bytes(bytes, detail);
                }
                K::Generate(C::Noise {
                    kind,
                    scale,
                    octaves,
                    seed,
                }) => {
                    bytes.extend([4, kind as u8]);
                    for value in [scale, octaves, seed] {
                        u32_bytes(bytes, value);
                    }
                }
                // The strokes are keyed by the PaintMask input; only the
                // white start inverts the stage.
                K::Generate(C::Paint { white }) => bytes.extend([10, u8::from(white)]),
                K::Generate(C::TextureMap {
                    channel,
                    tiling,
                    offset,
                    ..
                }) => {
                    bytes.extend([11, channel as u8]);
                    u32_bytes(bytes, tiling);
                    floats(bytes, &offset);
                }
                K::Generate(C::Layer { channel, .. }) => bytes.extend([12, channel as u8]),
                K::Generate(C::BaseMap { channel, .. }) => bytes.extend([24, channel as u8]),
                K::Generate(C::Pattern {
                    kind,
                    scale,
                    angle,
                    width,
                    softness,
                    offset_x,
                    offset_y,
                    seed,
                }) => {
                    bytes.extend([25, kind as u8]);
                    u32_bytes(bytes, scale);
                    u32_bytes(bytes, seed);
                    floats(bytes, &[angle, width, softness, offset_x, offset_y]);
                }
                K::Normalize => bytes.push(26),
                K::Generate(C::PositionGradient {
                    angle,
                    offset,
                    softness,
                    mirror,
                }) => {
                    bytes.extend([14, u8::from(mirror)]);
                    floats(bytes, &[angle, offset, softness]);
                }
                K::Generate(C::NormalDirection {
                    angle,
                    tilt,
                    softness,
                }) => {
                    bytes.push(15);
                    floats(bytes, &[angle, tilt, softness]);
                }
                K::Combine { op, opacity } => {
                    bytes.extend([5, op as u8]);
                    float_bytes(bytes, opacity);
                }
                K::Modify(M::Levels { low, high }) => {
                    bytes.push(6);
                    floats(bytes, &[low, high]);
                }
                K::Modify(M::Invert) => bytes.push(7),
                K::Modify(M::Projection {
                    scale,
                    offset,
                    rotation,
                }) => {
                    bytes.push(13);
                    floats(bytes, &scale);
                    floats(bytes, &offset);
                    float_bytes(bytes, rotation);
                }
                K::Modify(M::Blur { radius_px }) => {
                    bytes.push(8);
                    float_bytes(bytes, radius_px);
                }
                K::Modify(M::Clamp { min, max }) => {
                    bytes.push(9);
                    floats(bytes, &[min, max]);
                }
                K::Modify(M::GradientRemap { ref stops }) => {
                    bytes.extend([16, stops.len() as u8]);
                    for stop in stops {
                        floats(bytes, &[stop.position, stop.value]);
                    }
                }
                K::Modify(M::Distort {
                    strength,
                    scale,
                    seed,
                    kind,
                }) => {
                    bytes.extend([17, kind as u8]);
                    float_bytes(bytes, strength);
                    u32_bytes(bytes, scale);
                    u32_bytes(bytes, seed);
                }
                K::Modify(M::Normalize) => unreachable!("validated: normalize is its own stage"),
                K::Generate(_) => unreachable!("all mask components are encoded"),
            }
        }
        MaterialNodeParams::SmartMask {
            source,
            detail,
            invert,
            low,
            high,
            breakup,
            noise_scale,
            seed,
            ..
        } => {
            use crate::MaskSource;
            bytes.push(match source {
                MaskSource::Edges => 0,
                MaskSource::Cavities => 1,
                MaskSource::AmbientOcclusion => 2,
                MaskSource::Height => 3,
                MaskSource::Noise => 4,
            });
            bytes.push(u8::from(*invert));
            let (low, high) = if params.bypass_mask_levels() {
                (0.0, 0.0)
            } else {
                (*low, *high)
            };
            // (0, 0) lies outside the valid Levels interval.
            floats(bytes, &[low, high, *breakup, *detail]);
            let samples_noise = *breakup > 0.0 || *source == MaskSource::Noise;
            u32_bytes(bytes, if samples_noise { *noise_scale } else { 8 });
            u32_bytes(bytes, if samples_noise { *seed } else { 1 });
        }
        MaterialNodeParams::GroupLayer { .. }
        | MaterialNodeParams::PaintLayer { .. }
        | MaterialNodeParams::DecalLayer { .. }
        | MaterialNodeParams::MaterialLayer { .. } => {
            unreachable!("layer parameters are per output")
        }
        MaterialNodeParams::SolidSource { values, .. } => match output {
            OutputPort::Albedo => values.albedo.iter().for_each(|v| float_bytes(bytes, *v)),
            OutputPort::Height => float_bytes(bytes, values.height),
            OutputPort::Roughness => float_bytes(bytes, values.roughness),
            OutputPort::Metallic => float_bytes(bytes, values.metallic),
            _ => unreachable!("validated solid output"),
        },
        MaterialNodeParams::NormalizeHeight {} => {}
        MaterialNodeParams::LegacySource(value)
        | MaterialNodeParams::ColorSource(value)
        | MaterialNodeParams::HeightSource(value) => source(bytes, value),
        MaterialNodeParams::BalancedColorSource {
            source: value,
            gain,
        } => {
            source(bytes, value);
            gain.iter().for_each(|v| float_bytes(bytes, *v));
        }
        MaterialNodeParams::ScalarSource {
            source: value,
            channel,
        } => {
            source(bytes, value);
            bytes.push(output_tag(*channel));
        }
        MaterialNodeParams::NormalSource {
            source: value,
            convention: normal_convention,
        } => {
            source(bytes, value);
            convention(bytes, *normal_convention);
        }
        MaterialNodeParams::HeightFromAlbedo {
            band_weights,
            coarse_weight,
            remove_coarse,
            boundary: mode,
        } => {
            float_vector(bytes, band_weights);
            float_bytes(bytes, *coarse_weight);
            bytes.push(u8::from(*remove_coarse));
            boundary(bytes, *mode);
        }
        MaterialNodeParams::NormalFromHeight {
            strength,
            filter,
            scale_weights,
            boundary: mode,
            convention: normal_convention,
        } => {
            float_bytes(bytes, *strength);
            bytes.push(match filter {
                NormalFilter::Central => 0,
                NormalFilter::Sobel => 1,
                NormalFilter::Scharr => 2,
            });
            float_vector(bytes, scale_weights);
            boundary(bytes, *mode);
            convention(bytes, *normal_convention);
        }
        MaterialNodeParams::HeightFromNormal {
            boundary: mode,
            v_cycles,
            pre_smooth,
            post_smooth,
            coarsest_iterations,
            relative_tolerance,
            absolute_tolerance,
        } => {
            boundary(bytes, *mode);
            for count in [*v_cycles, *pre_smooth, *post_smooth, *coarsest_iterations] {
                u32_bytes(bytes, count);
            }
            floats(bytes, &[*relative_tolerance, *absolute_tolerance]);
        }
        MaterialNodeParams::HorizonAo {
            directions,
            steps,
            radius_source_px,
            bias,
            boundary: mode,
        } => {
            u32_bytes(bytes, *directions);
            u32_bytes(bytes, *steps);
            floats(bytes, &[*radius_source_px, *bias]);
            boundary(bytes, *mode);
        }
        MaterialNodeParams::Curvature {
            edge_scale,
            cavity_scale,
            boundary: mode,
        } => {
            floats(bytes, &[*edge_scale, *cavity_scale]);
            boundary(bytes, *mode);
        }
        MaterialNodeParams::Roughness {
            curve,
            base,
            invert,
        } => {
            u32_bytes(bytes, curve.len() as u32);
            for knot in curve {
                floats(bytes, knot);
            }
            float_bytes(bytes, *base);
            bytes.push(u8::from(*invert));
        }
        MaterialNodeParams::Metallic {
            picked_color,
            radius,
            threshold,
            feather,
            mask_mode,
        } => {
            floats(bytes, picked_color);
            floats(bytes, &[*radius, *threshold, *feather]);
            bytes.push(match mask_mode {
                MaskMode::Replace => 0,
                MaskMode::Add => 1,
                MaskMode::Subtract => 2,
            });
        }
        MaterialNodeParams::PaintMask {
            boundary: mode,
            extent,
            stroke_digest,
            ..
        } => {
            extent_bytes(bytes, *extent);
            bytes.extend_from_slice(stroke_digest);
            // Repeat preserves the original frozen schema-2 parameter bytes.
            if *mode == Boundary::Clamp {
                bytes.push(0);
            }
        }
        MaterialNodeParams::Levels {
            black,
            white,
            gamma,
            boundary: mode,
        } => {
            floats(bytes, &[*black, *white, *gamma]);
            boundary(bytes, *mode);
        }
        MaterialNodeParams::Blur {
            sigma_source_px,
            boundary: mode,
        } => {
            float_bytes(bytes, *sigma_source_px);
            boundary(bytes, *mode);
        }
        MaterialNodeParams::Seamless {
            method,
            boundary: mode,
        } => {
            seamless(bytes, method);
            boundary(bytes, *mode);
        }
    }
}

fn mesh_component_bytes(bytes: &mut Vec<u8>, source: &crate::MaskComponent) {
    use crate::MaskComponent as C;
    match *source {
        C::MeshCurvature { mode } => bytes.extend([19, mode as u8]),
        C::MeshAo => bytes.push(20),
        C::MeshNormalDirection {
            direction,
            threshold,
            softness,
        } => {
            bytes.push(21);
            floats(bytes, &direction);
            floats(bytes, &[threshold, softness]);
        }
        C::MeshPositionGradient {
            axis,
            offset,
            softness,
        } => {
            bytes.extend([22, axis as u8]);
            floats(bytes, &[offset, softness]);
        }
        C::MeshId { colour, tolerance } => {
            bytes.push(23);
            floats(bytes, &colour);
            float_bytes(bytes, tolerance);
        }
        C::MeshNoise {
            scale,
            octaves,
            seed,
        } => {
            bytes.push(24);
            u32_bytes(bytes, scale);
            u32_bytes(bytes, octaves);
            u32_bytes(bytes, seed);
        }
        _ => unreachable!("mesh mask component"),
    }
}
