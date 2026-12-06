//! Mentions: inline links to another note, or to a section of it, written with `@` in the
//! editor. In the Markdown a mention is `[@Title](<id>.md)` or `[@Title › Section](<id>.md#slug)`;
//! the `@` keeps a mention on its own line from reading as a sub-page block (`[Title](<id>.md)`).
//! A section is a heading, addressed by its GitHub-style slug. Any link to a note that isn't a
//! page block, in a note or a task's notes, counts as a reference to it ([`references`]).

use std::path::Path;

use super::{NoteId, SearchEntry, split};
use crate::editor::{
    display_text, labelled_links, link_markdown,
    model::{Kind, parse},
};
use crate::tasks::Id as TaskId;

/// Between the page and the section in a mention's label.
pub const SECTION_SEP: &str = " › ";

/// A heading of a note, as a mention can point at it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Section {
    pub level: u8,
    /// As shown (inline Markdown markers hidden).
    pub text: String,
    /// Unique within the note.
    pub slug: String,
}

/// GitHub-style anchor: lowercase, punctuation dropped, spaces to `-`.
pub fn slug(text: &str) -> String {
    text.trim()
        .to_lowercase()
        .chars()
        .filter_map(|c| match c {
            ' ' | '-' => Some('-'),
            c if c.is_alphanumeric() || c == '_' => Some(c),
            _ => None,
        })
        .collect()
}

/// The non-empty headings of a note's content (after the title line), in order; a repeated
/// slug gets `-1`, `-2`, … as on GitHub.
pub fn sections(content: &str) -> Vec<Section> {
    let mut out: Vec<Section> = Vec::new();
    for block in parse(content).blocks {
        let Kind::Heading(level) = block.kind else {
            continue;
        };
        let text = display_text(&block.text).trim().to_string();
        if text.is_empty() {
            continue;
        }
        let base = slug(&text);
        let mut slug = base.clone();
        let mut n = 0;
        while out.iter().any(|s| s.slug == slug) {
            n += 1;
            slug = format!("{base}-{n}");
        }
        out.push(Section { level, text, slug });
    }
    out
}

/// The Markdown of a mention of note `id` (titled `title`), or of one of its sections.
pub fn mention_markdown(id: NoteId, title: &str, section: Option<&Section>) -> String {
    let title = or_untitled(title);
    match section {
        Some(s) => link_markdown(
            &format!("@{title}{SECTION_SEP}{}", s.text),
            &format!("{id}.md#{}", s.slug),
        ),
        None => link_markdown(&format!("@{title}"), &format!("{id}.md")),
    }
}

fn or_untitled(title: &str) -> &str {
    match title.trim() {
        "" => "Untitled",
        title => title,
    }
}

/// A link target naming a note: `<id>.md`, optionally with `#section`.
pub fn note_target(url: &str) -> Option<(NoteId, Option<String>)> {
    let (path, section) = match url.split_once('#') {
        Some((path, section)) => (path, (!section.is_empty()).then(|| section.to_string())),
        None => (url, None),
    };
    let id = path.strip_suffix(".md")?;
    if id.is_empty() || !id.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    Some((id.parse().ok()?, section))
}

/// [`note_target`] for a link clicked in Markdown whose relative links resolve against `dir`:
/// in a note it always names a note; elsewhere (task notes) unless a file by that name sits
/// in `dir`.
pub fn note_link(url: &str, dir: &Path) -> Option<(NoteId, Option<String>)> {
    let found = note_target(url)?;
    let path = url.split('#').next().unwrap_or(url);
    (dir == super::NoteStore::dir() || !dir.join(path).exists()).then_some(found)
}

/// What holds a reference.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Source {
    Note(NoteId),
    Task(TaskId),
}

/// A place in another note or a task's notes that links to this note.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Reference {
    pub source: Source,
    /// The section of this note it points at (a slug), `None` for the whole page.
    pub section: Option<String>,
    /// The block holding the link, as shown.
    pub snippet: String,
}

/// Links to note `target` in `content` (Markdown without a note's title line), in order. Page
/// blocks are structure, not references, and aren't counted.
pub fn references_in(source: Source, content: &str, target: NoteId) -> Vec<Reference> {
    let needle = format!("{target}.md");
    if source == Source::Note(target) || !content.contains(&needle) {
        return Vec::new();
    }
    let mut out = Vec::new();
    for block in parse(content).blocks {
        if !(block.kind.is_text() || block.kind == Kind::Table) || !block.text.contains(&needle) {
            continue;
        }
        let snippet = display_text(&block.text).replace('\n', " ");
        for link in labelled_links(&block.text) {
            if let Some((id, section)) = note_target(&link.url)
                && id == target
            {
                out.push(Reference {
                    source,
                    section,
                    snippet: snippet.clone(),
                });
            }
        }
    }
    out
}

/// Every reference to note `target` in the notes of `entries`, then in `tasks` (id, notes), in
/// their order. Reads one file at a time; meant for a background thread.
pub fn references(
    entries: &[SearchEntry],
    tasks: &[(TaskId, String)],
    target: NoteId,
) -> Vec<Reference> {
    let notes = entries.iter().filter(|e| e.id != target).flat_map(|e| {
        let text = std::fs::read_to_string(&e.path).unwrap_or_default();
        references_in(Source::Note(e.id), split(&text).content, target)
    });
    let tasks = tasks
        .iter()
        .flat_map(|(id, notes)| references_in(Source::Task(*id), notes, target));
    notes.chain(tasks).collect()
}

/// `content` with each mention's label brought up to date: `title` gives a note's current
/// title (`None` if it's gone), `sections` its headings. A mention of a section no longer
/// there reads as one of the whole page, keeping its target in case the heading comes back.
/// Ordinary links to notes are left as written. `None` when nothing changed.
pub fn relabel(
    content: &str,
    title: impl Fn(NoteId) -> Option<String>,
    mut sections: impl FnMut(NoteId) -> Vec<Section>,
) -> Option<String> {
    if !content.contains("[@") {
        return None;
    }
    let mut doc = parse(content);
    let mut changed = false;
    for block in &mut doc.blocks {
        if !block.kind.is_text() || !block.text.contains("[@") {
            continue;
        }
        let mut text = block.text.clone();
        // Back to front, so earlier ranges stay valid.
        for link in labelled_links(&block.text).into_iter().rev() {
            if !link.label.starts_with('@') {
                continue;
            }
            let Some((id, slug)) = note_target(&link.url) else {
                continue;
            };
            let Some(new_title) = title(id) else { continue };
            let markdown = match slug {
                None => mention_markdown(id, &new_title, None),
                Some(slug) => match sections(id).into_iter().find(|s| s.slug == slug) {
                    Some(section) => mention_markdown(id, &new_title, Some(&section)),
                    None => link_markdown(
                        &format!("@{}", or_untitled(&new_title)),
                        &format!("{id}.md#{slug}"),
                    ),
                },
            };
            if text[link.range.clone()] != markdown {
                text.replace_range(link.range, &markdown);
            }
        }
        if text != block.text {
            block.set_text(text);
            changed = true;
        }
    }
    changed.then(|| doc.to_markdown())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn slugs_follow_github() {
        assert_eq!(slug("Budget & Plan (2026)"), "budget--plan-2026");
        assert_eq!(slug("  Über café "), "über-café");
        assert_eq!(slug("snake_case"), "snake_case");
    }

    #[test]
    fn sections_are_headings_with_unique_slugs() {
        let s = sections("Intro\n\n## Goals\n\ntext\n\n### **Goals**\n\n# \n\n## Risks");
        let got: Vec<_> = s
            .iter()
            .map(|s| (s.level, s.text.as_str(), s.slug.as_str()))
            .collect();
        assert_eq!(
            got,
            [
                (2, "Goals", "goals"),
                (3, "Goals", "goals-1"),
                (2, "Risks", "risks")
            ]
        );
    }

    #[test]
    fn mentions_round_trip_and_never_read_as_page_blocks() {
        let section = Section {
            level: 2,
            text: "Q1 [draft]".into(),
            slug: "q1-draft".into(),
        };
        let md = mention_markdown(12, "Plan", Some(&section));
        assert_eq!(md, r"[@Plan › Q1 \[draft\]](12.md#q1-draft)");
        assert_eq!(mention_markdown(3, " ", None), "[@Untitled](3.md)");
        assert_eq!(
            note_target("12.md#q1-draft"),
            Some((12, Some("q1-draft".into())))
        );
        assert_eq!(note_target("12.md"), Some((12, None)));
        assert_eq!(note_target("12.md#"), Some((12, None)));
        assert_eq!(note_target("a/12.md"), None);
        assert_eq!(note_target("notes.md"), None);
        // Alone on a line, a mention stays text: it must not move the page under this one.
        let doc = parse("[@Plan](12.md)\n\n[Plan](12.md)");
        assert_eq!(doc.blocks[0].kind, Kind::Paragraph);
        assert_eq!(doc.blocks[1].kind, Kind::Page(12));
    }

    #[test]
    fn outside_notes_a_file_by_the_same_name_wins() {
        let dir = std::env::temp_dir().join(format!("buffer-note-link-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("5.md"), "").unwrap();
        assert_eq!(note_link("5.md#a", &dir), None);
        assert_eq!(note_link("6.md#a", &dir), Some((6, Some("a".into()))));
        assert_eq!(note_link("notes.md", &dir), None);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn references_skip_page_blocks_and_code() {
        let text = "See [@Plan › Goals](12.md#goals) and **[plan](12.md)**\n\n\
                    [Plan](12.md)\n\n```\n[@Plan](12.md)\n```\n\n- [@Other](13.md)";
        let refs = references_in(Source::Note(1), text, 12);
        assert_eq!(refs.len(), 2);
        assert_eq!(refs[0].section.as_deref(), Some("goals"));
        assert_eq!(refs[1].section, None);
        assert_eq!(refs[0].snippet, "See @Plan › Goals and plan");
        assert!(references_in(Source::Note(12), text, 12).is_empty());
        // A task can share a note's id.
        assert_eq!(references_in(Source::Task(12), text, 12).len(), 2);
        assert!(references_in(Source::Note(1), text, 99).is_empty());
    }

    #[test]
    fn relabel_follows_renames() {
        let content = "Hi [@Old › Goals](12.md#goals), [@Gone](9.md), [old](12.md), \
                       [@Old](12.md#risks), [@Old › Dropped](12.md#dropped)\n\n`[@x](12.md)`";
        let title = |id| (id == 12).then(|| "New".to_string());
        let sections = |_| sections("## Goals\n\n## Risks");
        assert_eq!(
            relabel(content, title, sections).as_deref(),
            Some(
                "Hi [@New › Goals](12.md#goals), [@Gone](9.md), [old](12.md), \
                 [@New › Risks](12.md#risks), [@New](12.md#dropped)\n\n`[@x](12.md)`"
            )
        );
        assert_eq!(relabel("Hi [@New](12.md)", title, sections), None);
        // The heading came back.
        assert_eq!(
            relabel("[@New](12.md#goals)", title, sections).as_deref(),
            Some("[@New › Goals](12.md#goals)")
        );
    }
}
