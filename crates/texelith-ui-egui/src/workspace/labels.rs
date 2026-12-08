use fluent_bundle::{FluentArgs, FluentBundle, FluentResource};

fn bundle(locale: &str, source: &str) -> FluentBundle<FluentResource> {
    let mut bundle = FluentBundle::new(vec![locale.parse().unwrap()]);
    bundle
        .add_resource(FluentResource::try_new(source.to_owned()).expect("valid workspace catalog"))
        .expect("unique workspace keys");
    bundle
}

thread_local! {
    static EN: FluentBundle<FluentResource> = bundle("en-US", include_str!("en-US.ftl"));
    static TR: FluentBundle<FluentResource> = bundle("tr-TR", include_str!("tr-TR.ftl"));
}

pub fn text(key: &str) -> String {
    format(key, None)
}

pub fn format(key: &str, args: Option<&FluentArgs<'_>>) -> String {
    let lookup = |bundle: &FluentBundle<FluentResource>| {
        bundle
            .get_message(key)
            .and_then(|m| m.value())
            .map(|pattern| {
                bundle
                    .format_pattern(pattern, args, &mut vec![])
                    .to_string()
            })
    };
    if crate::material_ui::labels::is_turkish()
        && let Some(value) = TR.with(lookup)
    {
        return value;
    }
    EN.with(lookup).unwrap_or_else(|| key.to_owned())
}

#[cfg(test)]
mod tests {
    #[test]
    fn workspace_catalogs_have_complete_translations() {
        crate::input_locale::labels::check_coverage(
            include_str!("en-US.ftl"),
            include_str!("tr-TR.ftl"),
        )
        .unwrap();
    }
}
