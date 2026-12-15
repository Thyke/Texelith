//! Evidence fixtures: texture sets generated from CC0 photos and written in
//! four naming styles, so the Pack module sees what real downloads look like.
use std::path::{Path, PathBuf};
use texelith_io::encoders::{PngChannels, PngColorIntent, encode_png8, encode_png16};

/// Generated maps of one photo at `size`×`size`, as 0..1 planes.
struct Maps {
    size: u32,
    albedo: Vec<[u8; 3]>,
    height: Vec<f32>,
    normal: Vec<[f32; 3]>,
    roughness: Vec<f32>,
    ao: Vec<f32>,
    metallic: Vec<f32>,
}

fn generate(photo: &Path, size: u32, metal: bool) -> Result<Maps, String> {
    let image = texelith_io::decode_path(photo, texelith_io::ColorIntent::PhotoSrgb)
        .map_err(|e| format!("{}: {e}", photo.display()))?;
    let from = [image.width, image.height];
    let plane = |c: usize| {
        let values = image
            .rgba8
            .as_chunks::<4>()
            .0
            .iter()
            .map(|p| u16::from(p[c]) * 257)
            .collect();
        texelith_io::pack::resize_plane(values, from, [size, size], true)
    };
    let (r, g, b) = (plane(0), plane(1), plane(2));
    let n = (size * size) as usize;
    let albedo: Vec<[u8; 3]> = (0..n)
        .map(|i| [r[i], g[i], b[i]].map(texelith_io::pack::to_u8))
        .collect();
    let lum: Vec<f32> = albedo
        .iter()
        .map(|p| {
            (0.2126 * f32::from(p[0]) + 0.7152 * f32::from(p[1]) + 0.0722 * f32::from(p[2])) / 255.
        })
        .collect();
    let at = |x: i64, y: i64| {
        let s = i64::from(size);
        (y.rem_euclid(s) * s + x.rem_euclid(s)) as usize
    };
    // A 5×5 box blur of luminance stands in for height.
    let height: Vec<f32> = (0..n)
        .map(|i| {
            let (x, y) = ((i as u32 % size) as i64, (i as u32 / size) as i64);
            let mut sum = 0.;
            for dy in -2..=2 {
                for dx in -2..=2 {
                    sum += lum[at(x + dx, y + dy)];
                }
            }
            sum / 25.
        })
        .collect();
    let normal = (0..n)
        .map(|i| {
            let (x, y) = ((i as u32 % size) as i64, (i as u32 / size) as i64);
            let dx = height[at(x + 1, y)] - height[at(x - 1, y)];
            let dy = height[at(x, y + 1)] - height[at(x, y - 1)];
            let v = [-dx * 6., dy * 6., 1.];
            let l = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
            v.map(|c| c / l)
        })
        .collect();
    let roughness = lum
        .iter()
        .map(|l| (0.35 + (1. - l) * 0.55).clamp(0., 1.))
        .collect();
    let ao = height
        .iter()
        .map(|h| (0.35 + h.sqrt() * 0.75).clamp(0., 1.))
        .collect();
    let metallic = albedo
        .iter()
        .map(|p| {
            let max = p.iter().copied().max().unwrap_or(0);
            let min = p.iter().copied().min().unwrap_or(0);
            if metal && max > 120 && f32::from(max - min) < f32::from(max) * 0.25 {
                1.
            } else {
                0.
            }
        })
        .collect();
    Ok(Maps {
        size,
        albedo,
        height,
        normal,
        roughness,
        ao,
        metallic,
    })
}

fn code(v: f32) -> u8 {
    (v.clamp(0., 1.) * 255.).round() as u8
}

fn write(path: PathBuf, bytes: Result<Vec<u8>, texelith_io::IoError>) -> Result<PathBuf, String> {
    std::fs::write(&path, bytes.map_err(|e| e.to_string())?).map_err(|e| e.to_string())?;
    Ok(path)
}

impl Maps {
    fn rgb(&self, path: PathBuf, srgb: bool, pixels: Vec<u8>) -> Result<PathBuf, String> {
        let intent = if srgb {
            PngColorIntent::Srgb
        } else {
            PngColorIntent::Linear
        };
        write(
            path,
            encode_png8(self.size, self.size, PngChannels::Rgb, intent, &pixels),
        )
    }
    fn albedo(&self, path: PathBuf) -> Result<PathBuf, String> {
        self.rgb(path, true, self.albedo.iter().flatten().copied().collect())
    }
    fn normal(&self, path: PathBuf, directx: bool) -> Result<PathBuf, String> {
        let pixels = self
            .normal
            .iter()
            .flat_map(|n| {
                let y = if directx { -n[1] } else { n[1] };
                [n[0], y, n[2]].map(|c| code(c * 0.5 + 0.5))
            })
            .collect();
        self.rgb(path, false, pixels)
    }
    fn gray(&self, path: PathBuf, values: &[f32], size: u32) -> Result<PathBuf, String> {
        let codes: Vec<u16> = values
            .iter()
            .map(|v| (v.clamp(0., 1.) * 65535.).round() as u16)
            .collect();
        let resized =
            texelith_io::pack::resize_plane(codes, [self.size, self.size], [size, size], false);
        let pixels: Vec<u8> = resized.into_iter().map(texelith_io::pack::to_u8).collect();
        write(
            path,
            encode_png8(
                size,
                size,
                PngChannels::Scalar,
                PngColorIntent::Linear,
                &pixels,
            ),
        )
    }
    fn height16(&self, path: PathBuf) -> Result<PathBuf, String> {
        let values: Vec<u16> = self
            .height
            .iter()
            .map(|v| (v * 65535.).round() as u16)
            .collect();
        write(
            path,
            encode_png16(
                self.size,
                self.size,
                PngChannels::Scalar,
                PngColorIntent::Linear,
                &values,
            ),
        )
    }
    fn orm(&self, path: PathBuf) -> Result<PathBuf, String> {
        let pixels = (0..self.albedo.len())
            .flat_map(|i| {
                [
                    code(self.ao[i]),
                    code(self.roughness[i]),
                    code(self.metallic[i]),
                ]
            })
            .collect();
        self.rgb(path, false, pixels)
    }
}

/// Sets for the pack polish evidence, one folder each, from the CC0 photos:
/// a brick set whose roughness PNG is tagged sRGB, a Unity mask map to
/// unpack, a cut-out with an opacity map for padding, and a rock set for the
/// Terrain3D layout.
pub(crate) fn write_a2_fixtures(photos: &Path, folder: &Path) -> Result<Vec<PathBuf>, String> {
    let size = 512;
    let photo = |name: &str| photos.join(name);
    let dir = |name: &str| -> Result<PathBuf, String> {
        let path = folder.join(name);
        std::fs::create_dir_all(&path).map_err(|e| e.to_string())?;
        Ok(path)
    };

    let brick_dir = dir("brick")?;
    let brick = generate(&photo("red_brick_03_diff_2k.jpg"), size, false)?;
    let j = |name: &str| brick_dir.join(name);
    brick.albedo(j("red_brick_03_diff_512.png"))?;
    brick.normal(j("red_brick_03_nor_gl_512.png"), false)?;
    // Saved through a colour pipeline: tagged sRGB although it is data.
    let rough = brick.roughness.iter().flat_map(|&r| [code(r); 3]).collect();
    brick.rgb(j("red_brick_03_rough_512.png"), true, rough)?;
    brick.gray(j("red_brick_03_ao_512.png"), &brick.ao, size)?;

    let metal_dir = dir("maskmap")?;
    let metal = generate(&photo("rusty_metal_02_diff_2k.jpg"), size, true)?;
    let j = |name: &str| metal_dir.join(name);
    metal.albedo(j("RustyCrate_BaseColor.png"))?;
    metal.normal(j("RustyCrate_Normal.png"), false)?;
    let mask: Vec<u8> = (0..metal.albedo.len())
        .flat_map(|i| {
            [
                code(metal.metallic[i]),
                code(metal.ao[i]),
                0,
                code(1. - metal.roughness[i]),
            ]
        })
        .collect();
    write(
        j("RustyCrate_MaskMap.png"),
        encode_png8(size, size, PngChannels::Rgba, PngColorIntent::Linear, &mask),
    )?;

    let cut_dir = dir("cutout")?;
    let wood = generate(&photo("wood_planks_diff_2k.jpg"), size, false)?;
    let j = |name: &str| cut_dir.join(name);
    // A leaf: two overlapping discs, on a magenta background.
    let inside = |i: usize| {
        let (x, y) = ((i as u32 % size) as f32, (i as u32 / size) as f32);
        let s = size as f32;
        let disc = |cx: f32, cy: f32, r: f32| (x - cx).hypot(y - cy) < r;
        disc(s * 0.42, s * 0.5, s * 0.3) && disc(s * 0.58, s * 0.5, s * 0.3)
    };
    let color = (0..wood.albedo.len())
        .flat_map(|i| {
            if inside(i) {
                wood.albedo[i]
            } else {
                [255, 0, 255]
            }
        })
        .collect();
    wood.rgb(j("Leaf_BaseColor.png"), true, color)?;
    let opacity: Vec<f32> = (0..wood.albedo.len())
        .map(|i| if inside(i) { 1. } else { 0. })
        .collect();
    wood.gray(j("Leaf_Opacity.png"), &opacity, size)?;

    let rock_dir = dir("terrain")?;
    let rock = generate(&photo("rock_wall_08_diff_2k.jpg"), size, false)?;
    let j = |name: &str| rock_dir.join(name);
    rock.albedo(j("ground_rock_col.png"))?;
    rock.normal(j("ground_rock_nrm_gl.png"), false)?;
    rock.gray(j("ground_rock_rough.png"), &rock.roughness, size)?;
    rock.height16(j("ground_rock_height.png"))?;
    Ok(vec![brick_dir, metal_dir, cut_dir, rock_dir])
}

/// Write four sets from the photos in `photos` into `folder`:
/// lowercase map-then-resolution names with an OpenGL hint and no metallic,
/// id-resolution-map names with gloss, an unknown normal, a half-size AO and
/// a cavity map, engine `T_` names with a packed ORM, and resolution/container
/// names with both normal conventions.
pub(crate) fn write_fixture_sets(photos: &Path, folder: &Path) -> Result<(), String> {
    let size = 1024;
    let photo = |name: &str| photos.join(name);
    let brick = generate(&photo("red_brick_03_diff_2k.jpg"), size, false)?;
    let j = |name: &str| folder.join(name);
    brick.albedo(j("red_brick_03_diff_1k.png"))?;
    brick.normal(j("red_brick_03_nor_gl_1k.png"), false)?;
    brick.gray(j("red_brick_03_rough_1k.png"), &brick.roughness, size)?;
    brick.height16(j("red_brick_03_disp_1k.png"))?;
    brick.gray(j("red_brick_03_ao_1k.png"), &brick.ao, size)?;

    let rock = generate(&photo("rock_wall_08_diff_2k.jpg"), size, false)?;
    rock.albedo(j("rock_wall_2K_Albedo.png"))?;
    rock.normal(j("rock_wall_2K_Normal_LOD0.png"), false)?;
    let gloss: Vec<f32> = rock.roughness.iter().map(|r| 1. - r).collect();
    rock.gray(j("rock_wall_2K_Gloss.png"), &gloss, size)?;
    rock.gray(j("rock_wall_2K_AO.png"), &rock.ao, size / 2)?;
    rock.height16(j("rock_wall_2K_Displacement.png"))?;
    rock.gray(j("rock_wall_2K_Cavity.png"), &rock.ao, size)?;

    let metal = generate(&photo("rusty_metal_02_diff_2k.jpg"), size, true)?;
    metal.albedo(j("T_RustyMetal_D.png"))?;
    metal.normal(j("T_RustyMetal_N.png"), true)?;
    metal.orm(j("T_RustyMetal_ORM.png"))?;

    let wood = generate(&photo("wood_planks_diff_2k.jpg"), size, false)?;
    wood.albedo(j("WoodPlanks_1K-PNG_Color.png"))?;
    wood.normal(j("WoodPlanks_1K-PNG_NormalDX.png"), true)?;
    wood.normal(j("WoodPlanks_1K-PNG_NormalGL.png"), false)?;
    wood.gray(j("WoodPlanks_1K-PNG_Roughness.png"), &wood.roughness, size)?;
    wood.gray(j("WoodPlanks_1K-PNG_Metalness.png"), &wood.metallic, size)?;
    Ok(())
}
