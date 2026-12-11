use exr::prelude::*;
use std::io::Cursor;
use texelith_io::encoders::*;
use tiff::decoder::{Decoder, DecodingResult};

#[test]
fn tiff_preserves_samples_at_all_precisions() {
    let eight = [1, 19, 93, 255, 37, 11, 251, 0];
    let sixteen = [0, 1, 255, 256, 32768, 65535, 12345, 54321];
    let floats = [-4.5, 0.0031308, 0.25, 0.5, 1.0, 1.1234567, 20.125, 0.125];
    for (layout, count) in [
        (PngChannels::Scalar, 1),
        (PngChannels::Rgb, 3),
        (PngChannels::Rgba, 4),
    ] {
        let count = 2 * count;
        let bytes = encode_tiff8(2, 1, layout, &eight[..count]).unwrap();
        let mut decoder = Decoder::new(Cursor::new(bytes)).unwrap();
        assert_eq!(decoder.dimensions().unwrap(), (2, 1));
        assert!(
            matches!(decoder.read_image().unwrap(), DecodingResult::U8(v) if v == eight[..count])
        );

        let bytes = encode_tiff16(2, 1, layout, &sixteen[..count]).unwrap();
        let mut decoder = Decoder::new(Cursor::new(bytes)).unwrap();
        assert!(
            matches!(decoder.read_image().unwrap(), DecodingResult::U16(v) if v == sixteen[..count])
        );

        let bytes = encode_tiff32(2, 1, layout, &floats[..count]).unwrap();
        let mut decoder = Decoder::new(Cursor::new(bytes)).unwrap();
        assert!(
            matches!(decoder.read_image().unwrap(), DecodingResult::F32(v) if v == floats[..count])
        );
    }
}

#[test]
fn exr_writes_full_float_rgba_and_tga_preserves_byte_order() {
    let samples = [-0.125, 0.001, 0.1234567, 0.375, 1.0, 4.125, 100.0, 0.0];
    let bytes = encode_exr_float(2, 1, PngChannels::Rgba, &samples).unwrap();
    let pixels = read()
        .no_deep_data()
        .largest_resolution_level()
        .rgba_channels(
            |size, _| vec![[0.0; 4]; size.area()],
            |pixels, position, value: (f32, f32, f32, f32)| {
                pixels[position.x()] = [value.0, value.1, value.2, value.3];
            },
        )
        .first_valid_layer()
        .all_attributes()
        .non_parallel()
        .from_buffered(Cursor::new(bytes))
        .unwrap();
    assert_eq!(
        pixels.layer_data.channel_data.pixels.as_flattened(),
        &samples
    );

    let bytes = [7, 99, 191, 11, 27, 109, 211, 251];
    for (layout, count) in [
        (PngChannels::Scalar, 1),
        (PngChannels::Rgb, 3),
        (PngChannels::Rgba, 4),
    ] {
        let samples = &bytes[..2 * count];
        let output = encode_tga8(2, 1, layout, samples).unwrap();
        let image = image::load_from_memory_with_format(&output, image::ImageFormat::Tga).unwrap();
        assert_eq!((image.width(), image.height()), (2, 1));
        assert_eq!(image.as_bytes(), samples);
    }
}
