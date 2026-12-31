use gpui_component::highlighter::LanguageRegistry;

pub fn install() {
    let registry = LanguageRegistry::singleton();
    let Some(mut rust) = registry.language("rust") else {
        return;
    };
    rust.highlights = combine(&rust.highlights).into();
    registry.register("rust", &rust);
}

fn combine(library: &str) -> String {
    let rest = library
        .find("[\n  (line_comment)")
        .map_or("", |start| &library[start..]);
    let rest: String = rest
        .lines()
        .filter(|line| {
            !["(integer_literal)", "(float_literal)", "(boolean_literal)"]
                .iter()
                .any(|n| line.starts_with(n))
        })
        .collect::<Vec<_>>()
        .join("\n");
    format!("{}\n{rest}\n", include_str!("rust.scm"))
}
