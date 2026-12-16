# Bake import bridge (model documents)
bake-import = Import baked maps…
bake-import-tip = Drop a folder or files from Blender, Marmoset, Substance or xNormal; maps are assigned by name.
bake-import-heading = Import baked maps
bake-import-hint = Files are matched to slots by name. Check each row, then import.
bake-import-pick-files = Choose files…
bake-import-pick-folder = Choose folder…
bake-import-scanning = Reading files…
bake-import-empty = No PNG, JPEG or TGA files found.
bake-import-file = File
bake-import-map = Detected
bake-import-slot = Slot
bake-import-convention = Convention
bake-import-resolution = Resolution
bake-import-skip = Skip
bake-import-no-slot = No slot on a model
bake-import-unknown = Not recognised
bake-import-guessed = { $name } (from pixels)
bake-import-resample = { $from } → { $to }, resampled
bake-import-resample-warning = { $count ->
    [one] 1 map differs
   *[other] { $count } maps differ
} from the document size ({ $size }) and will be resampled.
bake-import-apply = Import
bake-import-cancel = Cancel
bake-import-progress = Importing maps { $done }/{ $total }…
bake-import-done = { $count ->
    [one] Imported 1 map.
   *[other] Imported { $count } maps.
}
bake-import-resampled = { $count ->
    [one] Imported 1 map
   *[other] Imported { $count } maps
}; resampled to { $size }: { $name }.
bake-import-no-cache = No cache folder for converted maps. Set a library folder first.
bake-map-normal = Normal (tangent)
bake-map-world-normal = Normal (world)
bake-map-ao = Ambient occlusion
bake-map-curvature = Curvature
bake-map-position = Position
bake-map-thickness = Thickness
bake-map-id = Color ID
bake-map-height = Height
convention-opengl = OpenGL
convention-directx = DirectX

# Color ID mask component
color-id = Color ID
color-id-colour = Colour
color-id-pick = Pick from model
color-id-pick-tip = Click the model in 3D or the 2D UV view to take the ID colour under the cursor.
color-id-add = Add colour
color-id-add-tip = Pick another ID colour; it is added to this mask.
color-id-picking = Click the model to pick an ID colour. Esc cancels.
color-id-tolerance = Tolerance
color-id-no-map = Bake or import an ID map first.

# Auto-export and watched sources
auto-export = Auto-export
auto-export-tip = After each save, export again with this document's export settings into the folder of its last export. Files there are replaced; nothing else is overwritten.
auto-export-idle = Also after edits, when idle for
auto-export-seconds = { $seconds } s
auto-export-needs-export = Export once by hand to choose the folder and maps.
auto-export-folder = Writes to { $path }
auto-export-done-now = Auto-exported just now
auto-export-done-minutes = Auto-exported { $minutes } min ago
auto-export-running = Auto-exporting…
auto-export-failed = Auto-export failed: { $error }
watch-source = Watch source photo
watch-source-tip = Notice when the source photo changes on disk and offer to reload it.
watch-source-changed = The source photo changed on disk: { $name }
watch-source-reload = Reload
watch-source-ignore = Ignore
watch-source-save-first = Save the document first to reload its source.
watch-source-reloaded = Source reloaded: { $name }
