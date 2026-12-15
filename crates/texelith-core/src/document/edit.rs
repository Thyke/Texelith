//! Document edits behind the layer commands. The session records them in
//! history and recompiles; nothing here reads ownership from graph shapes.
use super::{
    HeightBlend, ImageSource, Layer, LayerDoc, LayerId, LayerKind, MaskStack, MaterialDocument,
    Owner, PhotoGenerator, PrivateNode, default_detail, default_levels, derive_detail,
};
use crate::layers::CHANNELS;
use crate::{
    Boundary, ChannelSource, CoreError, ExportPlan, Extent, Graph, InputPort, LayerBlend, MapKind,
    MaskSource, MaterialGraphDto, MaterialNode, MaterialNodeParams as P, MaterialOutputs, NodeId,
    OutputRef, ParameterId, ParameterValue, SourceDescriptor,
};

fn exhausted() -> CoreError {
    CoreError::InvalidMaterial("material node IDs exhausted")
}

/// One past the largest persistent ID, including dormant private branches.
pub(crate) fn next_id(doc: &MaterialDocument) -> Result<u64, CoreError> {
    doc.max_id().checked_add(1).ok_or_else(exhausted)
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    Group,
    Paint,
    Decal,
    Material,
}

fn kind(layer: &Layer) -> Kind {
    match layer.kind {
        LayerKind::Group { .. } => Kind::Group,
        LayerKind::Paint { .. } => Kind::Paint,
        LayerKind::Decal { .. } => Kind::Decal,
        LayerKind::Material { .. } => Kind::Material,
    }
}

/// A new layer's ID, per-kind ordinal and the extent of the stack channels.
fn defaults(
    doc: &MaterialDocument,
    graph: &Graph,
    new: Kind,
) -> Result<(u64, u32, Extent), CoreError> {
    let outputs = graph
        .material_outputs()
        .ok_or(CoreError::InvalidMaterial("layers require a material"))?;
    let output = CHANNELS
        .iter()
        .find_map(|port| outputs.get(&port.map_kind()))
        .ok_or(CoreError::InvalidMaterial("material has no stack channels"))?;
    let ordinal = doc
        .layers
        .walk()
        .filter(|layer| kind(layer) == new)
        .map(|layer| layer.ordinal)
        .max()
        .unwrap_or(0)
        .checked_add(1)
        .ok_or(CoreError::InvalidMaterial("layer ordinals exhausted"))?;
    Ok((
        next_id(doc)?,
        ordinal,
        graph.material_output_extent(*output)?,
    ))
}

pub(crate) fn prepare_group(
    group: Layer,
    doc: &MaterialDocument,
    graph: &Graph,
) -> Result<Layer, CoreError> {
    let (_, _, extent) = defaults(doc, graph, Kind::Group)?;
    copy_layer(group, doc, Some(extent))
}

fn copy_layer(
    layer: Layer,
    doc: &MaterialDocument,
    import_extent: Option<Extent>,
) -> Result<Layer, CoreError> {
    let mut layers = LayerDoc {
        layers: vec![layer],
        ..Default::default()
    };
    let clipped = layers.layers[0].clip_to_below;
    layers.layers[0].clip_to_below = false;
    layers.validate_stack()?;
    layers.layers[0].clip_to_below = clipped;
    if layers.node_count() > crate::MAX_MATERIAL_NODES {
        return Err(super::node_limit());
    }
    let saved: std::collections::BTreeSet<_> = layers
        .walk()
        .flat_map(|layer| std::iter::once(layer.id.node()).chain(layer.owned_ids()))
        .collect();
    let mut id = doc.max_id();
    let mut allocate = || {
        loop {
            id = id.checked_add(1).ok_or_else(exhausted)?;
            if !saved.contains(&NodeId(id)) {
                return Ok::<_, CoreError>(NodeId(id));
            }
        }
    };
    let mut ordinals = [0u32; 4];
    for existing in doc.layers.walk() {
        let n = &mut ordinals[kind(existing) as usize];
        *n = (*n).max(existing.ordinal);
    }
    fn prepare(
        layer: &mut Layer,
        import_extent: Option<Extent>,
        ordinals: &mut [u32; 4],
        allocate: &mut impl FnMut() -> Result<NodeId, CoreError>,
    ) -> Result<(), CoreError> {
        layer.extent.validate()?;
        if let Some(extent) = import_extent {
            layer.extent = extent;
        }
        layer.id = LayerId(allocate()?.0);
        let n = &mut ordinals[kind(layer) as usize];
        *n = n
            .checked_add(1)
            .ok_or(CoreError::InvalidMaterial("layer ordinals exhausted"))?;
        layer.ordinal = *n;
        for image in layer.images_mut() {
            image.node = allocate()?;
        }
        match &mut layer.kind {
            LayerKind::Group { children } => {
                for child in children {
                    prepare(child, import_extent, ordinals, allocate)?;
                }
            }
            LayerKind::Material {
                source: super::SurfaceSource::Generated { generator, .. },
                ..
            } => {
                for node in generator.nodes_mut() {
                    node.id = allocate()?;
                }
            }
            LayerKind::Material {
                source: super::SurfaceSource::Imported(maps),
                ..
            } if import_extent.is_some() => {
                maps.provenance = None;
            }
            _ => {}
        }
        if let Some(mask) = &mut layer.mask {
            mask.validate()?;
            for node in mask.nodes_mut() {
                node.id = allocate()?;
                if let (Some(extent), P::PaintMask { extent: e, .. }) =
                    (import_extent, &mut node.params)
                {
                    *e = extent;
                }
            }
        }
        Ok(())
    }
    let original = layers.ids();
    prepare(
        &mut layers.layers[0],
        import_extent,
        &mut ordinals,
        &mut allocate,
    )?;
    let remap: std::collections::BTreeMap<_, _> = original.into_iter().zip(layers.ids()).collect();
    let external = layers
        .walk()
        .flat_map(|layer| &layer.mask)
        .flat_map(|s| &s.items)
        .filter_map(|i| i.kind.layer_target())
        .any(|target| !remap.contains_key(&target.node()));
    let dangling = (import_extent.is_some() && external)
        .then(&mut allocate)
        .transpose()?;
    layers.visit_mut(|layer| {
        for item in layer.mask.iter_mut().flat_map(|stack| &mut stack.items) {
            if let crate::MaskItemKind::Component {
                source: crate::MaskComponent::Layer { layer, .. },
                ..
            } = &mut item.kind
                && let Some(target) = remap.get(&layer.node()).copied().or(dangling)
            {
                *layer = LayerId(target.0);
            }
        }
    });
    Ok(layers.layers.pop().expect("one group"))
}

pub(crate) fn duplicate_layer(
    doc: &MaterialDocument,
    node: NodeId,
) -> Result<(LayerDoc, NodeId), CoreError> {
    let (parent, index) = doc.layers.location(node)?;
    let layer = doc
        .layers
        .layer(LayerId(node.0))
        .ok_or(CoreError::MissingNode(node))?;
    let copy = copy_layer(layer.clone(), doc, None)?;
    let id = copy.id.node();
    let mut next = doc.layers.clone();
    let siblings = next.level_mut(parent)?;
    // Insert after the original clipping run so its base stays the same.
    let mut insert = index + 1;
    if !layer.clip_to_below {
        insert += siblings[insert..]
            .iter()
            .take_while(|layer| layer.clip_to_below)
            .count();
    }
    siblings.insert(insert, copy);
    Ok((next, id))
}

fn common(id: u64, ordinal: u32, extent: Extent, kind: LayerKind) -> Layer {
    Layer {
        id: LayerId(id),
        placement: Default::default(),
        channels: Default::default(),
        tag: None,
        ordinal,
        name: None,
        visible: true,
        clip_to_below: false,
        opacity: 1.0,
        blend: LayerBlend::Normal,
        extent,
        kind,
        mask: None,
    }
}

/// Apply to a private candidate. Compilation validates the resulting sibling
/// clips and group depth before the session installs it or records history.
pub(crate) fn restructure(
    doc: &MaterialDocument,
    graph: &Graph,
    request: &crate::CommandRequest,
) -> Result<LayerDoc, CoreError> {
    use crate::{CommandRequest as C, LayerMoveTarget};
    let mut next = doc.layers.clone();
    match request {
        C::GroupLayers { nodes } => {
            let (id, ordinal, extent) = defaults(doc, graph, Kind::Group)?;
            let mut positions = nodes
                .iter()
                .map(|n| next.location(*n))
                .collect::<Result<Vec<_>, _>>()?;
            positions.sort_unstable();
            let &(parent, start) = positions
                .first()
                .ok_or(CoreError::InvalidMaterial("select layers to group"))?;
            if !positions
                .iter()
                .enumerate()
                .all(|(i, &pos)| pos == (parent, start + i))
            {
                return Err(CoreError::InvalidMaterial(
                    "group requires contiguous siblings",
                ));
            }
            let level = next.level_mut(parent)?;
            let children = level.drain(start..start + nodes.len()).collect();
            level.insert(
                start,
                common(id, ordinal, extent, LayerKind::Group { children }),
            );
        }
        C::UngroupLayer { node } => {
            let (parent, i) = next.location(*node)?;
            let level = next.level_mut(parent)?;
            let LayerKind::Group { children } = level.remove(i).kind else {
                return Err(CoreError::InvalidMaterial("target must be a group"));
            };
            level.splice(i..i, children);
        }
        C::SetClip { node, clip } => {
            next.layer_mut(LayerId(node.0))
                .ok_or(CoreError::MissingNode(*node))?
                .clip_to_below = *clip;
        }
        C::MoveLayerTo(LayerMoveTarget::Parent { node, index, .. })
        | C::MoveLayer { node, index } => {
            let (current, i) = next.location(*node)?;
            let parent = match request {
                C::MoveLayerTo(LayerMoveTarget::Parent { parent, .. }) => *parent,
                _ => current,
            };
            let layer = next.level_mut(current)?.remove(i);
            let target = next.level_mut(parent)?;
            if *index > target.len() {
                return Err(CoreError::InvalidMaterial("layer index out of range"));
            }
            target.insert(*index, layer);
        }
        C::RemoveLayer { node } => {
            let (parent, i) = next.location(*node)?;
            next.level_mut(parent)?.remove(i);
        }
        _ => unreachable!("structural layer edit"),
    }
    Ok(next)
}

pub(crate) fn new_paint(doc: &MaterialDocument, graph: &Graph) -> Result<Layer, CoreError> {
    let (id, ordinal, extent) = defaults(doc, graph, Kind::Paint)?;
    Ok(common(
        id,
        ordinal,
        extent,
        LayerKind::Paint {
            boundary: Boundary::Repeat,
            stroke_digest: [0; 32],
            strokes: Vec::new(),
        },
    ))
}

pub(crate) fn new_decal(
    doc: &MaterialDocument,
    graph: &Graph,
    source: SourceDescriptor,
) -> Result<Layer, CoreError> {
    let (id, ordinal, extent) = defaults(doc, graph, Kind::Decal)?;
    let image = NodeId(id.checked_add(1).ok_or_else(exhausted)?);
    source.extent.validate()?;
    let aspect = (extent.width as f32 / extent.height as f32)
        * (source.extent.height as f32 / source.extent.width as f32);
    let width = (1.0_f32 / 3.0).min(8.0 / aspect);
    Ok(common(
        id,
        ordinal,
        extent,
        LayerKind::Decal {
            image: ImageSource {
                node: image,
                source,
            },
            center: [0.5; 2],
            size: [width, (width * aspect).min(8.0)],
            rotation: 0.0,
            wrap: true,
            roughness: None,
            metallic: None,
            height: None,
        },
    ))
}

pub(crate) fn new_material(
    doc: &MaterialDocument,
    graph: &Graph,
    source: SourceDescriptor,
) -> Result<Layer, CoreError> {
    new_surface(doc, graph, |id| {
        id.checked_add(6).ok_or_else(exhausted)?;
        let seamless = crate::material_options(graph).0;
        let (nodes, _) = crate::material::layer_photo(NodeId(id + 1), source, seamless);
        let [color, stage, bands, normalize, roughness, metallic] =
            <[MaterialNode; 6]>::try_from(nodes).expect("six photo pipeline nodes");
        let P::ColorSource(source) = color.params else {
            unreachable!("photo pipelines start at the color source")
        };
        let private = |node: MaterialNode| PrivateNode {
            id: node.id,
            params: node.params,
        };
        Ok(super::SurfaceSource::Generated {
            photo: ImageSource {
                node: color.id,
                source,
            },
            generator: Box::new(PhotoGenerator {
                seamless,
                stage: Some(private(stage)),
                bands: private(bands),
                normalize: private(normalize),
                roughness: private(roughness),
                metallic: private(metallic),
            }),
        })
    })
}

pub(crate) enum MaskEdit {
    Add,
    Remove,
    Source(MaskSource),
}

pub(crate) fn new_surface(
    doc: &MaterialDocument,
    graph: &Graph,
    surface: impl FnOnce(u64) -> Result<super::SurfaceSource, CoreError>,
) -> Result<Layer, CoreError> {
    let (id, ordinal, extent) = defaults(doc, graph, Kind::Material)?;
    let source = surface(id)?;
    let liquid = matches!(source, super::SurfaceSource::Liquid(_));
    let atlas = matches!(&source, super::SurfaceSource::Imported(maps) if maps.opacity.is_some());
    let first_import = doc.layers.is_empty()
        && doc.base_solid().is_some()
        && matches!(source, super::SurfaceSource::Imported(_));
    let mut layer = common(
        id,
        ordinal,
        extent,
        LayerKind::Material {
            source,
            height_blend: HeightBlend {
                enabled: !atlas && !first_import && !liquid,
                offset: 0.0,
                softness: 0.25,
                cover_from_above: false,
                scale: 1.0,
                wrap: 0.0,
                preserve_details: 0.0,
                blur_underlying: 0.0,
                frequency_radius: crate::material::default_frequency_radius(),
                frequency_low: 1.0,
                frequency_high: 1.0,
            },
        },
    );
    if atlas {
        layer.placement.mode = super::PlacementMode::Freeform;
    }
    Ok(layer)
}

pub(crate) fn imported_surface(
    mut id: u64,
    maps: &super::SurfaceMaps<SourceDescriptor>,
) -> Result<super::SurfaceSource, CoreError> {
    let images = maps.try_map(|_, source| {
        id = id.checked_add(1).ok_or_else(exhausted)?;
        Ok::<_, CoreError>(ImageSource {
            node: NodeId(id),
            source: source.clone(),
        })
    })?;
    Ok(super::SurfaceSource::Imported(Box::new(images)))
}

/// The imported layer at `index` with every map and the provenance replaced
/// by `maps`. A channel present before and after keeps its image node ID;
/// a new channel gets a fresh ID.
pub(crate) fn replace_imported_surface(
    doc: &MaterialDocument,
    index: usize,
    maps: &super::SurfaceMaps<SourceDescriptor>,
) -> Result<Layer, CoreError> {
    let mut layer = doc.layers.at(index).clone();
    let LayerKind::Material { source, .. } = &mut layer.kind else {
        return Err(CoreError::InvalidMaterial(
            "target must be an imported surface",
        ));
    };
    let super::SurfaceSource::Imported(old) = source else {
        if matches!(layer.placement.mode, super::PlacementMode::Strip(_)) {
            *source = imported_surface(next_id(doc)?, maps)?;
            return Ok(layer);
        }
        return Err(CoreError::InvalidMaterial(
            "target must be an imported surface",
        ));
    };
    let mut next = next_id(doc)? - 1;
    let images = maps.try_map(|port, source| {
        let node = match old.iter().find(|(p, _)| *p == port) {
            Some((_, image)) => image.node,
            None => {
                next = next.checked_add(1).ok_or_else(exhausted)?;
                NodeId(next)
            }
        };
        Ok::<_, CoreError>(ImageSource {
            node,
            source: source.clone(),
        })
    })?;
    **old = images;
    Ok(layer)
}

/// The layer with its mask added, removed or re-sourced; `None` when nothing
/// changes. The mask node keeps its ID across source changes.
pub(crate) fn edit_mask(
    doc: &MaterialDocument,
    layer: NodeId,
    edit: MaskEdit,
) -> Result<Option<Layer>, CoreError> {
    let Some(owner) = doc.layers.layer(LayerId(layer.0)) else {
        return Err(if doc.owner(layer).is_some() {
            CoreError::InvalidMaterial("smart masks require a material layer, decal or group")
        } else {
            CoreError::MissingNode(layer)
        });
    };
    if !owner.supports_mask() {
        return Err(CoreError::InvalidMaterial(
            "smart masks require a material layer, decal or group",
        ));
    }
    let stack_height = doc.base.outputs.contains_key(&MapKind::Height);
    let mut next = next_id(doc)? - 1;
    let mut allocate = || {
        next = next.checked_add(1).ok_or_else(exhausted)?;
        Ok::<_, CoreError>(NodeId(next))
    };
    let current = owner.mask.as_ref().map(|s| &s.output);
    if let (MaskEdit::Source(source), Some(stack)) = (&edit, &owner.mask)
        && !stack.canonical_smart()
    {
        use crate::{CurvatureMode, MaskComponent as C, MaskItemKind as I, NoiseKind};
        let first = stack
            .items
            .iter()
            .find(|i| matches!(i.kind, I::Component { .. }))
            .ok_or(CoreError::InvalidMaterial("mask has no component"))?;
        let I::Component { op, opacity, .. } = first.kind else {
            unreachable!()
        };
        let P::SmartMask {
            detail,
            noise_scale,
            seed,
            ..
        } = stack.output.params
        else {
            unreachable!()
        };
        let source = match source {
            MaskSource::Edges => C::Curvature {
                mode: CurvatureMode::Edges,
                detail,
            },
            MaskSource::Cavities => C::Curvature {
                mode: CurvatureMode::Cavities,
                detail,
            },
            MaskSource::AmbientOcclusion => C::AmbientOcclusion { detail },
            MaskSource::Height => C::Height,
            MaskSource::Noise => C::Noise {
                kind: NoiseKind::Value,
                scale: noise_scale,
                octaves: 3,
                seed,
            },
        };
        return edit_item(
            doc,
            layer,
            crate::MaskItemEdit::Set {
                id: first.id,
                kind: I::Component {
                    source,
                    op,
                    opacity,
                },
                gesture: None,
            },
        );
    }
    let mask = match (edit, current) {
        (MaskEdit::Add, None) => new_mask_output(allocate()?, stack_height),
        (MaskEdit::Remove, Some(_)) => {
            let mut changed = owner.clone();
            changed.mask = None;
            return Ok(Some(changed));
        }
        (MaskEdit::Source(source), Some(old)) => {
            let mut mask = old.clone();
            let P::SmartMask {
                source: prior,
                low,
                high,
                ..
            } = &mut mask.params
            else {
                return Err(CoreError::InvalidMaterial(
                    "invalid private smart mask branch",
                ));
            };
            if *prior == source {
                return Ok(None);
            }
            if [*low, *high] == default_levels(*prior) {
                [*low, *high] = default_levels(source);
            }
            *prior = source;
            mask
        }
        (MaskEdit::Add, Some(_)) => {
            return Err(CoreError::InvalidMaterial("layer already has a mask"));
        }
        (_, None) => return Err(CoreError::InvalidMaterial("layer has no mask")),
    };
    let P::SmartMask { source, .. } = mask.params else {
        unreachable!("smart mask")
    };
    if source != MaskSource::Noise && !stack_height {
        return Err(CoreError::InvalidMaterial(
            "mask source requires stack height",
        ));
    }
    // Allocated source to consumer, stored consumer to source.
    let derived = new_mask_branch(source, &mut allocate)?;
    let mut stack = MaskStack::from_smart(mask, derived)?;
    stack.sync_detail();
    let mut changed = owner.clone();
    changed.mask = Some(stack);
    Ok(Some(changed))
}

/// A new mask's output: a smart mask on Cavities, or on Noise without a stack
/// height.
pub(super) fn new_mask_output(id: NodeId, stack_height: bool) -> PrivateNode {
    let source = if stack_height {
        MaskSource::Cavities
    } else {
        MaskSource::Noise
    };
    let [low, high] = default_levels(source);
    PrivateNode {
        id,
        params: P::SmartMask {
            source,
            detail: default_detail(),
            invert: false,
            low,
            high,
            breakup: 0.0,
            noise_scale: 8,
            seed: 1,
            document: None,
        },
    }
}

/// The private nodes a mask component owns.
#[derive(Clone, Copy)]
enum Branch {
    Smart(MaskSource),
    Paint,
    DirectionNormal,
}

fn new_mask_branch(
    source: MaskSource,
    allocate: &mut impl FnMut() -> Result<NodeId, CoreError>,
) -> Result<Vec<PrivateNode>, CoreError> {
    Ok(match source {
        MaskSource::Edges | MaskSource::Cavities => {
            let normal = PrivateNode {
                id: allocate()?,
                params: crate::material::normal_from_height(true),
            };
            let curvature = PrivateNode {
                id: allocate()?,
                params: crate::material::curvature(),
            };
            vec![curvature, normal]
        }
        MaskSource::AmbientOcclusion => vec![PrivateNode {
            id: allocate()?,
            params: crate::material::horizon_ao(),
        }],
        MaskSource::Height | MaskSource::Noise => Vec::new(),
    })
}

pub(crate) fn edit_item(
    doc: &MaterialDocument,
    layer: NodeId,
    edit: crate::MaskItemEdit,
) -> Result<Option<Layer>, CoreError> {
    use crate::{MaskComponent as C, MaskItemEdit as E, MaskItemKind as I, MaskKernel};
    let owner = doc
        .layers
        .layer(LayerId(layer.0))
        .ok_or(CoreError::MissingNode(layer))?;
    if let E::Replace { stack } = &edit {
        return replace_stack(doc, owner, (**stack).clone());
    }
    let mut changed = owner.clone();
    // Fresh private IDs for this edit: a new mask output, then a new branch.
    let mut next = doc.max_id();
    let mut allocate = || {
        next = next.checked_add(1).ok_or_else(exhausted)?;
        Ok::<_, CoreError>(NodeId(next))
    };
    if changed.mask.is_none() && matches!(edit, E::Add { .. }) {
        // Adding the first item creates the mask with just that item, in the
        // same step. The output keeps the inspector's defaults (`MaskEdit::Add`).
        if !changed.supports_mask() {
            return Err(CoreError::InvalidMaterial(
                "smart masks require a material layer, decal or group",
            ));
        }
        let stack_height = doc.base.outputs.contains_key(&MapKind::Height);
        changed.mask = Some(MaskStack {
            items: Vec::new(),
            output: new_mask_output(allocate()?, stack_height),
            world: None,
            generator: None,
        });
    }
    let extent = changed.extent;
    let stack = changed
        .mask
        .as_mut()
        .ok_or(CoreError::InvalidMaterial("layer has no mask"))?;
    let position = |id| {
        stack
            .items
            .iter()
            .position(|i| i.id == id)
            .ok_or(CoreError::InvalidMaterial("unknown mask item"))
    };
    let index_error = CoreError::InvalidMaterial("mask item index out of range");
    let new_target = match &edit {
        E::Add { kind, .. } => kind.layer_target(),
        E::Set { id, kind, .. } => {
            let previous = stack.items[position(*id)?].kind.layer_target();
            kind.layer_target()
                .filter(|target| Some(*target) != previous)
        }
        _ => None,
    };
    if doc.model.is_none()
        && let E::Add {
            kind: I::Component { source, .. },
            ..
        } = &edit
        && source.is_mesh_component()
    {
        return Err(CoreError::InvalidMaterial(
            "mesh mask requires a Model document",
        ));
    }
    if new_target.is_some_and(|target| !doc.layers.valid_mask_target(owner.id, target)) {
        return Err(CoreError::InvalidMaterial(
            "mask target must be an earlier layer outside the consumer's ancestry",
        ));
    }
    let adding = matches!(edit, E::Add { .. });
    let update = match edit {
        E::Add { id, index, kind } => {
            if position(id).is_ok() {
                return Err(CoreError::InvalidMaterial("duplicate mask item ID"));
            }
            if index > stack.items.len() {
                return Err(index_error);
            }
            stack
                .items
                .insert(index, crate::MaskItem::new(id, kind.clone()));
            Some((index, kind))
        }
        E::Set { id, kind, .. } => Some((position(id)?, kind)),
        E::Remove { id } => {
            let i = position(id)?;
            stack.items.remove(i);
            None
        }
        E::Move { id, index } => {
            let i = position(id)?;
            if index >= stack.items.len() {
                return Err(index_error);
            }
            let item = stack.items.remove(i);
            stack.items.insert(index, item);
            None
        }
        E::Enable { id, enabled } => {
            let i = position(id)?;
            stack.items[i].enabled = enabled;
            None
        }
        E::ClearPaint { id } => {
            let i = position(id)?;
            let item = &mut stack.items[i];
            let (
                I::Component {
                    source: C::Paint { .. },
                    ..
                },
                [paint],
            ) = (&item.kind, item.derived.as_mut_slice())
            else {
                return Err(CoreError::InvalidMaterial("not a paint mask item"));
            };
            if let P::PaintMask {
                strokes,
                stroke_digest,
                ..
            } = &mut paint.params
            {
                strokes.clear();
                *stroke_digest = [0; 32];
            }
            None
        }
        E::BeginGesture { .. } | E::Replace { .. } => {
            return Err(CoreError::InvalidMaterial("expected a mask item edit"));
        }
    };
    if let Some((index, mut kind)) = update {
        let item = &mut stack.items[index];
        if let I::Component {
            source: C::TextureMap { image, .. },
            ..
        } = &mut kind
        {
            image.node = match item.kind {
                I::Component {
                    source:
                        C::TextureMap {
                            image: ref previous,
                            ..
                        },
                    ..
                } if !adding => previous.node,
                _ => allocate()?,
            };
        }
        item.kind = kind;
        let branch = match &item.kind {
            I::Component { source, .. } => {
                MaskKernel::Generate(source.clone()).validate()?;
                match source {
                    C::Curvature { .. } => Some(Branch::Smart(MaskSource::Edges)),
                    C::AmbientOcclusion { .. } => Some(Branch::Smart(MaskSource::AmbientOcclusion)),
                    C::NormalDirection { .. } => Some(Branch::DirectionNormal),
                    C::Paint { .. } => Some(Branch::Paint),
                    _ => None,
                }
            }
            _ => None,
        };
        match (branch, item.derived.as_slice()) {
            (None, _) => item.derived.clear(),
            // An unchanged branch keeps its nodes: a curvature mode or detail
            // change keeps the derivation, a start or op change the strokes.
            (Some(Branch::Smart(MaskSource::Edges)), [curvature, _])
                if matches!(curvature.params, P::Curvature { .. }) => {}
            (Some(Branch::Smart(MaskSource::AmbientOcclusion)), [ao])
                if matches!(ao.params, P::HorizonAo { .. }) => {}
            (Some(Branch::Paint), [paint]) if matches!(paint.params, P::PaintMask { .. }) => {}
            (Some(Branch::DirectionNormal), [normal])
                if matches!(normal.params, P::NormalFromHeight { .. }) => {}
            (Some(Branch::Smart(source)), _) => {
                item.derived = new_mask_branch(source, &mut allocate)?;
            }
            (Some(Branch::Paint), _) => {
                item.derived = vec![PrivateNode {
                    id: allocate()?,
                    params: P::PaintMask {
                        boundary: Boundary::Repeat,
                        extent,
                        stroke_digest: [0; 32],
                        strokes: Vec::new(),
                    },
                }];
            }
            (Some(Branch::DirectionNormal), _) => {
                item.derived = vec![PrivateNode {
                    id: allocate()?,
                    params: crate::material::normal_from_height(false),
                }];
            }
        }
        stack.sync_detail();
    }
    stack.validate()?;
    if let Some((fused, _)) = stack.fused() {
        stack.output = fused;
        if let P::SmartMask { document, .. } = &mut stack.output.params {
            *document = None;
        }
    }
    Ok((changed != *owner).then_some(changed))
}

/// The layer with its whole mask stack replaced (A-1). An item that keeps its
/// ID keeps the private node IDs of the same branch and its image node, so
/// unchanged components stay cached; anything new gets fresh IDs. New images
/// cannot arrive this way: every image must already be in the old stack.
fn replace_stack(
    doc: &MaterialDocument,
    owner: &Layer,
    mut next: MaskStack,
) -> Result<Option<Layer>, CoreError> {
    use crate::{MaskComponent as C, MaskItemKind as I};
    if !owner.supports_mask() {
        return Err(CoreError::InvalidMaterial(
            "smart masks require a material layer, decal or group",
        ));
    }
    if doc.model.is_none()
        && next
            .items
            .iter()
            .any(|i| matches!(&i.kind, I::Component { source, .. } if source.is_mesh_component()))
    {
        return Err(CoreError::InvalidMaterial(
            "mesh mask requires a Model document",
        ));
    }
    let previous = owner.mask.as_ref();
    let old_item = |id: u64| previous.and_then(|s| s.items.iter().find(|i| i.id == id));
    for item in &next.items {
        if let Some(target) = item.kind.layer_target()
            && old_item(item.id).and_then(|i| i.kind.layer_target()) != Some(target)
            && !doc.layers.valid_mask_target(owner.id, target)
        {
            return Err(CoreError::InvalidMaterial(
                "mask target must be an earlier layer outside the consumer's ancestry",
            ));
        }
    }
    let mut last = doc.max_id();
    let mut allocate = || {
        last = last.checked_add(1).ok_or_else(exhausted)?;
        Ok::<_, CoreError>(NodeId(last))
    };
    next.output.id = match previous {
        Some(stack) => stack.output.id,
        None => allocate()?,
    };
    for item in &mut next.items {
        let old = old_item(item.id);
        if let I::Component {
            source: C::TextureMap { image, .. },
            ..
        } = &mut item.kind
        {
            image.node = old
                .and_then(|o| match &o.kind {
                    I::Component {
                        source: C::TextureMap { image: before, .. },
                        ..
                    } if before.source == image.source => Some(before.node),
                    _ => None,
                })
                .ok_or(CoreError::InvalidMaterial(
                    "a replaced mask cannot bring new images",
                ))?;
        }
        for (index, node) in item.derived.iter_mut().enumerate() {
            let kept = old.and_then(|o| o.derived.get(index)).filter(|before| {
                std::mem::discriminant(&before.params) == std::mem::discriminant(&node.params)
            });
            node.id = match kept {
                Some(before) => before.id,
                None => allocate()?,
            };
            if let P::PaintMask { extent, .. } = &mut node.params {
                *extent = owner.extent;
            }
        }
    }
    next.sync_detail();
    next.validate()?;
    if let Some((fused, _)) = next.fused() {
        next.output = fused;
        if let P::SmartMask { document, .. } = &mut next.output.params {
            *document = None;
        }
    }
    let mut changed = owner.clone();
    changed.mask = Some(next);
    Ok((changed != *owner).then_some(changed))
}

/// Apply the legacy inspector to a fused output that also carries authored
/// item IDs or disabled items. Only the effective slots of the fusion change.
pub(crate) fn edit_stack_parameter(
    layer: &Layer,
    node: NodeId,
    parameter: ParameterId,
    value: ParameterValue,
) -> Result<Layer, CoreError> {
    use crate::{
        MaskComponent as C, MaskItem, MaskItemKind as I, MaskModifier as M, MaskOp, NoiseKind,
    };
    let mut changed = layer.clone();
    let stack = changed
        .mask
        .as_mut()
        .ok_or(CoreError::InvalidMaterial("layer has no mask"))?;
    if node != stack.output.id {
        if matches!(
            parameter,
            ParameterId::ScaleWeights
                | ParameterId::EdgeScale
                | ParameterId::CavityScale
                | ParameterId::RadiusSourcePx
        ) {
            return Err(CoreError::InvalidMaterial(
                "private mask derivation is controlled by mask detail",
            ));
        }
        let branch = stack
            .items
            .iter_mut()
            .flat_map(|i| &mut i.derived)
            .find(|n| n.id == node)
            .ok_or(CoreError::MissingNode(node))?;
        branch.params = branch.params.with_parameter(parameter, value)?;
        return Ok(changed);
    }
    let (fused, _) = stack.fused().ok_or(CoreError::InvalidMaterial(
        "expanded mask requires an item address",
    ))?;
    let mut replacement = fused.params.with_parameter(parameter, value)?;
    let P::SmartMask {
        detail,
        low,
        high,
        invert,
        breakup,
        noise_scale,
        seed,
        document,
        ..
    } = &mut replacement
    else {
        unreachable!()
    };
    *document = None;
    let noise = C::Noise {
        kind: NoiseKind::Value,
        octaves: 3,
        scale: *noise_scale,
        seed: *seed,
    };
    let first = stack
        .items
        .iter()
        .position(|i| i.active() && matches!(i.kind, I::Component { .. }))
        .expect("fused component");
    let levels = stack.items[first + 1..]
        .iter()
        .position(|i| i.active() && matches!(i.kind, I::Modifier(M::Levels { .. })))
        .map(|i| i + first + 1);
    let after_levels = levels.unwrap_or(first) + 1;
    let next_id = |items: &[MaskItem]| {
        items
            .iter()
            .map(|i| i.id)
            .max()
            .unwrap_or(0)
            .checked_add(1)
            .ok_or_else(exhausted)
    };
    match parameter {
        ParameterId::MaskDetail => {
            if let I::Component {
                source: C::Curvature { detail: v, .. } | C::AmbientOcclusion { detail: v },
                ..
            } = &mut stack.items[first].kind
            {
                *v = *detail;
            }
        }
        ParameterId::MaskLow | ParameterId::MaskHigh => {
            let kind = I::Modifier(M::Levels {
                low: *low,
                high: *high,
            });
            if let Some(i) = levels {
                stack.items[i].kind = kind;
            } else {
                let id = next_id(&stack.items)?;
                stack.items.insert(after_levels, MaskItem::new(id, kind));
            }
        }
        ParameterId::Invert => {
            if *invert {
                let id = next_id(&stack.items)?;
                stack
                    .items
                    .insert(after_levels, MaskItem::new(id, I::Modifier(M::Invert)));
            } else if let Some(i) = stack.items[after_levels..]
                .iter()
                .position(|i| i.active() && i.kind == I::Modifier(M::Invert))
            {
                stack.items.remove(i + after_levels);
            }
        }
        ParameterId::MaskBreakup | ParameterId::MaskSeed | ParameterId::MaskNoiseScale => {
            if let I::Component {
                source: source @ C::Noise { .. },
                ..
            } = &mut stack.items[first].kind
            {
                *source = noise.clone();
            }
            // Prefer the active breakup over any authored zero-opacity copies.
            let slot = stack
                .items
                .iter()
                .enumerate()
                .skip(after_levels)
                .filter(|(_, i)| {
                    i.enabled
                        && matches!(
                            i.kind,
                            I::Component {
                                source: C::Noise {
                                    kind: NoiseKind::Value,
                                    octaves: 3,
                                    ..
                                },
                                op: MaskOp::Subtract,
                                ..
                            }
                        )
                })
                .max_by_key(|(_, i)| i.active())
                .map(|(i, _)| i);
            let kind = I::Component {
                source: noise,
                op: MaskOp::Subtract,
                opacity: *breakup,
            };
            if let Some(i) = slot {
                stack.items[i].kind = kind;
            } else if *breakup > 0.0 || *noise_scale != 8 || *seed != 1 {
                let id = next_id(&stack.items)?;
                stack.items.push(MaskItem::new(id, kind));
            }
        }
        _ => return Err(CoreError::InvalidMaterial("unknown mask control")),
    }
    stack.output.params = replacement;
    stack.sync_detail();
    Ok(changed)
}

/// Route the seamless stages and painted-mask links atomically, keeping node
/// edits. A material layer's stage follows the same switch as the base's.
pub(crate) fn configure(
    doc: &MaterialDocument,
    seamless: bool,
    painted_mask: bool,
) -> Result<MaterialDocument, CoreError> {
    let mut doc = doc.clone();
    if doc.layers.intent == crate::MaterialIntent::UvTexture && seamless {
        return Err(CoreError::InvalidMaterial(
            "UV textures preserve their texel positions",
        ));
    }
    let base = &mut doc.base;
    let mask = base.outputs.get(&MapKind::Mask).copied();
    for node in &mut base.graph {
        if matches!(node.params, P::Roughness { .. } | P::Metallic { .. }) {
            node.inputs.retain(|edge| edge.port != InputPort::Mask);
            if painted_mask {
                node.inputs.push(crate::InputEdge {
                    port: InputPort::Mask,
                    source: mask
                        .ok_or(CoreError::InvalidMaterial("material has no painted mask"))?,
                });
            }
        }
    }
    if doc.layers.intent == crate::MaterialIntent::UvTexture {
        return Ok(doc);
    }
    let stages: Vec<_> = base
        .graph
        .iter()
        .filter_map(|n| match n.params {
            P::Seamless { .. } => Some((
                OutputRef {
                    node: n.id,
                    port: n.inputs[0].source.port,
                },
                n.inputs[0].source,
            )),
            _ => None,
        })
        .collect();
    for (stage, original) in stages {
        let target = if seamless { stage } else { original };
        for node in &mut base.graph {
            if node.id == stage.node {
                continue;
            }
            for edge in &mut node.inputs {
                if edge.source == stage || edge.source == original {
                    edge.source = target;
                }
            }
        }
        for output in base.outputs.values_mut() {
            if *output == stage || *output == original {
                *output = target;
            }
        }
        if base.selected_output == stage || base.selected_output == original {
            base.selected_output = target;
        }
    }
    doc.layers.visit_mut(|layer| {
        if let LayerKind::Material {
            source: super::SurfaceSource::Generated { photo, generator },
            ..
        } = &mut layer.kind
        {
            let albedo = |node| OutputRef {
                node,
                port: crate::OutputPort::Albedo,
            };
            let Some(stage) = &generator.stage else {
                return;
            };
            generator.seamless = seamless;
            let (stage, color) = (albedo(stage.id), albedo(photo.node));
            let selected = &mut doc.base.selected_output;
            if *selected == stage || *selected == color {
                *selected = if seamless { stage } else { color };
            }
        }
    });
    Ok(doc)
}

/// The compiled nodes a validated parameter write changes. The node rules own
/// parameter semantics; a mask's Detail also re-derives its private chain.
pub(crate) fn parameter_updates(
    doc: &MaterialDocument,
    graph: &Graph,
    node: NodeId,
    parameter: ParameterId,
    value: ParameterValue,
) -> Result<Vec<(NodeId, crate::MaterialNodeParams)>, CoreError> {
    let owner = doc.owner(node).ok_or(CoreError::MissingNode(node))?;
    // White balance corrects the Material module's photo. Layer photos keep
    // the plain source their generated pipeline is recognised by.
    if parameter == ParameterId::WhiteBalance && !matches!(owner, Owner::Base) {
        return Err(CoreError::InvalidMaterial(
            "white balance applies to the base photo",
        ));
    }
    let mask = match owner {
        Owner::Private(index) => doc
            .layers
            .at(index)
            .mask
            .as_ref()
            .and_then(MaskStack::smart),
        _ => None,
    };
    if matches!(
        parameter,
        ParameterId::ScaleWeights
            | ParameterId::EdgeScale
            | ParameterId::CavityScale
            | ParameterId::RadiusSourcePx
    ) && mask.is_some_and(|(_, derived)| derived.iter().any(|n| n.id == node))
    {
        return Err(CoreError::InvalidMaterial(
            "private mask derivation is controlled by mask detail",
        ));
    }
    let target = graph
        .material_node(node)
        .ok_or(CoreError::MissingNode(node))?;
    let replacement = target.params.with_parameter(parameter, value)?;
    if matches!(replacement, P::DecalLayer { .. }) {
        MaterialNode {
            id: node,
            inputs: target.inputs.clone(),
            params: replacement.clone(),
        }
        .validate()?;
    }
    let mut updates = Vec::new();
    if let (ParameterId::MaskDetail, P::SmartMask { detail, .. }, Some((mask, derived))) =
        (parameter, &replacement, mask)
        && mask.id == node
    {
        for private in derived {
            let mut params = private.params.clone();
            derive_detail(*detail, &mut params);
            updates.push((private.id, params));
        }
    }
    updates.insert(0, (node, replacement));
    Ok(updates)
}

/// Store a compiled node's parameters in the document slot it compiles from.
pub(crate) fn write(
    doc: &mut MaterialDocument,
    node: NodeId,
    params: crate::MaterialNodeParams,
) -> Result<(), CoreError> {
    match doc.owner(node).ok_or(CoreError::MissingNode(node))? {
        Owner::Base => {
            let index = doc
                .base
                .graph
                .binary_search_by_key(&node, |n| n.id)
                .map_err(|_| CoreError::MissingNode(node))?;
            doc.base.graph[index].params = params;
        }
        Owner::Layer(index) => doc.layers.at_mut(index).set_node_params(params)?,
        Owner::Private(index) => {
            let layer = doc.layers.at_mut(index);
            if let Some(stack) = &mut layer.mask
                && stack.output.id == node
            {
                let derived = stack
                    .items
                    .first()
                    .map(|i| i.derived.clone())
                    .unwrap_or_default();
                *stack = MaskStack::from_smart(PrivateNode { id: node, params }, derived)?;
                return Ok(());
            }
            if let LayerKind::Material {
                source: super::SurfaceSource::Imported(maps),
                ..
            } = &mut layer.kind
                && let Some((normal, convention)) = &mut maps.normal
                && normal.node == node
                && let P::NormalSource {
                    source,
                    convention: next,
                } = params
            {
                normal.source = source;
                *convention = next;
                return Ok(());
            }
            if let Some(image) = layer.images_mut().find(|image| image.node == node) {
                image.source = match params {
                    P::ColorSource(source)
                    | P::HeightSource(source)
                    | P::ScalarSource { source, .. } => source,
                    _ => {
                        return Err(CoreError::InvalidMaterial(
                            "invalid private image parameters",
                        ));
                    }
                };
                return Ok(());
            }
            layer
                .private_node_mut(node)
                .expect("owned private node")
                .params = params;
        }
    }
    Ok(())
}

/// Replace a decal image or material photo, returning the previous source.
pub(crate) fn set_image(
    doc: &mut MaterialDocument,
    layer: NodeId,
    source: SourceDescriptor,
) -> Result<SourceDescriptor, CoreError> {
    let image = doc
        .layers
        .layer_mut(LayerId(layer.0))
        .and_then(Layer::image_mut)
        .ok_or(CoreError::InvalidMaterial(
            "target must be a decal or material layer",
        ))?;
    Ok(std::mem::replace(&mut image.source, source))
}

/// A structural stack edit: insert, remove, move, or change a layer in place.
#[derive(Clone, Debug)]
pub(crate) struct LayerDiff {
    pub(crate) from: Option<usize>,
    pub(crate) to: Option<usize>,
    /// The layer at `from`, or the inserted layer.
    pub(crate) layer: Layer,
    /// The layer at `to` when its content changes in place.
    pub(crate) changed: Option<Box<Layer>>,
}

impl LayerDiff {
    pub(crate) fn id(&self) -> LayerId {
        self.layer.id
    }

    /// The layer removed from the stack when replayed in this direction.
    pub(crate) fn removes(&self, redo: bool) -> bool {
        if redo {
            self.to.is_none()
        } else {
            self.from.is_none()
        }
    }

    pub(crate) fn in_place(&self) -> bool {
        self.changed.is_some()
    }

    /// Validates both indices before changing the document.
    pub(crate) fn apply(&self, doc: &mut LayerDoc, redo: bool) -> Result<(), CoreError> {
        if let Some(changed) = &self.changed {
            let slot = doc
                .layer_mut(self.layer.id)
                .ok_or(CoreError::MissingNode(self.layer.id.node()))?;
            *slot = if redo { changed.as_ref() } else { &self.layer }.clone();
            return Ok(());
        }
        let (from, to, inserted) = if redo {
            (
                self.from,
                self.to,
                self.changed.as_deref().unwrap_or(&self.layer),
            )
        } else {
            (self.to, self.from, &self.layer)
        };
        if let Some(index) = from
            && doc
                .layers
                .get(index)
                .is_none_or(|layer| layer.id != self.layer.id)
        {
            return Err(CoreError::InvalidMaterial("incorrect layer index"));
        }
        if to.is_some_and(|index| index > doc.layers.len() - usize::from(from.is_some())) {
            return Err(CoreError::InvalidMaterial("layer index out of range"));
        }
        if let Some(index) = from {
            doc.layers.remove(index);
        }
        if let Some(index) = to {
            doc.layers.insert(index, inserted.clone());
        }
        Ok(())
    }

    pub(crate) fn byte_count(&self) -> usize {
        self.layer.owned_bytes() + self.changed.as_ref().map_or(0, |layer| layer.owned_bytes())
    }
}

/// The selection after an insert, removal or move: a named channel follows the
/// stack; a removed layer's channel falls back to the base output it read;
/// anything else that disappears falls back to the first named output.
pub(crate) fn reselect(
    before: &MaterialGraphDto,
    base: &MaterialGraphDto,
    stack: &[NodeId],
    after: &MaterialGraphDto,
) -> OutputRef {
    let selected = before.selected_output;
    let map = selected.port.map_kind();
    if before.outputs.get(&map) == Some(&selected) {
        return after.outputs[&map];
    }
    if after
        .node(selected.node)
        .is_some_and(|n| n.has_output(selected.port))
    {
        return selected;
    }
    if stack.contains(&selected.node)
        && CHANNELS.contains(&selected.port)
        && let Some(below) = base.outputs.get(&map)
    {
        return *below;
    }
    *after
        .outputs
        .values()
        .next()
        .expect("material has named outputs")
}

/// Named bindings follow the stack. Other bindings keep their exact source, so
/// removing a layer that owns one of those sources would invalidate the plan.
pub(crate) fn rebind_export(
    plan: &mut ExportPlan,
    before: &MaterialOutputs,
    after: &MaterialGraphDto,
) -> Result<(), CoreError> {
    for output in &mut plan.outputs {
        for channel in &mut output.channels {
            let ChannelSource::Map(reference, _) = &mut channel.source else {
                continue;
            };
            let map = reference.port.map_kind();
            if before.get(&map) == Some(reference) {
                // A layer edit preserves the set of named channels.
                *reference = after.outputs[&map];
            } else if after
                .node(reference.node)
                .is_none_or(|n| !n.has_output(reference.port))
            {
                return Err(CoreError::LayerOutputUsedByExport(*reference));
            }
        }
    }
    Ok(())
}
