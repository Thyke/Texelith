# Texturing an existing model

Open the model’s albedo PNG or JPEG and choose **Texture for a model (UV)**. Load the OBJ, glTF, GLB or FBX in the 3D preview. Texelith reads UV set 0. If you load the mesh first, the image choice highlights UV mode. If a tileable material is already open, the mesh-load hint lets you switch in one click.

For a layered project on the mesh, switch to **Mix** and choose **Import model…** from **Preview** at the bottom of the viewport, or from the **Setup** tab behind the viewport gear. Use the same menu to preview the stack on a plane, sphere, cube or cylinder while keeping the model and its mesh maps in the document. Choose the model by name to return to it. **Mesh maps** shows bake progress and map status. Select a material layer to switch its projection between **UV** and **Triplanar**; see [Triplanar projection](model-document.md#triplanar-projection).

Skeletal meshes load in their bind pose. Texelith uses the base geometry and ignores skin weights, morph targets and animation. Mesh parts in the imported scene share one preview model and UV space.

In **Tile**, choose **Texture for a model (UV)** to keep each albedo texel at its original coordinates. The preview uses 1× tiling and disables random tile rotation and parallax. Height, normal, roughness and AO use the usual derivation. Filters that sample neighboring pixels keep their existing boundary settings, so leave padding around UV islands. An atlas layer's opacity controls how that layer blends into the material.

## Layers

Use the icons above the layer list to add a material, atlas or decal, smart material, solid, liquid, noise, paint layer, or empty group. The overflow contains the same actions as text entries. The controls below the list add a mask, group the selection, or delete the selected layer.

On a material above the Base, **Height blend** compares the material’s height with the stack beneath it. Switch on **Invert** to cover from above. **Blend radius** widens the comparison’s transition. **Blur underlying** filters the incoming height for that comparison, in document pixels. Open **Height frequency** to adjust the large-scale and fine contributions of the layer’s own height. Open **Channels** to toggle each channel with its eye or expand its adjustments.

In a layer’s mask, use **Pattern** to add stripes, checks, bricks or tiles, dots, or hexagons. **Texture map** can read a custom image, an earlier layer, an imported or baked library material, or the base layer. **Normalize** stretches the sampled values to the full interval before **Invert** and the **Range** limits.

## Export textures

Click **Export** in the top bar and choose a preset and output folder. **Advanced** offers a resolution independent of the working preview, up to 4096 pixels per axis. UV textures default to source size. When you resize, set the longest edge and Texelith calculates the other edge from the original aspect, rounded to the nearest pixel. Export uses the UV document's compiled material with seamless processing disabled.

In **Channel packing**, select a file and choose Gray, RGB or RGBA where the format supports it. Assign a map or constant to each channel. The document's Painted Mask is available when present. Use Linear for numeric data and sRGB for albedo color. Choose OpenGL or DirectX for normal orientation. PNG and TIFF support 8-bit and 16-bit integers. TIFF and linear EXR support 32-bit floats. TGA uses 8 bits per channel. EXR displacement has its own single-channel option.

Each file inherits the set naming template or uses its own file template. Use `{name}`, `{map}`, `{preset}` and `{index}`. Texelith adds the extension. Preset JSON stores per-file overrides as `map|template` in the output's `name` field. Use **Copy preset JSON** and **Paste preset JSON** to share one versioned preset. The export's `assignment.json` records the transfer and channel assignments, including for TGA and TIFF.

Choose **Tileable surface** for a photo you want to repeat across a larger surface. **Make seamless (for tiling surfaces)** blends the texture across its edges. Use the 2× or 3× preview to inspect the repeat. You can switch between the two intents in **Tile** and undo the switch.
