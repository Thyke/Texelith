# Changelog

Changes are recorded using the [Keep a Changelog](https://keepachangelog.com/en/1.1.0/) format.

## [Unreleased]

## [0.5.0] - 2026-12-16

### Added

- Trim sheets: Mix documents can be 2:1, 4:1 or 8:1 (wide or tall), and a Trim sheet template builds material strips with bevel, chamfer or groove transitions, strip guides in 2D and 3D, and an optional `trim-layout.json` next to the export.
- Real-time shadows in the 3D view: displaced surfaces shadow themselves and models cast a soft contact shadow, with shadow resolution, softness and strength in Display settings.
- Pack & optimize writes BC1, BC3, BC7 and ASTC (4×4, 6×6, 8×8) in DDS and KTX2 with mipmaps and sRGB variants, and reads compressed TIFF and multi-channel EXR sources.
- Import baked maps for model documents: files from external bakers are matched by name (normal, ambient occlusion, curvature, position, thickness, ID), with a confirm list, DirectX/OpenGL detection and resampling.
- A Color ID mask component that selects parts of a model by their ID colour.
- Auto-export after each save with the document's last export settings, and an offer to reload when a Material document's source photo changes on disk.
- `texelith-cli`, a command-line tool next to the app: `material` turns photos into PBR sets, `export` exports projects and `pack` runs Pack & optimize, with JSON output and exit codes.

### Changed

- Starting Texelith from the Start menu, a shortcut or Explorer no longer opens an empty console window behind the app on Windows.
- A non-square Mix shows on a matching rectangular plane in 3D, and painting and drops follow it.
- The README gallery shows the current interface: three modules, generator presets, Pack, trim sheets and shadows.

## [0.4.0] - 2026-12-15

### Added

- One-click masked layers in Mix: add a material, solid or PBR set with an empty mask and a generator already inside it, opened in the mask view.
- Eight generator presets for masks: Edge wear, Dirt in cavities, Dust on top, Rust patches, Leaks, Wet / puddles, Moss in crevices and Snow on top, each with a few simple sliders over a fully editable mask stack. They work on planes and models.
- Adjust layers that change only the roughness, height or colour (tint, hue, saturation, brightness, contrast) of the stack below.
- A Quick ground template: pick two or three materials and get a height-blended group with dirt and puddles, named by role.
- World scale for generator presets and smart materials, so they keep the same physical size on models of different sizes. Masks you build by hand keep their UV scale.
- New brush presets and a pen pressure toggle for size and opacity.
- Pack & optimize: invert any output channel, unpack ORM or Mask map files back into separate maps, edge padding before mipmaps, Godot Terrain3D and Separate maps presets, and an engine import checklist that can be saved as `IMPORT.txt` next to each exported set.
- Autosave and crash recovery: recovery copies of unsaved Material and Mix documents every few minutes (File menu), and a "Recover unsaved work?" prompt after a crash. Your own project files are never overwritten.

### Changed

- Pack & optimize warns about colour space only when a data map is marked sRGB. Linear data in 8-bit PNG, TGA or TIFF is covered by the import checklist instead.

## [0.3.0] - 2026-12-15

### Added

- Pack & optimize, a third module for texture sets you already have: files are grouped into sets by name, with warnings for missing maps, mixed resolutions, gloss maps, unknown normal conventions and duplicates.
- Engine targets for Pack & optimize: Unreal (ORM), Unity URP/HDRP (Mask map), Unity Built-in (Metallic/Smoothness), Godot and custom channel layouts, with normal Y flip, gloss to roughness, resizing, file naming templates and saved profiles.
- PNG, TGA, TIFF, EXR, DDS (RGBA8, BC4, BC5, with mipmaps) and KTX2 output, a channel-by-channel preview, a compressed versus original comparison and a GPU memory estimate per map, per set and in total.
- A white-balance eyedropper in the Material module: pick a pixel that should be neutral and every generated map uses the corrected colour.
- A Validate overlay that marks albedo pixels outside the recommended PBR range in 2D and 3D, with the share of pixels out of range.
- Triplanar projection for material layers on models, with scale, rotation and blend sharpness.
- Viewport tonemapping (Standard, ACES Filmic, Neutral) and exposure. They change only the preview, not exported maps.

### Changed

- The start screen and title bar show three modules: Material, Mix and Pack.
- Large source files were split into smaller modules. Behaviour and project files are unchanged.

## [0.2.0] - 2026-12-14

### Added

- Mix workspace for combining materials in a layer stack over a base, with a library of saved materials, built-in smart materials and an “Update from project” action for linked layers.
- A start screen and a New Mix dialog, plus a Setup tab for the preview model, plane size and double-sided preview.
- Decal layers for placing PNG and JPEG images on materials, with 2D transform controls, tile-edge wrapping, optional roughness, metallic and height values under the image, and image replacement.
- Material layers from a photo, a PBR texture set or a solid colour, blended over the stack by height with offset, softness, Wrap and Preserve details controls.
- Noise, Liquid and Atlas layers. Atlas layers cut out PBR detail with opacity, region picking and freeform placement.
- Smart masks computed from the material below (edges, cavities, ambient occlusion, height or noise), and a full mask stack with painted masks, masks from an image or another layer’s channel, Gradient Remap, Distort, Position Gradient, Normal direction, Projection and mask presets.
- Groups with opacity and masks, clipping to the layer below, smart material packages saved from a group, and Flatten for a group or the whole mix.
- Layer placement controls for tiling, offset, rotation, scale and freeform positioning, plus per-channel layer controls and colour tags.
- Per-channel blend modes for colour, height, roughness and metallic, and normal, including Invert and Blur underlying.
- Texturing models: import OBJ, glTF, GLB and FBX (including skinned and animated meshes, loaded in bind pose), UV texture mode that keeps each texel at its UV coordinates, mesh map baking, and Box or UV projection for material layers.
- 3D painting on models, with projected brush strokes for paint layers and paint masks.
- Real displacement in the 3D view, with subdivided preview meshes displaced by the height map.
- A new 3D viewport: pivot navigation with free orbit, view modes, environments with a blurred background, display and performance settings, double-sided preview, and the F key to frame the model or plane.
- More painting controls: displacement raise, lower and set, brush presets and shapes, spacing, flow, angle, jitter, falloff curves, and a colour picker with an eyedropper.
- A library right-click menu to show in the file manager, rename, delete (Windows Recycle Bin) and hide items, and support for Megascans-style PBR set file names, including EXR displacement maps.
- Export audit: per-map channel packing, bit depth, colour space and naming templates.
- A 3D view mesh menu with “Load model…” and drag-and-drop for models and HDR and EXR environments.

### Changed

- Texelith now has two modules, Material and Mix. Model projects open in Mix, and the former Model workspace is part of Mix.
- Projects are saved with the `.texelith` extension. Files with the older `.texelith.json` extension still open.
- The first layer in a Mix is its base, and a Mix uses a single Blend section.
- The interface has progressive disclosure for panels, a simpler Export view, layer rename and duplicate, and a larger default UI scale.
- Layer numbering is per kind: Paint 1, Decal 1 and Material 1.
- Smart mask curvature and ambient occlusion follow surface features instead of photo micro-noise.
- GPU memory limits now scale with the adapter, so 4K material layers and many photos evaluate.

### Fixed

- Height blending no longer shows a cliff at the transition, and displacement no longer spikes at plane edges.
- Importing Megascans PBR sets with EXR displacement no longer fails with an unsupported format error.
- Dropping a model or environment file no longer reports it as unavailable.

## [0.1.0] - 2026-12-08

### Added

- Material map generation and seamless tools with a seam heatmap.
- 3D material preview with sky, HDRI and preview meshes.
- Engine export presets, including Unreal DDS BC5 normals.
- Project files and batch processing.
- Paint layers with multi-channel strokes for color, roughness, metallic and height, plus opacity, visibility and layer ordering. Blend modes include Normal, Multiply, Screen, Overlay and Add.
- Eraser strokes on paint layers.
- Clone and Heal across material maps, with an aligned source option and frequency separation for healing.

### Changed

- Redesigned the interface with Inter typography, a custom title bar, Generate / Tile / Paint / Export workspace modes, a contextual tool-options bar and floating viewport controls.
- Added keyboard shortcuts for paint tools, brush size and hardness, and hiding the interface.
- Reduced preview startup time on the reference GPU to about 0.2 seconds for the first 3D frame and about 1.9 seconds for the first 2D image from a 2048 × 2048 import.
