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
While the camera moves, you can cap rendering at 50% or pause geometry
displacement and shadows. Each option starts off. Display and performance
preferences such as field of view, grid and resolution are shared app
settings. Light intensity and displacement remain in the document's saved view.

## Shadows

**Display → Shadow resolution** offers **Off**, **1K**, **2K** (default) and
**4K**. Higher resolutions resolve smaller relief details. Use **Shadow
softness** to widen the filtered edge. **Shadow strength** controls how much
direct light the shadow blocks, from 0 to 1 (0.85 by default). Environment
lighting and reflections continue to light shaded surfaces. With geometry displacement active,
raised material details can shade the lower parts of the same surface. Models
and solid preview shapes also cast onto the ground beneath them. The Plane
preview receives its own relief shadows.

**Light rotation** turns the light and its shadows together. An imported
HDRI with a distinct bright region supplies the shadow direction. You can
pause shadows during navigation and turntable playback in **Performance**.
The 2D view and exported maps are unaffected. If the device cannot support
the requested depth map, the viewport renders without shadows.

## Tonemapping and exposure

**Display → Tonemapping** chooses how the lit 3D view and the environment
sky turn light into screen colours. Exported maps, the 2D view and the
single-channel views are never tonemapped.

- **Standard** is the default and keeps frames exactly as before.
- **ACES Filmic** is the common fitted ACES curve. Highlights roll off more
  gently and bright saturated colours drift towards white. A fixed one-stop
  gain keeps mid grey about where Standard puts it, so switching curves
  changes how highlights and colours behave rather than overall brightness.
- **Neutral** is a filmic curve that maps the brightest channel and scales
  the other two by the same ratio, so every colour keeps its hue; near white
  it eases towards grey of the same value.

**Exposure** (−4 to +4 EV, 0 by default) multiplies the light reaching the
curve by two per stop, for the material and the sky alike. The legacy
**Exposure** in the View settings window still brightens the material only.
Both settings are app preferences and apply to both sides of an A/B compare.

## Validating albedo

In the Material module, **Validate** (next to the seam heatmap) marks albedo
outside the recommended PBR range on the 2D albedo view and on the lit 3D
view:

- **Blue**: a non-metal darker than 30/255.
- **Red**: a non-metal brighter than 240/255.
- **Orange**: a metal (metallic above 0.5) darker than 180/255.

Brightness is the sRGB value of the albedo's luminance. Real non-metal surfaces
sit between charcoal and fresh snow, and metals reflect most light, so values
outside these limits usually mean shadows or highlights baked into the photo.
A legend in the corner gives the share of albedo pixels in each class,
counted at display resolution. Validation changes only the view; exported maps
are untouched.

## White balance

A photo taken under warm or cool light carries that colour cast into every
map. In the Material module's **Generate** step, select **Albedo**: **White
balance** in Albedo Properties shows the current per-channel gain as a swatch
and R/G/B values. Choose **Pick neutral**, then click a pixel on the 2D view
that should be neutral grey, such as mortar, concrete or a grey card. Each
channel of the photo is scaled so that pixel turns grey at its original
luminance. The correction is applied to the photo before any map is generated,
so albedo, height, roughness and metallic all see the corrected colour. A pick
is one undo step; **Reset** returns the gain to one. Picks on an already
balanced photo refine the current gain. Very dark pixels, or ones that would
need more than a 20× gain in a channel, cannot be balanced. Projects without
a white balance open and render exactly as before.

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
