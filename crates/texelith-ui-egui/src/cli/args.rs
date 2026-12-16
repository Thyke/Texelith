//! Argument parsing and help text for the headless subcommands.
use std::{collections::BTreeSet, ffi::OsString, path::PathBuf};
use texelith_core::{MapKind, pack::PackFormat};

/// The executable name shown in help and error text.
pub(crate) const PROGRAM: &str = "texelith-cli";
/// Largest square `--size`; the export device is created with 4096 textures.
pub(crate) const MAX_SIZE: u32 = 4096;
const MIN_SIZE: u32 = 16;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Overwrite {
    #[default]
    Never,
    Ask,
    Always,
}

impl Overwrite {
    pub(crate) fn name(self) -> &'static str {
        match self {
            Self::Never => "never",
            Self::Ask => "ask",
            Self::Always => "always",
        }
    }
}

/// Options every subcommand takes.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Common {
    pub out: PathBuf,
    pub overwrite: Overwrite,
    pub json: bool,
    pub recursive: bool,
}

/// An export preset: a built-in id or a custom preset file.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Preset {
    Builtin(&'static str),
    File(PathBuf),
}

/// A Pack target: an engine preset or a saved profile file.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Target {
    Engine(texelith_core::pack::EnginePreset),
    File(PathBuf),
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct MaterialArgs {
    pub input: PathBuf,
    pub preset: Preset,
    pub seamless: bool,
    pub size: Option<u32>,
    pub maps: Option<BTreeSet<MapKind>>,
    pub adapter: Option<String>,
    pub common: Common,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct ExportArgs {
    pub input: PathBuf,
    pub preset: Option<Preset>,
    pub size: Option<u32>,
    pub adapter: Option<String>,
    pub common: Common,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct PackArgs {
    pub input: PathBuf,
    pub target: Target,
    pub format: Option<FormatChoice>,
    pub common: Common,
}

/// `--format`: a compression or file type applied to every output that can hold it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum FormatChoice {
    /// One format for every output.
    Fixed(PackFormat),
    /// A block format whose container (DDS or KTX2) follows each output.
    Block { dds: PackFormat, ktx2: PackFormat },
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Command {
    /// General help, or help for one subcommand.
    Help(Option<&'static str>),
    Material(MaterialArgs),
    Export(ExportArgs),
    Pack(PackArgs),
}

pub(crate) const SUBCOMMANDS: [&str; 3] = ["material", "export", "pack"];

/// Whether these arguments ask for the command line instead of the window.
pub(crate) fn is_cli(first: Option<&OsString>) -> bool {
    first
        .and_then(|arg| arg.to_str())
        .is_some_and(|arg| SUBCOMMANDS.contains(&arg) || matches!(arg, "help" | "--help" | "-h"))
}

/// A parse failure: the message and the subcommand whose help applies.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Usage {
    pub command: Option<&'static str>,
    pub message: String,
}

fn usage(command: &'static str, message: impl Into<String>) -> Usage {
    Usage {
        command: Some(command),
        message: message.into(),
    }
}

pub(crate) fn parse(args: Vec<OsString>) -> Result<Command, Usage> {
    let mut args = args.into_iter();
    let first = args.next().map(text).transpose().map_err(|message| Usage {
        command: None,
        message,
    })?;
    let command = match first.as_deref() {
        None | Some("help" | "--help" | "-h") => {
            let topic = args.next().map(text).transpose().map_err(|message| Usage {
                command: None,
                message,
            })?;
            return match topic.as_deref() {
                None => Ok(Command::Help(None)),
                Some(topic) => SUBCOMMANDS
                    .into_iter()
                    .find(|name| *name == topic)
                    .map(|name| Command::Help(Some(name)))
                    .ok_or(Usage {
                        command: None,
                        message: format!("unknown command: {topic}"),
                    }),
            };
        }
        Some("material") => "material",
        Some("export") => "export",
        Some("pack") => "pack",
        Some(other) => {
            return Err(Usage {
                command: None,
                message: format!("unknown command: {other}"),
            });
        }
    };
    let raw = Raw::collect(command, args)?;
    if raw.help {
        return Ok(Command::Help(Some(command)));
    }
    match command {
        "material" => raw.material().map(Command::Material),
        "export" => raw.export().map(Command::Export),
        _ => raw.pack().map(Command::Pack),
    }
}

fn text(arg: OsString) -> Result<String, String> {
    arg.into_string()
        .map_err(|_| "arguments must be Unicode text".to_owned())
}

/// Flags as written, before each subcommand checks which it accepts.
#[derive(Default)]
struct Raw {
    command: &'static str,
    input: Option<PathBuf>,
    values: Vec<(&'static str, String)>,
    switches: BTreeSet<&'static str>,
    help: bool,
}

const VALUE_FLAGS: [&str; 8] = [
    "--out",
    "--overwrite",
    "--preset",
    "--size",
    "--maps",
    "--target",
    "--format",
    "--adapter",
];
const SWITCHES: [&str; 3] = ["--json", "--recursive", "--seamless"];

impl Raw {
    fn collect(command: &'static str, args: impl Iterator<Item = OsString>) -> Result<Self, Usage> {
        let mut raw = Self {
            command,
            ..Default::default()
        };
        let mut args = args.peekable();
        while let Some(arg) = args.next() {
            // Inputs may be any path, Unicode or not.
            if !arg.to_string_lossy().starts_with('-') {
                if raw.input.is_some() {
                    return Err(usage(command, "expected one input path"));
                }
                raw.input = Some(arg.into());
                continue;
            }
            let arg = text(arg).map_err(|message| usage(command, message))?;
            if matches!(arg.as_str(), "--help" | "-h") {
                raw.help = true;
                continue;
            }
            let (name, inline) = match arg.split_once('=') {
                Some((name, value)) => (name, Some(value.to_owned())),
                None => (arg.as_str(), None),
            };
            if let Some(flag) = SWITCHES.into_iter().find(|flag| *flag == name) {
                if inline.is_some() {
                    return Err(usage(command, format!("{flag} takes no value")));
                }
                if !raw.switches.insert(flag) {
                    return Err(usage(command, format!("{flag} given twice")));
                }
                continue;
            }
            let Some(flag) = VALUE_FLAGS.into_iter().find(|flag| *flag == name) else {
                return Err(usage(command, format!("unknown option: {name}")));
            };
            let value = match inline {
                Some(value) => value,
                None => args
                    .next()
                    .ok_or_else(|| usage(command, format!("missing {flag} value")))
                    .and_then(|value| text(value).map_err(|message| usage(command, message)))?,
            };
            if value.is_empty() {
                return Err(usage(command, format!("{flag} must not be empty")));
            }
            // `--maps` may repeat; its lists are joined.
            if flag != "--maps" && raw.values.iter().any(|(known, _)| *known == flag) {
                return Err(usage(command, format!("{flag} given twice")));
            }
            raw.values.push((flag, value));
        }
        Ok(raw)
    }

    fn reject(&self, allowed: &[&str]) -> Result<(), Usage> {
        let flags = self
            .values
            .iter()
            .map(|(flag, _)| *flag)
            .chain(self.switches.iter().copied());
        for flag in flags {
            if !allowed.contains(&flag) {
                return Err(usage(
                    self.command,
                    format!("{flag} does not apply to {}", self.command),
                ));
            }
        }
        Ok(())
    }

    fn value(&self, flag: &str) -> Option<&str> {
        self.values
            .iter()
            .find(|(known, _)| *known == flag)
            .map(|(_, value)| value.as_str())
    }

    fn common(&self) -> Result<(PathBuf, Common), Usage> {
        let input = self.input.clone().ok_or_else(|| {
            usage(
                self.command,
                match self.command {
                    "material" => "missing input photo or folder",
                    "export" => "missing input project or folder",
                    _ => "missing input folder",
                },
            )
        })?;
        let out = self
            .value("--out")
            .ok_or_else(|| usage(self.command, "missing --out <dir>"))?;
        let overwrite = match self.value("--overwrite").unwrap_or("never") {
            "never" => Overwrite::Never,
            "ask" => Overwrite::Ask,
            "always" => Overwrite::Always,
            _ => {
                return Err(usage(
                    self.command,
                    "--overwrite must be never, ask or always",
                ));
            }
        };
        Ok((
            input,
            Common {
                out: out.into(),
                overwrite,
                json: self.switches.contains("--json"),
                recursive: self.switches.contains("--recursive"),
            },
        ))
    }

    fn size(&self) -> Result<Option<u32>, Usage> {
        self.value("--size")
            .map(|value| {
                value
                    .parse::<u32>()
                    .ok()
                    .filter(|size| (MIN_SIZE..=MAX_SIZE).contains(size))
                    .ok_or_else(|| {
                        usage(
                            self.command,
                            format!("--size must be a whole number from {MIN_SIZE} to {MAX_SIZE}"),
                        )
                    })
            })
            .transpose()
    }

    fn preset(&self) -> Result<Option<Preset>, Usage> {
        self.value("--preset")
            .map(|value| parse_preset(value).map_err(|message| usage(self.command, message)))
            .transpose()
    }

    fn material(self) -> Result<MaterialArgs, Usage> {
        self.reject(&[
            "--out",
            "--overwrite",
            "--json",
            "--recursive",
            "--preset",
            "--seamless",
            "--size",
            "--maps",
            "--adapter",
        ])?;
        let (input, common) = self.common()?;
        let preset = self
            .preset()?
            .ok_or_else(|| usage(self.command, "missing --preset"))?;
        let maps = if self.values.iter().any(|(flag, _)| *flag == "--maps") {
            let mut maps = BTreeSet::new();
            for (_, list) in self.values.iter().filter(|(flag, _)| *flag == "--maps") {
                for name in list.split(',').map(str::trim).filter(|n| !n.is_empty()) {
                    maps.insert(parse_map(name).map_err(|message| usage(self.command, message))?);
                }
            }
            if maps.is_empty() {
                return Err(usage(self.command, "--maps needs at least one map"));
            }
            Some(maps)
        } else {
            None
        };
        Ok(MaterialArgs {
            input,
            preset,
            seamless: self.switches.contains("--seamless"),
            size: self.size()?,
            maps,
            adapter: self.value("--adapter").map(str::to_owned),
            common,
        })
    }

    fn export(self) -> Result<ExportArgs, Usage> {
        self.reject(&[
            "--out",
            "--overwrite",
            "--json",
            "--recursive",
            "--preset",
            "--size",
            "--adapter",
        ])?;
        let (input, common) = self.common()?;
        Ok(ExportArgs {
            input,
            preset: self.preset()?,
            size: self.size()?,
            adapter: self.value("--adapter").map(str::to_owned),
            common,
        })
    }

    fn pack(self) -> Result<PackArgs, Usage> {
        self.reject(&[
            "--out",
            "--overwrite",
            "--json",
            "--recursive",
            "--target",
            "--format",
        ])?;
        let (input, common) = self.common()?;
        let target = self
            .value("--target")
            .ok_or_else(|| usage(self.command, "missing --target"))?;
        let target = parse_target(target).map_err(|message| usage(self.command, message))?;
        let format = self
            .value("--format")
            .map(|value| parse_format(value).map_err(|message| usage(self.command, message)))
            .transpose()?;
        Ok(PackArgs {
            input,
            target,
            format,
            common,
        })
    }
}

fn is_json_path(value: &str) -> bool {
    value.to_ascii_lowercase().ends_with(".json")
}

pub(crate) fn parse_preset(value: &str) -> Result<Preset, String> {
    if is_json_path(value) {
        return Ok(Preset::File(value.into()));
    }
    let id = match value.to_ascii_lowercase().as_str() {
        "unreal" | "unreal-v1" => "unreal-v1",
        "unity" | "unity-urp" | "unity-urp-v1" => "unity-urp-v1",
        "unity-hdrp" | "unity-hdrp-v1" => "unity-hdrp-v1",
        "godot" | "godot-v1" => "godot-v1",
        "blender" | "blender-v1" => "blender-v1",
        "gltf" | "gltf2" | "gltf2-v1" => "gltf2-v1",
        _ => {
            return Err(format!(
                "unknown preset: {value} (use unreal, unity, unity-hdrp, godot, blender, gltf or a .json preset file)"
            ));
        }
    };
    Ok(Preset::Builtin(id))
}

pub(crate) fn parse_target(value: &str) -> Result<Target, String> {
    use texelith_core::pack::EnginePreset;
    if is_json_path(value) {
        return Ok(Target::File(value.into()));
    }
    Ok(Target::Engine(match value.to_ascii_lowercase().as_str() {
        "unreal" => EnginePreset::Unreal,
        "unity-urp" | "unity-hdrp" | "unity" => EnginePreset::UnityUrpHdrp,
        "unity-builtin" => EnginePreset::UnityBuiltIn,
        "godot" => EnginePreset::Godot,
        "terrain3d" => EnginePreset::GodotTerrain3D,
        "separate" => EnginePreset::Separate,
        _ => {
            return Err(format!(
                "unknown target: {value} (use unreal, unity-urp, unity-builtin, godot, terrain3d, separate or a .texelith-pack.json profile)"
            ));
        }
    }))
}

pub(crate) fn parse_format(value: &str) -> Result<FormatChoice, String> {
    let block = |dds, ktx2| Ok(FormatChoice::Block { dds, ktx2 });
    let fixed = |format| Ok(FormatChoice::Fixed(format));
    match value.to_ascii_lowercase().as_str() {
        "png" | "png8" => fixed(PackFormat::Png8),
        "png16" => fixed(PackFormat::Png16),
        "tga" => fixed(PackFormat::Tga8),
        "tiff" | "tiff8" => fixed(PackFormat::Tiff8),
        "tiff16" => fixed(PackFormat::Tiff16),
        "exr" => fixed(PackFormat::Exr32),
        "dds" => fixed(PackFormat::DdsRgba8),
        "ktx2" => fixed(PackFormat::Ktx2),
        "bc1" => block(PackFormat::DdsBc1, PackFormat::Ktx2Bc1),
        "bc3" => block(PackFormat::DdsBc3, PackFormat::Ktx2Bc3),
        "bc4" => block(PackFormat::DdsBc4, PackFormat::Ktx2Bc4),
        "bc5" => block(PackFormat::DdsBc5, PackFormat::Ktx2Bc5),
        "bc7" => block(PackFormat::DdsBc7, PackFormat::Ktx2Bc7),
        "astc4x4" | "astc" => fixed(PackFormat::Ktx2Astc4x4),
        "astc6x6" => fixed(PackFormat::Ktx2Astc6x6),
        "astc8x8" => fixed(PackFormat::Ktx2Astc8x8),
        _ => Err(format!(
            "unknown format: {value} (use png, png16, tga, tiff, tiff16, exr, dds, ktx2, bc1, bc3, bc4, bc5, bc7, astc4x4, astc6x6 or astc8x8)"
        )),
    }
}

pub(crate) fn parse_map(value: &str) -> Result<MapKind, String> {
    Ok(match value.to_ascii_lowercase().as_str() {
        "basecolor" | "albedo" | "color" => MapKind::Albedo,
        "normal" => MapKind::Normal,
        "height" | "displacement" => MapKind::Height,
        "roughness" => MapKind::Roughness,
        "metallic" => MapKind::Metallic,
        "ao" | "occlusion" => MapKind::Ao,
        "curvature" => MapKind::Curvature,
        "edge" => MapKind::Edge,
        "cavity" => MapKind::Cavity,
        "mask" => MapKind::Mask,
        _ => {
            return Err(format!(
                "unknown map: {value} (use basecolor, normal, height, roughness, metallic, ao, curvature, edge, cavity or mask)"
            ));
        }
    })
}

pub(crate) fn help(command: Option<&str>) -> String {
    let text = match command {
        Some("material") => MATERIAL_HELP,
        Some("export") => EXPORT_HELP,
        Some("pack") => PACK_HELP,
        _ => GENERAL_HELP,
    };
    text.replace("{program}", PROGRAM)
}

const GENERAL_HELP: &str = "\
Texelith command line. Runs without a window and exits when done. The
desktop app is Texelith (texelith-ui-egui), which accepts the same commands.

Usage:
  {program} material <photo|folder> --preset <preset> --out <dir> [options]
  {program} export <project|folder> --out <dir> [options]
  {program} pack <folder> --target <target> --out <dir> [options]
  {program} help [command]

Commands:
  material  Make a PBR texture set from each photo
  export    Export saved Material and Mix projects
  pack      Pack and compress existing texture sets for an engine

Common options:
  --out <dir>                    Folder for the results (required)
  --overwrite never|ask|always   Existing result folders: skip them (default),
                                 ask on the terminal, or replace them
  --json                         Print a JSON summary on stdout
  --recursive                    Include subfolders of a folder input
  -h, --help                     Show help for a command

Exit codes: 0 done, 1 one or more items failed, 2 usage error.
Progress is printed on stderr.
";

const MATERIAL_HELP: &str = "\
Make a PBR texture set from each photo.

Usage:
  {program} material <photo|folder> --preset <preset> --out <dir> [options]

Input: a PNG, JPEG or EXR photo, or a folder of them. Each photo gets its own
folder <out>/<photo name>/ with its maps and assignment.json.

Options:
  --preset <preset>              unreal, unity, unity-hdrp, godot, blender, gltf,
                                 or a custom export preset .json file (required)
  --seamless                     Make the result tile (default: keep the photo
                                 as it is)
  --size <pixels>                Square output size, 16 to 4096 (default: the
                                 photo's own size)
  --maps <list>                  Only these maps, comma separated: basecolor,
                                 normal, height, roughness, metallic, ao,
                                 curvature, edge, cavity, mask
  --adapter <name>               Use the GPU whose name contains this text
  --out <dir>                    Folder for the results (required)
  --overwrite never|ask|always   Existing result folders (default never)
  --json                         Print a JSON summary on stdout
  --recursive                    Include subfolders of a folder input

Example:
  {program} material photos/ --preset unreal --seamless --size 2048 --out textures/
";

const EXPORT_HELP: &str = "\
Export saved Material and Mix projects.

Usage:
  {program} export <project|folder> --out <dir> [options]

Input: a .texelith project, or a folder of them. Linked images must be where
the project expects them. Each project is exported to <out>/<project name>/
with the export settings saved in it, unless --preset or --size is given.

Options:
  --preset <preset>              unreal, unity, unity-hdrp, godot, blender, gltf,
                                 or a custom export preset .json file
  --size <pixels>                Square output size, 16 to 4096
  --adapter <name>               Use the GPU whose name contains this text
  --out <dir>                    Folder for the results (required)
  --overwrite never|ask|always   Existing result folders (default never)
  --json                         Print a JSON summary on stdout
  --recursive                    Include subfolders of a folder input

Example:
  {program} export projects/ --preset godot --out exports/
";

const PACK_HELP: &str = "\
Pack and compress existing texture sets for an engine (Pack & optimize).

Usage:
  {program} pack <folder> --target <target> --out <dir> [options]

Input: a folder of texture sets, grouped by name as in the Pack module. Each
set is written to its own folder in <out>, with an IMPORT.txt checklist when
the profile asks for one. No GPU is needed.

Options:
  --target <target>              unreal, unity-urp, unity-builtin, godot,
                                 terrain3d, separate, or a saved
                                 .texelith-pack.json profile (required)
  --format <format>              Write every output that can hold it as png,
                                 png16, tga, tiff, tiff16, exr, dds, ktx2, bc1,
                                 bc3, bc4, bc5, bc7, astc4x4, astc6x6 or
                                 astc8x8; other outputs keep their format
  --out <dir>                    Folder for the results (required)
  --overwrite never|ask|always   Existing set folders (default never)
  --json                         Print a JSON summary on stdout
  --recursive                    Include subfolders of the input folder

Example:
  {program} pack downloads/rock_wall/ --target unity-urp --format bc7 --out packed/
";
