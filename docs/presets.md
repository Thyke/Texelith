# Mixer presets

The Mask presets menu saves the selected layer’s complete mask stack in
`<Library>/Mask presets/<name>.texelith-mask/`. The folder contains
`mask.json` and an `assets/` directory. Copy the entire folder to move the preset.

The version 1 manifest contains `version`, `mask` (the project MaskStack JSON),
and `assets` (project-style asset records with package-relative paths, decoded
hashes and image interpretations). Loading verifies the linked images and
replaces the destination mask in one undo step. Paint components retain their
strokes. From layer components are disabled and their targets cleared.

Custom brush presets live in `brushes-v1.json` in Texelith’s application settings
folder. They store radius in UV units, hardness, opacity, mode and, for paint
layers, channel toggles and values. Selecting a preset changes the active tool.
