# README gallery

The gallery uses Texelith's own `--ui-snapshot --readme-snapshots` mode at **1920×1080, scale 1.0**. The hero screenshot and captured interface panels retain their native resolution. The composites resize texture and viewport crops and draw their Segoe UI labels at output size. All files use lossless RGB PNG encoding.

Enable the evidence harness when building the capture executable.

```powershell
cargo run --release -p texelith-ui-egui --features harness -- --input <photo> --ui-snapshot <directory> --readme-snapshots
```

## Sources

Sample textures: Poly Haven (CC0). The original diffuse 2K JPGs are local screenshot inputs only and are not redistributed.

| Input file | Source | Author |
|---|---|---|
| `red_brick_03_diff_2k.jpg` | [Red Brick 03](https://polyhaven.com/a/red_brick_03) | Rob Tuytel |
| `rock_wall_08_diff_2k.jpg` | [Rock Wall 08](https://polyhaven.com/a/rock_wall_08) | Amal Kumar |
| `wood_planks_diff_2k.jpg` | [Wood Planks](https://polyhaven.com/a/wood_planks) | Amal Kumar |
| `rusty_metal_02_diff_2k.jpg` | [Rusty Metal 02](https://polyhaven.com/a/rusty_metal_02) | Rob Tuytel |

## Reproduce

On Windows, with the repository Rust toolchain and Python with Pillow available, place the four files in the git-ignored `target/readme-inputs/`, then run:

```powershell
powershell -ExecutionPolicy Bypass -File scripts/readme-images.ps1
```

The script builds the app, runs four sequential self-capturing sessions, checks their validation reports and assembles the six gallery images. Raw captures and reports stay under git-ignored `target-evidence/readme-gallery/`. You can assemble again from those captures with `-SkipCapture`.

```powershell
powershell -ExecutionPolicy Bypass -File scripts/readme-images.ps1 -SkipCapture
```

- `hero.png` uses the full brick `workspace-generate` capture in Split view. `export.png` crops the workspace tabs, 3D pane and Export panel from the brick `workspace-export` capture at native scale. The panel shows the Unreal preset and the example path `C:\Textures\Texelith`.
- `maps.png` crops the center of the rock wall's seven individual 2D map captures, clear of the floating controls.
- `materials.png` crops the Preview ball and surrounding sky from each `3d` capture. The camera, exposure and procedural sky match across inputs. Rusty metal uses metallic color `[0.4, 0.4, 0.4]`, radius `0.12` and threshold `0.45`, subtracts the empty painted mask, and uses normal strength `0.3`.
- `seamless.png` crops the wood albedo tiled 3×3 from `tiled-before` and `tiled-after` and the centered heatmap from `seams-before` and `seams-after`. The before and after captures use matching crop bounds around the joins, with the default offset blend enabled for the after captures.
- `paint.png` uses the brick `workspace-paint` capture. The driver adds a layer and uses the Brush tool to apply one soft moss-green Color stroke at fixed UVs. The composite keeps the captured title bar, tool options and layer controls at native size and crops the 2D albedo and 3D preview.

The assembly script checks every source capture is 1920×1080 and rejects any PNG over 900,000 bytes or a gallery total over 5,000,000 bytes. It does not fetch textures, create exports or publish files.
