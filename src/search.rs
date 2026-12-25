//! Unified search (⌘P) over notes and tasks: titles, properties/categories and bodies. Each
//! hit carries excerpts — the lines that matched, as they read (Markdown markers hidden), with
//! the heading they sit under — so the search panel can show where a match comes from.
//! Pure functions; [`search`] reads note files and is meant for a background thread.

use std::{ops::Range, path::PathBuf};

use chrono::{DateTime, Utc};

use crate::{
    editor::{
        display_text,
        model::{Kind, parse},
    },
    notes::{NoteId, NoteStore, mentions::slug, split},
    pages::LabTool,
    storage,
    tasks::{Id as TaskId, TaskStore},
};

/// Hits returned at most.
const MAX_HITS: usize = 100;
/// Excerpts kept per hit (the count of all matching lines is kept too).
const MAX_EXCERPTS: usize = 30;
/// Characters of an excerpt around its first match.
pub const EXCERPT_CHARS: usize = 280;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Source {
    Note(NoteId),
    Task(TaskId),
    /// A tool on the Labs page.
    Lab(LabTool),
}

/// Which kinds of item a search covers.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Scope {
    #[default]
    All,
    Notes,
    Tasks,
}

impl Scope {
    pub const ALL: [Scope; 3] = [Scope::All, Scope::Notes, Scope::Tasks];

    pub fn label(self) -> &'static str {
        match self {
            Scope::All => "All",
            Scope::Notes => "Notes",
            Scope::Tasks => "Tasks",
        }
    }

    pub fn covers(self, source: Source) -> bool {
        match self {
            Scope::All => true,
            Scope::Notes => matches!(source, Source::Note(_)),
            Scope::Tasks => matches!(source, Source::Task(_)),
        }
    }
}

/// A searchable item, snapshotted on the UI thread.
#[derive(Clone, Debug)]
pub struct Doc {
    pub source: Source,
    pub title: String,
    /// Where it lives: parent pages, or the task's status and categories.
    pub trail: String,
    pub edited: DateTime<Utc>,
    /// Property values / category names: they match but give no excerpt.
    pub meta: String,
    pub body: Body,
}

#[derive(Clone, Debug)]
pub enum Body {
    /// A note file: its first line is the title, skipped.
    File(PathBuf),
    /// Already in memory (a task's notes).
    Text(String),
    /// A plain-text file, every line as written (a Labs tool's text).
    Plain(PathBuf),
}

impl Body {
    fn read(&self) -> String {
        match self {
            Body::File(path) | Body::Plain(path) => {
                std::fs::read_to_string(path).unwrap_or_default()
            }
            Body::Text(text) => text.clone(),
        }
    }

    /// The readable lines of `raw` (what [`Body::read`] gave).
    fn lines(&self, raw: &str) -> Vec<(Option<Section>, String)> {
        match self {
            Body::File(_) => lines(split(raw).content),
            Body::Text(_) => lines(raw),
            Body::Plain(_) => raw
                .lines()
                .map(str::trim)
                .filter(|l| !l.is_empty())
                .map(|l| (None, l.to_string()))
                .collect(),
        }
    }
}

/// A heading a match sits under; opening the hit scrolls there.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Section {
    pub text: String,
    pub slug: String,
}

/// A line that matched, clipped around its first match.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Excerpt {
    pub section: Option<Section>,
    pub text: String,
    /// Byte ranges of the matched terms in `text`.
    pub ranges: Vec<Range<usize>>,
}

#[derive(Clone, Debug)]
pub struct Hit {
    pub source: Source,
    pub title: String,
    pub title_ranges: Vec<Range<usize>>,
    pub trail: String,
    pub edited: DateTime<Utc>,
    pub excerpts: Vec<Excerpt>,
    /// Matching lines, including those past `excerpts`.
    pub matches: usize,
}

/// A Labs tool as a searchable item: its name and keywords, and the text it saved in `file`
/// (none: name and keywords only).
fn lab_doc(tool: LabTool, file: Option<PathBuf>) -> Doc {
    let edited = file
        .as_ref()
        .and_then(|f| std::fs::metadata(f).and_then(|m| m.modified()).ok())
        .map(DateTime::<Utc>::from)
        .unwrap_or_default();
    Doc {
        source: Source::Lab(tool),
        title: tool.label().into(),
        trail: "Labs".into(),
        edited,
        meta: tool.keywords().into(),
        body: match file {
            Some(file) => Body::Plain(file),
            None => Body::Text(String::new()),
        },
    }
}

/// Notes, tasks and Labs tools to search, most recently edited first.
pub fn snapshot(notes: &NoteStore, tasks: &TaskStore) -> Vec<Doc> {
    let category = |id: TaskId| {
        tasks
            .categories()
            .iter()
            .find(|c| c.id == id)
            .map(|c| c.name.clone())
    };
    let mut docs = notes.search_docs();
    docs.extend(tasks.tasks().iter().map(|t| {
        let names: Vec<String> = t.categories.iter().filter_map(|c| category(*c)).collect();
        let trail = std::iter::once(format!("Tasks · {}", t.status().label()))
            .chain(names.iter().cloned())
            .collect::<Vec<_>>()
            .join(" · ");
        Doc {
            source: Source::Task(t.id),
            title: if t.title.trim().is_empty() {
                "Untitled".into()
            } else {
                t.title.clone()
            },
            trail,
            edited: t.updated_at.unwrap_or(t.created_at),
            meta: names.join("\n"),
            body: Body::Text(t.notes.clone()),
        }
    }));
    docs.extend(
        LabTool::ALL
            .into_iter()
            .map(|tool| lab_doc(tool, tool.file().map(storage::path))),
    );
    // Stable: notes before tasks edited at the same instant.
    docs.sort_by(|a, b| b.edited.cmp(&a.edited));
    docs
}

/// The first `max` readable lines of a doc, for a preview without matches.
pub fn opening(doc: &Doc, max: usize) -> Vec<Excerpt> {
    let raw = doc.body.read();
    doc.body
        .lines(&raw)
        .into_iter()
        .take(max)
        .map(|(section, line)| Excerpt {
            section,
            text: clip(&line, &[], EXCERPT_CHARS).0,
            ranges: Vec::new(),
        })
        .collect()
}

/// Lowercase words of a query; an item must contain each of them somewhere.
pub fn terms(query: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for t in query.split_whitespace().map(str::to_lowercase) {
        if !out.contains(&t) {
            out.push(t);
        }
    }
    out
}

/// Items matching every word of `query`, best first: title matches (exact, then prefix, then
/// anywhere), then by number of matching lines; ties keep the snapshot's order (recent first).
pub fn search(docs: &[Doc], query: &str, scope: Scope) -> Vec<Hit> {
    let terms = terms(query);
    if terms.is_empty() {
        return Vec::new();
    }
    let mut scored: Vec<(u32, Hit)> = docs
        .iter()
        .filter(|d| scope.covers(d.source))
        .filter_map(|d| match_doc(d, &terms, &query.trim().to_lowercase()))
        .collect();
    scored.sort_by(|a, b| b.0.cmp(&a.0));
    scored.truncate(MAX_HITS);
    scored.into_iter().map(|(_, hit)| hit).collect()
}

fn match_doc(doc: &Doc, terms: &[String], phrase: &str) -> Option<(u32, Hit)> {
    let title_lower = doc.title.to_lowercase();
    let meta = doc.meta.to_lowercase();
    // Cheap pass first: a doc missing a term in title, meta and raw body is out.
    let raw = doc.body.read();
    let raw_lower = raw.to_lowercase();
    if !terms.iter().all(|t| {
        title_lower.contains(t.as_str()) || meta.contains(t.as_str()) || raw_lower.contains(t)
    }) {
        return None;
    }
    let mut excerpts = Vec::new();
    let mut matches = 0;
    let mut seen = vec![false; terms.len()];
    for (section, line) in doc.body.lines(&raw) {
        let ranges = find_terms(&line, terms);
        if ranges.is_empty() {
            continue;
        }
        let lower = line.to_lowercase();
        for (i, t) in terms.iter().enumerate() {
            seen[i] |= lower.contains(t.as_str());
        }
        matches += 1;
        if excerpts.len() < MAX_EXCERPTS {
            let (text, ranges) = clip(&line, &ranges, EXCERPT_CHARS);
            excerpts.push(Excerpt {
                section,
                text,
                ranges,
            });
        }
    }
    // The raw text can hold a term only in hidden Markdown (a link target): not a match.
    let found = terms
        .iter()
        .enumerate()
        .all(|(i, t)| seen[i] || title_lower.contains(t.as_str()) || meta.contains(t.as_str()));
    if !found {
        return None;
    }
    let title_ranges = find_terms(&doc.title, terms);
    let title_score = if title_lower.trim() == phrase {
        3000
    } else if title_lower.starts_with(phrase) {
        2000
    } else if terms.iter().all(|t| title_lower.contains(t.as_str())) {
        1000
    } else if !title_ranges.is_empty() {
        500
    } else {
        0
    };
    let meta_score = if terms.iter().any(|t| meta.contains(t.as_str())) {
        100
    } else {
        0
    };
    let score = title_score + meta_score + matches.min(50) as u32;
    Some((
        score,
        Hit {
            source: doc.source,
            title: doc.title.clone(),
            title_ranges,
            trail: doc.trail.clone(),
            edited: doc.edited,
            excerpts,
            matches,
        },
    ))
}

/// The readable lines of a note's content, each with the heading above it.
fn lines(content: &str) -> Vec<(Option<Section>, String)> {
    let mut out = Vec::new();
    let mut section: Option<Section> = None;
    let mut slugs: Vec<String> = Vec::new();
    for block in parse(content).blocks {
        match &block.kind {
            Kind::Heading(_) => {
                let text = flat(&display_text(&block.text));
                if text.is_empty() {
                    continue;
                }
                // Repeated headings get `-1`, `-2`, … as in `mentions::sections`.
                let base = slug(&text);
                let mut s = base.clone();
                let mut n = 0;
                while slugs.contains(&s) {
                    n += 1;
                    s = format!("{base}-{n}");
                }
                slugs.push(s.clone());
                section = Some(Section {
                    text: text.clone(),
                    slug: s,
                });
                out.push((section.clone(), text));
            }
            Kind::Divider => {}
            Kind::Table => {
                for row in block.text.lines() {
                    let cells: Vec<String> = row
                        .trim()
                        .trim_matches('|')
                        .split('|')
                        .map(|c| flat(&display_text(c.trim())))
                        .filter(|c| !c.is_empty())
                        .collect();
                    let separator = cells
                        .iter()
                        .all(|c| c.chars().all(|ch| matches!(ch, '-' | ':' | ' ')));
                    if !cells.is_empty() && !separator {
                        out.push((section.clone(), cells.join(" · ")));
                    }
                }
            }
            Kind::Code(_) | Kind::Raw => {
                for line in block.text.lines().map(str::trim).filter(|l| !l.is_empty()) {
                    out.push((section.clone(), line.to_string()));
                }
            }
            _ => {
                let text = flat(&display_text(&block.text));
                if !text.is_empty() {
                    out.push((section.clone(), text));
                }
            }
        }
    }
    out
}

/// One line: whitespace runs (newlines included) become one space.
fn flat(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Byte ranges in `text` where any of `terms` (lowercase) occurs, case-insensitively, sorted
/// and merged.
pub fn find_terms(text: &str, terms: &[String]) -> Vec<Range<usize>> {
    let chars: Vec<(usize, char)> = text.char_indices().collect();
    let lower: Vec<char> = chars.iter().map(|(_, c)| fold(*c)).collect();
    let mut ranges: Vec<Range<usize>> = Vec::new();
    for term in terms {
        let needle: Vec<char> = term.chars().map(fold).collect();
        if needle.is_empty() || needle.len() > lower.len() {
            continue;
        }
        for start in 0..=lower.len() - needle.len() {
            if lower[start..start + needle.len()] == needle[..] {
                let from = chars[start].0;
                let to = chars
                    .get(start + needle.len())
                    .map_or(text.len(), |(i, _)| *i);
                ranges.push(from..to);
            }
        }
    }
    ranges.sort_by_key(|r| r.start);
    let mut merged: Vec<Range<usize>> = Vec::new();
    for r in ranges {
        match merged.last_mut() {
            Some(last) if r.start <= last.end => last.end = last.end.max(r.end),
            _ => merged.push(r),
        }
    }
    merged
}

fn fold(c: char) -> char {
    c.to_lowercase().next().unwrap_or(c)
}

/// At most `max` characters of `text` around its first range, with `…` where cut, and the
/// ranges moved to match (ones cut off are dropped, partial ones trimmed).
pub fn clip(text: &str, ranges: &[Range<usize>], max: usize) -> (String, Vec<Range<usize>>) {
    let count = text.chars().count();
    if count <= max {
        return (text.to_string(), ranges.to_vec());
    }
    let first = ranges
        .first()
        .map_or(0, |r| text[..r.start].chars().count());
    // Some lead-in before the match, the rest after it.
    let lead = (max / 4).min(first);
    let start_char = (first - lead).min(count - max);
    let end_char = start_char + max;
    let byte = |c: usize| text.char_indices().nth(c).map_or(text.len(), |(i, _)| i);
    let (from, to) = (byte(start_char), byte(end_char));
    let prefix = if from > 0 { "…" } else { "" };
    let suffix = if to < text.len() { "…" } else { "" };
    let shift = prefix.len();
    let out = format!("{prefix}{}{suffix}", &text[from..to]);
    let ranges = ranges
        .iter()
        .filter(|r| r.end > from && r.start < to)
        .map(|r| r.start.max(from) - from + shift..r.end.min(to) - from + shift)
        .collect();
    (out, ranges)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn doc(source: Source, title: &str, body: &str) -> Doc {
        Doc {
            source,
            title: title.into(),
            trail: String::new(),
            edited: Utc::now(),
            meta: String::new(),
            body: Body::Text(body.into()),
        }
    }

    #[test]
    fn finds_terms_case_insensitively() {
        let t = terms("scb Acc");
        assert_eq!(find_terms("SCB acc no: 2111", &t), vec![0..3, 4..7]);
        assert_eq!(find_terms("Ünïcode ü", &terms("ü")), vec![0..2, 10..12]);
        assert!(find_terms("nothing", &t).is_empty());
    }

    #[test]
    fn excerpts_carry_their_section() {
        let docs = [doc(
            Source::Task(1),
            "Info",
            "# Bank\n\nSCB acc no: **2111**\n\n## Cards\n\n- SCB card [link](https://x.test/scb)\n",
        )];
        let hits = search(&docs, "scb", Scope::All);
        assert_eq!(hits.len(), 1);
        let ex = &hits[0].excerpts;
        assert_eq!(ex.len(), 2);
        assert_eq!(ex[0].text, "SCB acc no: 2111");
        assert_eq!(ex[0].section.as_ref().unwrap().slug, "bank");
        assert_eq!(ex[1].text, "SCB card link");
        assert_eq!(ex[1].section.as_ref().unwrap().text, "Cards");
    }

    #[test]
    fn labs_are_found_by_name_keyword_and_text() {
        let dir = std::env::temp_dir().join(format!("buffer-search-labs-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let scratch = dir.join("scratch.txt");
        std::fs::write(&scratch, "first line kept\nremember the milk\n").unwrap();
        let docs = [
            lab_doc(LabTool::Diagram, Some(dir.join("missing.mmd"))),
            lab_doc(LabTool::Scratch, Some(scratch)),
        ];
        let sources = |q: &str, scope| -> Vec<Source> {
            search(&docs, q, scope).iter().map(|h| h.source).collect()
        };
        assert_eq!(
            sources("diag", Scope::All),
            vec![Source::Lab(LabTool::Diagram)]
        );
        assert_eq!(
            sources("mermaid", Scope::All),
            vec![Source::Lab(LabTool::Diagram)]
        );
        // The first line of the text counts too (it isn't a title).
        assert_eq!(
            sources("kept", Scope::All),
            vec![Source::Lab(LabTool::Scratch)]
        );
        let hits = search(&docs, "milk", Scope::All);
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].source, Source::Lab(LabTool::Scratch));
        assert_eq!(hits[0].trail, "Labs");
        assert_eq!(hits[0].excerpts[0].text, "remember the milk");
        // Only "All" covers them.
        assert!(sources("diag", Scope::Notes).is_empty());
        assert!(sources("diag", Scope::Tasks).is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn every_term_must_match_and_titles_rank_first() {
        let docs = [
            doc(Source::Note(1), "Monthly", "scb 76,284\n\nscb again"),
            doc(Source::Note(2), "SCB", "nothing else"),
            doc(Source::Note(3), "Flat", "rent only"),
        ];
        let ids: Vec<Source> = search(&docs, "scb", Scope::All)
            .iter()
            .map(|h| h.source)
            .collect();
        assert_eq!(ids, vec![Source::Note(2), Source::Note(1)]);
        assert!(search(&docs, "scb rent", Scope::All).is_empty());
        assert!(search(&docs, "scb", Scope::Tasks).is_empty());
        // Only in a hidden link target: no match.
        let hidden = [doc(Source::Note(4), "x", "[see](https://scb.test)")];
        assert!(search(&hidden, "scb", Scope::All).is_empty());
    }

    #[test]
    fn tables_and_code_match_by_line() {
        let docs = [doc(
            Source::Note(1),
            "T",
            "| Bank | No |\n|---|---|\n| SCB | 42 |\n\n```\nlet scb = 1;\n```\n",
        )];
        let hits = search(&docs, "scb", Scope::All);
        let texts: Vec<&str> = hits[0].excerpts.iter().map(|e| e.text.as_str()).collect();
        assert_eq!(texts, vec!["SCB · 42", "let scb = 1;"]);
    }

    #[test]
    fn clips_around_the_match() {
        let text = format!("{}needle{}", "a".repeat(100), "b".repeat(100));
        let ranges = find_terms(&text, &terms("needle"));
        let (out, r) = clip(&text, &ranges, 40);
        assert!(out.starts_with('…') && out.ends_with('…'));
        assert_eq!(&out[r[0].clone()], "needle");
        assert_eq!(out.chars().count(), 42);
    }
}
