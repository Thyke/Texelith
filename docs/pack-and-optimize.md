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
TIFF (8/16-bit integer or 32-bit float, including LZW and Deflate) and
single-part EXR (16/32-bit float, including ZIP and PIZ) are read. Scalar EXR
maps use a channel named for the map, then `R`, `Y` or the only channel.
Pack rescales scalar float sources outside 0–1 from their own minimum and
maximum and reports it in the preview. RGB(A) EXR base colour and emissive
maps convert linear RGB to sRGB, while normal, packed data and alpha use
linear values. Material and Mix set imports also accept these TIFFs and
EXRs, preserving float displacement through a cached height map.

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
| Unity mask map | `maskmap` (R metallic, G occlusion, A smoothness = 1 − roughness) |
| Unity metallic/smoothness | `metallicsmoothness` (R metallic, A smoothness) |
| UV coverage mask | `uvmask`, `coverage`, `uvcoverage` (white where the mesh uses the texture; drives edge padding, never written) |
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
- a file whose header cannot be read;
- a data map (roughness, metallic, occlusion, height, opacity) saved as sRGB
  colour: an 8-bit PNG with an `sRGB` or `iCCP` chunk, or `gAMA` near 1/2.2.
  Its values were probably gamma-encoded by a colour pipeline.

Click a chip to use the file as another map, or **Ignore** it. Your choice is
kept when the folder is rescanned.

### Unpacking packed files

A packed file (ORM/ARM, a Unity mask map, Unity metallic/smoothness, or the
Terrain3D albedo + height and normal + roughness files) is read through its
**input channel mapping**: which map each of its R, G, B and A channels holds,
and whether it is stored inverted (smoothness for roughness). Pick the layout
from the chip's menu; for a packed layout the same menu lists the four
channels, so any other packing can be described too. The set then has those
maps as if they were separate files: choose **Separate maps (unpack)** to
write one file per map, or another engine target to repack them directly
(a Unity mask map straight to an Unreal ORM, for example). A file of the map
itself always wins over a packed channel.

## Output profile

**Engine target** fills in the channel layouts, suffixes and naming:

| Target | Normals | Outputs (suffix) |
| --- | --- | --- |
| Unreal Engine | DirectX | Base color `D`, Normal `N`, `ORM` = occlusion R / roughness G / metallic B, optional `H`, `A`, `E` |
| Unity URP / HDRP | OpenGL | `BaseMap`, `Normal`, `MaskMap` = metallic R / occlusion G / detail mask B (1) / smoothness A (1 − roughness), optional `Height`, `Opacity`, `Emission` |
| Unity Built-in | OpenGL | `Albedo`, `Normal`, `MetallicSmoothness` = metallic RGB / smoothness A, `Occlusion`, optional maps |
| Godot | OpenGL | `albedo`, `normal`, `orm` (ORMMaterial3D: occlusion R / roughness G / metallic B), optional maps |
| Godot Terrain3D | OpenGL | `albedo_height` = albedo RGB / height A, `normal_roughness` = normal RGB / roughness A |
| Separate maps (unpack) | OpenGL | `basecolor`, `normal`, `roughness`, `metallic`, `ao`, optional `height`, `opacity`, `emissive` |
| Custom | your choice | starts from the current layouts; edit channels per output |

Optional outputs (height, opacity, emissive) are written only for sets that
have the map. Choosing **Custom** keeps the current layouts and unlocks the
channel editor: per channel a source map and component or a constant, and
invert; outputs and channels can be added and removed.

Under each output in the table its channel slots are shown as chips
(`R AO`, `G Rough`, `A 1−Rough`). Clicking a chip stores that channel
inverted (`1 − x`) or back, for every target, not only Custom: the presets
already invert where the engine needs it (Unity smoothness). Inversion is
applied after gloss conversion and the normal flip.

The Terrain3D layout follows Terrain3D's texture preparation guide: albedo
with height in alpha, normal (OpenGL) with roughness in alpha. Godot imports
the normal + roughness file with **Normal Map: Disabled**, because normal-map
compression would drop the roughness in alpha.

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
- **Format** per output: PNG 8/16, TGA 8, TIFF 8/16, EXR 32F, uncompressed DDS
  RGBA8 or KTX2 R8/RG8/RGBA8, and DDS or KTX2 with BC1, BC3, BC4, BC5 or BC7.
  Use BC1 for opaque RGB, BC3 for RGBA, and BC7 for higher-quality RGB or RGBA
  (including ORM and MaskMap). BC4 stores one channel. BC5 stores two channels,
  so an engine can rebuild blue from the red and green channels of a normal
  map. KTX2 also offers ASTC LDR 4×4, 6×6 and 8×8 for RGB or RGBA. Larger blocks
  use less VRAM.
- **Compression quality**: Fast, Normal or Best. BC7 and ASTC have three
  search presets. BC1 and BC3 use their quality preset for both Normal and
  Best. The setting applies to the profile's exports and compressed preview.
- **Mips**: DDS and KTX2 files store a full chain (floor halving to 1×1). For
  other formats the toggle only affects the memory estimate, since engines
  build mips on import.
- **Edge padding** (0, 4, 8, 16, 32 px or ∞) and **Pad** per output: colour
  bleeds outward from covered texels so mips and filtering never pull in the
  background around UV islands or cut-outs. Coverage comes from a UV coverage
  mask file, else the opacity map, else the base colour's alpha (texels at
  least half opaque); a set with none of these is left as it is. Each ring of
  padding takes the average of its already filled neighbours; ∞ fills every
  texel. Padding runs on the packed output before the DDS/KTX2 mip chain is
  built, so no level bleeds background. Pad is on by default for base colour,
  normal and packed outputs, off for opacity and height; normals are
  renormalized afterwards. The default is 16 px.

### Colour space

Base colour and emissive are sRGB colour; every other map is data and is
written linear, even if **sRGB colour** is ticked on it in Custom. Storing
linear data in an 8-bit PNG, TGA or TIFF is normal and gives no warning; the
import checklist says to switch sRGB off for it. Only real mistakes warn:

- sRGB ticked on a data output: a **Colour space** block below the outputs
  table explains it in one line ("Roughness is data, not colour: engines must
  read it linear, so it is written linear even though sRGB is ticked");
- a data source that looks gamma-encoded (an 8-bit PNG tagged as sRGB), shown
  under its set.

### Import checklist

Next to the export summary, the **Import checklist** lists the import settings
for the selected engine and set, file by file:

| Engine | Colour | Data (ORM, mask map, height…) | Normal | Alpha holds data |
| --- | --- | --- | --- | --- |
| Unreal | sRGB on | sRGB off, Compression "Masks (no sRGB)" | Compression "Normalmap"; DirectX green | keep alpha |
| Unity | "sRGB (Color Texture)" on | "sRGB (Color Texture)" off | Texture Type "Normal map"; OpenGL green | Alpha Source "Input Texture Alpha", "Alpha Is Transparency" off |
| Godot | default | no setting needed (data slots are read linear) | Normal Map "Enable" (Terrain3D: "Disabled", VRAM Compressed, mipmaps on) | keep alpha |

With **Write IMPORT.txt into each set folder** on (the default, saved in the
profile), the same list is written as `IMPORT.txt` beside the textures, in the
language the app is shown in. It is not counted as a texture file.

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
roughness, metallic, opacity) is UNORM/linear, whatever its sRGB box says.

BC4 is one channel of BC5: blocks are fitted by the same deterministic
endpoint search as the BC5 export codec (both palette modes around the block's
extremes), on all CPU cores.

## Encoder choice

Pack uses `rusty_dds` (MIT) for BC1, BC3, ASTC and decoding, and
`rustbcx` (Apache-2.0) for BC7's eight-mode search. Both run as pure
Rust without build scripts. The wgpu compute candidate supports the pinned
wgpu release, requires GPU transfers and does not cover ASTC. Texpresso
covers BC1–BC5. BC4 and BC5 use the existing CPU encoders.

## Preview

The centre shows the selected set's output with **RGB** or one channel as grey
(**R**, **G**, **B**, **A**). **Compressed** shows the decoded blocks, and
**Difference ×8** shows the amplified error against the uncompressed result,
including alpha when isolated. The preview uses up to 256 px for BC1, BC3,
BC7 and ASTC, and up to 1024 px otherwise. Two-channel normals are shown with
their blue rebuilt.

## GPU memory

Each output, the selected set and all sets are estimated live:

```text
bytes = Σ over mip levels l of size(max(1, W >> l), max(1, H >> l))
levels = floor(log2(max(W, H))) + 1 with mips, else 1
size(w, h) = w · h · bytes per pixel                     (uncompressed)
           = ceil(w / edge) · ceil(h / edge) · block bytes (compressed)
```

BC1 and BC4 use 8 bytes per 4×4 block. BC3, BC5 and BC7 use 16 bytes per
4×4 block. ASTC uses 16 bytes per 4×4, 6×6 or 8×8 block.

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
