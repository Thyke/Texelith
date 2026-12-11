# Texturing an existing model

Open the model’s albedo PNG or JPEG and choose **Texture for a model (UV)**. Load the OBJ, glTF, GLB or FBX in the 3D preview. Texelith reads UV set 0. If you load the mesh first, the image choice highlights UV mode. If a tileable material is already open, the mesh-load hint lets you switch in one click.

Skeletal meshes load in their bind pose. Texelith uses the base geometry and ignores skin weights, morph targets and animation. Mesh parts in the imported scene share one preview model and UV space.

In **Tile**, choose **Texture for a model (UV)** to keep each albedo texel at its original coordinates. The preview uses 1× tiling and disables random tile rotation and parallax. Export keeps the source width and height, including rectangular atlases. Height, normal, roughness and AO use the usual derivation. Filters that sample neighboring pixels keep their existing boundary settings, so leave padding around UV islands. Albedo exports RGB color. Texelith treats opacity as a separate channel.

Choose **Tileable surface** for a photo you want to repeat across a larger surface. **Make seamless (for tiling surfaces)** blends the texture across its edges. Use the 2× or 3× preview to inspect the repeat. You can switch between the two intents in **Tile** and undo the switch.
