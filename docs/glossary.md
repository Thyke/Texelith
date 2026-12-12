# Texelith glossary

| Term | Meaning |
| --- | --- |
| Layer | An editable contribution to the material. Layer order determines which layers are below it and which are above. |
| Base | The bottom material in a new Mix. An empty Mix previews a neutral grey plane until you add a material. The Base covers the surface wherever its channels contribute, so its blend controls, opacity and mask are hidden. Any saved mask and blend settings take effect again if the material moves above the Base. Older projects can have a separate **Base · Solid** or **Base · &lt;photo name&gt;** row. |
| Blend radius | The width of the transition between the incoming height and the selected material’s height. |
| Blur underlying | Softens the incoming height used to decide layer coverage. The height used to compose the final surface retains its original detail. |
| Height frequency | Adjusts large-scale shape and fine detail independently. Radius sets the size of the Gaussian split in document pixels. Gains of 1 preserve the layer’s original height. |
| Mask | The coverage of a layer. White reveals the layer, black hides it, and grey gives partial coverage. Use **+ Mask** to add one. |
| Component | An entry that supplies coverage to a mask, such as Edges, AO, a paint mask, or an image. Names ending in **(mesh)** use the imported model. |
| Pattern | A procedural mask component with stripes, checks, bricks or tiles, dots, or hexagons. |
| Texture map | A mask component sourced from a custom image, an earlier layer, a library material’s baked or imported map, or the document base. |
| Modifier | An entry that transforms the mask assembled above it, such as Levels, Invert, or Blur. |
| Group | A layer that contains a stack of layers. A group's opacity and mask apply to the combined contribution of its contents. |
| Smart material | A reusable layer group with its authored properties and masks. Add it from the Library to use or edit it in a document. |
| Library | The browser for reusable material sources, saved projects, and smart materials. |
| Preview | The viewport that shows the current material, a map, or an active diagnostic on the selected preview shape. |
| Material workspace | The workspace for generating, tiling, and painting a single material. |
| Mix workspace | The workspace for combining layers and masks over a base. The Model workspace uses the same layer workflow with an imported mesh. |
