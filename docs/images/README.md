# README gallery

Texelith captures its own window at **1920×1080, scale 1.0**. The full-window images keep that resolution. The generator composite is also 1920×1080, with resized viewport crops and Segoe UI labels. The older composites resize only their texture and viewport crops. All files use lossless RGB PNG.

The capture sessions use default settings and an isolated library. The trim session saves four generated Material projects to that library.

## Sources

The four diffuse 2K JPGs are from Poly Haven (CC0). Keep them in the local input directory. The gallery distributes only rendered screenshots. Texelith supplies the presets, procedural layers, solids and preview shapes.

| Input file | Source | Author | Gallery use |
|---|---|---|---|
| `red_brick_03_diff_2k.jpg` | [Red Brick 03](https://polyhaven.com/a/red_brick_03) | Rob Tuytel | Mix layer, Pack, trim, Material and Export |
| `rock_wall_08_diff_2k.jpg` | [Rock Wall 08](https://polyhaven.com/a/rock_wall_08) | Amal Kumar | Mix base, Pack, trim and Material maps |
| `wood_planks_diff_2k.jpg` | [Wood Planks](https://polyhaven.com/a/wood_planks) | Amal Kumar | Pack, trim, Material and seam comparison |
| `rusty_metal_02_diff_2k.jpg` | [Rusty Metal 02](https://polyhaven.com/a/rusty_metal_02) | Rob Tuytel | Pack, trim and Material |

## Reproduce

On Windows, with the repository Rust toolchain and Python with Pillow available, place the four files in the git-ignored `target/readme-inputs/` and run the script.

```powershell
powershell -ExecutionPolicy Bypass -File scripts/readme-images.ps1
```

The script builds the release executable with `harness`, captures one session at a time, checks the reports and assembles the refreshed images. Raw PNGs and reports stay in the git-ignored `target-evidence/readme-gallery/`. Pass `-Executable` to use an existing harness build, `-InputDirectory` or `-CaptureDirectory` to change the paths, or `-SkipCapture` to assemble from existing captures. The script checks every source frame and enforces a 900,000-byte limit per output.

```powershell
powershell -ExecutionPolicy Bypass -File scripts/readme-images.ps1 -SkipCapture
```

Add `-IncludeLegacyComposites` to rebuild `maps.png`, `materials.png`, `seamless.png` and `blend-modes.png` as well.

### Harness flags

Pass `--ui-snapshot <directory> --scale 1.0 --report <file>` with each scenario.

| Scenario | Gallery output |
|---|---|
| `--gallery-snapshots <brick photo> --input <rock photo>` | Start, hero, generators, painted cube and blend modes |
| `--gallery-pack <photo folder>` | Unreal ORM preview and VRAM panel |
| `--gallery-trim <photo folder>` | Trim sheet from four Material projects and three solids |
| `--readme-snapshots --input <photo>` | Material export panel and source frames for the Material composites |

### Mix and start screen

The session starts on the start screen, creates a 2048 px mix named "Rock and brick" with the rock wall photo as its base, and captures:

- `start.png`: the start screen with Material, Mix and Pack & optimize.
- `blend-modes.png`: the base alone, then a Noise layer named "Rust stains" (Perlin, rust and white) in Normal, Multiply and Overlay, with its height and normal channels off. The last panel turns them on with height mode Add and shows the height map. The composite crops the 2D view of each capture.
- `hero.png`: red brick over rock wall, with height offset −0.73, blend radius 0.10 and a Moss in crevices generator layer. Studio lighting, a gradient background, displacement and 2K shadows make the relief visible. The brick layer is selected to show its Blend controls.
- `generators.png`: Edge wear, Moss in crevices, Snow on top and Leaks and streaks on the same rounded cube. The harness bakes mesh maps for the cube and swaps the generator layer between captures.
- `mix-model.png`: the same mix on the rounded cube with a separate moss-colored paint layer, raised height and the Brush dock open.
- `trim-sheet.png`: a square sheet with seven named strips, bevel transitions, and strip guides in 3D. Red brick, rock wall, wood planks and rusty metal are generated in Material, saved and baked into the Mix strips. Dark grout, bronze and charcoal are solids.

### Pack & optimize

`pack.png` shows a single Unreal profile with a DDS BC7 ORM output, the roughness channel isolated, and per-output and aggregate VRAM. The harness derives four map sets from the local photos and writes them using different naming conventions before scanning them in Pack.

### Material module (`--readme-snapshots`)

- `export.png` crops the title bar's Export button and the Export panel from the brick `workspace-export` capture at native scale. The panel shows the Unreal preset, Auto-export and the example path `C:\Textures\Texelith`.
- `maps.png` crops the center of the rock wall's seven individual 2D map captures, clear of the floating controls.
- `materials.png` crops the Preview ball and surrounding sky from each `3d` capture. The camera, exposure and procedural sky match across inputs. Rusty metal uses metallic color `[0.4, 0.4, 0.4]`, radius `0.12` and threshold `0.45`, subtracts the empty painted mask, and uses normal strength `0.3`.
- `seamless.png` crops the wood albedo tiled 3×3 from `tiled-before` and `tiled-after` and the centered heatmap from `seams-before` and `seams-after`. The before and after captures use matching crop bounds around the joins, with the default offset blend enabled for the after captures.
