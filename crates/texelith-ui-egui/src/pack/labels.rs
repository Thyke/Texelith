//! Pack module catalog, following the shared locale selection.
use fluent_bundle::{FluentArgs, FluentBundle, FluentResource, FluentValue};

pub(crate) const EN: &str = include_str!("en-US.ftl");
pub(crate) const TR: &str = include_str!("tr-TR.ftl");

fn bundle(locale: &str, source: &str) -> FluentBundle<FluentResource> {
    let mut bundle = FluentBundle::new(vec![locale.parse().unwrap()]);
    // Plain text: no bidi isolation marks around arguments in file names.
    bundle.set_use_isolating(false);
    bundle
        .add_resource(FluentResource::try_new(source.to_owned()).expect("valid pack catalog"))
        .expect("unique pack keys");
    bundle
}

thread_local! {
    static ENGLISH: FluentBundle<FluentResource> = bundle("en-US", EN);
    static TURKISH: FluentBundle<FluentResource> = bundle("tr-TR", TR);
}

pub(crate) fn text(key: &str) -> String {
    format(key, None)
}

pub(crate) fn format(key: &str, args: Option<&FluentArgs<'_>>) -> String {
    let lookup = |bundle: &FluentBundle<FluentResource>| {
        let pattern = bundle.get_message(key)?.value()?;
        Some(
            bundle
                .format_pattern(pattern, args, &mut vec![])
                .to_string(),
        )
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
    #[test]
    fn pack_catalogs_have_complete_translations() {
        crate::input_locale::labels::check_coverage(super::EN, super::TR).unwrap();
    }
}
