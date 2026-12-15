# Mix: the daily loop

The most common Mix workflow is a loop: add a material, give it a black
mask, put a generator in the mask (edge wear, dirt, rust…), tweak, repeat.
Texelith makes each turn of that loop one click and one undo step.

## Masked layers

A masked layer arrives with a black mask that already holds a generator, and
its mask stack opens so you can tweak it straight away.

- **Masked layer** in the layer tool strip: pick a generator, then where the
  material comes from (a solid, the library, a photo, a PBR set, noise or an
  Adjust layer).
- **Add masked** in a library tile's right-click menu, with the generator to
  use.
- **Alt + drag** a library tile onto the stack or the viewport: the material
  gets the last generator you used (Edge wear at first).

While a masked add waits for its material (a file dialog, a library pick or a
project bake), a note above the layer list says which generator the next
layer gets; **Cancel** drops it. Adding without any of these keeps the usual
behaviour.

The mask alone decides where a masked layer shows, so its height blend starts
off. A masked solid colours the surface and keeps the relief below it: its
height, normal and AO channels start off. A procedural fill is named after its
generator; photos and sets keep their file names.

The mask panel's **+ Generator** menu adds a generator to an existing mask,
multiplied into what is there, in one undo step; in an empty mask it becomes
the whole stack.

## Generator presets

| Preset | What it finds |
| --- | --- |
| Edge wear | Convex edges (curvature), broken up by fine noise |
| Dirt in cavities | Occluded areas and grooves (AO and cavities) |
| Dust on top | High, upward-facing surfaces, with fine breakup |
| Rust patches | Distorted noise patches that start at edges and corners |
| Leaks and streaks | Vertical drips from edges downward |
| Wet and puddles | Low ground (height) in broad, low-frequency patches |
| Moss in crevices | Cracks and sheltered ledges, in organic clumps |
| Snow on top | Surfaces that face up, gathered on high ground |

Leaks and streaks use Texelith's own formula: value noise stretched along the
vertical (a Projection with a Y scale of 1/8), bent by a little Perlin
distortion, faded from the top by a position gradient and seeded at edges.

Each preset is an ordinary mask stack over the existing components. Its
controls come first:

- **Amount** – how much of the surface it covers.
- **Sharpness** – how hard its edges are.
- **Scale** – the size of its noise features (see World scale).

The items underneath stay editable. Amount and Sharpness change only the
preset's final Levels, and Scale only the noise periods, so your own edits to
the other items survive. **Change…** swaps the preset and keeps Amount and
Sharpness. Every slider commits once, when you let go, as one undo step.

Presets work on any layer that takes a mask, in plane and model documents.
On a model, edges, upward faces and vertical fades come from the baked mesh
maps (curvature, normal, position); dirt and moss also add the baked AO.
Grooves and cavities always come from the material's height, which a convex
model's baked maps do not have. The **Normalize** modifier, new with the
presets, stretches the field above it to the full black-to-white range so a
preset reads the same on a shallow photo height as on a deep one.

## World scale

Generator presets, the built-in smart materials and Quick ground keep their
noise the same size in metres on any surface:

- On the Plane, one texture tile is always 2 m: a larger plane repeats the
  material (see the viewport's plane size), so feature sizes do not change
  with it.
- On a model, the tile size comes from the texel density: the square root of
  the mesh's surface area over its UV area.

A world-scale mask records the tile size its integer noise periods were
resolved for. Inserting a smart material onto another surface recalibrates
those periods. **Scale** on the mask is the per-layer override: 2 makes every
feature twice as large. The panel shows the tile size it uses.

On a model, **World noise (mesh)** in the mask's **+ Component** menu is noise
over the model's baked object-space position instead of its UVs, so it runs
across UV seams and islands without a break; its Scale counts cycles across
the model's bounding box. Rust patches use it on models.

Projects and smart materials saved before world scale have no record and keep
their UV-relative noise exactly; they load and evaluate as before. Masks you
build by hand also stay UV-relative.

## Adjust layers

**Adjust layer** (tool strip, or **+ Layer → Material**) changes only the
channels you tick, over everything below:

- **Colour** – tint, brightness, contrast, saturation and hue of the colour
  below.
- **Roughness** – **Set** to a value, **Multiply** by a value, or **Offset**
  up or down.
- **Height** – **Offset** up or down, or **Scale** the relief about mid-grey.

The other channels pass through unchanged, bit for bit. An Adjust layer takes
a mask like any material layer, so a masked add can make one (for example,
lower roughness only where Wet and puddles puts water).

Under the hood it is a full-coverage solid layer with only the chosen
channels enabled, using the per-channel blend modes for roughness and height
offset. Colour and height scale read the stack below through the layer's
channel adjustments. The solid and channel settings stay editable below the
Adjust controls.

## Quick ground

**Library → Templates → Quick ground** builds a ground from two or three
materials: library PBR sets, built-in solids or noise. The first covers the
ground; the others blend into it by height (softness 0.2) in clear patches
over about half the ground. **Puddles** adds still water in the lowest areas
only (the Wet and puddles preset at Amount 0.28), and **Dirt** adds a light
dusting in the grooves (the Dirt in cavities preset at Amount 0.3, 60 %
opacity), so both materials stay readable. The result is one group named
Quick ground, added in one undo step, and everything in it stays editable.
Each layer is named by its source or role: the materials' names, then Dirt
and Puddles.

Library sets are read once on the background worker to identify their images,
then inserted like a smart material. PBR sets with an opacity map (atlases)
and saved projects are not offered.

## Brush presets and pen pressure

The brush preset grid adds six textured stamps: Noise, Chalk, Splatter,
Scratches, Stipple and Rough edge. They are the existing procedural shapes
with tuned spacing, flow and jitter, so they work on paint layers, mask paint
and model painting alike.

Once a pen or tablet reports pressure (egui touch events with a force), the
brush settings show **Pen pressure** with **Size** and **Opacity**. Size
scales each dab's radius and Opacity its strength; both can be on. Without a
pressure-reporting device the toggles stay hidden and strokes use full
pressure. Strokes saved before keep their exact digest.
