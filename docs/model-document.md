# Model document and mesh maps

Model projects link a UV0 mesh and use one texture set. The decoded geometry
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
