# Model previews and mesh maps in Mix

## Texturing a model in Mix

1. Open **Mix** and select **Import model…** from **Preview**, or drop an
   OBJ, glTF, GLB or FBX file with UV0 into the window. Binding a model keeps existing
   layers and adopts the mesh’s UV space. **Mesh maps** shows the bake status.
2. Click or drag a material from the library to lay down a base. Select a material
   layer to choose **UV** for the existing UV layout or **Triplanar** for
   object-space projection (see [Triplanar projection](#triplanar-projection)).
3. Add a smart material such as **Edge wear**, or add a mask and choose a
   mesh component from **+ Component**. Choose **2D** or click the UV inset to
   inspect the texture and wireframe. Select a Paint layer to edit the texture,
   or click **Export** to write the active Mix document’s maps.

## Triplanar projection

Triplanar projects a material onto the model along its three object axes
instead of through the UV layout. Use it when the UVs stretch, pinch at the
poles of a sphere, or split a surface into islands whose seams show. The
**Placement** section of a triplanar layer has:

- **Scale**: repeats of the material per model size along each axis.
- **Rotation X / Y / Z**: turns the projection axes around the model.
- **Blend sharpness**: how sharply the three projections meet. At 1 each
  pixel takes the axis its surface faces most, which gives hard box seams.
  Lower values blend the axes by surface angle; the weight of each axis is
  the matching component of the surface normal raised to the power
  1 / (1 − sharpness), normalised so the three weights add up to one.

Colour, height, roughness and the other scalar channels blend with the same
weights. Normal maps are not averaged: each axis turns its sample into a slope
along that projection's own axes, the weighted slopes are added and the result
is expressed in the mesh's tangent frame, so a flat normal map stays flat at
every sharpness. Projects saved with the earlier Box projection open
unchanged; at full sharpness the result is the same as before.

Use **Import model…** again to replace the model and bake against its geometry.
Imported mesh maps are cleared when the geometry changes. **Rebake** opens the AO
and padding controls, and **Mesh maps** provides the per-map import action.
**Import baked maps…** brings in a whole folder from an external baker and
assigns the maps by name; see [Bake import and auto-export](bake-import.md).
Choosing a primitive in **Preview** keeps the model bound so you can choose it
again by name. The texture still evaluates in the model’s UV space.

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
object-space proportions in triplanar projection. Curvature uses signed dihedral
angles between welded geometric edges. Object-space distance controls the
falloff from edges and their endpoints, including across duplicated UV seams.
AO stores cosine-weighted visibility from directional depth maps. Mesh
occlusion masks use one minus visibility.

Mesh map imports are linear 8-bit PNG or JPEG at the document extent. Normal
RGB encodes the object-space vector in the unit interval. Curvature uses red
for convex edges and green for concave edges. AO uses red for visibility, and
ID uses RGB for part identity. Triplanar projection always uses the baked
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
Drag with Alt + left mouse button to orbit, or drag with the middle mouse
button to pan while a paint tool is active. See [viewport controls](viewport.md).

To paint a mask, open the target layer's mask and select a Paint component.
The 3D preview shows the resulting material as you paint. Fill applies to the
UV island under the cursor. In a mask, click to reveal the island or Shift-click
to hide it. Switch to **2D** to check the islands or paint with the usual
2D brush and eraser.

Undo or redo each stroke or fill as one edit. Projects save the brush samples
and camera or the filled island ID. The mesh supplies the data needed to replay
the edit at the evaluation resolution. Replacing the model with different
geometry hides the projected edits until their original mesh is restored.
