//! Catalog of the bake import bridge, the Color ID mask and auto-export,
//! following the shared locale selection.
use fluent_bundle::{FluentArgs, FluentBundle, FluentResource, FluentValue};

pub(crate) const EN: &str = include_str!("en-US.ftl");
pub(crate) const TR: &str = include_str!("tr-TR.ftl");

fn bundle(locale: &str, source: &str) -> FluentBundle<FluentResource> {
    let mut bundle = FluentBundle::new(vec![locale.parse().unwrap()]);
    // Plain text: no bidi isolation marks around file names.
    bundle.set_use_isolating(false);
    bundle
        .add_resource(FluentResource::try_new(source.to_owned()).expect("valid watch catalog"))
        .expect("unique watch keys");
    bundle
}

thread_local! {
    static ENGLISH: FluentBundle<FluentResource> = bundle("en-US", EN);
    static TURKISH: FluentBundle<FluentResource> = bundle("tr-TR", TR);
}

pub(crate) fn text(key: &str) -> String {
    format(key, None)
}

fn format(key: &str, args: Option<&FluentArgs<'_>>) -> String {
    let lookup = |bundle: &FluentBundle<FluentResource>| {
        let pattern = bundle.get_message(key)?.value()?;
        let mut errors = vec![];
        let value = bundle
            .format_pattern(pattern, args, &mut errors)
            .to_string();
        errors.is_empty().then_some(value)
    };
    if crate::material_ui::labels::is_turkish()
        && let Some(value) = TURKISH.with(lookup)
    {
        return value;
    }
    ENGLISH.with(lookup).unwrap_or_else(|| key.to_owned())
}

/// Format `key` with named arguments.
pub(crate) fn with<'a>(key: &str, args: &[(&'a str, FluentValue<'a>)]) -> String {
    let mut fluent = FluentArgs::new();
    for (name, value) in args {
        fluent.set(*name, value.clone());
    }
    format(key, Some(&fluent))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn keys(source: &str) -> Vec<String> {
        let mut keys: Vec<String> = source
            .lines()
            .filter_map(|line| line.split_once(" = ").map(|(key, _)| key.trim()))
            .filter(|key| !key.is_empty() && !key.starts_with(['#', ' ', '[', '*']))
            .map(str::to_owned)
            .collect();
        keys.sort();
        keys
    }

    #[test]
    fn watch_catalogs_cover_the_same_keys_and_format() {
        assert_eq!(keys(EN), keys(TR));
        for (locale, source) in [("en-US", EN), ("tr-TR", TR)] {
            let catalog = bundle(locale, source);
            for key in keys(source) {
                let mut args = FluentArgs::new();
                for name in ["count", "done", "total", "minutes", "seconds"] {
                    args.set(name, 2);
                }
                for name in ["from", "to", "size", "name", "error", "path"] {
                    args.set(name, "x");
                }
                let pattern = catalog
                    .get_message(&key)
                    .and_then(|m| m.value())
                    .unwrap_or_else(|| panic!("{locale}: {key}"));
                let mut errors = vec![];
                catalog.format_pattern(pattern, Some(&args), &mut errors);
                assert!(errors.is_empty(), "{locale}: {key}: {errors:?}");
            }
        }
    }
}
