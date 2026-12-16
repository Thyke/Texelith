# Command line

`texelith-cli` runs Texelith's batch tools without a window. It does the job,
prints a summary and exits. Terminals and scripts wait for it and get its
exit code.

```text
texelith-cli material <photo|folder> --preset <preset> --out <dir> [options]
texelith-cli export <project|folder> --out <dir> [options]
texelith-cli pack <folder> --target <target> --out <dir> [options]
texelith-cli help [command]
```

`texelith-cli <command> --help` lists the options for each command. Run
without arguments, it prints the help and exits with code 2.

Where to find it:

| Platform | Location |
| --- | --- |
| Windows | `texelith-cli.exe` next to `Texelith.exe` in the ZIP or the installation folder |
| Linux | `/usr/bin/texelith-cli`, which links to `/opt/texelith/texelith-cli` |
| macOS | `Texelith.app/Contents/MacOS/texelith-cli` |
| From source | `cargo run --release -p texelith-ui-egui --bin texelith-cli -- help` |

## Common behaviour

- **`--out <dir>` is required.** Results go only to that folder, never next
  to the sources. Each input gets its own result folder inside it.
- **One transaction per result folder.** Results are published the way the
  app publishes them: the files are written to a staging folder and the
  complete set is moved into place. A failed item leaves no partial result
  folder behind.
- **`--overwrite never|ask|always`** decides what happens when a result folder
  already exists. `never` (the default) keeps it and reports the item as
  skipped. `ask` asks on the terminal for each one. Without a terminal, for
  example in a script or CI job, nothing can answer, so `ask` keeps the folder.
  `always` replaces it in the same transaction, so the old folder stays until
  the new one is complete. All decisions are made before any work starts.
  Re-running a command with `never` therefore finishes an interrupted batch
  without redoing finished items.
- **`--recursive`** includes subfolders of a folder input. Results keep the
  input's folder layout.
- **Progress** lines go to stderr: one per step, with the item number and name.
- **`--json`** prints the summary on stdout as one JSON object (below). Without
  it, stdout gets one line per item and a final count.
- **Exit codes**: `0` when every item was written or skipped, `1` when one or
  more items failed or the run could not start (no GPU, no inputs found),
  `2` for a usage error, such as an unknown option, a missing `--out` or an
  input path that does not exist.

`material` and `export` need a GPU with the same capabilities as the app. They
create the device without a window or surface. `TEXELITH_BACKEND` chooses the
backend, as it does for the app, and `--adapter <name>` picks the first GPU
whose name contains the given text. `pack` runs on the CPU.

## material

Makes a PBR texture set from each photo, using the same pipeline as the app:
the photo is imported into a new Material document, its export is captured
with the chosen preset, and the set is evaluated on the GPU and published.

| Option | Meaning |
| --- | --- |
| `--preset <preset>` | `unreal`, `unity` (URP), `unity-hdrp`, `godot`, `blender`, `gltf`, or a custom preset `.json` file. Required. |
| `--seamless` | Make the result tile (the Tileable intent). Without it the photo is used as it is (UV texture). |
| `--size <pixels>` | Square output size from 16 to 4096. By default the photo's own size. |
| `--maps <list>` | Only these maps, comma separated: `basecolor`, `normal`, `height`, `roughness`, `metallic`, `ao`, `curvature`, `edge`, `cavity`, `mask`. As in the Export panel, a packed file is kept while one of its maps is selected; the others become neutral constants. |

The input is a PNG, JPEG or EXR photo, or a folder of them. The photo
`photos/brick.jpg` is written to `<out>/brick/`, with one file per output of
the preset and `assignment.json`. Two photos with the same name, such as
`brick.png` and `brick.jpg`, would share a result folder; the second fails
and must be renamed.

A custom preset file contains one export preset as saved by the export
packing editor, or a preset library (`export-presets-v1.json`) that holds
exactly one preset. Custom preset IDs start with `custom-`.

```powershell
texelith-cli material photos/ --preset unreal --seamless --size 2048 --out textures/
```

## export

Exports saved Material and Mix projects. The input is a `.texelith` project or
a folder of them. A project opens as it does in the app: its linked images are
read and checked, and a linked model's mesh maps are baked. If a linked file
is missing or has changed, that project fails with the file named; open it in
the app to relink or accept the change, then save.

Each project is exported to `<out>/<project name>/` with the export settings
saved in it. `--preset <preset>` exports with another preset instead, and
`--size <pixels>` changes the size of either. The project file is not changed.

```powershell
texelith-cli export projects/ --preset godot --out exports/
```

## pack

Runs Pack & optimize on texture sets that already exist. Sets are found and
grouped by file name exactly as in the Pack module (see
[Pack & optimize](pack-and-optimize.md)), and each set is written to its own
folder in `<out>`, with `IMPORT.txt` when the profile asks for it.

| Option | Meaning |
| --- | --- |
| `--target <target>` | `unreal`, `unity-urp` (also HDRP), `unity-builtin`, `godot`, `terrain3d`, `separate`, or a profile saved from Pack (`.texelith-pack.json`). Required. |
| `--format <format>` | `png`, `png16`, `tga`, `tiff`, `tiff16`, `exr`, `dds`, `ktx2`, `bc1`, `bc3`, `bc4`, `bc5`, `bc7`, `astc4x4`, `astc6x6` or `astc8x8`. |

`--format` changes every enabled output that can hold the format. An output
whose channel count the format does not support, or whose sRGB colour the
format cannot tag, keeps the profile's format, and a note says so. For
example, with `--format bc7` the base colour and ORM become BC7, while a
two-channel BC5 normal stays BC5. Block formats follow each output's
container: an output in a KTX2 profile becomes KTX2 BC7 and one in a DDS
profile becomes DDS BC7.

Files that are not recognised as maps are counted in a note on stderr.

```powershell
texelith-cli pack downloads/rock_wall/ --target unity-urp --format bc7 --out packed/
```

## JSON summary

With `--json`, stdout holds exactly one object:

```json
{
  "adapter": "NVIDIA GeForce RTX 5070 Ti (Dx12)",
  "command": "material",
  "counts": { "failed": 1, "skipped": 1, "total": 3, "written": 1 },
  "error": null,
  "exit_code": 1,
  "items": [
    {
      "destination": "C:\\work\\textures\\broken",
      "error": "cannot read the photo: UnsupportedFormat",
      "files": [],
      "input": "photos\\broken.png",
      "status": "failed",
      "warnings": []
    },
    {
      "destination": "C:\\work\\textures\\red_brick",
      "error": null,
      "files": [],
      "input": "photos\\red_brick.jpg",
      "status": "skipped",
      "warnings": ["exists; kept (--overwrite never)"]
    },
    {
      "destination": "C:\\work\\textures\\rock_wall",
      "error": null,
      "files": [
        "T_rock_wall_albedo.png",
        "T_rock_wall_height.png",
        "T_rock_wall_normal.png",
        "T_rock_wall_normal_bc5.dds",
        "T_rock_wall_orm.png",
        "assignment.json"
      ],
      "input": "photos\\rock_wall.jpg",
      "status": "written",
      "warnings": []
    }
  ],
  "ok": false,
  "out": "C:\\work\\textures",
  "overwrite": "never",
  "schema": "texelith.cli.summary",
  "version": 1
}
```

Key order carries no meaning. Photos and projects from a folder are listed
sorted by path; Pack sets in the order Pack groups them.

- `input` is the photo or project. For `pack` it is the set: its folder
  joined with the set name.
- `status` is `written`, `skipped` (the folder existed and was kept) or
  `failed` (see `error`).
- `files` lists what the result folder holds after a write, sorted. The
  export transaction's own marker file is left out.
- `warnings` holds why an item was skipped and, for `pack`, the set's
  warnings and `--format` notes.
- `error` at the top level is set when the run stopped before or between
  items, for example when no GPU or no input was found. `items` then lists
  any items already decided.
- `adapter` is the GPU used, or `null` for `pack` and for runs that did not
  need one.
- A new `version` is used when a field changes meaning; new fields may be
  added within a version.

## The desktop app and the console

The desktop app (`Texelith.exe`, `texelith-ui-egui`) accepts the same
commands. On Windows, release builds of the app are GUI programs, so
starting it from the Start menu, a shortcut or Explorer opens no console
window. When it is given a command, or cannot start, it attaches to the
terminal it was started from to print. A terminal does not wait for a GUI
program, though: the prompt returns at once and `cmd` gets no exit code.
Use `texelith-cli` from terminals and scripts. It is a console program, so
the terminal waits for it and receives its exit code.

Debug builds and builds with the `harness` feature keep the console, for
development scripts.
