//! Range, finiteness and positivity checks shared by material validation.

use super::MAX_PYRAMID_BANDS;
use crate::CoreError;

pub(super) fn invalid(reason: &'static str) -> CoreError {
    CoreError::InvalidMaterial(reason)
}

pub(super) fn finite(value: f32) -> Result<(), CoreError> {
    if value.is_finite() {
        Ok(())
    } else {
        Err(invalid("material parameters must be finite"))
    }
}

pub(super) fn range(value: f32, min: f32, max: f32) -> Result<(), CoreError> {
    finite(value)?;
    if (min..=max).contains(&value) {
        Ok(())
    } else {
        Err(invalid("material parameter outside its permitted range"))
    }
}

pub(super) fn positive(value: f32) -> Result<(), CoreError> {
    finite(value)?;
    if value > 0.0 {
        Ok(())
    } else {
        Err(invalid("solver tolerances must be positive"))
    }
}

pub(super) fn bands(values: &[f32]) -> Result<(), CoreError> {
    if !(1..=MAX_PYRAMID_BANDS).contains(&values.len()) {
        return Err(invalid("pyramid requires 1..=16 bands"));
    }
    values.iter().try_for_each(|value| finite(*value))
}

pub(super) fn splat(grid: u32, overlap: f32) -> Result<(), CoreError> {
    if !(2..=8).contains(&grid) {
        return Err(invalid("splat grid must be in 2..=8"));
    }
    range(overlap, 0.1, 0.5)
}
