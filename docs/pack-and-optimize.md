# Pack & optimize

The third module takes texture sets you already have on disk — your own
exports, downloaded CC0 sets, hand-made maps — and turns them into the files
an engine expects: renamed, channel-packed, resized and, where you want it,
block compressed. It shows how much GPU memory each set will take. It never
generates or edits materials, and it never changes your source files.

Open it with **Pack & optimize** on the start screen or the **Pack** tab in the
title bar. Pack has its own state; switching to Material or Mix and back keeps
your sets and profile. There is no project file: save the output profile
instead (below).

## Inputs

Drop files or folders on the window, or use **Add folder…** / **Add files…**.
**Include subfolders** scans folders recursively. PNG, JPEG, TGA (8/16-bit),
uncompressed TIFF (8/16/32-bit) and single-channel EXR (16/32-bit float) are
read. A float source outside 0–1 (displacement in scene units) is rescaled from
its own minimum and maximum, and the preview says so.

Files are grouped into **sets** by name: `<name>_<map>` with the usual map
words, in any order with resolution, container and level-of-detail tokens.

| Map | Recognised tokens |
| --- | --- |
| Base color | `albedo`, `basecolor`, `diffuse`, `diff`, `color`, `col` |
| Normal | `normal`, `nor`, `nrm`, `norm`, `normalgl`, `normaldx` (`gl`/`dx`/`opengl`/`directx` give the convention) |
| Roughness / gloss | `roughness`, `rough`, `rgh` / `gloss`, `glossiness`, `smoothness` |
| Metallic | `metallic`, `metalness`, `metal`, `mtl` |
| Occlusion | `ao`, `occlusion`, `ambientocclusion` |
| Packed ORM | `orm`, `arm`, `occlusionroughnessmetallic` (R occlusion, G roughness, B metallic) |
| Height | `height`, `displacement`, `disp`, `bump` |
| Opacity | `opacity`, `alpha`, `mask`, `cutout` |
| Emissive | `emissive`, `emission`, `emit`, `glow` |
| Ignored | `cavity`, `specular`, `translucency`, `preview` |

Resolution tokens (`1k`…`16k`, `512`…`8192`), container tokens (`jpg`, `png`,
`exr`, …) and `lod0`-style tokens are dropped from the set name, so
`rock_wall_08_nor_gl_2k.png`, `abc123_2K_Normal_LOD0.jpg` and
`Bricks059_2K-JPG_NormalGL.jpg` name the sets `rock_wall_08`, `abc123` and
`Bricks059`. Engine-style names with a `T_` prefix and short suffixes
(`T_Brick_D`, `_N`, `_R`, `_M`, `_O`, `_H`, `_E`, `_A`, `_ORM`) are read too. The
same name in two folders becomes two sets (`stone`, `stone_2`). Files with no
map word are left out and counted under the set list.

### The set list

Each set shows its maps as chips, its pixel size and its warnings:

- a map an enabled output needs is missing (its default is used: white
  occlusion and opacity, neutral 0.5 height, flat normal, mid-grey colour and
  roughness, no metal or emission);
- mixed resolutions (smaller maps are scaled up to the largest);
- a gloss map stands in for roughness (converted unless switched off);
- a normal map whose name gives no convention (it is assumed to already match
  the target; set **Normal source** to GL or DX to say otherwise);
- a duplicate file for a map (the one with the better priority and larger
  resolution is used; height beats bump, roughness beats gloss);
- a file whose header cannot be read.

Click a chip to use the file as another map, or **Ignore** it. Your choice is
kept when the folder is rescanned.

## Output profile

**Engine target** fills in the channel layouts, suffixes and naming:

| Target | Normals | Outputs (suffix) |
| --- | --- | --- |
| Unreal Engine | DirectX | Base color `D`, Normal `N`, `ORM` = occlusion R / roughness G / metallic B, optional `H`, `A`, `E` |
| Unity URP / HDRP | OpenGL | `BaseMap`, `Normal`, `MaskMap` = metallic R / occlusion G / detail mask B (1) / smoothness A (1 − roughness), optional `Height`, `Opacity`, `Emission` |
| Unity Built-in | OpenGL | `Albedo`, `Normal`, `MetallicSmoothness` = metallic RGB / smoothness A, `Occlusion`, optional maps |
| Godot | OpenGL | `albedo`, `normal`, `orm`, optional maps |
| Custom | your choice | starts from the current layouts; edit channels per output |

Optional outputs (height, opacity, emissive) are written only for sets that
have the map. Choosing **Custom** keeps the current layouts and unlocks the
channel editor: per channel a source map and component or a constant, and
invert; outputs and channels can be added and removed.

- **Normal convention**: Auto follows the target, or force DirectX/OpenGL. When
  the source convention differs, the green channel is flipped.
- **Convert gloss to roughness**: reads gloss as `1 − gloss`. A smoothness
  channel (`1 − roughness`) of a gloss source is then the gloss itself.
- **Resize**: Keep, Max size (512–8192, aspect kept) or Power of two (each edge
  to the nearest power of two, ties up). Sources up to 8192 px per side are
  read; outputs never exceed 8192. Resampling integrates each output pixel's footprint (the same area filter as
  the material-set downsample); colour channels are averaged in linear light
  and resized normals are renormalized.
- **Naming**: tokens `{name}` (set), `{map}` (the output's suffix) and `{res}`
  (`2K` for whole multiples of 1024, otherwise the pixel count). The panel lists
  the resulting file names for the selected set.
- **Format** per output: PNG 8/16, TGA 8, TIFF 8/16, EXR 32F, DDS RGBA8, DDS BC4
  (one channel), DDS BC5 (two channels, normals), KTX2 (uncompressed R8, RG8 or
  RGBA8 by channel count), KTX2 BC4 and KTX2 BC5. Choosing BC5 for a normal map
  keeps its red and green channels; engines rebuild blue. BC1, BC3, BC7 and ASTC
  are listed as coming soon.
- **Mips**: DDS and KTX2 files store a full chain (floor halving to 1×1). For
  other formats the toggle only affects the memory estimate, since engines
  build mips on import.

**Save profile…** / **Load profile…** store the profile as
`*.texelith-pack.json` (versioned JSON; newer versions are refused).

### Containers

DDS files use the DX10 header: `DXGI_FORMAT_R8G8B8A8_UNORM` (or `_SRGB` for
colour), `BC4_UNORM` and `BC5_UNORM`, with the mip chain stored level 0 first.
KTX2 files are written by Texelith itself without supercompression: Vulkan
formats `R8_UNORM`, `R8G8_UNORM`, `R8G8B8A8_UNORM`/`_SRGB`, `BC4_UNORM_BLOCK` and
`BC5_UNORM_BLOCK`, a basic data format descriptor (RGBSDA, BC4 or BC5 colour
model, BT.709 primaries, sRGB or linear transfer, alpha marked linear in sRGB
textures), a `KTXwriter` entry, and levels stored smallest first, each aligned
to lcm(texel block size, 4).

Base colour and emissive outputs are written with sRGB formats (`_SRGB` in DDS
and KTX2, an sRGB chunk in PNG); every data map (normal, ORM, mask map, height,
roughness, metallic, opacity) is UNORM/linear.

BC4 is one channel of BC5: blocks are fitted by the same deterministic
endpoint search as the BC5 export codec (both palette modes around the block's
extremes), on all CPU cores.

## Preview

The centre shows the selected set's output (up to 1024 px) with **RGB** or one
channel as grey (**R**, **G**, **B**, **A**). For BC4/BC5 outputs **Compressed**
shows the decoded blocks and **Difference ×8** the amplified error against the
uncompressed result. Two-channel normals are shown with their blue rebuilt.

## GPU memory

Each output, the selected set and all sets are estimated live:

```text
bytes = Σ over mip levels l of size(max(1, W >> l), max(1, H >> l))
levels = floor(log2(max(W, H))) + 1 with mips, else 1
size(w, h) = w · h · bytes per pixel              (uncompressed)
           = ceil(w / 4) · ceil(h / 4) · 8 or 16  (BC4 or BC5)
```

Uncompressed formats count what the GPU stores: three channels pad to four,
16-bit files keep two bytes per channel and EXR four. Values are shown in MiB
(2²⁰ bytes).

## Export

The **Output folder** starts as `<Documents>/Texelith/Pack` (created on the
first export) and, once you pick another with **Choose…**, the last folder you
chose; it is never taken from the source folders. Each set is written to its
own subfolder `<output>/<set name>/`, so nothing lands next to your sources
unless you choose that folder. **Export N sets** runs in the background with per-set progress and
**Cancel** (Escape also cancels). Each set is published as one transaction:
staged, flushed and renamed into place, and rolled back on failure. An
existing set folder is replaced only after you confirm the overwrite prompt;
otherwise it is skipped. A destination that contains a set's own source files
is always refused. The summary lists written sets and files, skipped sets and
warnings.
