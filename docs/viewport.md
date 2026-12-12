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

Orbit and dolly pick the visible surface when the gesture begins, including
relief from geometry displacement. A click or scroll over the background keeps
the last pivot. Plain left and right gestures are available to the tools. With
the projected Fill tool in Mix, click to reveal a mask island and Shift-click
to hide it.

The view mode menu starts with PBR in 3D. Use the individual channel entries to
inspect material maps. Layer mask shows the selected layer's coverage after
blending. Active mask shows the mask open for editing. Edge and Curvature
appear when the document can supply them.

The environment menu offers seven procedural lighting presets. A local HDRI
can also be loaded through the same menu. Open the gear for background, field
of view, light, anti-aliasing, displacement and grid controls. The grid follows
the surface UVs.

New documents start with Medium displacement and a strength of 0.075 scene
units. An empty Mix shows a neutral checkerboard plane. With displacement off,
tileable materials can use parallax occlusion mapping for relief. Saved
projects keep their existing displacement settings.

In Display → Performance, select Full, 75% or 50% viewport resolution.
While-moving reductions can temporarily cap rendering at 50% or turn off
geometry displacement. Both reductions start off. Display and performance
preferences such as field of view, grid and resolution are shared app
settings. Light intensity and displacement remain in the document's saved view.
