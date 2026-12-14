<p align="center">
  <img src="packaging/windows/icon.svg" width="72" height="72" alt="Texelith logo">
</p>
<h1 align="center">Texelith</h1>
<p align="center"><strong>Turn a photo into an engine-ready, tileable PBR material set.</strong></p>
<p align="center">A lightweight desktop texture studio, built with Rust and GPU-native processing.</p>
<p align="center">
  <a href="https://github.com/Thyke/Texelith/actions/workflows/ci.yml"><img src="https://github.com/Thyke/Texelith/actions/workflows/ci.yml/badge.svg" alt="CI"></a>
  <a href="LICENSE"><img src="https://img.shields.io/badge/license-MIT-blue" alt="License: MIT"></a>
  <img src="https://img.shields.io/badge/platform-Windows-0078D4" alt="Platform: Windows">
</p>
<p align="center">
  <a href="https://github.com/Thyke/Texelith/releases"><strong>Download for Windows</strong></a> ·
  <a href="#quick-start">Quick start</a> ·
  <a href="ROADMAP.md">Roadmap</a>
</p>

![Texelith Generate mode in Split view, with the red brick normal map, a lit 3D preview, and floating viewport controls](docs/images/hero.png)

*Generate mode puts the map and lit material side by side, with workspace tabs in the title bar and map controls in the viewport.*

## Why Texelith

- **One photo, seven maps.** Generate albedo, height, normal, ambient occlusion, roughness, metallic and edge maps.
- **See every adjustment.** Inspect maps in 2D and the material in 3D, with a split view and procedural sky or HDRI lighting.
- **Check the repeat.** Make textures seamless, preview tiling and inspect edge mismatch with a seam heatmap.
- **Paint in layers.** Brush in color, roughness, metallic and height, erase strokes, and combine layers with blend modes.
- **Retouch across maps.** Clone material detail from a sampled source or use Heal to blend it into the destination.
- **Mix materials and masks.** Stack material, decal, noise and atlas layers with smart masks, height blending and a material library, then paint directly on an imported model in 3D.
- **Go straight to your engine.** Export with Unreal, Unity and Godot presets, save projects or process images in batches.

**Workflow** · In the Material module, generate and tune maps, use Tile to check the repeat, retouch in Paint, and assemble your texture set in Export. In the Mix module, layer materials and masks over a base, on a plane or your own model.

## From source to surface

![Seven generated rock wall maps, individually labelled](docs/images/maps.png)

*Every map comes from the same rock wall photo. Nonmetal surfaces keep a black metallic map.*

![Red brick, rock wall, wood planks and rusty metal on Preview balls under identical procedural sky lighting](docs/images/materials.png)

*Four real photo inputs, the same camera and lighting. Rusty metal uses a color selection for its metallic response.*

![Wood albedo tiled 3×3 before and after Make Seamless, with small seam heatmap insets](docs/images/seamless.png)

*Make Seamless blends the visible vertical joins. The heatmap insets show edge mismatch, and offset blending changes the pattern.*

![Paint mode with a moss-green brush stroke on red brick in the 2D albedo and 3D previews, alongside the layer controls](docs/images/paint.png)

*A soft Color stroke on its own paint layer appears in the albedo and on the lit material.*

![Unreal export preset with neutral output folder, material name, map selection and Export button](docs/images/export.png)

*Choose the engine preset, output folder and maps. Unreal export includes DDS BC5 normals.*

## Quick start

1. Download the latest Windows build from [Releases](https://github.com/Thyke/Texelith/releases), unzip it and run `Texelith.exe`.
2. Open a texture photo. In **Generate**, pick a map and switch between **2D**, **3D** and **Split** to inspect your changes.
3. In **Tile**, use **Make Seamless**, check a **3×3** repeat and enable **Seam heatmap** to inspect the edges.
4. In **Paint**, add a layer, choose the channels to paint and brush on the 2D map. With Clone/Heal selected, use **Alt+click** to sample a source.
5. In **Export**, choose a preset, folder, material name and maps, then click **Export** in the title bar.
6. For layered materials, switch to **Mix** or start from **Mix materials** on the start screen. See [Texturing an existing model](docs/texturing-an-existing-model.md) for working on your own mesh.

- **Ctrl+K** opens the command palette.
- **B**, **E** and **S** select Brush, Eraser and Clone/Heal.
- **`[`** and **`]`** decrease and increase brush size. Hold **Shift** to adjust hardness. These shortcuts use the physical key positions, including on non-US layouts.
- **Tab** hides or restores the UI.

Requires Windows 10 or later and a GPU with DirectX 12 or Vulkan support. Linux and macOS builds are experimental.

## Pre-release notes

- The Windows build is unsigned. If SmartScreen appears, choose **More info → Run anyway**.
- This release opens older projects. Projects saved with paint layers require this release or newer.

## Build from source

Install the Rust toolchain specified in [rust-toolchain.toml](rust-toolchain.toml) and the platform's native build tools. From the repository root:

```sh
cargo run -p texelith-ui-egui --release --locked
```

See [CONTRIBUTING.md](CONTRIBUTING.md) for development and verification commands.

## What's next

Normal editing and AI-assisted layers are planned. See the [roadmap](ROADMAP.md) for completed work and future ideas.

## AI-assisted development

Texelith is developed with AI assistance: Claude Code orchestrates the work and OpenAI Codex agents implement and test changes. Every change is reviewed, verified and merged by the maintainer.

## License and credits

[MIT](LICENSE). See [third-party notices](THIRD_PARTY_NOTICES.md) and the [asset licensing inventory](docs/licensing.md).

Sample textures: Poly Haven (CC0). [Screenshot sources and reproduction](docs/images/README.md).
