param(
    [string]$InputDirectory = 'target/readme-inputs',
    [string]$CaptureDirectory = 'target-evidence/readme-gallery',
    [string]$Executable,
    [switch]$SkipCapture,
    [switch]$IncludeLegacyComposites
)
$ErrorActionPreference = 'Stop'
Set-Location (Split-Path $PSScriptRoot -Parent)
# Requires the repository Rust toolchain and Python with Pillow. No desktop capture tools.
$materials = [ordered]@{
    brick = 'red_brick_03_diff_2k.jpg'
    rock = 'rock_wall_08_diff_2k.jpg'
    wood = 'wood_planks_diff_2k.jpg'
    metal = 'rusty_metal_02_diff_2k.jpg'
}
if (-not $SkipCapture) {
    foreach ($file in $materials.Values) {
        if (-not (Test-Path -LiteralPath (Join-Path $InputDirectory $file))) {
            throw "Missing Poly Haven CC0 input: $file"
        }
    }
    if (-not $Executable) {
        cargo build -p texelith-ui-egui --locked --release --features harness
        if ($LASTEXITCODE -ne 0) { throw 'Snapshot build failed' }
        $Executable = Join-Path $(if ($env:CARGO_TARGET_DIR) { $env:CARGO_TARGET_DIR } else { 'target' }) 'release/texelith-ui-egui.exe'
    }
    # Sequential captures share the GPU. egui captures its own surface at scale 1.0.
    New-Item -ItemType Directory -Force -Path $CaptureDirectory | Out-Null
    # Start-Process joins arguments into one Windows command line; quote paths with spaces.
    $photo = @{}
    foreach ($entry in $materials.GetEnumerator()) {
        $photo[$entry.Key] = "`"$(Join-Path $InputDirectory $entry.Value)`""
    }
    $photos = "`"$(Resolve-Path -LiteralPath $InputDirectory)`""
    $sessions = [ordered]@{
        mix = @('--gallery-snapshots', $photo.brick, '--input', $photo.rock)
        pack = @('--gallery-pack', $photos)
        trim = @('--gallery-trim', $photos)
        brick = @('--readme-snapshots', '--input', $photo.brick)
    }
    if ($IncludeLegacyComposites) {
        foreach ($key in 'rock', 'wood', 'metal') {
            $sessions[$key] = @('--readme-snapshots', '--input', $photo[$key])
        }
    }
    foreach ($session in $sessions.GetEnumerator()) {
        $out = Join-Path $CaptureDirectory $session.Key
        New-Item -ItemType Directory -Force -Path $out | Out-Null
        $arguments = @('--ui-snapshot', "`"$out`"", '--scale', '1.0', '--report', "`"$out.json`"") + $session.Value
        $process = Start-Process -FilePath (Resolve-Path -LiteralPath $Executable) -ArgumentList $arguments `
            -WindowStyle Hidden -RedirectStandardError "$out.log" -PassThru -Wait
        if ($process.ExitCode -ne 0) { throw "Snapshot failed for $($session.Key); see $out.log" }
        $report = Get-Content -Raw -LiteralPath "$out.json" | ConvertFrom-Json
        if (-not $report.passed) { throw "Snapshot validation failed for $($session.Key)" }
    }
}
@'
import io
import os
import sys
from pathlib import Path
from PIL import Image, ImageDraw, ImageFont

captures = Path(sys.argv[1])
include_legacy = sys.argv[2] == 'True'
output = Path('docs/images')
output.mkdir(parents=True, exist_ok=True)
fonts = Path(os.environ.get('WINDIR', 'C:/Windows')) / 'Fonts'
regular = lambda size: ImageFont.truetype(str(fonts / 'segoeui.ttf'), size)
bold = lambda size: ImageFont.truetype(str(fonts / 'segoeuib.ttf'), size)
bg, panel, white, muted, amber = '#1b1c1e', '#232427', '#eeeeee', '#a3a5ab', '#e8973a'

# The 1x map and seam heatmap are centered. The 3x albedo preview is left-aligned.
# Keep all three crops below the top pills and above the bottom zoom controls.
centered_texture = (330, 160, 1170, 1000)
tiled_texture = (52, 160, 892, 1000)
preview_ball = (485, 238, 1035, 920)

def capture(material, state):
    # Material sessions include the dimensions in the capture name.
    name = (f'{state}-1.0.png' if material in {'mix', 'pack', 'trim'}
            else f'studio-{state}-1920x1080-1.0.png')
    path = captures / material / name
    with Image.open(path) as source:
        if source.size != (1920, 1080):
            raise ValueError(f'{path}: expected native 1920x1080, got {source.size}')
        return source.convert('RGB')

def canvas(title, subtitle, height=1080, width=1920):
    image = Image.new('RGB', (width, height), bg)
    draw = ImageDraw.Draw(image)
    draw.rectangle((32, 34, 37, 78), fill=amber)
    draw.text((54, 25), title, font=bold(34), fill=white)
    draw.text((54, 75), subtitle, font=regular(22), fill=muted)
    return image

gallery = {}

def save(image, name):
    # RGB PNG optimization only: no palette quantization, no UI text resampling.
    with io.BytesIO() as buffer:
        image.save(buffer, format='PNG', optimize=True, compress_level=9)
        gallery[name] = image.size, buffer.getvalue()

def write_gallery():
    for name, (_, png) in gallery.items():
        if len(png) > 900_000:
            raise ValueError(f'{name}.png: {len(png):,} bytes exceeds 900 KB')
    for name, ((width, height), png) in gallery.items():
        path = output / f'{name}.png'
        path.write_bytes(png)
        print(f'{path}: {width}x{height}, {len(png):,} bytes')

# The Mix gallery captures are used whole, at native size.
save(capture('mix', 'hero'), 'hero')
save(capture('mix', 'gallery-start'), 'start')
save(capture('mix', 'mix-model'), 'mix-model')
save(capture('pack', 'pack'), 'pack')
save(capture('trim', 'trim-sheet'), 'trim-sheet')
# The title bar's Export button and its Export panel, at their captured scale.
save(capture('brick', 'workspace-export').crop((1439, 0, 1912, 492)), 'export')

generators = canvas('Generator presets', 'Brick and rock / rounded cube')
draw = ImageDraw.Draw(generators)
for index, (state, label) in enumerate([
    ('edge-wear', 'Edge wear'), ('moss', 'Moss in crevices'),
    ('snow', 'Snow on top'), ('leaks', 'Leaks and streaks'),
]):
    x, y = 32 + (index % 2) * 940, 120 + (index // 2) * 468
    draw.rectangle((x, y, x + 915, y + 444), fill=panel)
    tile = capture('mix', f'generator-{state}').crop((240, 130, 1240, 970))
    generators.paste(tile.resize((500, 420), Image.Resampling.LANCZOS), (x + 404, y + 12))
    draw.text((x + 36, y + 201), label, font=bold(31), fill=white)
save(generators, 'generators')

if not include_legacy:
    write_gallery()
    sys.exit(0)

maps = canvas('Seven maps. One source photo.', 'Rock wall / generated in Texelith / individual map previews',
              height=790, width=1440)
draw = ImageDraw.Draw(maps)
for index, (state, label) in enumerate([
    ('Albedo', 'Albedo'), ('Height', 'Height'), ('Normal', 'Normal'), ('AO', 'Ambient occlusion'),
    ('Roughness', 'Roughness'), ('Metallic', 'Metallic'), ('Edge', 'Edge / curvature'),
]):
    x, y = 24 + (index % 4) * 352, 126 + (index // 4) * 326
    draw.rounded_rectangle((x, y, x + 336, y + 310), radius=10, fill=panel)
    # Only texture pixels are resized for the contact sheet; labels are drawn at native size.
    tile = capture('rock', state).crop(centered_texture)
    tile = tile.resize((260, 260), Image.Resampling.LANCZOS)
    maps.paste(tile, (x + 38, y + 12))
    draw.text((x + 24, y + 279), label, font=regular(20), fill=white)
draw.text((1104, 572), 'Rock is dielectric.\nIts metallic map stays black.', font=regular(21), fill=muted, spacing=8)
save(maps, 'maps')

materials = canvas('Four surfaces. The same light.', 'Preview ball / procedural sky / identical camera and exposure', 664)
draw = ImageDraw.Draw(materials)
for index, (key, label) in enumerate([
    ('brick', 'Red brick'), ('rock', 'Rock wall'), ('wood', 'Wood planks'), ('metal', 'Rusty metal'),
]):
    x = 24 + index * 472
    # Reduce only viewport pixels; all labels are drawn at native resolution.
    tile = capture(key, '3d').crop(preview_ball)
    tile = tile.resize((352, 436), Image.Resampling.LANCZOS)
    materials.paste(tile, (x + 52, 130))
    draw.text((x + 52, 600), label, font=bold(25), fill=white)
save(materials, 'materials')

seams = canvas('Make the repeat work.', 'Wood planks / actual albedo tiled 3 x 3 / default offset blend',
               height=963, width=1680)
draw = ImageDraw.Draw(seams)
for index, (state, label, note) in enumerate([
    ('before', 'BEFORE / original edges', 'Visible vertical joins'),
    ('after', 'AFTER / Make Seamless', 'Blended tile boundaries'),
]):
    x = 160 + index * 840
    draw.text((x, 129), label, font=bold(25), fill=amber if index else white)
    # Both are app-rendered captures. Keep the albedo unobscured and unadjusted.
    tile = capture('wood', f'tiled-{state}').crop(tiled_texture)
    tile = tile.resize((520, 520), Image.Resampling.LANCZOS)
    seams.paste(tile, (x, 177))
    draw.text((x, 716), note, font=regular(22), fill=white)
    inset = capture('wood', f'seams-{state}').crop(centered_texture)
    inset = inset.resize((112, 112), Image.Resampling.LANCZOS)
    seams.paste(inset, (x, 760))
    draw.rectangle((x - 1, 759, x + 112, 872), outline=muted)
    draw.text((x + 136, 773), 'Seam heatmap / diagnostic', font=bold(20), fill=white)
    draw.text((x + 136, 808), 'Warm colors = greater edge mismatch', font=regular(20), fill=muted)
draw.text((160, 912), 'Offset blending changes the pattern. Results depend on the source photo.', font=regular(22), fill=muted)
save(seams, 'seamless')

blend = canvas('One layer, four blend modes.',
               'Rock wall base / Rust stains Noise layer / 2D albedo, height map in the last panel', 610)
draw = ImageDraw.Draw(blend)
# The 2D map fills the viewport between the library edge and the Properties panel.
# Stay inside the map, clear of the A / B and Preview pills.
blend_texture = (276, 74, 1236, 1034)
for index, (state, label, note) in enumerate([
    ('base', 'Base', 'Rock wall alone'),
    ('normal', 'Normal', 'Covers the layers below'),
    ('multiply', 'Multiply', 'Darkens'),
    ('overlay', 'Overlay', 'Adds contrast'),
    ('height-add', 'Height: Add', 'Raises the relief below'),
]):
    x = 40 + index * 372
    # Reduce only texture pixels; labels are drawn at native resolution.
    tile = capture('mix', f'blend-{state}').crop(blend_texture)
    blend.paste(tile.resize((340, 340), Image.Resampling.LANCZOS), (x, 140))
    draw.text((x, 500), label, font=bold(25), fill=amber if index else white)
    draw.text((x, 540), note, font=regular(21), fill=muted)
save(blend, 'blend-modes')

write_gallery()
'@ | python - $CaptureDirectory $IncludeLegacyComposites.IsPresent.ToString()
if ($LASTEXITCODE -ne 0) { throw 'Gallery assembly or size validation failed' }
