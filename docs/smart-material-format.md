# Texelith smart materials

A smart material is a directory named `<Name>.texelith-smart`. It contains a UTF-8 `smart.json` manifest, an `assets/` directory, and a `thumb.png` preview shaded from the final albedo and height. The thumbnail preserves the material's aspect ratio.

## Version 1

| Field | Value |
| --- | --- |
| `format` | `"texelith.smart-material"` |
| `version` | Integer `1` |
| `name` | Display name |
| `group` | One project-format `Layer` of kind `Group`, with children in bottom-to-top order |
| `assets` | Up to 64 project-format `AssetRef` records |

Each asset has a package-local integer `id`, a slash-separated `relative_path` under `assets/`, a 32-byte `decoded_hash` encoded as a JSON array, and an `interpretation`. Paths must resolve inside the package. Readers reject unknown fields, unsupported versions, and missing or mismatched images.

The writer copies linked decal images, generator photos, and imported maps. File names use the hexadecimal decoded hash and the image extension. References that share an image identity reuse its copy. A normal map uses the OpenGL or DirectX convention recorded in its imported set. That convention contributes to the decoded hash, so the same file used with both conventions produces two assets. Baked sets travel with their images and without links to the originating project.

Every layer, including a group, can carry a `tag` with one of eight values: `Red`, `Orange`, `Yellow`, `Green`, `Teal`, `Blue`, `Purple`, or `Pink`. Omission means no colour tag. Tags affect only the layer list.

**Atlas layers.** In Mix, choose **+ Layer → Atlas…** and select the maps for one sheet. The importer recognizes `opacity`, `alpha`, `mask`, and `cutout` filename tokens. A separate opacity map takes precedence. An albedo PNG supplies its own alpha when any decoded pixel has alpha below 255. PBR set tiles with opacity carry an Atlas badge.

An atlas starts in Freeform placement with height blending off. **Pick region…** lets you drag a rectangle or click an island after **Auto-detect islands**. The detector uses four connected neighbours, a 0.5 opacity threshold and a four-pixel minimum on a preview up to 1024 pixels per side. The normalized `region` rectangle selects the same part of every map. Omitting it selects the full sheet. Opacity multiplies the placement footprint, layer opacity, mask, clipping and optional height comparison. BlendMask exposes the resulting coverage. Projects and smart materials retain the opacity asset and region.

Material layers can store a `channels` object. Its six `enabled` booleans correspond to Albedo, Height, Roughness, Metallic, detail Normal and detail AO, in that order. A disabled channel keeps the underlying value. Height blending still samples the layer height to compute coverage. The optional `height_mode` (`Add`, `Subtract`, `Max`, `Min`), `surface_mode` (`Multiply`, `Add`, `Subtract`, `Min`, `Max`, shared by roughness and metallic) and `normal_mode` (`Combine`) fields select channel blend modes. A layer's optional `blend` field selects its colour mode: `Multiply`, `Screen`, `Overlay`, `SoftLight`, `Add`, `Subtract`, `Darken` or `Lighten`. Groups store only `blend`. Every absent field means `Normal`.

| Channel field | Meaning | Default |
| --- | --- | --- |
| `albedo` | Linear RGB `tint` multiplier, `brightness` (−1 to 1), `contrast` and `saturation` (0 to 2), and `hue` in degrees (−180 to 180) | White, 0, 1, 1, 0 |
| `roughness`, `invert_roughness` | Output minimum and maximum in [0, 1]. Inversion precedes remapping. | [0, 1], false |
| `metallic` | Output minimum and maximum in [0, 1] | [0, 1] |
| `height_contrast` | Contrast around 0.5, applied before height scale | 1 |
| `normal_strength`, `ao_strength` | Detail strengths in [0, 2] and [0, 1] respectively | 1, 1 |

The writer omits `channels` when all six channels are enabled with identity adjustments. Readers supply these defaults for older manifests.

### Procedural material sources

Projects and packages store each procedural source inside the material layer's `source` field. Both kinds can use an empty asset list.

| Source | Stored parameters | Evaluation |
| --- | --- | --- |
| `Noise` | `kind` (`Value`, `Perlin` or `Worley`), integer `scale` (1–64), `octaves` (1–8), unsigned 32-bit `seed`, `contrast` (0–2), linear RGB `colour_a` and `colour_b`, `roughness_a` and `roughness_b`, `metallic_a` and `metallic_b`, and `height_amount` (0–1) | The periodic noise value is contrast-adjusted around 0.5 and clamped to [0, 1]. It interpolates each pair of channel values. Height is `0.5 + (noise − 0.5) × height_amount`. |
| `Liquid` | `level` (0–1), `edge_softness` (0–0.2), linear RGB `colour`, `depth_darkening` (0–1), and `roughness` (0–1, default 0.03) | Positive depth is the distance from the entering stack height to the liquid level. Coverage rises smoothly from zero at the level to one at the edge softness depth. Zero softness covers every texel strictly below the level. The covered surface takes the level height, liquid roughness, zero metallic and underlying albedo multiplied by the tint and by `clamp(1 − depth × depth_darkening, 0, 1)`. |

The Height channel’s contrast adjusts the source level before filling. Liquid uses its fill coverage in place of the height-blend comparison. Opacity, masks and clipping multiply that coverage. The result is available to subsequent layers through the Coverage channel.

## Applying a package

A material layer can store a `placement` object. Its `scale` contains X and Y repeat counts from 0.1 to 32. The sampler scales canvas UVs, applies `rotation` in degrees (−180 to 180), then adds the two-component UV `offset`. With `mode` set to `Tiling`, the sampler wraps. With `Freeform`, coverage is zero outside one copy. Tangent-space normals rotate with the surface. The writer omits the default one-to-one placement. All placement values survive insertion at a different resolution.

Layer masks stay in canvas space. A `Projection` mask modifier applies its own `scale`, `rotation` and `offset` to the accumulated mask field with wrap addressing. An image component's tiling and offset take effect before a subsequent Projection modifier.

Projects and smart materials store the following mask items in the layer's ordered mask stack.

| Item | Stored parameters and evaluation |
| --- | --- |
| `GradientRemap` modifier | `stops` contains one to eight objects with `position` and `value` in [0, 1], ordered by nondecreasing position. Values interpolate linearly, holding the curve's endpoints. At a repeated position the last stop takes effect. The default identity curve adds no evaluation pass. |
| `Distort` modifier | `strength` in [0, 0.25] UV, integer `scale` in [1, 64], unsigned 32-bit `seed`, and `kind` of `Value` or `Perlin`. Two periodic noise samples offset the UVs independently. The accumulated field is sampled with wrap addressing. Zero strength leaves the field unchanged. |
| `PositionGradient` component | `angle` in [0, 360] degrees, `offset` in [−1, 1], `softness` in [0, 1], and boolean `mirror`. The planar ramp at 0° increases left to right. Mirroring increases away from its center line on both sides. Zero softness produces a hard edge. |
| `NormalDirection` component | `angle` in [0, 360] degrees, `tilt` in [0, 90] degrees, and `softness` in [0, 1]. Selects the tangent-space slope of the normal entering the layer, with 0° pointing right and 90° up. Softness fades the result in above the tilt threshold. Flat normals pass only at a zero threshold. |

Image mask components use the same asset records as decal images. Each component retains its selected channel, tile count and UV offset. Saving a group detaches mask references to layers outside the group and warns the author. The detached components stay visible as inactive rows.

Insert assigns new layer and private-node IDs and per-kind ordinals. Layer and paint-mask extents take the destination stack's pixel dimensions. Decal center and size, stroke points, clone offsets, and brush radius use normalized UV units and retain their values. Linked images retain their original decoded dimensions.

The group lands above the target at the same sibling level, or at the top of the root stack when there is no target. Masks read the channels entering their layer in that stack. Normal project limits apply, including three levels of groups, a clipping base in the same sibling list, and at most 1,024 compiled nodes. A successful insertion is one undoable edit.

On insertion, a mask that references a layer inside the group receives that layer's new ID. Coverage reads its blend mask. The other channels read the stack output at that layer. A detached reference stays inactive even if the destination already contains a layer with the original ID.
