# README gallery

Every gallery image is captured by Texelith itself at **1920×1080, scale 1.0**, in five self-capturing sessions: `--readme-snapshots` once for each sample photo (Material module) and `--gallery-snapshots` once for the Mix module. Full-window captures keep their native resolution. The composites resize texture and viewport crops only and draw their Segoe UI labels at output size. All files use lossless RGB PNG encoding.

The capture sessions use an empty, temporary library and default settings, so screenshots never show your own library, recent projects or files. The library panel shows only built-in smart materials, procedural layers and solids.

Enable the evidence harness when building the capture executable.

```powershell
cargo run --release -p texelith-ui-egui --features harness -- --input <photo> --ui-snapshot <directory> --readme-snapshots
cargo run --release -p texelith-ui-egui --features harness -- --gallery-snapshots <layer photo> --input <base photo> --ui-snapshot <directory>
```

## Sources

Sample textures: Poly Haven (CC0). The original diffuse 2K JPGs are local screenshot inputs only and are not redistributed. Everything else in the images is Texelith's own content: built-in smart materials, Noise layers, solids and preview shapes.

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

The script builds the release app with the harness, runs the five sessions one after another, checks their validation reports and assembles the eight gallery images. Raw captures and reports stay under git-ignored `target-evidence/readme-gallery/`. You can assemble again from those captures with `-SkipCapture`.

```powershell
powershell -ExecutionPolicy Bypass -File scripts/readme-images.ps1 -SkipCapture
```

### Mix module (`--gallery-snapshots`)

The session starts on the start screen, creates a 2048 px mix named "Rock and brick" with the rock wall photo as its base, and captures:

- `start.png`: the start screen with both modules.
- `blend-modes.png`: the base alone, then a Noise layer named "Rust stains" (Perlin, rust and white) in Normal, Multiply and Overlay, with its height and normal channels off. The last panel turns them on with height mode Add and shows the height map. The composite crops the 2D view of each capture.
- `hero.png`: the red brick photo above the base with Height blend on, height −0.73 and blend radius 0.10. The brick's height frequency keeps little fine detail (large-scale 0.6, fine 0.2, radius 48 px) and the rock's large-scale shapes are raised (1.8, fine 0.35), so the rock shows through in large patches. The built-in Moss in crevices smart material sits above. The Plane is viewed from a low camera under the default Studio environment with the Gradient background and displacement at strength 0.06. The red brick layer is selected to show its Blend section, and the library is open.
- `mix-model.png`: the same stack on the Cube preview shape with the environment turned 320° so both visible faces are lit, a paint layer of moss-green strokes with raised height, and the Brush tool active.

### Material module (`--readme-snapshots`)

- `export.png` crops the title bar's Export button and the Export panel from the brick `workspace-export` capture at native scale. The panel shows the Unreal preset and the example path `C:\Textures\Texelith`.
- `maps.png` crops the center of the rock wall's seven individual 2D map captures, clear of the floating controls.
- `materials.png` crops the Preview ball and surrounding sky from each `3d` capture. The camera, exposure and procedural sky match across inputs. Rusty metal uses metallic color `[0.4, 0.4, 0.4]`, radius `0.12` and threshold `0.45`, subtracts the empty painted mask, and uses normal strength `0.3`.
- `seamless.png` crops the wood albedo tiled 3×3 from `tiled-before` and `tiled-after` and the centered heatmap from `seams-before` and `seams-after`. The before and after captures use matching crop bounds around the joins, with the default offset blend enabled for the after captures.

The assembly script checks every source capture is 1920×1080 and rejects any PNG over 900,000 bytes or a gallery total over 7,200,000 bytes. It does not fetch textures, create exports or publish files.
