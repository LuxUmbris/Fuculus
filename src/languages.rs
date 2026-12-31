//! Languages described by the user: `<config dir>/languages/<name>/language.toml`.
use crate::lsp::{Activation, Backend, Server};
use gpui_component::highlighter::LanguageRegistry;
use serde::Deserialize;
use std::{
    fs,
    path::{Path, PathBuf},
    sync::OnceLock,
};

#[derive(Deserialize, Default)]
#[serde(default, deny_unknown_fields)]
struct Spec {
    extensions: Vec<String>,
    activators: Vec<String>,
    lsp: Vec<String>,
    formatter: Option<String>,
    highlights: Option<PathBuf>,
    injections: Option<PathBuf>,
    /// A built-in grammar to reuse, such as "rust".
    parser: Option<String>,
    /// A compiled tree-sitter grammar (.so, .dylib or .dll).
    library: Option<PathBuf>,
}

struct Language {
    server: Server,
    folder: PathBuf,
    spec: Spec,
}

static CUSTOM: OnceLock<Vec<Language>> = OnceLock::new();

fn keep(text: &str) -> &'static str {
    // Read once at startup and needed until exit.
    Box::leak(text.into())
}

fn keep_all(list: &[String]) -> &'static [&'static str] {
    Box::leak(list.iter().map(|s| keep(s)).collect())
}

fn custom() -> &'static [Language] {
    CUSTOM.get_or_init(|| {
        let Some(root) = crate::config::Config::path()
            .ok()
            .and_then(|p| Some(p.parent()?.join("languages")))
        else {
            return Vec::new();
        };
        let Ok(entries) = fs::read_dir(root) else {
            return Vec::new();
        };
        entries
            .flatten()
            .filter_map(|entry| {
                let folder = entry.path();
                let name = folder.file_name()?.to_str()?.to_string();
                let text = fs::read_to_string(folder.join("language.toml")).ok()?;
                let spec: Spec = toml::from_str(&text)
                    .map_err(|e| eprintln!("Language {name} ignored: {e}"))
                    .ok()?;
                let backend = match spec.lsp.split_first() {
                    Some((program, args)) => Backend::Process(keep(program), keep_all(args)),
                    None => Backend::Plain,
                };
                let activation = if spec.activators.is_empty() {
                    Activation::Extension
                } else {
                    Activation::Marker(keep_all(&spec.activators))
                };
                let server = Server {
                    id: keep(&name),
                    extensions: keep_all(&spec.extensions),
                    activation,
                    backend,
                };
                Some(Language {
                    server,
                    folder,
                    spec,
                })
            })
            .collect()
    })
}

pub fn servers() -> impl Iterator<Item = &'static Server> {
    custom().iter().map(|l| &l.server)
}

pub fn name_for(path: &Path) -> Option<&'static str> {
    let ext = path.extension()?.to_str()?;
    servers()
        .find(|s| s.extensions.contains(&ext))
        .map(|s| s.id)
}

pub fn formatter(name: &str) -> Option<String> {
    custom()
        .iter()
        .find(|l| l.server.id == name)?
        .spec
        .formatter
        .clone()
}

fn highlights(language: &Language) -> Option<String> {
    let named = language.spec.highlights.clone().into_iter();
    let standard = ["grammar.scm", "syntaxes/grammar.scm"].map(PathBuf::from);
    named
        .chain(standard)
        .find_map(|p| fs::read_to_string(language.folder.join(p)).ok())
}

fn load_library(path: &Path, name: &str) -> Result<tree_sitter::Language, libloading::Error> {
    // SAFETY: a grammar is native code the user chose to put in their own config folder.
    // It must export the standard tree-sitter symbol, and stays loaded until exit.
    unsafe {
        let library = libloading::Library::new(path)?;
        let symbol = format!("tree_sitter_{}", name.replace('-', "_"));
        let function = *library.get::<unsafe extern "C" fn() -> *const ()>(symbol.as_bytes())?;
        std::mem::forget(library);
        Ok(tree_sitter::Language::new(
            tree_sitter_language::LanguageFn::from_raw(function),
        ))
    }
}

/// Registers each custom language's parser and highlighting rules.
pub fn install() {
    let registry = LanguageRegistry::singleton();
    for language in custom() {
        let name = language.server.id;
        let spec = &language.spec;
        let base =
            spec.parser
                .as_deref()
                .unwrap_or(if spec.library.is_some() { "rust" } else { name });
        let Some(mut config) = registry.language(base) else {
            eprintln!("Language {name}: set `parser` or `library` to get highlighting");
            continue;
        };
        if let Some(library) = &spec.library {
            match load_library(&language.folder.join(library), name) {
                Ok(grammar) => {
                    config.language = Some(grammar);
                    config.highlights = "".into();
                    config.injections = "".into();
                    config.locals = "".into();
                    config.injection_languages = Vec::new();
                }
                Err(error) => {
                    eprintln!("Language {name}: cannot load its parser: {error}");
                    continue;
                }
            }
        }
        if let Some(rules) = highlights(language) {
            config.highlights = rules.into();
        }
        if let Some(rules) = spec
            .injections
            .as_ref()
            .and_then(|p| fs::read_to_string(language.folder.join(p)).ok())
        {
            config.injections = rules.into();
        }
        if let Some(Err(error)) = config
            .language
            .as_ref()
            .map(|g| tree_sitter::Query::new(g, &config.highlights))
        {
            eprintln!("Language {name}: error in highlight rules: {error}");
            continue;
        }
        config.name = name.into();
        registry.register(name, &config);
    }
}
