//! Code highlighting for the code block being edited, and the languages a code block offers.
//!
//! Rendered fences are highlighted by the kit (its `syntect` feature); the block being edited
//! draws through our own `RichText`, so it needs the spans itself. Same crates, same scope →
//! highlight-name mapping as the kit's `syntect_backend`, colors from the theme's `highlight`
//! section (`themes/buffer.json`), so editing a block never recolors it.

use std::{cell::RefCell, collections::HashMap, ops::Range, rc::Rc, sync::LazyLock};

use gpui_kit::component::{Theme, highlighter::SyntaxColors};
use gpui_kit::{App, HighlightStyle};
use syntect::{
    parsing::{ParseState, Scope, ScopeStack, SyntaxReference, SyntaxSet},
    util::LinesWithEndings,
};

static SYNTAXES: LazyLock<SyntaxSet> = LazyLock::new(two_face::syntax::extra_newlines);

/// Languages offered by a code block's language menu: (fence info string, label). Any other
/// info string still works (typed in the Markdown source); it's shown as written.
pub const LANGUAGES: &[(&str, &str)] = &[
    ("", "Plain text"),
    ("bash", "Bash"),
    ("c", "C"),
    ("cpp", "C++"),
    ("csharp", "C#"),
    ("css", "CSS"),
    ("diff", "Diff"),
    ("dockerfile", "Dockerfile"),
    ("go", "Go"),
    ("graphql", "GraphQL"),
    ("html", "HTML"),
    ("java", "Java"),
    ("javascript", "JavaScript"),
    ("json", "JSON"),
    ("jsx", "JSX"),
    ("kotlin", "Kotlin"),
    ("lua", "Lua"),
    ("makefile", "Makefile"),
    ("markdown", "Markdown"),
    ("mermaid", "Mermaid diagram"),
    ("php", "PHP"),
    ("python", "Python"),
    ("ruby", "Ruby"),
    ("rust", "Rust"),
    ("scala", "Scala"),
    ("sql", "SQL"),
    ("swift", "Swift"),
    ("toml", "TOML"),
    ("tsx", "TSX"),
    ("typescript", "TypeScript"),
    ("xml", "XML"),
    ("yaml", "YAML"),
];

/// The name a fence's language goes by in the menu (`rs` → Rust), or the info string itself.
pub fn language_label(lang: &str) -> String {
    let token = lang.split_whitespace().next().unwrap_or("");
    if token.is_empty() {
        return "Plain text".into();
    }
    let canonical = canonical(token);
    LANGUAGES
        .iter()
        .find(|(id, _)| *id == canonical)
        .map(|(_, label)| label.to_string())
        .unwrap_or_else(|| token.to_string())
}

/// Common short names to the menu's ids (`py` → `python`).
pub fn canonical(token: &str) -> String {
    let lower = token.to_ascii_lowercase();
    match lower.as_str() {
        "sh" | "shell" | "zsh" | "console" => "bash",
        "c++" | "cc" | "hpp" => "cpp",
        "cs" | "c#" => "csharp",
        "js" | "mjs" | "cjs" => "javascript",
        "ts" | "mts" => "typescript",
        "py" | "py3" | "pyi" => "python",
        "rb" => "ruby",
        "rs" => "rust",
        "kt" | "kts" => "kotlin",
        "md" | "mdx" => "markdown",
        "yml" => "yaml",
        "make" => "makefile",
        "docker" => "dockerfile",
        "jsonc" | "json5" => "json",
        "htm" => "html",
        "svg" => "xml",
        "plain" | "plaintext" | "text" | "txt" => "",
        _ => return lower,
    }
    .into()
}

/// Theme-colored runs for `code` in `lang` (ordered, non-overlapping; byte ranges). Nothing
/// for a language syntect doesn't know. Parses are kept per (language, code): every code
/// block on the page is drawn again on each keystroke.
pub fn highlight(
    lang: &str,
    code: &str,
    colors: &SyntaxColors,
) -> Vec<(Range<usize>, HighlightStyle)> {
    type Names = Rc<Vec<(Range<usize>, &'static str)>>;
    thread_local! {
        static CACHE: RefCell<HashMap<(String, String), Names>> = RefCell::default();
    }
    /// Enough for every block of a long note plus the versions being typed.
    const KEEP: usize = 256;
    let key = (lang.to_string(), code.to_string());
    let names = CACHE.with(|cache| {
        if let Some(names) = cache.borrow().get(&key) {
            return names.clone();
        }
        let names: Names = Rc::new(names(lang, code));
        let mut cache = cache.borrow_mut();
        if cache.len() >= KEEP {
            cache.clear();
        }
        cache.insert(key, names.clone());
        names
    });
    names
        .iter()
        .filter_map(|(range, name)| colors.style(name).map(|style| (range.clone(), style)))
        .collect()
}

/// Highlight names for `code` in `lang`, uncached (safe off the main thread: for long text
/// such as a note's whole Markdown source). Resolve them with `styles`.
pub fn names(lang: &str, code: &str) -> Vec<(Range<usize>, &'static str)> {
    find_syntax(lang)
        .map(|syntax| parse(syntax, code))
        .unwrap_or_default()
}

/// `names` in `colors`.
pub fn styles(
    names: &[(Range<usize>, &'static str)],
    colors: &SyntaxColors,
) -> Vec<(Range<usize>, HighlightStyle)> {
    names
        .iter()
        .filter_map(|(range, name)| colors.style(name).map(|style| (range.clone(), style)))
        .collect()
}

/// The app theme's syntax colors for a light or dark background (slides pick by their own
/// theme, not the app's).
pub fn colors(dark: bool, cx: &App) -> SyntaxColors {
    let theme = Theme::global(cx);
    let config = if dark {
        &theme.dark_theme
    } else {
        &theme.light_theme
    };
    config
        .highlight
        .as_ref()
        .map(|h| h.syntax.clone())
        .unwrap_or_else(|| theme.highlight_theme.style.syntax.clone())
}

fn find_syntax(lang: &str) -> Option<&'static SyntaxReference> {
    let token = lang.split_whitespace().next()?;
    let canonical = canonical(token);
    let alias = match canonical.as_str() {
        "" => return None,
        "csharp" => "cs",
        "makefile" => "Makefile",
        "dockerfile" => "Dockerfile",
        "jsx" | "tsx" => "js",
        "markdown" => "md",
        other => other,
    };
    let syntaxes = &*SYNTAXES;
    [token, canonical.as_str(), alias]
        .into_iter()
        .find_map(|t| syntaxes.find_syntax_by_token(t))
        .filter(|syntax| syntax.name != "Plain Text")
}

fn parse(syntax: &SyntaxReference, text: &str) -> Vec<(Range<usize>, &'static str)> {
    let syntaxes = &*SYNTAXES;
    let mut parser = ParseState::new(syntax);
    let mut scopes = ScopeStack::new();
    let mut names = HashMap::<Scope, Option<&'static str>>::new();
    let mut out: Vec<(Range<usize>, &'static str)> = Vec::new();
    let mut offset = 0;
    let mut push =
        |range: Range<usize>, scopes: &ScopeStack, out: &mut Vec<(Range<usize>, &'static str)>| {
            if range.is_empty() {
                return;
            }
            // The innermost scope that names something wins (a string's quotes color as the string).
            let name =
                scopes.scopes.iter().rev().find_map(|scope| {
                    *names.entry(*scope).or_insert_with(|| semantic_name(*scope))
                });
            if let Some(name) = name {
                match out.last_mut() {
                    Some((last, last_name)) if last.end == range.start && *last_name == name => {
                        last.end = range.end;
                    }
                    _ => out.push((range, name)),
                }
            }
        };
    for line in LinesWithEndings::from(text) {
        if let Ok(ops) = parser.parse_line(line, syntaxes) {
            let mut cursor = 0;
            for (index, op) in ops {
                push(offset + cursor..offset + index, &scopes, &mut out);
                let _ = scopes.apply(&op);
                cursor = index;
            }
            push(offset + cursor..offset + line.len(), &scopes, &mut out);
        }
        offset += line.len();
    }
    out
}

/// The theme's highlight name for a TextMate scope (the kit's mapping), or `None` to let an
/// enclosing scope decide.
fn semantic_name(scope: Scope) -> Option<&'static str> {
    let scope = scope.build_string();
    if scope.ends_with(".markdown") || scope.ends_with(".markdown-gfm") {
        return markdown_name(&scope);
    }
    let is = |prefix: &str| {
        scope == prefix
            || scope
                .strip_prefix(prefix)
                .is_some_and(|rest| rest.starts_with('.'))
    };
    Some(
        if is("punctuation.definition.string")
            || is("punctuation.definition.comment")
            || is("invalid")
            || is("meta")
            || is("source")
            || is("text")
        {
            return None;
        } else if is("comment.block.documentation") || is("comment.line.documentation") {
            "comment.doc"
        } else if is("comment") {
            "comment"
        } else if is("constant.character.escape") {
            "string.escape"
        } else if is("string.regexp") {
            "string.regex"
        } else if is("string") {
            "string"
        } else if is("constant.numeric") {
            "number"
        } else if is("constant.language.boolean") {
            "boolean"
        } else if is("constant") || is("support.constant") || is("entity.name.constant") {
            "constant"
        } else if is("keyword.operator") {
            "operator"
        } else if is("keyword.control.import") {
            "preproc"
        } else if is("keyword") || is("storage.modifier") {
            "keyword"
        } else if is("storage.type") {
            // `fn`, `class` and `let` are declarations; `int` and `bool` are types.
            const DECLARATIONS: [&str; 13] = [
                "class",
                "enum",
                "function",
                "impl",
                "interface",
                "module",
                "namespace",
                "struct",
                "trait",
                "type",
                "let",
                "var",
                "const",
            ];
            if DECLARATIONS.iter().any(|word| scope.contains(word)) {
                "keyword"
            } else {
                "type"
            }
        } else if is("entity.name.function")
            || is("support.function")
            || is("variable.function")
            || is("meta.function-call")
        {
            "function"
        } else if is("entity.name.type")
            || is("entity.name.class")
            || is("entity.name.struct")
            || is("entity.name.enum")
            || is("entity.name.trait")
            || is("entity.name.interface")
            || is("entity.other.inherited-class")
            || is("support.type")
            || is("support.class")
        {
            "type"
        } else if is("entity.name.tag") {
            "tag"
        } else if is("entity.other.attribute-name") {
            "attribute"
        } else if is("entity.name.label") {
            "label"
        } else if is("entity.name.section") || is("markup.heading") {
            "title"
        } else if is("variable.language") {
            "variable.special"
        } else if is("variable.other.member")
            || is("variable.other.property")
            || is("support.variable.property")
            || is("meta.mapping.key")
        {
            "property"
        } else if is("variable") {
            "variable"
        } else if is("markup.bold") {
            "emphasis.strong"
        } else if is("markup.italic") {
            "emphasis"
        } else if is("markup.underline.link") {
            "link_uri"
        } else if is("markup.raw") {
            "text.literal"
        } else if is("markup.list") {
            "punctuation.list_marker"
        } else {
            return None;
        },
    )
}

/// Markdown source, quietly: markers muted, headings and links colored, emphasis as emphasis,
/// fenced code in its own language's colors.
fn markdown_name(scope: &str) -> Option<&'static str> {
    let is = |prefix: &str| scope.starts_with(prefix);
    Some(
        if is("punctuation.definition.")
            || is("punctuation.separator.table-cell")
            || is("markup.list.numbered.bullet")
        {
            "punctuation.list_marker"
        } else if is("entity.name.section") || is("markup.heading") {
            "title"
        } else if is("markup.bold") {
            "emphasis.strong"
        } else if is("markup.italic") || is("markup.quote") {
            "emphasis"
        } else if is("markup.raw.inline") {
            "text.literal"
        } else if is("meta.link.inline.description")
            || is("meta.link.reference.description")
            || is("meta.image.inline.description")
        {
            "link_text"
        } else if is("markup.underline.link") || is("constant.other.reference.link") {
            "link_uri"
        } else if is("constant.other.language-name") {
            "type"
        } else if is("markup.strikethrough") {
            "comment"
        } else {
            // Containers (paragraphs, fenced code around its own language) color nothing.
            return None;
        },
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn labels_and_aliases() {
        assert_eq!(language_label(""), "Plain text");
        assert_eq!(language_label("rs"), "Rust");
        assert_eq!(language_label("py title=x"), "Python");
        assert_eq!(language_label("nim"), "nim");
        assert_eq!(canonical("TS"), "typescript");
    }

    #[test]
    fn finds_every_offered_language() {
        for (id, _) in LANGUAGES {
            if id.is_empty() || *id == "mermaid" {
                continue;
            }
            assert!(find_syntax(id).is_some(), "no syntax for {id}");
        }
    }

    #[test]
    fn names_markdown_source() {
        let text = "# Title\n\nSome **bold** `code` [link](http://x)\n\n- item\n\n```rust\nfn a() {}\n```\n";
        let names = names("markdown", text);
        let name_of = |needle: &str| {
            let at = text.find(needle).unwrap();
            names.iter().find(|(r, _)| r.contains(&at)).map(|(_, n)| *n)
        };
        assert_eq!(name_of("Title"), Some("title"));
        assert_eq!(name_of("bold"), Some("emphasis.strong"));
        assert_eq!(name_of("**"), Some("punctuation.list_marker"));
        assert_eq!(name_of("code"), Some("text.literal"));
        assert_eq!(name_of("link"), Some("link_text"));
        assert_eq!(name_of("http"), Some("link_uri"));
        assert_eq!(name_of("fn"), Some("keyword"));
        assert_eq!(name_of("item"), None);
    }

    #[test]
    fn names_rust_tokens() {
        let names = parse(
            find_syntax("rust").unwrap(),
            "fn main() { let s = \"x\"; } // c\n",
        );
        let has = |n: &str| names.iter().any(|(_, name)| *name == n);
        assert!(has("keyword") && has("string") && has("comment"));
    }
}
