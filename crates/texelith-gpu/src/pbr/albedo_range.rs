//! The recommended PBR albedo range, shared by the viewport overlay (its WGSL
//! comes from [`shader_source`]) and the CPU statistics and 2D overlay in the UI.
//!
//! Convention: albedo is judged by its brightness as an sRGB code value, the
//! Rec. 709 luminance of the linear albedo encoded with the sRGB curve. Real
//! non-metal surfaces sit roughly between charcoal (about 30/255) and fresh
//! snow (about 240/255); values outside usually mean shadows or highlights
//! baked into the photo. Metals reflect most light, so a metal's albedo (its
//! specular colour) should stay above about 180/255. A pixel counts as metal
//! when its metallic value is above one half.

/// Darkest recommended non-metal albedo, as an sRGB code in `0..=1`.
pub const NON_METAL_MIN_SRGB: f32 = 30.0 / 255.0;
/// Brightest recommended non-metal albedo, as an sRGB code in `0..=1`.
pub const NON_METAL_MAX_SRGB: f32 = 240.0 / 255.0;
/// Darkest recommended metal albedo, as an sRGB code in `0..=1`.
pub const METAL_MIN_SRGB: f32 = 180.0 / 255.0;
/// Metallic values above this count as metal.
pub const METAL_THRESHOLD: f32 = 0.5;

/// Overlay colours (sRGB): blue for too dark, red for too bright, orange for
/// a metal that is too dark.
pub const MARK_TOO_DARK: [u8; 3] = [40, 110, 255];
pub const MARK_TOO_BRIGHT: [u8; 3] = [255, 45, 45];
pub const MARK_METAL_TOO_DARK: [u8; 3] = [255, 150, 20];

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum AlbedoRange {
    InRange,
    TooDark,
    TooBright,
    MetalTooDark,
}

impl AlbedoRange {
    pub fn mark(self) -> Option<[u8; 3]> {
        match self {
            Self::InRange => None,
            Self::TooDark => Some(MARK_TOO_DARK),
            Self::TooBright => Some(MARK_TOO_BRIGHT),
            Self::MetalTooDark => Some(MARK_METAL_TOO_DARK),
        }
    }
}

/// The albedo brightness the thresholds compare against, as an sRGB code.
pub fn brightness(albedo: [f32; 3]) -> f32 {
    let [r, g, b] = albedo.map(|c| c.clamp(0.0, 1.0));
    super::linear_to_srgb(0.2126 * r + 0.7152 * g + 0.0722 * b)
}

/// Classifies one pixel from its linear albedo and metallic value.
pub fn classify(albedo: [f32; 3], metallic: f32) -> AlbedoRange {
    let value = brightness(albedo);
    if metallic > METAL_THRESHOLD {
        if value < METAL_MIN_SRGB {
            AlbedoRange::MetalTooDark
        } else {
            AlbedoRange::InRange
        }
    } else if value < NON_METAL_MIN_SRGB {
        AlbedoRange::TooDark
    } else if value > NON_METAL_MAX_SRGB {
        AlbedoRange::TooBright
    } else {
        AlbedoRange::InRange
    }
}

/// Counts of each class over a set of pixels.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct AlbedoRangeStats {
    pub total: u64,
    pub too_dark: u64,
    pub too_bright: u64,
    pub metal_too_dark: u64,
}

impl AlbedoRangeStats {
    pub fn add(&mut self, range: AlbedoRange) {
        self.total += 1;
        match range {
            AlbedoRange::InRange => {}
            AlbedoRange::TooDark => self.too_dark += 1,
            AlbedoRange::TooBright => self.too_bright += 1,
            AlbedoRange::MetalTooDark => self.metal_too_dark += 1,
        }
    }

    pub fn out_of_range(&self) -> u64 {
        self.too_dark + self.too_bright + self.metal_too_dark
    }

    /// Share of pixels outside the range, in percent.
    pub fn percent(&self, count: u64) -> f32 {
        if self.total == 0 {
            0.0
        } else {
            (count as f64 * 100.0 / self.total as f64) as f32
        }
    }
}

fn linear(code: u8) -> f32 {
    let v = f32::from(code) / 255.0;
    if v <= 0.04045 {
        v / 12.92
    } else {
        ((v + 0.055) / 1.055).powf(2.4)
    }
}

/// WGSL for `albedo_mark(albedo, metallic) -> vec4<f32>`: the linear mark
/// colour in rgb and 1 in alpha when the pixel is out of range, else zero.
pub(crate) fn shader_source() -> String {
    let colour = |c: [u8; 3]| {
        let [r, g, b] = c.map(linear);
        format!("vec3({r:?}, {g:?}, {b:?})")
    };
    format!(
        "fn albedo_mark(albedo: vec3<f32>, metallic: f32) -> vec4<f32> {{
    let y = dot(clamp(albedo, vec3(0.0), vec3(1.0)), vec3(0.2126, 0.7152, 0.0722));
    let value = select(1.055 * pow(y, 1.0 / 2.4) - 0.055, 12.92 * y, y <= 0.0031308);
    if metallic > {metal:?} {{
        if value < {metal_min:?} {{ return vec4({metal_mark}, 1.0); }}
        return vec4(0.0);
    }}
    if value < {dark:?} {{ return vec4({dark_mark}, 1.0); }}
    if value > {bright:?} {{ return vec4({bright_mark}, 1.0); }}
    return vec4(0.0);
}}
",
        metal = METAL_THRESHOLD,
        metal_min = METAL_MIN_SRGB,
        dark = NON_METAL_MIN_SRGB,
        bright = NON_METAL_MAX_SRGB,
        metal_mark = colour(MARK_METAL_TOO_DARK),
        dark_mark = colour(MARK_TOO_DARK),
        bright_mark = colour(MARK_TOO_BRIGHT),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn from_code(code: u8) -> [f32; 3] {
        [linear(code); 3]
    }

    #[test]
    fn thresholds_follow_the_srgb_code_values() {
        assert_eq!(classify(from_code(29), 0.0), AlbedoRange::TooDark);
        assert_eq!(classify(from_code(31), 0.0), AlbedoRange::InRange);
        assert_eq!(classify(from_code(239), 0.0), AlbedoRange::InRange);
        assert_eq!(classify(from_code(241), 0.0), AlbedoRange::TooBright);
        assert_eq!(classify(from_code(179), 1.0), AlbedoRange::MetalTooDark);
        assert_eq!(classify(from_code(181), 1.0), AlbedoRange::InRange);
        // A bright metal is not a blown non-metal, and 0.5 is not yet metal.
        assert_eq!(classify(from_code(250), 0.9), AlbedoRange::InRange);
        assert_eq!(classify(from_code(100), 0.5), AlbedoRange::InRange);
    }

    #[test]
    fn stats_report_percentages() {
        let mut stats = AlbedoRangeStats::default();
        for range in [
            AlbedoRange::InRange,
            AlbedoRange::TooDark,
            AlbedoRange::TooBright,
            AlbedoRange::InRange,
        ] {
            stats.add(range);
        }
        assert_eq!(stats.out_of_range(), 2);
        assert_eq!(stats.percent(stats.out_of_range()), 50.0);
        assert_eq!(AlbedoRangeStats::default().percent(0), 0.0);
    }

    #[test]
    fn shader_constants_are_the_rust_constants() {
        let source = shader_source();
        assert!(source.contains(&format!("{NON_METAL_MIN_SRGB:?}")));
        assert!(source.contains(&format!("{NON_METAL_MAX_SRGB:?}")));
        assert!(source.contains(&format!("{METAL_MIN_SRGB:?}")));
    }
}
