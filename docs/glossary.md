# Texelith glossary

| Term | Meaning |
| --- | --- |
| Layer | An editable contribution to the material. Layer order determines which layers are below it and which are above. |
| Base | The starting surface under the layer stack. The row is named **Base · Solid** or **Base · &lt;photo name&gt;** for those sources. |
| Mask | The coverage of a layer. White reveals the layer, black hides it, and grey gives partial coverage. Use **+ Mask** to add one. |
| Component | An entry that supplies coverage to a mask, such as Edges, AO, a paint mask, or an image. Names ending in **(mesh)** use the imported model. |
| Modifier | An entry that transforms the mask assembled above it, such as Levels, Invert, or Blur. |
| Group | A layer that contains a stack of layers. A group's opacity and mask apply to the combined contribution of its contents. |
| Smart material | A reusable layer group with its authored properties and masks. Add it from the Library to use or edit it in a document. |
| Library | The browser for reusable material sources, saved projects, and smart materials. |
| Preview | The viewport that shows the current material, a map, or an active diagnostic on the selected preview shape. |
| Material workspace | The workspace for generating, tiling, and painting a single material. |
| Mix workspace | The workspace for combining layers and masks over a base. The Model workspace uses the same layer workflow with an imported mesh. |
