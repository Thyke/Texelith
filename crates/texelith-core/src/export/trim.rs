use crate::{Extent, Graph, MaterialNodeParams, PlacementMode};
use serde::Serialize;

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct TrimExportLayout {
    schema_version: u32,
    origin: &'static str,
    canvas: Extent,
    strips: Vec<Strip>,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
struct Strip {
    index: usize,
    layer_id: u64,
    pixels: Pixels,
    uv: Uv,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
struct Pixels {
    x: u32,
    y: u32,
    width: u32,
    height: u32,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
struct Uv {
    u_min: f64,
    v_min: f64,
    u_max: f64,
    v_max: f64,
}

/// Describe authored strip rectangles in document pixels and UVs,
/// with the same top-left origin in both coordinate systems.
pub fn trim_export_layout(graph: &Graph, extent: Extent) -> Option<TrimExportLayout> {
    let mut strips: Vec<_> = graph
        .material_nodes()
        .iter()
        .filter_map(|node| {
            let MaterialNodeParams::MaterialLayer { placement, .. } = &node.params else {
                return None;
            };
            if let PlacementMode::Strip(strip) = placement.mode
                && strip.validate(extent).is_ok()
            {
                Some((strip.top, node.id, strip))
            } else {
                None
            }
        })
        .collect();
    if strips.is_empty() {
        return None;
    }
    strips.sort_by_key(|&(top, node, _)| (top, node));
    let height = f64::from(extent.height);
    Some(TrimExportLayout {
        schema_version: 1,
        origin: "top-left",
        canvas: extent,
        strips: strips
            .into_iter()
            .enumerate()
            .map(|(index, (_, node, strip))| Strip {
                index: index + 1,
                layer_id: node.0,
                pixels: Pixels {
                    x: 0,
                    y: strip.top,
                    width: extent.width,
                    height: strip.height,
                },
                uv: Uv {
                    u_min: 0.0,
                    v_min: f64::from(strip.top) / height,
                    u_max: 1.0,
                    v_max: f64::from(strip.top + strip.height) / height,
                },
            })
            .collect(),
    })
}
