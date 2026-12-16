<p align="center">
  <img src="packaging/windows/icon.svg" width="72" height="72" alt="Texelith logo">
</p>
<h1 align="center">Texelith</h1>
<p align="center"><strong>Turn photos into PBR materials, then mix them into layered surfaces.</strong></p>
<p align="center">A lightweight desktop texture studio, built in Rust on the GPU. Open source.</p>
<p align="center">
  <a href="https://github.com/Thyke/Texelith/actions/workflows/ci.yml"><img src="https://github.com/Thyke/Texelith/actions/workflows/ci.yml/badge.svg" alt="CI"></a>
  <a href="LICENSE"><img src="https://img.shields.io/badge/license-MIT-blue" alt="License: MIT"></a>
  <img src="https://img.shields.io/badge/platform-Windows%20%7C%20Linux%20%2F%20macOS%20experimental-0078D4" alt="Platform: Windows; Linux and macOS experimental">
</p>
<p align="center">
  <a href="https://github.com/Thyke/Texelith/releases"><strong>Download for Windows</strong></a> ·
  <a href="#quick-start">Quick start</a> ·
  <a href="ROADMAP.md">Roadmap</a>
</p>

## Three modules

**Material** turns one photo into a seamless PBR set.

- Generate albedo, height, normal, ambient occlusion, roughness, metallic and edge maps from a single photo.
- Make the texture seamless, check the repeat in a 3×3 preview and find leftover seams with a heatmap.
- Correct a colour cast with a white-balance eyedropper, and check the albedo against PBR ranges with the Validate overlay.
- Paint color, roughness, metallic and height in layers, and retouch with Clone and Heal across all maps.
- Export with Unreal, Unity and Godot presets, or process a folder of photos in one batch.

**Mix** layers materials into one surface.

- Stack material, solid, noise, liquid, decal, atlas and paint layers over a base.
- Blend materials by height with a soft blend radius, so one fills the gaps of another.
- Choose a blend mode per channel: color, height, roughness and metallic, and normal.
- Control coverage with smart masks (edges, cavities, ambient occlusion, height, noise), mask stacks, Color ID and painted masks.
- Add a masked layer in one click with generator presets such as edge wear, dirt, dust, rust, leaks, puddles, moss and snow, or start from a Quick ground template.
- Preview displacement and real-time shadows on a plane, a preview shape or your own OBJ, glTF, GLB or FBX model, and paint in 3D.
- Wrap models without clean UVs with triplanar projection, and preview with Standard, ACES Filmic or Neutral tonemapping and exposure.
- Make reusable trim sheets with named material strips, bevels and UV guides.
- Build a library from Material projects, built-in smart materials and your own PBR sets. Megascans-style file naming is recognised.

**Pack & optimize** turns texture sets you already have into engine-ready files.

- Drop folders of maps; files are grouped into sets by name, with warnings for missing maps, mixed resolutions, gloss maps, unknown normal conventions and duplicates.
- Pack for Unreal (ORM), Unity (Mask map, Metallic/Smoothness), Godot or your own channel layout, with normal Y flip, gloss to roughness, resizing and file naming.
- Write PNG, TGA, TIFF, EXR, DDS (RGBA8, BC1, BC3, BC4, BC5, BC7, ASTC) or KTX2, compare the compressed result and see each set's GPU memory before exporting.
- Invert channels, unpack existing ORM or Mask map files, pad edges before mipmaps and get an import checklist for your engine.

## Gallery

### Mix

![The Mix workspace shows patches of red brick and rock with moss, relief and soft shadows on a displaced plane](docs/images/hero.png)

*Height blending lets the rock rise through the brick. The Moss in crevices preset adds green to the gaps, and Studio lighting casts soft shadows across the displaced surface.*

![Four rounded cubes show Edge wear, Moss in crevices, Snow on top and Leaks on the same brick and rock material](docs/images/generators.png)

*Four generator presets control where a layer appears on the same brick-and-rock mix.*

![Brick and rock on a rounded cube with moss-green paint strokes, the Brush dock and the layer stack](docs/images/mix-model.png)

*The Brush adds color and raised height on a separate paint layer.*

![A square trim sheet in the Mix 3D viewport with seven named strips, bevels and guides](docs/images/trim-sheet.png)

*Seven strips combine four photo-derived materials with three solids. The guides mark the UV boundaries. [Trim sheets](docs/trim-sheets.md)*

![One Noise layer over the rock wall in four modes: Normal, Multiply, Overlay, and Multiply with height Add](docs/images/blend-modes.png)

*One layer, four blend modes. Height Add raises the relief below instead of replacing it.*

### Pack & optimize

![Four texture sets in Pack, with the Unreal ORM preview isolating roughness, DDS BC7 selected and per-output GPU memory visible](docs/images/pack.png)

*Pack scans four naming styles into separate sets. The green ORM channel previews roughness, and the VRAM panel shows the cost of each output format.*

### Material

![Seven generated rock wall maps, individually labelled](docs/images/maps.png)

*Every map comes from the same rock wall photo. Nonmetal surfaces keep a black metallic map.*

![Red brick, rock wall, wood planks and rusty metal on Preview balls under identical procedural sky lighting](docs/images/materials.png)

*Four photos, the same camera and lighting. Rusty metal uses a color selection for its metallic response.*

![Wood albedo tiled 3×3 before and after Make Seamless, with small seam heatmap insets](docs/images/seamless.png)

*Make Seamless blends the visible joins. The heatmap insets show edge mismatch.*

![Unreal export preset with output folder, material name, map selection and Export button](docs/images/export.png)

*Choose the engine preset, output folder and maps. Unreal export includes DDS BC5 normals.*

## Quick start

Download the latest Windows build from [Releases](https://github.com/Thyke/Texelith/releases), unzip it and run `Texelith.exe`. The start screen asks what you want to make.

![Texelith start screen with cards for Material from a photo, Mix materials and Pack & optimize](docs/images/start.png)

### Material from a photo

1. Choose **Open photo…** or drop a PNG or JPEG on the window.
2. In **Generate**, pick a map and switch between **2D**, **3D** and **Split** to see your changes.
3. In **Tile**, click **Make Seamless**, check the **3×3** repeat and turn on **Seam heatmap**.
4. In **Paint**, add a layer and brush on the map. With Clone/Heal, **Alt+click** sets the source.
5. Click **Export** in the title bar, choose a preset, folder and maps, then **Export**.

### Mix materials

1. Choose **Start a mix**, enter a name and pick a working resolution of 1024, 2048 or 4096 px.
2. Drag a material from the library onto the canvas, or add one with **+ From photo** or **+ PBR set** below the library. The first layer becomes the base.
3. Drag more materials, smart materials, solids or Noise on top. Select a layer to set its blend mode and height blend in **Blend**.
4. Add a mask from the layer's menu, or press **N** for a paint mask and paint it with the Brush (**B**).
5. In the viewport gear, **Setup** chooses the plane, a preview shape or **Import model…**. See [Texturing an existing model](docs/texturing-an-existing-model.md).

| In the 3D view | Action |
| --- | --- |
| Alt + left drag | Orbit |
| Alt + right drag, or mouse wheel | Dolly |
| Middle drag | Pan |
| F | Frame the plane or model |

More on the viewport and painting in [docs/viewport.md](docs/viewport.md), and on the library and layers in [docs/library.md](docs/library.md).

### Pack & optimize

1. Choose **Pack & optimize** on the start screen (or the **Pack** tab) and drop folders of texture maps.
2. Check each set's chips and warnings; click a chip to use a file as another map or ignore it.
3. Pick an engine target, normal convention, resize and per-output formats; the centre shows the packed result per channel and the GPU memory.
4. Choose an output folder and **Export N sets**. Each set gets its own subfolder; nothing is overwritten without confirmation.

See [docs/pack-and-optimize.md](docs/pack-and-optimize.md) for naming rules, channel layouts, containers and the memory formula.

### Command line

`texelith-cli`, shipped next to the app, runs the same work without a window. It suits batches and build scripts:

```sh
texelith-cli material photos/ --preset unreal --seamless --size 2048 --out textures/
texelith-cli export projects/ --out exports/
texelith-cli pack downloads/ --target unity-urp --format bc7 --out packed/
```

Results go only to `--out`, one folder per input, and existing folders are kept unless `--overwrite always` is given. `--json` prints a machine-readable summary. Exit codes: 0 done, 1 an item failed, 2 usage error. See [docs/cli.md](docs/cli.md).

## Keyboard

| Keys | Action |
| --- | --- |
| Ctrl+N / Ctrl+Shift+N | New material / new mix |
| Ctrl+O, Ctrl+S, Ctrl+Shift+S | Open, save, save as |
| Ctrl+Z, Ctrl+Shift+Z or Ctrl+Y | Undo, redo |
| Ctrl+K | Command palette |
| B, E, S, F, V, A | Brush, Eraser, Clone/Heal, Fill, Transform, Select |
| `[` and `]` | Brush size. Hold Shift for hardness |
| 1–7 | Albedo, height, normal, AO, roughness, metallic, edge |
| Ctrl+G / Ctrl+Shift+G, Ctrl+D | Group / ungroup, duplicate layer |
| N / Alt+N | Add a white or black paint mask |
| L | Show or hide the library |
| Tab | Hide or restore the interface |

Brush shortcuts use physical key positions, so they also work on non-US layouts. **F** frames the view while the pointer is over the 3D view; elsewhere it selects Fill.

## Requirements

- Windows 10 or later, x64.
- A GPU with DirectX 12 or Vulkan support.
- Linux and macOS builds are experimental.

## Pre-release notes

- The Windows build is unsigned. If SmartScreen appears, choose **More info → Run anyway**.
- Projects are now saved with the `.texelith` extension. Projects from earlier releases, saved as `.texelith.json`, still open.

## Build from source

Install the Rust toolchain pinned in [rust-toolchain.toml](rust-toolchain.toml) and the platform's native build tools. From the repository root:

```sh
cargo run -p texelith-ui-egui --release --locked
```

See [CONTRIBUTING.md](CONTRIBUTING.md) for development and verification commands, and [docs/packaging.md](docs/packaging.md) for the Windows package.

## Links

- [Changelog](CHANGELOG.md) and [roadmap](ROADMAP.md)
- [Architecture](docs/architecture.md)
- [Contributing](CONTRIBUTING.md), including how Texelith is developed with AI assistance
- [Security policy](SECURITY.md)

## License and credits

[MIT](LICENSE). See [third-party notices](THIRD_PARTY_NOTICES.md) and the [asset licensing inventory](docs/licensing.md).

Sample textures: Poly Haven (CC0). [Screenshot sources and reproduction](docs/images/README.md).
