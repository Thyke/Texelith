# Model previews and mesh maps in Mix

## Texturing a model in Mix

1. Open **Mix** and select **Load a model…** from **Preview shape**, or drop an
   OBJ, glTF, or FBX file with UV0 into the window. In an empty Mix, select
   **1K**, **2K**, or **4K** before loading. Binding a model keeps existing layers
   and adopts the mesh's UV space. Checkmarks in the model card show when the
   automatic mesh-map bake is ready.
2. Click or drag a material from the library to lay down a base, or use
   **Add layer** to start from a photo or a solid. Select a material layer to
   choose **UV** for the existing UV layout or **Box** for object-space
   projection. Use **Seam softness** to blend the Box projection axes.
3. Add a smart material such as **Edge wear**, or add a mask and choose a
   mesh component from **+ Component**. Click **UV view** or the UV inset to
   inspect the texture and wireframe. Select a Paint layer to edit the texture,
   or open **Export** to write the active Mix document’s maps.

**Replace model…** keeps the layers and bakes against the new geometry at
the same resolution. Imported mesh maps are cleared when the geometry
changes. Use **Bake…** to adjust AO samples and padding, or **Import…** to
assign a file to a mesh-map slot. Choosing a primitive in **Preview shape**
restores tileable evaluation. Projected strokes stay hidden until the original
mesh is bound again.

The cold 2K bake for a generated 49,392-triangle stepped mesh took **0.410 s**
on an NVIDIA GeForce RTX 5070 Ti (DX12), using the defaults of 64 AO samples
and 12 px padding. The timing includes geometry preparation, GPU work and
completion, and excludes mesh file decoding.

A Mix project can link a UV0 mesh and use one texture set. Earlier Model projects open in Mix. The decoded geometry
hash includes positions, normals, tangents, UVs, triangle indices, and part
boundaries. A Save As rebases the links. Missing or changed linked files use the
project relink flow.

The bake key includes geometry, extent, AO and padding settings, and any
imported mesh-map hashes. The GPU worker keeps the most recent bake, reports
progress between directional depth batches, and publishes a complete result
after submission finishes. UV rasterization gives center hits priority in
overlaps and covers thin triangles that intersect a texel. The coverage map
records the original hits, and the shading maps extend into the padding.

Position uses the longest axis of the centered mesh bounds, which preserves
object-space proportions in Box projection. Curvature uses signed dihedral
angles between welded geometric edges. Object-space distance controls the
falloff from edges and their endpoints, including across duplicated UV seams.
AO stores cosine-weighted visibility from directional depth maps. Mesh
occlusion masks use one minus visibility.

Mesh map imports are linear 8-bit PNG or JPEG at the document extent. Normal
RGB encodes the object-space vector in the unit interval. Curvature uses red
for convex edges and green for concave edges. AO uses red for visibility, and
ID uses RGB for part identity. The Box projection always uses the baked
geometric normal and tangent frame. Imported normals can drive mesh masks.

The evidence strip shows Position, Normal, Curvature, AO, and ID from left
to right. The preview uses the same stepped mesh with a synthetic brick
texture projected in object space.

## Painting on the model

Add or select a Paint layer, then choose Brush or Eraser in the Mix viewport
and drag across the mesh. Paint flows across visible UV seams. Occluded surfaces
stay untouched, and the brush applies less paint at grazing angles. Toggle
**Fade at grazing angles** in the tool options to change this behavior. Use
`[` and `]` or drag horizontally with the right mouse button to resize the brush.
Drag with the middle mouse button to orbit while a paint tool is active.

To paint a mask, open the target layer's mask and select a Paint component.
The 3D preview shows the resulting material as you paint. Fill applies to the
UV island under the cursor. In a mask, click to reveal the island or Alt-click
to hide it. Switch to **UV view** to check the islands or paint with the usual
2D brush and eraser.

Undo or redo each stroke or fill as one edit. Projects save the brush samples
and camera or the filled island ID. The mesh supplies the data needed to replay
the edit at the evaluation resolution. Replacing the model with different
geometry hides the projected edits until their original mesh is restored.
