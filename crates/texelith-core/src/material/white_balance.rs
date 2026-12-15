//! White balance for a photo colour source: a per-channel gain on linear
//! colour, chosen by picking a pixel that should be neutral grey.

/// The allowed gain per channel. Wider than any real photo tint, narrow
/// enough that a near-black pick cannot blow the other channels up.
pub const WHITE_BALANCE_RANGE: std::ops::RangeInclusive<f32> = 0.05..=20.0;

/// Channels darker than this (linear) cannot be balanced reliably.
const MIN_PICK: f32 = 1e-4;

/// The gain that turns `picked` (linear RGB, as shown) neutral grey while
/// keeping its Rec. 709 luminance: each channel scales to that luminance.
/// `current` is the gain already applied to the shown colour; the result
/// replaces it. `None` when the pick is too dark or the gain leaves the range.
pub fn white_balance_gain(picked: [f32; 3], current: [f32; 3]) -> Option<[f32; 3]> {
    if picked.iter().any(|c| !c.is_finite() || *c < MIN_PICK) {
        return None;
    }
    let [r, g, b] = picked;
    let luminance = 0.2126 * r + 0.7152 * g + 0.0722 * b;
    let gain = std::array::from_fn(|i| current[i] * luminance / picked[i]);
    gain.iter()
        .all(|g| WHITE_BALANCE_RANGE.contains(g))
        .then_some(gain)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_tinted_pick_becomes_neutral_with_its_luminance() {
        let picked = [0.30, 0.20, 0.10];
        let gain = white_balance_gain(picked, [1.0; 3]).unwrap();
        let balanced: [f32; 3] = std::array::from_fn(|i| picked[i] * gain[i]);
        let luminance = 0.2126 * 0.30 + 0.7152 * 0.20 + 0.0722 * 0.10;
        for c in balanced {
            assert!((c - luminance).abs() < 1e-6, "{balanced:?}");
        }
        // A second pick on the balanced image keeps the same gain.
        let again = white_balance_gain(balanced, gain).unwrap();
        for (a, b) in again.iter().zip(gain) {
            assert!((a - b).abs() < 1e-5);
        }
    }

    #[test]
    fn grey_needs_no_gain_and_black_cannot_be_balanced() {
        assert_eq!(white_balance_gain([0.5; 3], [1.0; 3]), Some([1.0; 3]));
        assert_eq!(white_balance_gain([0.0, 0.2, 0.2], [1.0; 3]), None);
        assert_eq!(white_balance_gain([0.001, 0.9, 0.9], [1.0; 3]), None);
    }
}
