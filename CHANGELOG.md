# Changelog

Changes are recorded using the [Keep a Changelog](https://keepachangelog.com/en/1.1.0/) format.

## [Unreleased]

### Added

- Decal layers for placing PNG and JPEG images on materials, with 2D transform controls, tile-edge wrapping, optional roughness, metallic and height values under the image, and image replacement.
- Material layers generated from a second photo and blended over the layer stack by height, with offset, softness and fill-from-below or cover-from-above controls.
- Smart masks for material and decal layers, computed from the material below using edges, cavities, ambient occlusion, height or noise, with invert, range, detail, breakup noise and mask view controls.
- A 3D view mesh menu with “Load model…” and drag-and-drop support for OBJ, glTF and GLB models and HDR and EXR environments.

### Changed

- Layer numbering is per kind: Paint 1, Decal 1 and Material 1.

### Fixed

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
