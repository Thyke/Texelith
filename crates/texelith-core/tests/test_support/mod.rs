use texelith_core::{Extent, InputInterpretation, SourceDescriptor};

pub fn source(
    hash: u8,
    width: u32,
    height: u32,
    interpretation: InputInterpretation,
) -> SourceDescriptor {
    SourceDescriptor {
        content_hash: [hash; 32],
        extent: Extent::new(width, height).unwrap(),
        interpretation,
    }
}
