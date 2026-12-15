# Mix library

## Start a mix

**Start a mix** on the start screen, **File → New mix**, **Ctrl+Shift+N** and
**Start mix** on the empty Mix canvas all open the same dialog. Enter a name
and choose a working resolution of 1024, 2048 or 4096 px. The defaults are
"Untitled mix" and 2048 px. If a library project already uses that name, the
next free number is added. Press **Enter** or **Create** to start, or **Esc** or
**Cancel** to keep the current document. The name appears in the title bar and
suggests the file name for the first save and for export. The new mix starts
empty, with a checkered plane. Dropping a material or a photo on the empty Mix
starts a mix directly, without the dialog.

## Layer actions

Right-click a layer row to open its menu. The row is selected first unless it
is already part of a multiple selection. The ⋯ button on the row opens the same
menu. It offers Rename, Duplicate, Delete, Hide or Show, and Add mask, Edit mask
or Remove mask. Group puts the layer, or the selected adjacent layers, in a new
group. The menu also has the colour tag, Clip to layer below or Unclip, and Move
up or down. Groups add Ungroup, Flatten group and Save as smart material. Entries
that do not apply right now are greyed out and explain why on hover.

While a layer's mask is open, its mask thumbnail is highlighted. Click the
layer's name or thumbnail to return to the layer's properties, and click the
mask thumbnail to open the mask again.

## Blend modes

A layer's **Blend mode** sets how its colour combines with the layers below.
Material layers show it in the **Blend** section, and paint, decal and group
layers show it under the opacity. Each row in **Channels** has its own dropdown
for the height, roughness and metallic, and normal channels. Roughness and
metallic share one mode. A layer row shows a small badge when any mode differs
from Normal. Hover the badge to see the modes.

Opacity, masks, clipping and height blending decide where a layer applies, in
every mode. The result is `mix(below, mode(below, layer), coverage)`. Colour,
roughness and metallic results stay in 0–1. The Base always covers, so it has
no modes.

| Channel | Mode | Result |
| --- | --- | --- |
| Colour | Normal | The layer's colour |
| Colour | Multiply | below × layer; darkens, white changes nothing |
| Colour | Screen | 1 − (1 − below)(1 − layer); lightens, black changes nothing |
| Colour | Overlay | Multiply where below is dark, Screen where it is light |
| Colour | Soft light | below²(1 − 2·layer) + 2·below·layer; a layer value of 0.5 changes nothing |
| Colour | Add / Subtract | below + layer / below − layer |
| Colour | Darken / Lighten | The darker / lighter value per channel |
| Height | Normal | Height blending as before |
| Height | Add / Subtract | below ± (layer − 0.5) × height scale; a flat layer changes nothing |
| Height | Max / Min | The higher / lower of the two heights |
| Roughness, metallic | Normal, Multiply, Add, Subtract, Min, Max | As for colour |
| Normal | Normal | The layer's normal replaces the one below |
| Normal | Combine | The layer's normal is bent by the normal below, as a detail normal |

Colour maths runs on linear values. A group in a non-Normal mode first
composites its children, then blends that result as one layer. Flatten bakes
the blended result. Projects and smart materials keep the modes, and layers in
Normal mode save exactly as before.

## Library items

Right-click a library tile or a mask preset to see its actions. The **Delete**
key opens the same confirmation when the item has keyboard focus. On Windows,
**Delete** moves a Texelith library project, smart material, or mask preset to
the Recycle Bin. Project deletion includes the thumbnail and the bake cache
when they belong only to that project and the cache is free of open references.
Project assets outside those entries keep their original paths.

**Hide from library** removes a built-in or an externally stored item from the
browser. Turn on **Show hidden items** in the Library header, then right-click
the item and choose **Restore to library**. These actions update library
settings. **Show in Explorer** locates files and folders on disk.

**Rename** updates names and thumbnails for items stored in Texelith's own
library. Linked Mix layers resolve project renames through library settings,
and their next save records the new path. A project that is itself open or a
preset whose files are in use needs to be closed before it can be renamed.

## Masked adds and templates

A tile's right-click menu has **Add masked**: the material arrives with a
black mask and the chosen generator, its mask stack open. **Alt + drag** a
tile does the same with the last generator. Smart materials are already
masked groups and do not offer it. See [Mix: the daily loop](mix.md).

**Templates → Quick ground** builds a height-blended ground group from two or
three library sets, built-in solids or noise, with optional puddles and dirt.

Smart materials keep their noise sizes in metres: the built-ins were authored
on the 2 m plane tile and recalibrate to a model's texel density when
inserted. Packages saved before world scale insert unchanged.

## Import a PBR folder

Add the folder or its parent through **Library options → Add folder**. Texelith
scans the folder in the background. The library loads thumbnails as tiles come
into view, using a `*_Preview.png` when available and the albedo otherwise.
Click or drag a tile to add the set. An opacity map or an albedo with embedded
transparency also enables **Add as Atlas**.

Texelith recognizes Albedo, AO, Displacement, Normal, Roughness, Opacity and
Metalness. Displacement takes precedence over generic Height and Bump.
Roughness takes precedence over Gloss. A Gloss map on its own is converted to
roughness as `1 − gloss`. Cavity, Specular, Translucency and vendor JSON are
ignored. EXR displacement accepts a single floating-point channel stored with
ZIP, RLE, or uncompressed encoding.

For variants marked `_1K_`, `_2K_`, `_4K_` or `_8K_`, Texelith chooses the
highest available resolution at or below the document's longest edge. If all
variants are larger, it chooses the smallest. 8K maps are area-filtered to fit
within 4K, preserving their aspect ratio and float height samples. Missing
channels can use files from the other resolutions using the same selection
rule. Texelith caches the converted maps so saved documents can reopen using
the same pixels. The downloaded files keep their original contents.

Normal maps use the existing filename convention hints. An unmarked Normal
defaults to OpenGL. Use **Normal convention** on the tile to choose DirectX
or OpenGL explicitly, or choose **Automatic** to return to filename detection.
