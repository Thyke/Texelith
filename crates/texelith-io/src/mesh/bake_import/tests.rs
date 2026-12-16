use super::*;
use texelith_core::{MeshData, Vertex};

fn classify(name: &str) -> Option<(BakerMap, Option<NormalConvention>)> {
    classify_baker_map(Path::new(name)).map(|m| (m.map, m.convention))
}

fn root(name: &str) -> PathBuf {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../target/verify26-fixtures")
        .join(format!("{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&root).unwrap();
    root
}

fn png(path: &Path, width: u32, height: u32, rgba: &[u8]) {
    use image::ImageEncoder;
    let mut data = Vec::new();
    image::codecs::png::PngEncoder::new(&mut data)
        .write_image(rgba, width, height, image::ExtendedColorType::Rgba8)
        .unwrap();
    std::fs::write(path, data).unwrap();
}

#[test]
fn baker_naming_styles_map_to_slots() {
    use BakerMap::*;
    let cases = [
        // Substance 3D Painter / Designer
        ("Helmet_normal_base.png", Normal),
        ("Helmet_world_space_normals.png", WorldNormal),
        ("Helmet_ambient_occlusion.png", Ao),
        ("Helmet_curvature.png", Curvature),
        ("Helmet_position.png", Position),
        ("Helmet_thickness.png", Thickness),
        ("Helmet_id.png", Id),
        ("Helmet_height.png", Height),
        // Marmoset Toolbag
        ("Helmet_normals.png", Normal),
        ("Helmet_normalObj.png", WorldNormal),
        ("Helmet_ao.png", Ao),
        ("Helmet_materialID.png", Id),
        // xNormal
        ("helmet_normals.tga", Normal),
        ("helmet_occlusion.tga", Ao),
        ("helmet_curv.tga", Curvature),
        ("helmet_heights.tga", Height),
        // Blender
        ("Helmet Normal.png", Normal),
        ("Helmet Ambient Occlusion.png", Ao),
        ("Helmet Position.png", Position),
        // Short and engine-style forms
        ("T_Helmet_NRM.png", Normal),
        ("T_Helmet_Normal_TS.png", Normal),
        ("T_Helmet_WSN.png", WorldNormal),
        ("T_Helmet_WorldNormal.png", WorldNormal),
        ("T_Helmet_ColorID.png", Id),
        ("T_Helmet_Displacement.png", Height),
        ("T_Helmet_Pos.png", Position),
    ];
    for (name, map) in cases {
        assert_eq!(classify(name).map(|(m, _)| m), Some(map), "{name}");
    }
    for name in [
        "Helmet_bent_normals.png",
        "Helmet_basecolor.png",
        "Helmet_roughness.png",
        "notes.png",
    ] {
        assert_eq!(classify(name), None, "{name}");
    }
    assert_eq!(Normal.slot(), Some(0));
    assert_eq!(WorldNormal.slot(), Some(0));
    assert_eq!(Curvature.slot(), Some(1));
    assert_eq!(Ao.slot(), Some(2));
    assert_eq!(Id.slot(), Some(3));
    assert_eq!([Position, Thickness, Height].map(BakerMap::slot), [None; 3]);
}

#[test]
fn normal_names_carry_directx_or_opengl_hints() {
    use NormalConvention::*;
    for (name, convention) in [
        ("Helmet_normal_DX.png", Some(DirectX)),
        ("Helmet_NormalDX.png", Some(DirectX)),
        ("Helmet_normal_directx.png", Some(DirectX)),
        ("Helmet_normal_unreal.png", Some(DirectX)),
        ("Helmet_normal_gl.png", Some(OpenGl)),
        ("Helmet_NormalGL.png", Some(OpenGl)),
        ("Helmet_normal_opengl.png", Some(OpenGl)),
        ("Helmet_normal.png", None),
    ] {
        assert_eq!(
            classify(name),
            Some((BakerMap::Normal, convention)),
            "{name}"
        );
    }
    // Only tangent-space normals carry a convention.
    assert_eq!(classify("Helmet_ao_dx.png"), Some((BakerMap::Ao, None)));
}

/// A tangent-space normal map of Gaussian bumps, whose mixed slopes tell the
/// conventions apart.
fn bumps(convention: NormalConvention) -> Vec<u8> {
    let size = 64;
    let height = |x: f32, y: f32| {
        [(20.0, 18.0), (44.0, 40.0), (30.0, 50.0)]
            .iter()
            .map(|(cx, cy)| 6.0 * (-((x - cx).powi(2) + (y - cy).powi(2)) / 60.0).exp())
            .sum::<f32>()
    };
    let mut pixels = Vec::new();
    for y in 0..size {
        for x in 0..size {
            let (x, y) = (x as f32, y as f32);
            let hx = 0.5 * (height(x + 1.0, y) - height(x - 1.0, y));
            let hy = 0.5 * (height(x, y + 1.0) - height(x, y - 1.0));
            // OpenGL green points up the image, against +y.
            let green = if convention == NormalConvention::OpenGl {
                hy
            } else {
                -hy
            };
            let [r, g, b] = encode_vector([-hx, green, 1.0]);
            pixels.extend([r, g, b, 255]);
        }
    }
    pixels
}

#[test]
fn normal_convention_is_detected_from_the_pixels() {
    use NormalConvention::*;
    assert_eq!(
        guess_normal_convention(&bumps(OpenGl), 64, 64),
        Some(OpenGl)
    );
    assert_eq!(
        guess_normal_convention(&bumps(DirectX), 64, 64),
        Some(DirectX)
    );
    let flat = [128, 128, 255, 255].repeat(64 * 64);
    assert_eq!(guess_normal_convention(&flat, 64, 64), None);

    // The scan guesses a normal without a name hint and keeps a stated hint.
    let dir = root("baker-scan");
    png(&dir.join("Rock_normal.png"), 64, 64, &bumps(DirectX));
    png(&dir.join("Rock_normal_gl.png"), 64, 64, &bumps(DirectX));
    png(&dir.join("Rock_ao.png"), 32, 32, &[200; 32 * 32 * 4]);
    std::fs::write(dir.join("readme.txt"), "not an image").unwrap();
    let files = scan_baker_inputs(std::slice::from_ref(&dir));
    assert_eq!(files.len(), 3);
    let by_name = |name: &str| files.iter().find(|f| f.path.ends_with(name)).unwrap();
    assert_eq!(by_name("Rock_normal.png").convention(), DirectX);
    assert_eq!(by_name("Rock_normal_gl.png").convention(), OpenGl);
    assert_eq!(
        by_name("Rock_ao.png").extent,
        Some(Extent::new(32, 32).unwrap())
    );
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn a_world_normal_takes_the_normal_slot_before_a_tangent_one() {
    let extent = Extent::new(4, 4).ok();
    let file = |name: &str| BakerFile {
        path: PathBuf::from(name),
        detected: classify_baker_map(Path::new(name)),
        extent,
        guessed: None,
    };
    let files = [
        file("a_normal.png"),
        file("a_ao.png"),
        file("a_world_normal.png"),
        file("a_position.png"),
        file("a_id.png"),
    ];
    assert_eq!(
        assign_baker_files(&files),
        [Some(2), None, Some(1), Some(4)]
    );
}

#[test]
fn mismatched_sizes_resample_and_id_colours_stay_exact() {
    let dir = root("baker-prepare");
    let cache = dir.join("cache");
    let extent = Extent::new(8, 8).unwrap();

    // Exact 8-bit PNG: linked as is.
    let exact = dir.join("Rock_ao.png");
    png(&exact, 8, 8, &[90; 8 * 8 * 4]);
    let prepared = prepare_baker_map(
        &exact,
        BakerMap::Ao,
        NormalConvention::OpenGl,
        extent,
        None,
        Some(&cache),
    )
    .unwrap();
    assert_eq!(prepared.path, exact);
    assert!(!prepared.resampled);

    // Other size: a cached copy at the document extent, flagged for a warning.
    let small = dir.join("Rock_curvature.png");
    png(&small, 4, 4, &[120; 4 * 4 * 4]);
    let prepared = prepare_baker_map(
        &small,
        BakerMap::Curvature,
        NormalConvention::OpenGl,
        extent,
        None,
        Some(&cache),
    )
    .unwrap();
    assert!(prepared.resampled);
    assert_eq!(prepared.source, Extent::new(4, 4).unwrap());
    assert!(prepared.path.starts_with(cache.join("mesh-maps")));
    let decoded = crate::mesh::decode_mesh_map_path(&prepared.path, extent).unwrap();
    assert!(
        decoded
            .rgba8
            .as_chunks::<4>()
            .0
            .iter()
            .all(|p| p[..3] == [120; 3])
    );
    // Without a cache there is nowhere to put the copy.
    assert!(
        prepare_baker_map(
            &small,
            BakerMap::Curvature,
            NormalConvention::OpenGl,
            extent,
            None,
            None
        )
        .is_err()
    );

    // ID: two colours in halves stay exactly those two colours.
    let id = dir.join("Rock_id.png");
    let mut pixels = Vec::new();
    for _y in 0..3 {
        for x in 0..3 {
            pixels.extend(if x < 2 {
                [200, 10, 40, 255]
            } else {
                [15, 180, 90, 255]
            });
        }
    }
    png(&id, 3, 3, &pixels);
    let prepared = prepare_baker_map(
        &id,
        BakerMap::Id,
        NormalConvention::OpenGl,
        extent,
        None,
        Some(&cache),
    )
    .unwrap();
    let decoded = crate::mesh::decode_mesh_map_path(&prepared.path, extent).unwrap();
    assert!(
        decoded
            .rgba8
            .as_chunks::<4>()
            .0
            .iter()
            .all(|p| p[..3] == [200, 10, 40] || p[..3] == [15, 180, 90])
    );
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn sixteen_bit_maps_become_eight_bit_copies() {
    use image::ImageEncoder;
    let dir = root("baker-16bit");
    let path = dir.join("Rock_ao.png");
    // 4x4 16-bit grey: two bytes per sample.
    let samples = [0x80u8, 0x00].repeat(4 * 4);
    let mut data = Vec::new();
    image::codecs::png::PngEncoder::new(&mut data)
        .write_image(&samples, 4, 4, image::ExtendedColorType::L16)
        .unwrap();
    std::fs::write(&path, data).unwrap();
    let extent = Extent::new(4, 4).unwrap();
    assert!(crate::mesh::decode_mesh_map_path(&path, extent).is_err());
    let prepared = prepare_baker_map(
        &path,
        BakerMap::Ao,
        NormalConvention::OpenGl,
        extent,
        None,
        Some(&dir.join("cache")),
    )
    .unwrap();
    assert!(!prepared.resampled);
    assert_ne!(prepared.path, path);
    assert!(crate::mesh::decode_mesh_map_path(&prepared.path, extent).is_ok());
    std::fs::remove_dir_all(dir).unwrap();
}

/// A unit quad over the whole UV square with normal +Z and tangent +X.
fn quad() -> ModelGeometry {
    let vertex = |position: [f32; 3], uv: [f32; 2]| Vertex {
        position,
        normal: [0.0, 0.0, 1.0],
        uv,
        tangent: [1.0, 0.0, 0.0, 1.0],
    };
    ModelGeometry {
        mesh: MeshData {
            vertices: vec![
                vertex([-1.0, 1.0, 0.0], [0.0, 0.0]),
                vertex([1.0, 1.0, 0.0], [1.0, 0.0]),
                vertex([1.0, -1.0, 0.0], [1.0, 1.0]),
                vertex([-1.0, -1.0, 0.0], [0.0, 1.0]),
            ],
            indices: vec![0, 2, 1, 0, 3, 2],
        },
        triangle_parts: vec![0, 0],
    }
}

#[test]
fn tangent_normals_become_object_space_with_the_named_convention() {
    let dir = root("baker-tangent");
    let extent = Extent::new(4, 4).unwrap();
    let geometry = quad();
    let convert = |name: &str, rgb: [u8; 3], convention| {
        let path = dir.join(name);
        png(&path, 4, 4, &[rgb[0], rgb[1], rgb[2], 255].repeat(16));
        let prepared = prepare_baker_map(
            &path,
            BakerMap::Normal,
            convention,
            extent,
            Some(&geometry),
            Some(&dir.join("cache")),
        )
        .unwrap();
        let image = crate::mesh::decode_mesh_map_path(&prepared.path, extent).unwrap();
        decode_vector(&image.rgba8[..4])
    };
    let near = |a: [f32; 3], b: [f32; 3]| a.iter().zip(b).all(|(a, b)| (a - b).abs() < 0.02);
    // Flat stays the surface normal; +X follows the tangent.
    assert!(near(
        convert("flat_normal.png", [128, 128, 255], NormalConvention::OpenGl),
        [0.0, 0.0, 1.0]
    ));
    assert!(near(
        convert("x_normal.png", [255, 128, 128], NormalConvention::OpenGl),
        [1.0, 0.0, 0.0]
    ));
    // Green up is +B = cross(N, T) for OpenGL and the opposite for DirectX.
    assert!(near(
        convert(
            "up_normal_gl.png",
            [128, 255, 128],
            NormalConvention::OpenGl
        ),
        [0.0, 1.0, 0.0]
    ));
    assert!(near(
        convert(
            "up_normal_dx.png",
            [128, 255, 128],
            NormalConvention::DirectX
        ),
        [0.0, -1.0, 0.0]
    ));
    // Converting needs the model.
    let path = dir.join("flat_normal.png");
    assert!(
        prepare_baker_map(
            &path,
            BakerMap::Normal,
            NormalConvention::OpenGl,
            extent,
            None,
            Some(&dir.join("cache"))
        )
        .is_err()
    );
    std::fs::remove_dir_all(dir).unwrap();
}
