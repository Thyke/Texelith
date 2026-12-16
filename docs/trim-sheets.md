# Trim sheets

In Mix, choose **New mix** and set **Aspect** to 1:1, 2:1, 4:1, or 8:1. For a non-square aspect, choose Wide or Tall. Working resolution is the long side in pixels. The dialog shows the resulting dimensions before you create the canvas.

Open **Library → Templates → Trim sheet**. On an empty Mix, choose a canvas size and aspect. On an open Mix, the template fits its canvas. Pick **8 equal strips**, **4 / 8 / 16 mix**, or **Classic 1 / 2 / 4**. To specify your own layout, enter comma-separated pixel heights that sum to the canvas height, such as `64,128,320` on a 512 px tall canvas, or relative fractions such as `1/8,1/4,5/8`.

The template creates a group with one material layer and one empty mask per strip. Drop a solid, procedural material, material set, or saved project onto a 2D strip to fill it. Strip placement repeats horizontally, with the repeat size based on the strip height and source material aspect. The placement properties let you adjust horizontal scale and offset. **Show strip guides** toggles the boundaries and pixel labels.

Each internal boundary can use a bevel, chamfer, or groove. Width is measured inward from the boundary on each adjoining strip. Depth reduces height at the boundary, and the normal map follows the resulting relief. Enable **Edge wear** when creating a template to use the generator preset to vary the depth. The strip properties expose the transitions on each edge for later adjustments.

Export as usual to keep the map filenames. Select **Include trim-layout.json** to publish the authored layout alongside the maps. The sidecar lists one-based indices, layer IDs, and rectangles in document pixels and normalized UV coordinates. The origin is top-left for both coordinate systems. Use **Keep** for a direct pixel match to the exported maps.

The 2D view and the built-in 3D plane follow the canvas aspect. In 3D, the plane's long side is the plane size: a 4:1 canvas at 2 m is 2 m × 0.5 m, with its texels still square. The strip guides, the brush, and dropping onto a strip work on the 3D plane as they do in 2D.
