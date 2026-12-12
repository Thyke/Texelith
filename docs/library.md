# Mix library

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
