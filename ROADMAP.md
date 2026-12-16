# Roadmap

## Completed

- Phase 0: workspace foundation, GPU compute, image I/O, commands and undo.
- Phase 1: material maps, seamless processing, 3D preview, export presets, projects and batch processing.
- Phase 1.5: interface and workflow improvements.
- Phase 2: paint tools include layers with multi-channel strokes, an eraser, blend modes, and clone and heal across maps; decals.
- Phase 2.5: interface redesign (design system, custom title bar, workspace modes, viewport controls, shortcuts).
- Phase 3: material layers with height blending, smart masks, mask stacks, painted masks, groups and clipping, and layer placement.
- Mix (0.2.0): the Mix module with a material library and smart materials, per-channel blend modes, texturing imported models (OBJ, glTF, GLB, FBX), painting directly in 3D, displacement, a start screen, and a 3D viewport with orbit, dolly, pan and framing.
- Pack & optimize (0.3.0): channel packing for Unreal, Unity and Godot, DDS and KTX2 output with a GPU memory estimate; white balance, PBR validation, triplanar projection and viewport tonemapping.
- Daily loop (0.4.0): one-click masked layers, generator presets, adjust layers, a Quick ground template, world-scale presets, brush presets; Pack channel invert, unpack, edge padding and import checklists; autosave and crash recovery.
- Pipeline (0.5.0): trim sheets and non-square mixes, real-time viewport shadows, BC1/BC3/BC7/ASTC in Pack, baked map import with Color ID masks, auto-export, and the `texelith-cli` command-line tool.

## Planned

- Normal editing.
- AI-assisted layers.

## Later ideas

The product specification also describes AI material estimation, de-lighting, upscaling and masking; CLI and MCP automation; normal editing, stencil decals and symmetry painting. These are ideas for future work, not a release schedule.
