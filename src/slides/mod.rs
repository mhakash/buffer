//! Presenting a note as slides (Obsidian-style): [`parse`] turns its Markdown into a [`Deck`],
//! [`theme`] holds the slide themes, [`view::Presenter`] shows it full-screen.
//!
//! | Source | Becomes |
//! |---|---|
//! | a `---` line (outside code fences) | the break between two slides |
//! | no `---` lines at all | a slide per `#` / `##` heading |
//! | a `Note:` line | the start of the slide's speaker notes (rest of the slide) |
//! | frontmatter `theme:` / `transition:` (or a note property of that name) | the deck's look |
//! | a first slide that isn't an H1 | a title slide with the note's title goes first |

pub mod theme;
pub mod view;

/// How slides change.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Transition {
    #[default]
    Slide,
    Fade,
    None,
}

impl Transition {
    pub fn parse(value: &str) -> Option<Self> {
        match value.trim().to_ascii_lowercase().as_str() {
            "slide" => Some(Self::Slide),
            "fade" => Some(Self::Fade),
            "none" | "off" => Some(Self::None),
            _ => None,
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Deck {
    pub slides: Vec<Slide>,
    /// Theme id the note asks for (`theme:`), if any.
    pub theme: Option<String>,
    pub transition: Transition,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Slide {
    /// Markdown shown on the slide.
    pub body: String,
    /// Speaker notes (Markdown), shown only to the presenter.
    pub notes: String,
    /// Only headings and a line or two: laid out centered, like a title slide.
    pub centered: bool,
}

impl Slide {
    fn new(body: &str, notes: &str) -> Self {
        let body = body.trim_matches('\n').trim_end().to_string();
        let centered = is_title_like(&body);
        Self {
            body,
            notes: notes.trim().to_string(),
            centered,
        }
    }

    /// The slide's first heading, as plain text (for the presenter's "Next" line).
    pub fn heading(&self) -> Option<&str> {
        self.body
            .lines()
            .find_map(heading)
            .map(|(_, text)| text.trim())
    }
}

/// `title` = the note's title; `content` = its Markdown after the title line; `props` = its
/// properties (name, value).
pub fn parse<'a>(
    title: &str,
    content: &str,
    props: impl IntoIterator<Item = (&'a str, &'a str)>,
) -> Deck {
    let (meta, content) = frontmatter(content);
    let setting = |key: &str| {
        meta.iter()
            .find(|(k, _)| k.eq_ignore_ascii_case(key))
            .map(|(_, v)| v.clone())
    };
    let props: Vec<(&str, &str)> = props.into_iter().collect();
    let prop = |key: &str| {
        props
            .iter()
            .find(|(k, v)| k.trim().eq_ignore_ascii_case(key) && !v.trim().is_empty())
            .map(|(_, v)| v.trim().to_string())
    };
    let theme = setting("theme")
        .or_else(|| prop("theme"))
        .filter(|t| !t.is_empty());
    let transition = setting("transition")
        .or_else(|| prop("transition"))
        .and_then(|t| Transition::parse(&t))
        .unwrap_or_default();

    let chunks = chunks(content);
    let mut slides: Vec<Slide> = chunks
        .iter()
        .map(|chunk| {
            let (body, notes) = speaker_notes(chunk);
            Slide::new(body, notes)
        })
        .filter(|s| !s.body.is_empty() || !s.notes.is_empty())
        .collect();
    let title = title.trim();
    let starts_with_h1 = slides
        .first()
        .and_then(|s| s.body.lines().find(|l| !l.trim().is_empty()))
        .and_then(heading)
        .is_some_and(|(level, _)| level == 1);
    if !title.is_empty() && !starts_with_h1 {
        slides.insert(0, Slide::new(&format!("# {title}"), ""));
    }
    if slides.is_empty() {
        slides.push(Slide::new("", ""));
    }
    Deck {
        slides,
        theme,
        transition,
    }
}

/// Leading `---` YAML-ish frontmatter: its `key: value` pairs and the content after it.
fn frontmatter(content: &str) -> (Vec<(String, String)>, &str) {
    let trimmed = content.trim_start_matches(['\n', '\r']);
    let Some(rest) = trimmed
        .strip_prefix("---\n")
        .or_else(|| trimmed.strip_prefix("---\r\n"))
    else {
        return (Vec::new(), content);
    };
    let mut offset = 0;
    for line in rest.split_inclusive('\n') {
        if line.trim_end() == "---" {
            let meta = rest[..offset]
                .lines()
                .filter_map(|l| l.split_once(':'))
                .map(|(k, v)| {
                    let v = v.trim().trim_matches(['"', '\'']);
                    (k.trim().to_string(), v.to_string())
                })
                .collect();
            return (meta, &rest[offset + line.len()..]);
        }
        offset += line.len();
    }
    (Vec::new(), content)
}

/// Lines with whether each is inside a code fence (fence lines count as inside).
fn fenced(content: &str) -> Vec<(&str, bool)> {
    let mut open: Option<&str> = None;
    content
        .lines()
        .map(|line| {
            let t = line.trim_start();
            let marker = ["```", "~~~"].into_iter().find(|m| t.starts_with(m));
            match (open, marker) {
                (None, Some(m)) => {
                    open = Some(m);
                    (line, true)
                }
                (Some(o), Some(m)) if o == m && t.trim_end() == m => {
                    open = None;
                    (line, true)
                }
                (o, _) => (line, o.is_some()),
            }
        })
        .collect()
}

/// The slides' sources: split at `---` lines, or at `#`/`##` headings when there are none.
fn chunks(content: &str) -> Vec<String> {
    let lines = fenced(content);
    let is_break = |(line, code): &(&str, bool)| !code && line.trim() == "---";
    let split_at: Box<dyn Fn(&(&str, bool)) -> bool> = if lines.iter().any(is_break) {
        Box::new(is_break)
    } else {
        Box::new(|(line, code): &(&str, bool)| {
            !code && heading(line).is_some_and(|(level, _)| level <= 2)
        })
    };
    let breaks_are_lines = lines.iter().any(is_break);
    let mut chunks = vec![String::new()];
    for entry in &lines {
        if split_at(entry) {
            chunks.push(String::new());
            if breaks_are_lines {
                continue;
            }
        }
        let chunk = chunks.last_mut().expect("never empty");
        chunk.push_str(entry.0);
        chunk.push('\n');
    }
    chunks
}

/// Splits a slide at its `Note:` line: (body, notes).
fn speaker_notes(chunk: &str) -> (&str, &str) {
    let mut offset = 0;
    for (line, code) in fenced(chunk) {
        let t = line.trim_start();
        if !code && t.len() >= 5 && t[..5].eq_ignore_ascii_case("note:") {
            let after = offset + (line.len() - t.len()) + 5;
            return (&chunk[..offset], &chunk[after.min(chunk.len())..]);
        }
        offset += line.len() + 1;
    }
    (chunk, "")
}

/// `## Title` → (2, "Title").
fn heading(line: &str) -> Option<(usize, &str)> {
    let level = line.bytes().take_while(|b| *b == b'#').count();
    if !(1..=6).contains(&level) {
        return None;
    }
    let rest = &line[level..];
    (rest.is_empty() || rest.starts_with(' ')).then(|| (level, rest.trim()))
}

/// Headings only, or an H1 with at most two short lines under it.
fn is_title_like(body: &str) -> bool {
    let lines: Vec<&str> = body.lines().filter(|l| !l.trim().is_empty()).collect();
    let Some(first) = lines.first() else {
        return false;
    };
    let plain = |l: &&str| {
        let t = l.trim_start();
        !t.starts_with(['-', '*', '>', '|', '`', '!', '<', '~'])
            && !t.chars().next().is_some_and(|c| c.is_ascii_digit())
            && t.len() <= 120
    };
    if lines.iter().all(|l| heading(l).is_some()) {
        return true;
    }
    heading(first).is_some_and(|(level, _)| level == 1)
        && lines.len() <= 3
        && lines.iter().all(plain)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bodies(deck: &Deck) -> Vec<&str> {
        deck.slides.iter().map(|s| s.body.as_str()).collect()
    }

    #[test]
    fn splits_at_rules_outside_code() {
        let deck = parse(
            "Talk",
            "# Hello\n\n---\n\n## Two\n```\n---\n```\n---\nthree",
            [],
        );
        assert_eq!(bodies(&deck), ["# Hello", "## Two\n```\n---\n```", "three"]);
    }

    #[test]
    fn adds_a_title_slide_unless_the_deck_starts_with_h1() {
        let deck = parse("Talk", "## Agenda\n- a\n---\nend", []);
        assert_eq!(bodies(&deck), ["# Talk", "## Agenda\n- a", "end"]);
        assert!(deck.slides[0].centered);
        assert!(!deck.slides[1].centered);
    }

    #[test]
    fn splits_at_headings_without_rules() {
        let deck = parse("Notes", "intro\n# One\ntext\n### sub\n## Two\nmore", []);
        assert_eq!(
            bodies(&deck),
            ["# Notes", "intro", "# One\ntext\n### sub", "## Two\nmore"]
        );
    }

    #[test]
    fn speaker_notes_and_frontmatter() {
        let deck = parse(
            "T",
            "---\ntheme: night\ntransition: fade\n---\n# Hi\nNote: say hi\nand wave\n---\nnote:x",
            [],
        );
        assert_eq!(deck.theme.as_deref(), Some("night"));
        assert_eq!(deck.transition, Transition::Fade);
        assert_eq!(deck.slides[0].body, "# Hi");
        assert_eq!(deck.slides[0].notes, "say hi\nand wave");
        assert_eq!(deck.slides[1].body, "");
        assert_eq!(deck.slides[1].notes, "x");
    }

    #[test]
    fn properties_set_the_theme() {
        let deck = parse("T", "# a", [("Theme", "paper")]);
        assert_eq!(deck.theme.as_deref(), Some("paper"));
        assert_eq!(deck.slides.len(), 1);
    }

    #[test]
    fn empty_note_is_one_slide() {
        assert_eq!(parse("", "", []).slides.len(), 1);
        assert_eq!(bodies(&parse("Only", "", [])), ["# Only"]);
    }

    #[test]
    fn next_heading() {
        let deck = parse("T", "# A\n---\ntext\n## B", []);
        assert_eq!(deck.slides[1].heading(), Some("B"));
    }
}
