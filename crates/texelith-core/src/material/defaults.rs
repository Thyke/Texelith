//! Serde defaults, skip predicates and small normalisers for material parameters.

use super::Boundary;

pub(super) fn default_softness() -> f32 {
    0.25
}

pub(crate) fn is_true(value: &bool) -> bool {
    *value
}

pub(crate) fn is_zero(value: &f32) -> bool {
    *value == 0.0
}

pub(crate) fn default_frequency_radius() -> f32 {
    8.0
}

pub(crate) fn is_default_frequency_radius(value: &f32) -> bool {
    *value == default_frequency_radius()
}

pub(crate) fn is_one(value: &f32) -> bool {
    *value == 1.0
}

pub(crate) fn default_one() -> f32 {
    1.0
}

pub(super) fn default_true() -> bool {
    true
}

pub(crate) fn normalized_rotation(angle: f32) -> f32 {
    use std::f32::consts::{PI, TAU};
    let reduced = angle % TAU;
    if reduced <= -PI {
        reduced + TAU
    } else if reduced > PI {
        reduced - TAU
    } else {
        reduced
    }
}

pub(super) fn paint_boundary() -> Boundary {
    Boundary::Repeat
}

pub(super) fn is_paint_default(value: &Boundary) -> bool {
    *value == Boundary::Repeat
}
