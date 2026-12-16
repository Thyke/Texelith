//! Parsing, policy and schema checks, plus each subcommand on synthesized
//! inputs. Everything here runs on a test thread, where no window can open.
use super::{
    Console, Decision,
    args::{self, Command, FormatChoice, Overwrite, Preset, Target},
    decide, run,
    summary::{EXIT_FAILED, EXIT_OK, EXIT_USAGE, Item, SCHEMA, Summary},
};
use std::{
    ffi::OsString,
    path::{Path, PathBuf},
};
use texelith_core::{
    MapKind,
    pack::{EnginePreset, PackFormat, PackProfile},
};

fn os(args: &[&str]) -> Vec<OsString> {
    args.iter().map(OsString::from).collect()
}

fn parse(args: &[&str]) -> Result<Command, args::Usage> {
    args::parse(os(args))
}

/// Run the command line, capturing stdout and stderr; `answer` replies to prompts.
fn invoke(args: &[OsString], mut answer: Option<bool>) -> (u8, String, String, usize) {
    let mut out = Vec::new();
    let mut err = Vec::new();
    let mut asked = 0;
    let mut ask = |_: &Path| {
        asked += 1;
        answer.take()
    };
    let code = run(
        args.to_vec(),
        &mut Console {
            out: &mut out,
            err: &mut err,
            ask: &mut ask,
        },
    );
    (
        code,
        String::from_utf8(out).unwrap(),
        String::from_utf8(err).unwrap(),
        asked,
    )
}

fn json(stdout: &str) -> serde_json::Value {
    serde_json::from_str(stdout).unwrap_or_else(|e| panic!("{e}: {stdout}"))
}

#[test]
fn only_subcommands_and_help_leave_the_window_path() {
    for arg in ["material", "export", "pack", "help", "--help", "-h"] {
        assert!(args::is_cli(Some(&OsString::from(arg))), "{arg}");
    }
    for arg in ["--input", "photo.png", "Material", "--readme-snapshots"] {
        assert!(!args::is_cli(Some(&OsString::from(arg))), "{arg}");
    }
    assert!(!args::is_cli(None));
}

#[test]
fn help_is_available_for_every_command() {
    assert_eq!(parse(&["help"]).unwrap(), Command::Help(None));
    assert_eq!(parse(&["--help"]).unwrap(), Command::Help(None));
    assert_eq!(
        parse(&["help", "pack"]).unwrap(),
        Command::Help(Some("pack"))
    );
    for command in args::SUBCOMMANDS {
        assert_eq!(
            parse(&[command, "--help"]).unwrap(),
            Command::Help(Some(command))
        );
        let (code, out, err, _) = invoke(&os(&[command, "-h"]), None);
        assert_eq!(code, EXIT_OK);
        assert!(err.is_empty());
        assert!(
            out.contains(&format!("{} {command}", args::PROGRAM)),
            "{out}"
        );
        assert!(out.contains("--overwrite never|ask|always"), "{out}");
    }
    let (code, out, _, _) = invoke(&os(&["help"]), None);
    assert_eq!(code, EXIT_OK);
    assert!(out.contains("Exit codes: 0 done, 1 one or more items failed, 2 usage error."));
    assert!(parse(&["help", "paint"]).is_err());
}

#[test]
fn material_options_parse_in_both_spellings() {
    let Command::Material(material) = parse(&[
        "material",
        "photos",
        "--preset=unity",
        "--out",
        "textures",
        "--seamless",
        "--size",
        "2048",
        "--maps",
        "basecolor,normal",
        "--maps=roughness",
        "--overwrite=always",
        "--json",
        "--recursive",
    ])
    .unwrap() else {
        panic!("expected material");
    };
    assert_eq!(material.input, PathBuf::from("photos"));
    assert_eq!(material.preset, Preset::Builtin("unity-urp-v1"));
    assert!(material.seamless);
    assert_eq!(material.size, Some(2048));
    assert_eq!(
        material.maps,
        Some(
            [MapKind::Albedo, MapKind::Normal, MapKind::Roughness]
                .into_iter()
                .collect()
        )
    );
    assert_eq!(material.common.out, PathBuf::from("textures"));
    assert_eq!(material.common.overwrite, Overwrite::Always);
    assert!(material.common.json && material.common.recursive);

    let Command::Material(defaults) =
        parse(&["material", "a.jpg", "--preset", "my.JSON", "--out", "o"]).unwrap()
    else {
        panic!("expected material");
    };
    assert_eq!(defaults.preset, Preset::File("my.JSON".into()));
    assert_eq!(defaults.common.overwrite, Overwrite::Never);
    assert!(!defaults.seamless && !defaults.common.json && defaults.size.is_none());
}

#[test]
fn export_and_pack_options_parse() {
    let Command::Export(export) = parse(&["export", "p.texelith", "--out", "o"]).unwrap() else {
        panic!("expected export");
    };
    assert_eq!(export.preset, None);
    let Command::Export(export) = parse(&[
        "export", "projects", "--out", "o", "--preset", "godot", "--size", "512",
    ])
    .unwrap() else {
        panic!("expected export");
    };
    assert_eq!(export.preset, Some(Preset::Builtin("godot-v1")));
    assert_eq!(export.size, Some(512));

    let Command::Pack(pack) = parse(&[
        "pack",
        "sets",
        "--target",
        "unity-builtin",
        "--format",
        "bc7",
        "--out",
        "o",
    ])
    .unwrap() else {
        panic!("expected pack");
    };
    assert_eq!(pack.target, Target::Engine(EnginePreset::UnityBuiltIn));
    assert_eq!(
        pack.format,
        Some(FormatChoice::Block {
            dds: PackFormat::DdsBc7,
            ktx2: PackFormat::Ktx2Bc7
        })
    );
    let Command::Pack(pack) = parse(&[
        "pack",
        "sets",
        "--target",
        "mine.texelith-pack.json",
        "--out",
        "o",
    ])
    .unwrap() else {
        panic!("expected pack");
    };
    assert_eq!(pack.target, Target::File("mine.texelith-pack.json".into()));
    assert_eq!(pack.format, None);
}

#[test]
fn usage_errors_name_the_problem_and_exit_with_two() {
    let cases: [(&[&str], &str); 14] = [
        (
            &["material", "a.jpg", "--preset", "unreal"],
            "missing --out",
        ),
        (&["material", "a.jpg", "--out", "o"], "missing --preset"),
        (
            &["material", "--preset", "unreal", "--out", "o"],
            "missing input",
        ),
        (
            &[
                "material", "a.jpg", "b.jpg", "--preset", "unreal", "--out", "o",
            ],
            "one input",
        ),
        (
            &["material", "a.jpg", "--preset", "frostbite", "--out", "o"],
            "unknown preset",
        ),
        (
            &[
                "material", "a.jpg", "--preset", "unreal", "--out", "o", "--size", "0",
            ],
            "--size",
        ),
        (
            &[
                "material", "a.jpg", "--preset", "unreal", "--out", "o", "--size", "8192",
            ],
            "--size",
        ),
        (
            &[
                "material", "a.jpg", "--preset", "unreal", "--out", "o", "--maps", "gloss",
            ],
            "unknown map",
        ),
        (
            &[
                "material", "a.jpg", "--preset", "unreal", "--out", "o", "--target", "unreal",
            ],
            "does not apply",
        ),
        (
            &["export", "p", "--out", "o", "--overwrite", "sometimes"],
            "--overwrite",
        ),
        (&["export", "p", "--out", "o", "--out", "p"], "given twice"),
        (&["pack", "f", "--out", "o"], "missing --target"),
        (
            &[
                "pack", "f", "--out", "o", "--target", "unreal", "--format", "jpeg",
            ],
            "unknown format",
        ),
        (
            &["pack", "f", "--out", "o", "--target", "unreal", "--colour"],
            "unknown option",
        ),
    ];
    for (args, expected) in cases {
        let error = parse(args).unwrap_err();
        assert!(
            error.message.contains(expected),
            "{args:?}: {}",
            error.message
        );
        assert_eq!(error.command, Some(args[0]));
        let (code, out, err, _) = invoke(&os(args), None);
        assert_eq!(code, EXIT_USAGE, "{args:?}");
        assert!(out.is_empty(), "{args:?}: {out}");
        assert!(err.contains(&format!("{} --help", args[0])), "{err}");
    }
    assert_eq!(parse(&["paint"]).unwrap_err().command, None);
    let (code, _, err, _) = invoke(
        &os(&["pack", "no/such/folder", "--target", "unreal", "--out", "o"]),
        None,
    );
    assert_eq!(code, EXIT_USAGE);
    assert!(err.contains("cannot read input"), "{err}");
}

#[test]
fn overwrite_policy_decides_before_any_write() {
    let root = crate::test_support::unique_temp_dir("cli-overwrite");
    let existing = root.join("set");
    std::fs::create_dir_all(&existing).unwrap();
    let fresh = root.join("new");
    let mut never_asked = |_: &Path| -> Option<bool> { panic!("must not ask") };
    for policy in [Overwrite::Never, Overwrite::Ask, Overwrite::Always] {
        assert_eq!(
            decide(policy, &fresh, &mut never_asked),
            Decision::Write { replace: false }
        );
    }
    assert!(matches!(
        decide(Overwrite::Never, &existing, &mut never_asked),
        Decision::Skip(reason) if reason.contains("never")
    ));
    assert_eq!(
        decide(Overwrite::Always, &existing, &mut never_asked),
        Decision::Write { replace: true }
    );
    for (answer, expected) in [
        (Some(true), Decision::Write { replace: true }),
        (
            Some(false),
            Decision::Skip("exists; kept (answered no)".into()),
        ),
        (
            None,
            Decision::Skip("exists; kept (no terminal to ask)".into()),
        ),
    ] {
        let mut asked = Vec::new();
        let mut ask = |path: &Path| {
            asked.push(path.to_owned());
            answer
        };
        assert_eq!(decide(Overwrite::Ask, &existing, &mut ask), expected);
        assert_eq!(asked, vec![existing.clone()]);
    }
}

#[test]
fn summary_schema_counts_and_exit_codes() {
    let mut summary = Summary::new("pack", Path::new("out"), Overwrite::Never);
    let input = Path::new("in");
    summary.items = vec![
        Item::new(input, Some("out/a".into())).skipped("exists"),
        Item::new(input, None).skipped("exists"),
    ];
    assert_eq!(summary.exit_code(), EXIT_OK);
    let value = summary.to_json();
    assert_eq!(value["schema"], SCHEMA);
    assert_eq!(value["version"], 1);
    assert_eq!(value["command"], "pack");
    assert_eq!(value["ok"], true);
    assert_eq!(value["exit_code"], 0);
    assert_eq!(value["overwrite"], "never");
    assert_eq!(value["counts"]["skipped"], 2);
    assert_eq!(value["items"][1]["destination"], serde_json::Value::Null);
    let keys: Vec<_> = value["items"][0]
        .as_object()
        .unwrap()
        .keys()
        .cloned()
        .collect();
    assert_eq!(
        keys,
        [
            "destination",
            "error",
            "files",
            "input",
            "status",
            "warnings"
        ]
    );
    summary.items.push(Item::new(input, None).failed("broken"));
    assert_eq!(summary.exit_code(), EXIT_FAILED);
    assert_eq!(summary.to_json()["counts"]["failed"], 1);
    summary.items.clear();
    summary.error = Some("no GPU".into());
    assert_eq!(summary.exit_code(), EXIT_FAILED);
    assert_eq!(summary.to_json()["ok"], false);
    let mut text = Vec::new();
    summary.print(false, &mut text);
    assert!(String::from_utf8(text).unwrap().contains("error: no GPU"));
}

#[test]
fn format_override_keeps_outputs_that_cannot_hold_it() {
    let mut profile = PackProfile::preset(EnginePreset::Unreal);
    let notes = super::pack::apply_format(&mut profile, args::parse_format("bc7").unwrap());
    for output in profile.outputs.iter().filter(|o| o.enabled) {
        if matches!(output.channels.len(), 3 | 4) {
            assert_eq!(output.format, PackFormat::DdsBc7, "{}", output.label);
        } else {
            assert_ne!(output.format, PackFormat::DdsBc7, "{}", output.label);
            assert!(
                notes.iter().any(|n| n.starts_with(&output.label)),
                "{notes:?}"
            );
        }
    }
    profile.validate().unwrap();
    let mut profile = PackProfile::preset(EnginePreset::Unreal);
    super::pack::apply_format(&mut profile, args::parse_format("exr").unwrap());
    // EXR carries no sRGB tag, so colour outputs keep their own format.
    assert!(
        profile
            .outputs
            .iter()
            .filter(|o| o.enabled && o.srgb)
            .all(|o| o.format != PackFormat::Exr32)
    );
    profile.validate().unwrap();
}

#[test]
fn project_names_and_folder_scans() {
    use super::material::{find_projects, project_name};
    assert_eq!(project_name(Path::new("a/Wall.texelith")).unwrap(), "Wall");
    assert_eq!(project_name(Path::new("Old.TEXELITH.json")).unwrap(), "Old");
    assert!(project_name(Path::new(".texelith")).is_err());
    let root = crate::test_support::unique_temp_dir("cli-projects");
    std::fs::create_dir_all(root.join("nested")).unwrap();
    for name in [
        "b.texelith",
        "a.texelith.json",
        "notes.txt",
        "nested/c.texelith",
    ] {
        std::fs::write(root.join(name), b"{}").unwrap();
    }
    let flat = find_projects(&root, false).unwrap();
    assert_eq!(
        flat.iter()
            .map(|(p, r)| (p.file_name().unwrap().to_owned(), r.clone()))
            .collect::<Vec<_>>(),
        vec![
            ("a.texelith.json".into(), PathBuf::new()),
            ("b.texelith".into(), PathBuf::new())
        ]
    );
    let deep = find_projects(&root, true).unwrap();
    assert_eq!(deep.len(), 3);
    assert!(deep.contains(&(root.join("nested/c.texelith"), PathBuf::from("nested"))));
    assert!(find_projects(&root.join("notes.txt"), false).is_err());
    assert!(find_projects(&root.join("nested/c.texelith"), false).is_ok());
}

fn write_png(path: &Path, size: u32, seed: u8, channels: texelith_io::encoders::PngChannels) {
    use texelith_io::encoders::{PngChannels, PngColorIntent, encode_png8};
    let count = match channels {
        PngChannels::Scalar => 1,
        PngChannels::Rgb => 3,
        _ => 4,
    };
    let mut pixels = Vec::new();
    for y in 0..size {
        for x in 0..size {
            for c in 0..count {
                // A bumpy, photo-like pattern so generated maps are not flat.
                let wave = ((x * 7 + y * 13 + c * 29) % 64) as u8;
                pixels.push(seed.wrapping_add(wave).wrapping_add(((x ^ y) % 32) as u8));
            }
        }
    }
    let png = encode_png8(size, size, channels, PngColorIntent::Srgb, &pixels).unwrap();
    std::fs::write(path, png).unwrap();
}

fn pack_fixture(root: &Path) -> PathBuf {
    use texelith_io::encoders::PngChannels;
    let input = root.join("sets");
    std::fs::create_dir_all(&input).unwrap();
    write_png(&input.join("rock_BaseColor.png"), 64, 90, PngChannels::Rgb);
    write_png(&input.join("rock_Normal.png"), 64, 120, PngChannels::Rgb);
    write_png(
        &input.join("rock_Roughness.png"),
        64,
        30,
        PngChannels::Scalar,
    );
    write_png(&input.join("rock_AO.png"), 64, 200, PngChannels::Scalar);
    input
}

#[test]
fn pack_writes_sets_and_honours_the_overwrite_policy() {
    let root = crate::test_support::unique_temp_dir("cli-pack");
    let input = pack_fixture(&root);
    let out = root.join("out");
    let base = |extra: &[&str]| {
        let mut args = vec![
            OsString::from("pack"),
            input.clone().into(),
            "--target".into(),
            "unreal".into(),
            "--out".into(),
            out.clone().into(),
            "--json".into(),
        ];
        args.extend(extra.iter().map(OsString::from));
        args
    };
    let (code, stdout, stderr, _) = invoke(&base(&["--format", "png"]), None);
    assert_eq!(code, EXIT_OK, "{stderr}\n{stdout}");
    let value = json(&stdout);
    assert_eq!(value["command"], "pack");
    assert_eq!(value["counts"]["written"], 1, "{value}");
    let item = &value["items"][0];
    assert_eq!(item["status"], "written");
    let files: Vec<&str> = item["files"]
        .as_array()
        .unwrap()
        .iter()
        .map(|f| f.as_str().unwrap())
        .collect();
    assert!(files.contains(&"IMPORT.txt"), "{files:?}");
    assert!(
        files
            .iter()
            .all(|f| f.ends_with(".png") || *f == "IMPORT.txt"),
        "{files:?}"
    );
    let destination = PathBuf::from(item["destination"].as_str().unwrap());
    assert!(destination.starts_with(std::path::absolute(&out).unwrap()));
    for file in &files {
        assert!(destination.join(file).is_file());
    }
    assert!(stderr.contains("[1/1] rock"), "{stderr}");
    // Nothing is written next to the sources.
    assert_eq!(std::fs::read_dir(&input).unwrap().count(), 4);

    let (code, stdout, _, asked) = invoke(&base(&[]), Some(true));
    assert_eq!((code, asked), (EXIT_OK, 0));
    assert_eq!(json(&stdout)["items"][0]["status"], "skipped");

    let (code, stdout, _, asked) = invoke(&base(&["--overwrite", "ask"]), None);
    assert_eq!((code, asked), (EXIT_OK, 1));
    assert_eq!(json(&stdout)["counts"]["skipped"], 1);

    let (code, stdout, _, asked) = invoke(
        &base(&["--overwrite", "ask", "--format", "bc7"]),
        Some(true),
    );
    assert_eq!((code, asked), (EXIT_OK, 1));
    let value = json(&stdout);
    assert_eq!(value["items"][0]["status"], "written");
    assert!(
        value["items"][0]["files"]
            .as_array()
            .unwrap()
            .iter()
            .any(|f| f.as_str().unwrap().ends_with(".dds")),
        "{value}"
    );

    let (code, stdout, _, _) = invoke(&base(&["--overwrite", "always", "--format", "png"]), None);
    assert_eq!(code, EXIT_OK);
    assert_eq!(json(&stdout)["counts"]["written"], 1);
    // The replaced folder holds only the new set and no transaction leftovers.
    let names = super::summary::list_files(&out);
    assert_eq!(names, vec!["rock/".to_owned()], "{names:?}");
}

#[test]
fn pack_without_sets_fails_with_one() {
    let root = crate::test_support::unique_temp_dir("cli-pack-empty");
    std::fs::write(root.join("readme.txt"), b"no textures").unwrap();
    let args = os(&[
        "pack",
        root.to_str().unwrap(),
        "--target",
        "godot",
        "--json",
        "--out",
    ]);
    let mut args = args;
    args.push(root.join("out").into());
    let (code, stdout, _, _) = invoke(&args, None);
    assert_eq!(code, EXIT_FAILED);
    let value = json(&stdout);
    assert_eq!(value["ok"], false);
    assert!(value["error"].as_str().unwrap().contains("no texture sets"));
    assert!(!root.join("out").exists());
}

fn material_args(input: &Path, out: &Path, extra: &[&str]) -> Vec<OsString> {
    let mut args = vec![
        OsString::from("material"),
        input.into(),
        "--preset".into(),
        "unreal".into(),
        "--out".into(),
        out.into(),
        "--json".into(),
    ];
    args.extend(extra.iter().map(OsString::from));
    args
}

#[test]
fn material_turns_photos_into_sets_and_reports_partial_failures() {
    if crate::gpu_availability::skip_if_no_gpu() {
        return;
    }
    use texelith_io::encoders::PngChannels;
    let root = crate::test_support::unique_temp_dir("cli-material");
    let input = root.join("photos");
    std::fs::create_dir_all(&input).unwrap();
    write_png(&input.join("brick.png"), 64, 60, PngChannels::Rgb);
    let out = root.join("textures");
    let (code, stdout, stderr, _) = invoke(
        &material_args(&input, &out, &["--seamless", "--size", "32"]),
        None,
    );
    assert_eq!(code, EXIT_OK, "{stderr}\n{stdout}");
    let value = json(&stdout);
    assert_eq!(value["counts"]["written"], 1, "{value}");
    assert!(value["adapter"].is_string());
    let item = &value["items"][0];
    let destination = PathBuf::from(item["destination"].as_str().unwrap());
    assert_eq!(destination.file_name().unwrap(), "brick");
    let files: Vec<String> = item["files"]
        .as_array()
        .unwrap()
        .iter()
        .map(|f| f.as_str().unwrap().to_owned())
        .collect();
    assert!(files.contains(&"assignment.json".to_owned()), "{files:?}");
    assert!(
        files.iter().filter(|f| f.ends_with(".png")).count() >= 3,
        "{files:?}"
    );
    let assignment: serde_json::Value =
        serde_json::from_slice(&std::fs::read(destination.join("assignment.json")).unwrap())
            .unwrap();
    assert_eq!(assignment["plan"]["profile"]["id"], "unreal-v1");
    for png in files.iter().filter(|f| f.ends_with(".png")) {
        let extent = texelith_io::pack::probe_pack_dimensions(&destination.join(png)).unwrap();
        assert_eq!(extent, [32, 32], "{png}");
    }
    assert!(stderr.contains("[1/1] brick: decoding"), "{stderr}");
    assert_eq!(std::fs::read_dir(&input).unwrap().count(), 1);

    // A second photo, an unreadable one and the existing result.
    write_png(&input.join("tiles.png"), 48, 10, PngChannels::Rgb);
    std::fs::write(input.join("broken.png"), b"not an image").unwrap();
    let (code, stdout, stderr, _) = invoke(
        &material_args(&input, &out, &["--maps", "basecolor,normal"]),
        None,
    );
    assert_eq!(code, EXIT_FAILED, "{stderr}\n{stdout}");
    let value = json(&stdout);
    let status = |name: &str| {
        value["items"]
            .as_array()
            .unwrap()
            .iter()
            .find(|i| i["input"].as_str().unwrap().ends_with(name))
            .unwrap()["status"]
            .clone()
    };
    assert_eq!(status("brick.png"), "skipped");
    assert_eq!(status("broken.png"), "failed");
    assert_eq!(status("tiles.png"), "written");
    let tiles = super::summary::list_files(&out.join("tiles"));
    assert_eq!(
        tiles.iter().filter(|f| f.ends_with(".png")).count(),
        2,
        "{tiles:?}"
    );
    assert!(!out.join("broken").exists());
}

#[test]
fn export_writes_saved_projects_with_their_own_or_given_settings() {
    if crate::gpu_availability::skip_if_no_gpu() {
        return;
    }
    use crate::controls::Controls;
    use texelith_core::{Effect, NormalConvention};
    use texelith_io::encoders::PngChannels;
    let root = crate::test_support::unique_temp_dir("cli-export");
    let photo = root.join("wall.png");
    write_png(&photo, 64, 140, PngChannels::Rgb);
    let projects = root.join("projects");
    std::fs::create_dir_all(&projects).unwrap();
    let project = projects.join("Wall.texelith");
    let upload = crate::material_ui::presenter::decode(
        &photo,
        crate::material_ui::ImportKind::Photo,
        NormalConvention::OpenGl,
    )
    .unwrap();
    let mut c = Controls::new_material();
    c.open_image(photo.clone());
    let Effect::LoadImage { token, .. } = c.take_effects().remove(0) else {
        panic!("missing import effect");
    };
    c.complete_import(token, upload.descriptor).unwrap();
    c.select_export_preset("godot-v1").unwrap();
    let plan = c.packing_plan().unwrap();
    c.session
        .dispatch(texelith_core::CommandRequest::SetExportSettings { settings: plan })
        .unwrap();
    c.save_project_to(project.clone(), true).unwrap();
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(60);
    while c.project_busy() {
        c.poll_project_io();
        assert!(
            std::time::Instant::now() < deadline,
            "{}",
            c.project_feedback()
        );
        std::thread::sleep(std::time::Duration::from_millis(1));
    }
    assert!(project.is_file(), "{}", c.project_feedback());

    let out = root.join("exports");
    let args = |extra: &[&str]| {
        let mut args = vec![
            OsString::from("export"),
            projects.clone().into(),
            "--out".into(),
            out.clone().into(),
            "--json".into(),
        ];
        args.extend(extra.iter().map(OsString::from));
        args
    };
    let (code, stdout, stderr, _) = invoke(&args(&[]), None);
    assert_eq!(code, EXIT_OK, "{stderr}\n{stdout}");
    let value = json(&stdout);
    assert_eq!(value["counts"]["written"], 1, "{value}");
    let destination = out.join("Wall");
    let assignment = |destination: &Path| -> serde_json::Value {
        serde_json::from_slice(&std::fs::read(destination.join("assignment.json")).unwrap())
            .unwrap()
    };
    assert_eq!(
        assignment(&destination)["plan"]["profile"]["id"],
        "godot-v1"
    );
    assert!(stderr.contains("[1/1] Wall: opening"), "{stderr}");

    let (code, stdout, _, _) = invoke(&args(&[]), None);
    assert_eq!(code, EXIT_OK);
    assert_eq!(json(&stdout)["counts"]["skipped"], 1);

    let (code, stdout, stderr, _) = invoke(
        &args(&["--preset", "unreal", "--overwrite", "always"]),
        None,
    );
    assert_eq!(code, EXIT_OK, "{stderr}\n{stdout}");
    assert_eq!(json(&stdout)["counts"]["written"], 1);
    assert_eq!(
        assignment(&destination)["plan"]["profile"]["id"],
        "unreal-v1"
    );

    // A missing linked photo fails that project without touching the result.
    std::fs::remove_file(&photo).unwrap();
    let (code, stdout, _, _) = invoke(&args(&["--overwrite", "always"]), None);
    assert_eq!(code, EXIT_FAILED);
    let value = json(&stdout);
    assert!(
        value["items"][0]["error"]
            .as_str()
            .unwrap()
            .contains("wall.png"),
        "{value}"
    );
    assert_eq!(
        assignment(&destination)["plan"]["profile"]["id"],
        "unreal-v1"
    );
}
