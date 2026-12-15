//! Small CPU previews of mask items.
use super::*;

/// A tiny greyscale sketch of what the item contributes, until real per-item
/// previews exist (the compiled stages have no stable IDs to render).
pub(super) fn item_preview(
    ui: &mut egui::Ui,
    kind: &MaskItemKind,
    enabled: bool,
) -> egui::Response {
    const CELLS: usize = 6;
    let (rect, response) =
        ui.allocate_exact_size(egui::Vec2::splat(MIX_THUMB), egui::Sense::click());
    let cell = MIX_THUMB / CELLS as f32;
    let dim = if enabled { 1. } else { 0.4 };
    for y in 0..CELLS {
        for x in 0..CELLS {
            let (u, v) = (
                (x as f32 + 0.5) / CELLS as f32,
                (y as f32 + 0.5) / CELLS as f32,
            );
            let grey = (preview_value(kind, u, v).clamp(0., 1.) * dim * 255.) as u8;
            ui.painter().rect_filled(
                egui::Rect::from_min_size(
                    rect.min + egui::vec2(x as f32, y as f32) * cell,
                    egui::Vec2::splat(cell),
                ),
                0.,
                egui::Color32::from_gray(grey),
            );
        }
    }
    ui.painter().rect_stroke(
        rect,
        2,
        egui::Stroke::new(1., theme::SEPARATOR),
        egui::StrokeKind::Inside,
    );
    response
}

fn preview_value(kind: &MaskItemKind, u: f32, v: f32) -> f32 {
    match *kind {
        MaskItemKind::Component { ref source, .. } => {
            (component_info(source).preview)(source, u, v)
        }
        MaskItemKind::Modifier(ref modifier) => match *modifier {
            MaskModifier::Levels { low, high } => {
                ((u - low) / (high - low).max(1e-3)).clamp(0., 1.)
            }
            MaskModifier::Invert => 1. - u,
            MaskModifier::Normalize => u,
            MaskModifier::Blur { .. } => {
                let t = ((u - 0.2) / 0.6).clamp(0., 1.);
                t * t * (3. - 2. * t)
            }
            MaskModifier::Clamp { min, max } => u.clamp(min, max),
            MaskModifier::GradientRemap { ref stops } => GradientStop::sample(stops, u),
            MaskModifier::Distort {
                strength,
                kind,
                seed,
                ..
            } => (u + strength * (2.0 * noise_preview(kind, seed, u, v) - 1.0)).rem_euclid(1.0),
            MaskModifier::Projection {
                scale,
                offset,
                rotation,
            } => {
                let (sin, cos) = rotation.to_radians().sin_cos();
                (cos * u * scale[0] - sin * v * scale[1] + offset[0]).rem_euclid(1.0)
            }
        },
    }
}

fn hash01(x: i32, y: i32, seed: u32) -> f32 {
    let mut h = (x as u32).wrapping_mul(0x9E37_79B1)
        ^ (y as u32).wrapping_mul(0x85EB_CA77)
        ^ seed.wrapping_mul(0xC2B2_AE3D);
    h ^= h >> 15;
    h = h.wrapping_mul(0x2C1B_3C6D);
    h ^= h >> 12;
    (h & 0xFFFF) as f32 / 65535.
}

pub(super) fn noise_preview(kind: NoiseKind, seed: u32, u: f32, v: f32) -> f32 {
    match kind {
        NoiseKind::Value => hash01((u * 6.) as i32, (v * 6.) as i32, seed),
        NoiseKind::Perlin => {
            let (x, y) = (u * 2., v * 2.);
            let (ix, iy) = (x.floor(), y.floor());
            let (fx, fy) = (x - ix, y - iy);
            let at = |dx: i32, dy: i32| hash01(ix as i32 + dx, iy as i32 + dy, seed);
            let top = at(0, 0) * (1. - fx) + at(1, 0) * fx;
            let bottom = at(0, 1) * (1. - fx) + at(1, 1) * fx;
            top * (1. - fy) + bottom * fy
        }
        NoiseKind::Worley => {
            let (x, y) = (u * 3., v * 3.);
            let (ix, iy) = (x.floor() as i32, y.floor() as i32);
            let mut best = f32::MAX;
            for dy in -1..=1 {
                for dx in -1..=1 {
                    let (cx, cy) = (ix + dx, iy + dy);
                    let px = cx as f32 + hash01(cx, cy, seed);
                    let py = cy as f32 + hash01(cy, cx, seed ^ 0x55);
                    best = best.min(((x - px).powi(2) + (y - py).powi(2)).sqrt());
                }
            }
            1. - best.min(1.)
        }
    }
}
