//! Fluent catalogs share the existing locale selection and fonts.
use fluent_bundle::{FluentArgs, FluentBundle, FluentResource};
use std::collections::BTreeSet;

pub const EN: &str = include_str!("../../locales/en-US.ftl");
pub const TR: &str = include_str!("../../locales/tr-TR.ftl");

fn bundle(locale: &str, source: &str) -> Result<FluentBundle<FluentResource>, String> {
    let resource = FluentResource::try_new(source.to_owned()).map_err(|(_, e)| format!("{e:?}"))?;
    let mut bundle = FluentBundle::new(vec![locale.parse().map_err(|e| format!("{e:?}"))?]);
    bundle
        .add_resource(resource)
        .map_err(|e| format!("{e:?}"))?;
    Ok(bundle)
}
fn find(
    bundle: &FluentBundle<FluentResource>,
    key: &str,
    args: Option<&FluentArgs<'_>>,
) -> Option<String> {
    let pattern = bundle.get_message(key)?.value()?;
    let mut errors = vec![];
    let result = bundle
        .format_pattern(pattern, args, &mut errors)
        .to_string();
    (errors.is_empty() && !result.trim().is_empty()).then_some(result)
}
thread_local! {
    static ENGLISH: FluentBundle<FluentResource> = bundle("en-US", EN).expect("valid English input catalog");
    static TURKISH: FluentBundle<FluentResource> = bundle("tr-TR", TR).expect("valid Turkish input catalog");
}
pub fn lookup(locale: &str, key: &str) -> String {
    if locale == "tr-TR"
        && let Some(value) = TURKISH.with(|b| find(b, key, None))
    {
        return value;
    }
    ENGLISH
        .with(|b| find(b, key, None))
        .unwrap_or_else(|| key.to_owned())
}
pub fn text(key: &str) -> String {
    lookup(
        if crate::material_ui::labels::is_turkish() {
            "tr-TR"
        } else {
            "en-US"
        },
        key,
    )
}
pub fn command_key(id: texelith_core::CommandId) -> String {
    format!("command-{}", id.as_str().replace(['.', '_'], "-"))
}
pub fn command(id: texelith_core::CommandId) -> String {
    text(&command_key(id))
}

pub fn import_kind(kind: crate::material_ui::ImportKind) -> String {
    text(match kind {
        crate::material_ui::ImportKind::Photo => "import-photo",
        crate::material_ui::ImportKind::Height => "import-height",
        crate::material_ui::ImportKind::Normal => "import-normal",
    })
}

pub fn legacy(english: &str) -> String {
    let words: Vec<_> = english
        .split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|word| !word.is_empty())
        .collect();
    let key = format!("legacy-{}", words.join("-").to_ascii_lowercase());
    let value = text(&key);
    if value == key {
        english.to_owned()
    } else {
        value
    }
}

fn catalog_keys(source: &str) -> BTreeSet<String> {
    source
        .lines()
        .filter(|line| !line.starts_with(char::is_whitespace))
        .filter_map(|line| line.split_once('=').map(|(key, _)| key.trim().to_owned()))
        .collect()
}
pub fn keys() -> BTreeSet<String> {
    catalog_keys(EN)
}

pub fn with_fallback(key: &str, translated: &str, english: &str) -> Result<String, String> {
    Ok(find(&bundle("tr-TR", translated)?, key, None)
        .or_else(|| find(&bundle("en-US", english).ok()?, key, None))
        .unwrap_or_else(|| key.to_owned()))
}
pub fn check_coverage(english: &str, translated: &str) -> Result<(), String> {
    let keys = catalog_keys(english);
    if keys != catalog_keys(translated) {
        return Err("catalog key coverage mismatch".into());
    }
    for (locale, source) in [("en-US", english), ("tr-TR", translated)] {
        let catalog = bundle(locale, source)?;
        for key in &keys {
            let mut args = FluentArgs::new();
            match key.as_str() {
                "paint-layer-name"
                | "decal-layer-name"
                | "material-layer-name"
                | "atlas-layer-name"
                | "noise-layer-name"
                | "liquid-layer-name"
                | "adjust-layer-name"
                | "group-layer-name" => args.set("ordinal", 1),
                "masked-add-armed" => args.set("generator", "Edge wear"),
                "generator-world-tile" => args.set("metres", "2.00"),
                "quick-ground-material" => args.set("index", 1),
                "base-photo" | "decal-image" | "material-source-file" => {
                    args.set("filename", "layer.png")
                }
                "material-map-file" => {
                    args.set("channel", "Roughness");
                    args.set("filename", "rock_rough.png");
                }
                "material-import-failed" | "material-height-derived" => {
                    args.set("error", "Invalid image")
                }
                "library-baking"
                | "library-source-project"
                | "library-delete-prompt"
                | "library-hide-prompt"
                | "library-rename-prompt"
                | "flattened-from"
                | "flatten-dependant" => args.set("name", "Brick"),
                "library-baking-progress" => {
                    args.set("name", "Brick");
                    args.set("done", 2);
                    args.set("total", 6);
                }
                "library-bake-failed" => {
                    args.set("name", "Brick");
                    args.set("error", "Invalid image");
                }
                "transform-status" | "mask-of-layer" => args.set("layer", "Decal 1"),
                "mask-item-noise" => args.set("kind", "Perlin"),
                "model-summary" => args.set("triangles", "12.4"),
                "new-mix-default-name-numbered" => args.set("number", 2),
                "mix-mask-section-count" => args.set("count", 3),
                "preview-shape-value" => args.set("shape", "Plane"),
                "erasing-status" | "cloning-status" | "healing-status" => {
                    args.set("layer", "Paint 1")
                }
                "painting-status" => {
                    args.set("layer", "Paint 1");
                    args.set("channels", "Albedo");
                }
                key if key.starts_with("pack-") => {
                    for (name, value) in [
                        ("set", "rock"),
                        ("map", "Occlusion"),
                        ("file", "rock_ao.png"),
                        ("error", "Invalid image"),
                        ("size", "1024 × 1024"),
                    ] {
                        args.set(name, value);
                    }
                    for name in [
                        "count", "done", "total", "sets", "files", "skipped", "warnings",
                    ] {
                        args.set(name, 2);
                    }
                }
                _ => {}
            }
            if find(&catalog, key, Some(&args)).is_none() {
                return Err(format!("missing or invalid {locale} label: {key}"));
            }
        }
    }
    Ok(())
}
pub fn validate_catalogs() -> Result<(), String> {
    for (en, tr) in [
        (EN, TR),
        (
            include_str!("../workspace/en-US.ftl"),
            include_str!("../workspace/tr-TR.ftl"),
        ),
        (
            include_str!("../inspectors/en-US.ftl"),
            include_str!("../inspectors/tr-TR.ftl"),
        ),
        (
            include_str!("../material_ui/en-US.ftl"),
            include_str!("../material_ui/tr-TR.ftl"),
        ),
        (
            include_str!("../compare/en-US.ftl"),
            include_str!("../compare/tr-TR.ftl"),
        ),
        (crate::pack::labels::EN, crate::pack::labels::TR),
    ] {
        check_coverage(en, tr)?;
    }
    for d in texelith_core::command_descriptors() {
        if !keys().contains(&command_key(d.id)) {
            return Err(format!("missing command label: {}", d.id.as_str()));
        }
    }
    Ok(())
}
