//! Original deterministic BC4 fitting primitives for BC4 and BC5 blocks.
//!
//! The CPU fitter is a reference; `Bc5Kernel` supplies bounded GPU encoding and
//! normal-aware DDS mips to the immutable export worker's format adapter.
//! BC4 is one BC5 channel: the same fit, an 8-byte block. The image helpers
//! below encode whole levels on CPU worker threads with the GPU kernel's
//! default endpoint search, and decode blocks for previews.

mod gpu;
pub use gpu::{Bc5Kernel, Bc5Quality, PreparedBc5, block_mips};

/// Endpoint search radius of the CPU reference (`Bc5Quality::Maximum`).
const REFERENCE_RADIUS: u8 = 4;
/// Search radius of the image helpers: both palette modes around the extrema
/// plus one step, which fits gradients the extrema alone miss.
const IMAGE_RADIUS: u8 = 1;

/// Encode two UNORM channels in row-major order as a BC5 block.
pub fn encode_block(pixels: &[[u8; 2]; 16]) -> [u8; 16] {
    let mut result = [0; 16];
    for channel in 0..2 {
        let values = pixels.map(|pixel| pixel[channel]);
        result[channel * 8..channel * 8 + 8]
            .copy_from_slice(&encode_channel(&values, REFERENCE_RADIUS));
    }
    result
}

/// Encode one UNORM channel in row-major order as a BC4 block.
pub fn encode_bc4_block(values: &[u8; 16]) -> [u8; 8] {
    encode_channel(values, REFERENCE_RADIUS)
}

fn palette(e0: u8, e1: u8) -> [f32; 8] {
    let mut palette = [0.0f32; 8];
    palette[0] = f32::from(e0);
    palette[1] = f32::from(e1);
    if e0 > e1 {
        for i in 1..=6 {
            palette[i + 1] = ((7 - i) as f32 * palette[0] + i as f32 * palette[1]) / 7.0;
        }
    } else {
        for i in 1..=4 {
            palette[i + 1] = ((5 - i) as f32 * palette[0] + i as f32 * palette[1]) / 5.0;
        }
        palette[6] = 0.0;
        palette[7] = 255.0;
    }
    palette
}

fn encode_channel(values: &[u8; 16], radius: u8) -> [u8; 8] {
    let min = *values.iter().min().unwrap();
    let max = *values.iter().max().unwrap();
    // Search a bounded neighbourhood of the extrema. Include both BC4 palette
    // modes; strict comparison gives deterministic endpoint/index tie-breaking.
    let mut best_error = u64::MAX;
    let mut best = [0; 8];
    for a in min.saturating_sub(radius)..=min.saturating_add(radius) {
        for b in max.saturating_sub(radius)..=max.saturating_add(radius) {
            for (e0, e1) in [(a, b), (b, a)] {
                let palette = palette(e0, e1);
                let mut bits = 0u64;
                let mut error = 0u64;
                for (index, value) in values.iter().enumerate() {
                    let (choice, distance) = palette
                        .iter()
                        .enumerate()
                        .map(|(i, p)| {
                            let delta = (f32::from(*value) - p) * 35.0;
                            (i, (delta * delta).round() as u64)
                        })
                        .min_by_key(|&(_, distance)| distance)
                        .unwrap();
                    error += distance;
                    bits |= (choice as u64) << (3 * index);
                }
                if error < best_error {
                    best_error = error;
                    best[0] = e0;
                    best[1] = e1;
                    best[2..].copy_from_slice(&bits.to_le_bytes()[..6]);
                }
            }
        }
    }
    best
}

/// Decode a BC4 block to 16 values in row-major order, rounding palette
/// entries to the nearest code as hardware UNORM decoders do.
pub fn decode_bc4_block(block: &[u8; 8]) -> [u8; 16] {
    let palette = palette(block[0], block[1]).map(|p| p.round() as u8);
    let mut bits = [0u8; 8];
    bits[..6].copy_from_slice(&block[2..]);
    let bits = u64::from_le_bytes(bits);
    std::array::from_fn(|index| palette[((bits >> (3 * index)) & 7) as usize])
}

/// Decode a BC5 block to 16 (red, green) pairs in row-major order.
pub fn decode_bc5_block(block: &[u8; 16]) -> [[u8; 2]; 16] {
    let red = decode_bc4_block(block[..8].try_into().unwrap());
    let green = decode_bc4_block(block[8..].try_into().unwrap());
    std::array::from_fn(|index| [red[index], green[index]])
}

/// Run `encode` for every block row of a `width`×`height` level on all cores,
/// concatenating `block_bytes`-sized blocks in row-major block order.
fn encode_rows(
    width: u32,
    height: u32,
    block_bytes: usize,
    encode: impl Fn(u32, u32) -> Vec<u8> + Sync,
) -> Vec<u8> {
    let rows = height.div_ceil(4);
    let row_bytes = width.div_ceil(4) as usize * block_bytes;
    let mut out = vec![0u8; rows as usize * row_bytes];
    let threads = std::thread::available_parallelism()
        .map_or(1, |n| n.get())
        .clamp(1, 32);
    let per_thread = (rows as usize).div_ceil(threads).max(1);
    std::thread::scope(|scope| {
        for (chunk, slice) in out.chunks_mut(per_thread * row_bytes).enumerate() {
            let encode = &encode;
            scope.spawn(move || {
                for (offset, row) in slice.chunks_mut(row_bytes).enumerate() {
                    let block_y = (chunk * per_thread + offset) as u32;
                    for block_x in 0..width.div_ceil(4) {
                        let start = block_x as usize * block_bytes;
                        row[start..start + block_bytes].copy_from_slice(&encode(block_x, block_y));
                    }
                }
            });
        }
    });
    out
}

/// Gather a 4×4 block of one channel, repeating the last row/column at edges.
fn gather(
    data: &[u8],
    width: u32,
    height: u32,
    stride: usize,
    channel: usize,
    bx: u32,
    by: u32,
) -> [u8; 16] {
    std::array::from_fn(|i| {
        let x = (bx * 4 + i as u32 % 4).min(width - 1) as usize;
        let y = (by * 4 + i as u32 / 4).min(height - 1) as usize;
        data[(y * width as usize + x) * stride + channel]
    })
}

/// Encode one 8-bit channel (`width`×`height` values) as BC4 blocks.
pub fn encode_bc4_image(width: u32, height: u32, values: &[u8]) -> Vec<u8> {
    assert_eq!(values.len(), width as usize * height as usize);
    encode_rows(width, height, 8, |bx, by| {
        encode_channel(&gather(values, width, height, 1, 0, bx, by), IMAGE_RADIUS).to_vec()
    })
}

/// Encode interleaved 8-bit red/green pairs as BC5 blocks.
pub fn encode_bc5_image(width: u32, height: u32, rg: &[u8]) -> Vec<u8> {
    assert_eq!(rg.len(), width as usize * height as usize * 2);
    encode_rows(width, height, 16, |bx, by| {
        let mut block =
            encode_channel(&gather(rg, width, height, 2, 0, bx, by), IMAGE_RADIUS).to_vec();
        block.extend(encode_channel(
            &gather(rg, width, height, 2, 1, bx, by),
            IMAGE_RADIUS,
        ));
        block
    })
}

/// Decode BC4 blocks back to `width`×`height` values.
pub fn decode_bc4_image(width: u32, height: u32, blocks: &[u8]) -> Vec<u8> {
    let mut out = vec![0u8; width as usize * height as usize];
    let columns = width.div_ceil(4) as usize;
    for (index, block) in blocks.as_chunks::<8>().0.iter().enumerate() {
        let values = decode_bc4_block(block);
        let (bx, by) = ((index % columns) as u32, (index / columns) as u32);
        for (i, value) in values.into_iter().enumerate() {
            let (x, y) = (bx * 4 + i as u32 % 4, by * 4 + i as u32 / 4);
            if x < width && y < height {
                out[y as usize * width as usize + x as usize] = value;
            }
        }
    }
    out
}

/// Decode BC5 blocks back to interleaved red/green pairs.
pub fn decode_bc5_image(width: u32, height: u32, blocks: &[u8]) -> Vec<u8> {
    let mut out = vec![0u8; width as usize * height as usize * 2];
    let columns = width.div_ceil(4) as usize;
    for (index, block) in blocks.as_chunks::<16>().0.iter().enumerate() {
        let pairs = decode_bc5_block(block);
        let (bx, by) = ((index % columns) as u32, (index / columns) as u32);
        for (i, pair) in pairs.into_iter().enumerate() {
            let (x, y) = (bx * 4 + i as u32 % 4, by * 4 + i as u32 / 4);
            if x < width && y < height {
                let at = (y as usize * width as usize + x as usize) * 2;
                out[at..at + 2].copy_from_slice(&pair);
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lcg(seed: &mut u32) -> u8 {
        *seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        (*seed >> 24) as u8
    }

    #[test]
    fn bc4_round_trip_stays_within_the_palette_step() {
        let mut seed = 7;
        for case in 0..400 {
            let values: [u8; 16] = match case % 4 {
                // Random spread.
                0 => std::array::from_fn(|_| lcg(&mut seed)),
                // Narrow noise around a level.
                1 => {
                    let base = lcg(&mut seed) / 2 + 40;
                    std::array::from_fn(|_| base + lcg(&mut seed) % 24)
                }
                // Smooth ramp.
                2 => {
                    let start = lcg(&mut seed) / 2;
                    std::array::from_fn(|i| start + (i as u8) * 7)
                }
                // Flat.
                _ => [lcg(&mut seed); 16],
            };
            let (min, max) = (*values.iter().min().unwrap(), *values.iter().max().unwrap());
            let range = f64::from(max - min);
            for (block, radius) in [
                (encode_bc4_block(&values), REFERENCE_RADIUS),
                (encode_channel(&values, IMAGE_RADIUS), IMAGE_RADIUS),
            ] {
                let decoded = decode_bc4_block(&block);
                // The (max, min) eight-level candidate is always searched and
                // is within range/14 of every value, so the least-squares fit
                // is no worse in RMS (plus palette rounding on decode).
                let squared: f64 = values
                    .iter()
                    .zip(decoded)
                    .map(|(a, b)| f64::from(a.abs_diff(b)).powi(2))
                    .sum();
                assert!(
                    (squared / 16.).sqrt() <= range / 14. + 1.,
                    "case {case}: {values:?} -> {decoded:?}"
                );
                // Any value is at most half a six-level step from the palette
                // spanning extrema moved by the search radius.
                let r = f64::from(radius);
                let bound = r.max(((range + 2. * r) / 10.).ceil()) + 1.;
                for (a, b) in values.iter().zip(decoded) {
                    assert!(
                        f64::from(a.abs_diff(b)) <= bound,
                        "case {case}: {values:?} -> {decoded:?}"
                    );
                }
            }
            if case % 4 == 3 {
                assert_eq!(decode_bc4_block(&encode_bc4_block(&values)), values);
            }
        }
    }

    #[test]
    fn bc4_is_one_bc5_channel_and_images_decode_back() {
        let values: [u8; 16] = std::array::from_fn(|i| (i * 13) as u8);
        let pairs: [[u8; 2]; 16] = std::array::from_fn(|i| [values[i], 255 - values[i]]);
        let bc5 = encode_block(&pairs);
        assert_eq!(bc5[..8], encode_bc4_block(&values));
        assert_eq!(
            decode_bc5_block(&bc5).map(|p| p[0]),
            decode_bc4_block(&encode_bc4_block(&values))
        );
        // Odd sizes exercise edge clamping and partial blocks.
        let (w, h) = (13, 6);
        // A smooth ramp: at most 30 codes across a block.
        let plane: Vec<u8> = (0..w * h).map(|i| (i % w * 4 + i / w * 6) as u8).collect();
        let blocks = encode_bc4_image(w, h, &plane);
        assert_eq!(blocks.len(), (w.div_ceil(4) * h.div_ceil(4) * 8) as usize);
        let decoded = decode_bc4_image(w, h, &blocks);
        for (a, b) in plane.iter().zip(&decoded) {
            assert!(a.abs_diff(*b) <= 5, "{a} vs {b}");
        }
        let rg: Vec<u8> = plane.iter().flat_map(|&v| [v, 255 - v]).collect();
        let decoded = decode_bc5_image(w, h, &encode_bc5_image(w, h, &rg));
        for (a, b) in rg.iter().zip(&decoded) {
            assert!(a.abs_diff(*b) <= 5, "{a} vs {b}");
        }
    }
}
