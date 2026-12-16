# Bake import and auto-export

Texelith fits between your DCC, your baker and your engine. Mesh maps baked
elsewhere come in by name, and a document can export again by itself after
each save.

## Importing baked maps

A model document in Mix bakes its own mesh maps (see
[Model documents](model-document.md)). To use maps from Blender, Marmoset
Toolbag, Substance 3D Painter or Designer, or xNormal instead, open
**Mesh maps → Import baked maps…** in the Mix viewport, then choose files or a
folder. You can also drop a baker's export folder, or several of its files,
onto the window while a model is open. A drop goes to the bake import when it
holds a map only bakers write (curvature, position, thickness, ID or a world
normal) and is not a PBR material set. With the import dialog open, every drop
goes to the bake import.

Files are matched by the words in their names. Separators, camel case and
digits split the words, and the last matching word wins, so
`T_Helmet_NormalDX.png` reads as a DirectX normal map.

| Map | Recognised names | Model slot |
|---|---|---|
| Normal (tangent space) | `normal`, `normals`, `nrm`, `nor`, `normal_ts`, `normal_base`, `normal_gl`, `normal_dx` | Normal, converted to object space |
| Normal (world or object space) | `world_normal`, `world_space_normals`, `wsn`, `normal_obj`, `object_normal` | Normal |
| Ambient occlusion | `ao`, `occlusion`, `ambient_occlusion`, `mixed_ao` | AO |
| Curvature | `curvature`, `curv` | Curvature |
| Color ID | `id`, `material_id`, `matid`, `color_id`, `object_id` | ID |
| Position | `position`, `pos` | none |
| Thickness | `thickness` | none |
| Height | `height`, `heights`, `displacement` | none |

Bent normals, cavity and PBR channel maps (base colour, roughness, metallic) in
the same folder are not matched. Position, thickness and height are recognised
but have no slot: the mesh masks bake position from the geometry, and nothing
on a model reads thickness or height yet.

### The confirm list

Before anything is imported, the dialog lists every image file with its
detected map, the slot it goes to, the normal convention and its resolution.
Change a slot to reassign a file or choose **Skip**. Choosing a slot that
another row holds frees that row. A world normal fills the Normal slot before
a tangent-space one.

For the Normal slot, choose **OpenGL**, **DirectX** or **Normal (world)**. The
convention starts from the name (`dx`, `directx`, `d3d` or `unreal` mean
DirectX; `gl`, `opengl`, `ogl`, `unity` or `blender` mean OpenGL). Without a
hint, Texelith reads the pixels: a baked surface's slopes have matching mixed
derivatives, and reading green with the wrong sign breaks that. The guess is
marked *(from pixels)*. A map without mixed slopes, such as a flat map or ridges
along one axis, cannot be told apart and starts as OpenGL.

A file whose size differs from the document is resampled to the document size.
The row shows both sizes, a warning under the list counts them, and the status
after the import names the resampled files. Color ID maps use
nearest-neighbour sampling so their colours stay exact.

### What happens on import

A model slot reads an 8-bit PNG or JPEG at the document size. A file that
already fits is linked as is. Any other file is converted once into a PNG named
after its content under the library cache (`.cache/mesh-maps/` in the default
library folder). This covers resampled maps, 16-bit PNG, TGA and every
tangent-space normal. The document links the converted file, so saving,
reopening and relinking use exactly the pixels that were imported.

A tangent-space normal becomes the object-space normal the Normal slot holds.
Each texel uses the frame of the model triangle under it, `x·T + y·B + z·N`
with `B = cross(N, T)·w`. DirectX maps flip green first. Imported maps feed the
same mask components as baked ones: Normal direction, AO, Edges and Cavities,
and Color ID.

## Color ID masks

Add **ID (mesh)** to a layer's mask, then click **Pick from model** and click
the model in the 3D view or in the 2D UV view. The component takes the ID
colour under the cursor: the imported ID map's texel, or the colour the
built-in bake gives that geometry part. **Tolerance** is the largest RGB
distance (0 to 1) that still counts as the picked colour. **Add colour** picks
another colour and adds a second ID component below the first with the Max
operation, so the mask covers both. Escape cancels a pick.

## Auto-export

Open the **Export** panel of a Material or Mix document and turn on
**Auto-export**. After each save of that document, Texelith exports it again
in the background. The preset, maps, naming and size are the document's
export settings, the ones the save stores. The files go into the folder of the
document's last manual export. Export once by hand to choose that folder.
Until then, a save shows *Export once by hand to choose the folder and maps*.

Auto-export uses the same export transaction as a manual export. Its files
replace the previous files in that folder, and no file outside it is written.
The folder field can show a different folder that you typed but never exported
to; auto-export does not use it.

**Also after edits, when idle for** exports after unsaved edits once the
document has been idle for 10, 30, 60 or 300 seconds. Each document revision
is exported at most once.

The status bar shows *Auto-exported just now* or how many minutes ago. A
failure appears once as a notification. It then stays in the status bar and in
the Export panel until the next auto-export succeeds, and an idle export does
not retry the same edit. Auto-export runs for the document that is open in
front; a save of the other document exports when you switch back to it. The
settings belong to the open document and start off for a new or opened
document.

## Watching the source photo

In a Material document's Export panel, **Watch source photo** checks the
source photo file once a second while the document is open in front. When the
file changes on disk, Texelith offers **Reload** or **Ignore**. Reload reopens
the saved project and accepts the changed photo, so every edit you made to the
material stays. With unsaved edits, the usual discard prompt comes first, and a
document that was never saved has to be saved before it can reload. With
**Auto-export** on, a saved document without unsaved edits reloads by itself
and then exports.
