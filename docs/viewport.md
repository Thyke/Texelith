# Material and Mix viewport

Use the 2D, 3D and Split control to switch between a flat texture, a lit model
and both views side by side. In Split, the right pane takes the 3D camera
gestures.

| Input in the 3D pane | Action |
| --- | --- |
| Alt + left drag | Orbit. Horizontal motion changes yaw and vertical motion changes pitch. |
| Alt + right drag | Dolly toward or away from the surface. |
| Mouse wheel | Dolly toward or away from the surface. |
| Middle drag | Pan the view and its pivot together. |
| F | Frame the preview shape. |

Plane previews sit flat as ground. New Plane views and **F** look down from
35° and fit the whole plane to about 70% of the viewport width when space
allows. Other shapes use a three-quarter view. Changing the preview shape
reframes it. Opening a saved project restores its camera.
If a saved camera shows the ground plane edge-on, press **F** to reframe it.

Orbit and dolly pick the visible surface when the gesture begins, including
relief from geometry displacement. A click or scroll over the background keeps
the last pivot. A horizontal drag across the 3D pane makes one full turn.
Plain left and right gestures are available to the tools. With
the projected Fill tool in Mix, click to reveal a mask island and Shift-click
to hide it.

The view mode menu starts with PBR in 3D. Use the individual channel entries to
inspect material maps. Layer mask shows the selected layer's coverage after
blending. Active mask shows the mask open for editing. Edge and Curvature
appear when the document can supply them.

The environment menu offers seven procedural lighting presets. A local HDRI
can also be loaded through the same menu. The gear opens three tabs: **Setup**,
**Display** and **Performance**. Display holds background, field of view,
light, anti-aliasing, displacement and grid controls. The grid follows the
surface UVs. The 3D view uses the current environment as a blurred background
by default. Display also offers gradient and flat backgrounds.

Setup chooses the model: Plane, Sphere, Cube or a custom model, with **Import
model…** for a new one. **Plane size** sets the plane's edge from 0.5 to 10
metres, 2 m by default. Materials keep their real-world size, so a larger plane
repeats them: at 4 m a material made for 2 m appears twice across. **Double
sided** draws the back of the surface too, so a plane stays visible from below.
Setup also shows the working resolution. That resolution is chosen when a mix
is created and cannot be changed later yet. Plane size and Double sided are
saved with the project; older projects open with a 2 m single-sided plane.

New documents start with Medium displacement and a strength of 0.075 scene
units. An empty Mix shows a neutral checkerboard plane. With displacement off,
tileable materials can use parallax occlusion mapping for relief. Saved
projects keep their existing displacement settings.

In the Performance tab, select Full, 75% or 50% viewport resolution.
While-moving reductions can temporarily cap rendering at 50% or turn off
geometry displacement. Both reductions start off. Display and performance
preferences such as field of view, grid and resolution are shared app
settings. Light intensity and displacement remain in the document's saved view.

## Painting

Select a paint layer or paint mask and activate the Brush tool (**B**). The
brush controls dock at the left of the viewport. Paint directly in 2D or the
model's UV view, or paint through the camera in a model's 3D view. A projected
stroke follows the visible mesh surface. **Facing** reduces the stroke's weight
on surfaces at an oblique angle to the camera.

- **Presets** include soft and hard round brushes, geometric shapes and
  procedural textured stamps. Open **Custom presets** to save or manage your
  own brushes.
- **Settings** controls the size, angle and spacing between dabs as a
  percentage of brush diameter. Flow sets the strength of each dab. Overlap
  builds up to the stroke's opacity cap. Lift and start another stroke to
  build over the previous one.
- **Shape** controls the hard inner area and the falloff outside it. Center
  Curve shapes the edge of the hard area and Base Curve shapes the outer tail.
  The graph shows the cross-section from the center to the edge.
- **Jitter** varies size, angle and flow per dab. The same saved stroke replays
  with the same variation.
- **Set values** enables individual paint-layer channels. For Height, **Set**
  blends toward an absolute height. **Raise** and **Lower** add or subtract the
  entered amount in height units, weighted by the stroke. Try the default
  amount of 0.08, then orbit to a shallow angle in 3D to see the relief. Paint
  masks use the same brush controls to reveal or hide a layer.

Open an albedo or tint swatch to edit its color with the saturation/value
square, hue strip, RGB, HSV or hex fields. Live Preview applies edits to the
swatch as you work. Turn it off to preview the color in the dialog until you
choose Apply. With the eyedropper active, click the material to sample the
final albedo at that texture location. In 3D, the eyedropper uses the source
mesh and the displayed camera, the same geometry used for projected paint.
