//! Presenting a note as slides. [`parse`] turns the note's Markdown into a [`Deck`] (this file:
//! slide breaks, deck settings, per-slide directives, blocks and build steps); [`theme`] holds
//! the looks; [`show::Show`] is the running presentation (shared by every window showing it);
//! [`render`] draws a slide; [`view::Presenter`] is the main window's overlay (audience view or
//! speaker console) and [`audience::Audience`] the audience window on a second display.
//!
//! | Source | Becomes |
//! |---|---|
//! | `---` line (outside code) | slide break; with none at all, a slide per `#` / `##` heading |
//! | `Note:` line, `^ ` lines | speaker notes |
//! | frontmatter or note property | deck setting ([`Settings::set`]) |
//! | `<!-- key: value -->` line | slide directive (`layout`, `bg`, `theme`, `transition`, `hide`, …) |
//! | `<!-- column -->`, `[.column]`, `::right::` | column break |
//! | `. . .`, `<!-- pause -->` | build step: what follows appears on the next step |
//! | `+ item`, `<!-- fragment -->` / `<!-- element class="fragment" -->` at a line's end | an item / block of its own step |
//! | ```` ```lang {1|3-4} ```` | code with line highlights stepping through |
//! | `![bg](img)`, `![bg left 40%](img)` | background / side image; `![w:400](img)` a sized image |

/// Instructions for an LLM writing a deck in this syntax (**Copy slides prompt for AI**). Keep it
/// in step with [`parse`] and docs/guide/slides.md; the `prompt_example_parses` test checks its
/// example deck.
pub const PROMPT: &str = include_str!("prompt.md");

/// [`PROMPT`] followed by the user's own instructions, when there are any.
pub fn prompt(extra: &str) -> String {
    let extra = extra.trim();
    if extra.is_empty() {
        return PROMPT.to_string();
    }
    format!(
        "{}\n\n## The user's own instructions\n\nFollow these too. Where they conflict with the \
         guidance above, they win; the **Rule** items still hold.\n\n{extra}\n",
        PROMPT.trim_end()
    )
}

/// Puts the slides prompt (with Settings → Prompts' instructions) on the clipboard and says so.
pub fn copy_prompt(window: &mut gpui_kit::Window, cx: &mut gpui_kit::App) {
    use gpui_kit::component::WindowExt;
    let text = prompt(&crate::prefs::get(cx).slides_prompt);
    cx.write_to_clipboard(gpui_kit::ClipboardItem::new_string(text));
    window.push_notification(
        "Slides prompt copied: paste it into your AI tool with what the deck is about",
        cx,
    );
}

pub mod audience;
pub mod export;
pub mod render;
pub mod show;
pub mod theme;
pub mod view;

/// How slides change.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Transition {
    #[default]
    Slide,
    Fade,
    Zoom,
    None,
}

impl Transition {
    pub fn parse(value: &str) -> Option<Self> {
        match value.trim().to_ascii_lowercase().as_str() {
            "slide" | "slide-left" | "push" => Some(Self::Slide),
            "fade" | "dissolve" => Some(Self::Fade),
            "zoom" | "scale" => Some(Self::Zoom),
            "none" | "off" | "cut" => Some(Self::None),
            _ => None,
        }
    }
}

/// How a slide arranges its content.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Layout {
    /// Top-aligned, title first.
    #[default]
    Default,
    /// Everything centered.
    Center,
    /// Title slide: centered, larger, lines under the title muted.
    Cover,
    /// Section divider: a large heading, left, with an accent bar.
    Section,
    /// One big statement, centered.
    Statement,
    /// A large quote, centered.
    Quote,
}

impl Layout {
    pub fn parse(value: &str) -> Option<Self> {
        match value.trim().to_ascii_lowercase().as_str() {
            "default" | "top" | "content" => Some(Self::Default),
            "center" | "centered" | "middle" => Some(Self::Center),
            "cover" | "title" | "intro" | "lead" | "end" => Some(Self::Cover),
            "section" | "chapter" | "divider" => Some(Self::Section),
            "statement" | "big" | "fact" => Some(Self::Statement),
            "quote" => Some(Self::Quote),
            _ => None,
        }
    }

    pub fn centered(self) -> bool {
        matches!(
            self,
            Self::Center | Self::Cover | Self::Statement | Self::Quote
        )
    }
}

/// Deck-wide settings, from frontmatter or the note's properties.
#[derive(Clone, Debug, PartialEq)]
pub struct Settings {
    pub theme: Option<String>,
    pub transition: Transition,
    pub footer: Option<String>,
    pub numbers: bool,
    /// Every list builds item by item.
    pub incremental: bool,
    /// Planned length, in minutes: the console shows time left and pacing.
    pub duration: Option<f32>,
    /// Width over height.
    pub aspect: f32,
    /// Put a title slide first when the deck doesn't start with an H1.
    pub title_slide: bool,
    pub subtitle: Option<String>,
    pub author: Option<String>,
    pub date: Option<String>,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            theme: None,
            transition: Transition::Slide,
            footer: None,
            numbers: true,
            incremental: false,
            duration: None,
            aspect: 16. / 9.,
            title_slide: true,
            subtitle: None,
            author: None,
            date: None,
        }
    }
}

impl Settings {
    /// Applies one `key: value`; unknown keys are ignored.
    pub fn set(&mut self, key: &str, value: &str) {
        let value = value.trim();
        let text = || (!value.is_empty()).then(|| value.to_string());
        match normal_key(key).as_str() {
            "theme" => self.theme = text(),
            "transition" => {
                if let Some(t) = Transition::parse(value) {
                    self.transition = t;
                }
            }
            "footer" => self.footer = text(),
            "numbers" | "slidenumbers" | "paginate" | "slide-numbers" => {
                if let Some(b) = flag(value) {
                    self.numbers = b;
                }
            }
            "incremental" | "build-lists" | "buildlists" => {
                if let Some(b) = flag(value) {
                    self.incremental = b;
                }
            }
            "duration" | "time" | "timing" => self.duration = minutes(value),
            "aspect" | "aspect-ratio" | "aspectratio" | "size" => {
                if let Some(a) = aspect(value) {
                    self.aspect = a;
                }
            }
            "title-slide" | "titleslide" => {
                if let Some(b) = flag(value) {
                    self.title_slide = b;
                }
            }
            "subtitle" => self.subtitle = text(),
            "author" | "presenter" | "speaker" | "by" => self.author = text(),
            "date" => self.date = text(),
            _ => {}
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Deck {
    pub slides: Vec<Slide>,
    pub settings: Settings,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Slide {
    /// Content above the columns (all of it when there are none).
    pub header: Vec<Block>,
    pub columns: Vec<Column>,
    /// Speaker notes (Markdown).
    pub notes: String,
    pub layout: Layout,
    /// `bg:` color (`#hex` or a CSS color name).
    pub background: Option<String>,
    pub image: Option<SlideImage>,
    pub theme: Option<String>,
    pub transition: Option<Transition>,
    /// Skipped while presenting (still in the overview).
    pub hidden: bool,
    pub numbers: Option<bool>,
    pub footer: Option<String>,
    /// Build steps after the first view (0: shown all at once).
    pub steps: usize,
}

impl Slide {
    pub fn blocks(&self) -> impl Iterator<Item = &Block> {
        self.header
            .iter()
            .chain(self.columns.iter().flat_map(|c| c.blocks.iter()))
    }

    /// The slide's first heading, as plain text.
    pub fn heading(&self) -> Option<&str> {
        self.blocks().find_map(|b| match &b.kind {
            BlockKind::Markdown {
                text,
                heading: Some(_),
            } => Some(text.trim_start_matches('#').trim()),
            _ => None,
        })
    }

    pub fn is_empty(&self) -> bool {
        self.blocks().next().is_none() && self.image.is_none()
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Column {
    /// Share of the row (weights are relative to each other).
    pub weight: f32,
    pub blocks: Vec<Block>,
}

/// Space above a block, by what came before it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Gap {
    #[default]
    None,
    /// Between items of one list.
    Item,
    /// Under a heading.
    Heading,
    Paragraph,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Block {
    pub kind: BlockKind,
    /// The build step it appears at (0: from the start).
    pub step: usize,
    pub gap: Gap,
}

#[derive(Clone, Debug, PartialEq)]
pub enum BlockKind {
    /// Markdown drawn by the text view; `heading` = its level when it is one.
    Markdown {
        text: String,
        heading: Option<u8>,
    },
    Image(Image),
    Code(Code),
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Size {
    /// Points on a slide 1280 wide.
    Points(f32),
    /// Share of the space there is.
    Percent(f32),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Image {
    pub src: String,
    pub width: Option<Size>,
    pub height: Option<Size>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Code {
    pub lang: String,
    pub lines: Vec<String>,
    /// Lines to highlight from a step on (1-based, inclusive ranges; empty: none).
    pub highlights: Vec<(usize, Vec<(usize, usize)>)>,
}

impl Code {
    /// Highlighted ranges at `step` (none: every line plain).
    pub fn highlight_at(&self, step: usize) -> Option<&[(usize, usize)]> {
        self.highlights
            .iter()
            .rev()
            .find(|(at, _)| *at <= step)
            .map(|(_, r)| r.as_slice())
            .filter(|r| !r.is_empty())
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Side {
    #[default]
    Full,
    Left,
    Right,
}

/// A `![bg]` image behind the slide or beside its content.
#[derive(Clone, Debug, PartialEq)]
pub struct SlideImage {
    pub src: String,
    pub side: Side,
    /// Share of the width a side image takes.
    pub share: f32,
    /// Fit whole (`contain`) instead of covering.
    pub contain: bool,
    /// Darken it and use light text (`dim`, `dark`).
    pub dim: bool,
}

/// `title` = the note's title; `content` = its Markdown after the title line; `props` = its
/// properties (name, value).
pub fn parse<'a>(
    title: &str,
    content: &str,
    props: impl IntoIterator<Item = (&'a str, &'a str)>,
) -> Deck {
    let (meta, content) = frontmatter(content);
    let mut settings = Settings::default();
    for (k, v) in props {
        settings.set(k, v);
    }
    // Frontmatter in the body wins over properties.
    for (k, v) in &meta {
        settings.set(k, v);
    }

    let mut slides: Vec<Slide> = chunks(content)
        .iter()
        .map(|chunk| slide(chunk, &settings))
        .filter(|s| !s.is_empty() || !s.notes.is_empty())
        .collect();

    let title = title.trim();
    let starts_with_h1 = slides
        .first()
        .and_then(|s| s.header.first())
        .is_some_and(|b| {
            matches!(
                b.kind,
                BlockKind::Markdown {
                    heading: Some(1),
                    ..
                }
            )
        });
    if settings.title_slide && !title.is_empty() && !starts_with_h1 {
        let mut cover = format!("# {title}");
        if let Some(sub) = &settings.subtitle {
            cover.push_str(&format!("\n\n{sub}"));
        }
        let byline: Vec<&str> = [&settings.author, &settings.date]
            .into_iter()
            .flatten()
            .map(String::as_str)
            .collect();
        if !byline.is_empty() {
            cover.push_str(&format!("\n\n{}", byline.join(" · ")));
        }
        let mut cover = slide(&cover, &settings);
        cover.layout = Layout::Cover;
        slides.insert(0, cover);
    }
    if slides.is_empty() {
        slides.push(Slide::default());
    }
    Deck { slides, settings }
}

/// Leading `---` frontmatter: its `key: value` pairs and the content after it.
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
    let by_rule = lines.iter().any(is_break);
    let mut chunks = vec![String::new()];
    for entry in &lines {
        let split = if by_rule {
            is_break(entry)
        } else {
            !entry.1 && heading(entry.0).is_some_and(|(level, _)| level <= 2)
        };
        if split {
            chunks.push(String::new());
            if by_rule {
                continue;
            }
        }
        let chunk = chunks.last_mut().expect("never empty");
        chunk.push_str(entry.0);
        chunk.push('\n');
    }
    chunks
}

/// What a line is, for splitting a slide into blocks.
#[derive(Clone, Debug, PartialEq)]
enum Line {
    Text { text: String, fragment: bool },
    Blank,
    Pause,
    Column(f32),
}

/// One slide from its source.
fn slide(chunk: &str, settings: &Settings) -> Slide {
    let mut slide = Slide::default();
    let mut notes = Vec::new();
    let mut lines = Vec::new();
    let mut in_notes = false;
    let mut incremental = None;
    for (line, code) in fenced(chunk) {
        if in_notes {
            notes.push(line.to_string());
            continue;
        }
        if code {
            lines.push(Line::Text {
                text: line.to_string(),
                fragment: false,
            });
            continue;
        }
        let t = line.trim();
        if let Some(rest) = strip_ci(t, "note:").or_else(|| strip_ci(t, "notes:")) {
            in_notes = true;
            notes.push(rest.trim().to_string());
            continue;
        }
        if let Some(rest) = t.strip_prefix("^ ").or((t == "^").then_some("")) {
            notes.push(rest.to_string());
            continue;
        }
        if t.is_empty() {
            lines.push(Line::Blank);
            continue;
        }
        if t == ". . ." {
            lines.push(Line::Pause);
            continue;
        }
        if let Some(weight) = column_marker(t) {
            lines.push(Line::Column(weight));
            continue;
        }
        if let Some(body) = comment(t) {
            match directive(body, &mut slide, &mut incremental) {
                Some(Line::Pause) => lines.push(Line::Pause),
                Some(Line::Column(w)) => lines.push(Line::Column(w)),
                _ => {}
            }
            continue;
        }
        if let Some(image) = background(t) {
            slide.image = Some(image);
            continue;
        }
        let (text, fragment) = fragment_mark(line);
        lines.push(Line::Text {
            text: text.to_string(),
            fragment,
        });
    }
    slide.notes = notes.join("\n").trim().to_string();
    blocks(
        &lines,
        incremental.unwrap_or(settings.incremental),
        &mut slide,
    );
    if slide.layout == Layout::Default && slide.columns.is_empty() && slide.image.is_none() {
        if is_title_like(&slide.header) {
            slide.layout = Layout::Cover;
        }
    }
    slide
}

/// Applies a `<!-- … -->` directive to `slide` (`incremental`: the slide's own list setting);
/// pauses and column breaks come back as lines.
fn directive(body: &str, slide: &mut Slide, incremental: &mut Option<bool>) -> Option<Line> {
    let body = body.trim();
    let body = body
        .strip_prefix(".slide:")
        .or_else(|| body.strip_prefix("slide "))
        .unwrap_or(body)
        .trim();
    let lower = body.to_ascii_lowercase();
    if lower == "pause" || lower == "fragment" {
        return Some(Line::Pause);
    }
    if let Some(w) = column_marker(&format!("<!--{body}-->")) {
        return Some(Line::Column(w));
    }
    for (key, value) in attributes(body) {
        let value = value.as_str();
        match normal_key(&key).as_str() {
            "layout" | "class" => {
                if let Some(layout) = value.split_whitespace().find_map(Layout::parse) {
                    slide.layout = layout;
                }
            }
            "bg" | "background" | "background-color" | "backgroundcolor" => {
                if is_color(value) {
                    slide.background = Some(value.to_string());
                } else if !value.is_empty() {
                    slide.image = Some(SlideImage {
                        src: value.to_string(),
                        side: Side::Full,
                        share: 0.5,
                        contain: false,
                        dim: false,
                    });
                }
            }
            "theme" => slide.theme = Some(value.to_string()),
            "transition" => slide.transition = Transition::parse(value),
            "hide" | "hidden" | "skip" => slide.hidden = flag(value).unwrap_or(true),
            "numbers" | "paginate" | "slidenumbers" => slide.numbers = flag(value),
            "footer" => slide.footer = Some(value.to_string()),
            "incremental" | "build-lists" => *incremental = Some(flag(value).unwrap_or(true)),
            _ => {}
        }
    }
    None
}

/// `key: value`, `key=value key2="v 2"` or a bare `key`.
fn attributes(body: &str) -> Vec<(String, String)> {
    let body = body.trim_start_matches('_');
    if body.contains('=') {
        let mut out = Vec::new();
        let mut rest = body.trim();
        while let Some(eq) = rest.find('=') {
            let key = rest[..eq].trim().to_string();
            let after = rest[eq + 1..].trim_start();
            let (value, next) = if let Some(q) = after.strip_prefix('"') {
                let end = q.find('"').unwrap_or(q.len());
                (&q[..end], &q[(end + 1).min(q.len())..])
            } else {
                let end = after.find(char::is_whitespace).unwrap_or(after.len());
                (&after[..end], &after[end..])
            };
            out.push((key, value.to_string()));
            rest = next.trim_start();
        }
        return out;
    }
    match body.split_once(':') {
        Some((k, v)) => vec![(k.trim().to_string(), v.trim().to_string())],
        None => vec![(body.trim().to_string(), String::new())],
    }
}

/// `<!-- column -->`, `<!-- column: 40% -->`, `[.column]`, `::left::`, `::right::`; its weight.
fn column_marker(line: &str) -> Option<f32> {
    let t = line.trim();
    if t == "::left::" || t == "::right::" || t == "[.column]" {
        return Some(1.);
    }
    let inner = comment(t).map(str::trim).or_else(|| {
        t.strip_prefix("[.column:")
            .and_then(|r| r.strip_suffix(']'))
    })?;
    let rest = inner
        .strip_prefix("column")
        .or_else(|| inner.strip_prefix("col"))
        .or_else(|| (!t.starts_with("<!--")).then_some(inner))?;
    let rest = rest.trim().trim_start_matches([':', '=']).trim();
    if rest.is_empty() {
        return Some(1.);
    }
    let number: String = rest
        .chars()
        .filter(|c| c.is_ascii_digit() || *c == '.')
        .collect();
    number.parse::<f32>().ok().filter(|w| *w > 0.).or(Some(1.))
}

/// The text inside `<!-- … -->` when that is the whole line.
fn comment(line: &str) -> Option<&str> {
    line.strip_prefix("<!--")?.strip_suffix("-->")
}

/// Strips a trailing fragment annotation: (text, is a fragment).
fn fragment_mark(line: &str) -> (&str, bool) {
    let t = line.trim_end();
    if let Some(start) = t.rfind("<!--")
        && t.ends_with("-->")
    {
        let inner = t[start + 4..t.len() - 3].to_ascii_lowercase();
        if inner.contains("fragment") {
            return (t[..start].trim_end(), true);
        }
    }
    (line, false)
}

/// `![bg …](src)` alone on a line.
fn background(line: &str) -> Option<SlideImage> {
    let (alt, src) = single_image(line)?;
    let mut tokens = alt.split_whitespace().map(str::to_ascii_lowercase);
    if !tokens.any(|t| t == "bg" || t == "background") {
        return None;
    }
    let mut image = SlideImage {
        src,
        side: Side::Full,
        share: 0.5,
        contain: false,
        dim: false,
    };
    for token in alt.split_whitespace().map(str::to_ascii_lowercase) {
        let (word, pct) = match token.split_once(':') {
            Some((w, p)) => (w.to_string(), p.to_string()),
            None => (token.clone(), String::new()),
        };
        match word.as_str() {
            "left" => image.side = Side::Left,
            "right" => image.side = Side::Right,
            "contain" | "fit" => image.contain = true,
            "dim" | "dark" | "darken" => image.dim = true,
            _ => {}
        }
        if let Some(p) = percent(&pct).or_else(|| percent(&token)) {
            image.share = (p / 100.).clamp(0.1, 0.9);
        }
    }
    Some(image)
}

/// `![alt](src)` and nothing else on the line: (alt, src).
fn single_image(line: &str) -> Option<(String, String)> {
    let t = line.trim();
    let rest = t.strip_prefix("![")?;
    let close = rest.find("](")?;
    let alt = &rest[..close];
    let after = &rest[close + 2..];
    let end = after.find(')')?;
    if !after[end + 1..].trim().is_empty() {
        return None;
    }
    let src = after[..end].trim();
    let src = src.split_once(" \"").map_or(src, |(s, _)| s).trim();
    Some((alt.to_string(), src.trim_matches(['<', '>']).to_string()))
}

/// A sized image (`w:400`, `width:50%`, `h:300`); none when it has no size.
fn sized_image(line: &str) -> Option<Image> {
    let (alt, src) = single_image(line)?;
    let mut image = Image {
        src,
        width: None,
        height: None,
    };
    for token in alt.split_whitespace() {
        let Some((key, value)) = token.split_once(':') else {
            continue;
        };
        let size = percent(value).map(|p| Size::Percent(p / 100.)).or_else(|| {
            value
                .trim_end_matches("px")
                .parse::<f32>()
                .ok()
                .map(Size::Points)
        });
        match key.to_ascii_lowercase().as_str() {
            "w" | "width" => image.width = size,
            "h" | "height" => image.height = size,
            _ => {}
        }
    }
    Some(image)
}

fn percent(s: &str) -> Option<f32> {
    s.strip_suffix('%')?.parse().ok()
}

/// Splits a slide's lines into blocks (header, then columns) and numbers their build steps.
fn blocks(lines: &[Line], incremental: bool, slide: &mut Slide) {
    struct Builder {
        /// Highest step handed out, and the one ordinary blocks appear at (pauses raise it).
        top: usize,
        base: usize,
        pause: bool,
    }
    let mut b = Builder {
        top: 0,
        base: 0,
        pause: false,
    };
    let mut container: Vec<Block> = Vec::new();
    let mut prev: Option<(bool, bool)> = None; // (list item, heading) of the last block
    let mut blank_before = false;
    let mut columns: Vec<Column> = Vec::new();
    let mut weight = 1.;
    let mut header: Option<Vec<Block>> = None;

    let mut i = 0;
    let text_at = |i: usize| match lines.get(i) {
        Some(Line::Text { text, .. }) => Some(text.as_str()),
        _ => None,
    };
    while i < lines.len() {
        match &lines[i] {
            Line::Blank => {
                blank_before = true;
                i += 1;
                continue;
            }
            Line::Pause => {
                b.pause = true;
                i += 1;
                continue;
            }
            Line::Column(w) => {
                if header.is_none() {
                    header = Some(std::mem::take(&mut container));
                } else {
                    columns.push(Column {
                        weight,
                        blocks: std::mem::take(&mut container),
                    });
                }
                weight = *w;
                prev = None;
                i += 1;
                continue;
            }
            Line::Text { .. } => {}
        }
        let first = text_at(i).unwrap_or_default();
        let t = first.trim_start();
        let mut fragment = false;
        let mut take = |i: usize| {
            if let Some(Line::Text { fragment: f, .. }) = lines.get(i) {
                fragment |= *f;
            }
        };
        let (kind, list, plus) = if let Some(fence) =
            ["```", "~~~"].into_iter().find(|f| t.starts_with(f))
        {
            take(i);
            i += 1;
            let mut body = Vec::new();
            while let Some(line) = text_at(i) {
                i += 1;
                if line.trim_start().starts_with(fence) && line.trim() == fence {
                    break;
                }
                body.push(line.to_string());
            }
            (code_block(first, &body), false, false)
        } else if let Some((level, _)) = heading(t) {
            take(i);
            i += 1;
            (
                BlockKind::Markdown {
                    text: t.to_string(),
                    heading: Some(level as u8),
                },
                false,
                false,
            )
        } else if let Some((marker_len, plus)) = list_marker(first) {
            take(i);
            let indent = first.len() - t.len();
            let mut text = if plus {
                format!("{}- {}", &first[..indent], &t[marker_len..])
            } else {
                first.to_string()
            };
            i += 1;
            // Continuation: indented lines (after blanks too) and lazy lines.
            loop {
                let mut j = i;
                while matches!(lines.get(j), Some(Line::Blank)) {
                    j += 1;
                }
                let Some(next) = text_at(j) else { break };
                let next_indent = next.len() - next.trim_start().len();
                let blank = j > i;
                let continues = next_indent > indent
                    || (!blank && list_marker(next).is_none() && !starts_block(next.trim_start()));
                if !continues {
                    break;
                }
                for _ in i..j {
                    text.push('\n');
                }
                take(j);
                text.push('\n');
                text.push_str(next);
                i = j + 1;
            }
            (
                BlockKind::Markdown {
                    text,
                    heading: None,
                },
                true,
                plus,
            )
        } else if let Some(image) = sized_image(first) {
            take(i);
            i += 1;
            (BlockKind::Image(image), false, false)
        } else {
            // Paragraph, table or quote: up to a blank line or another block.
            let table = t.starts_with('|');
            let quote = t.starts_with('>');
            let mut text = vec![first.to_string()];
            take(i);
            i += 1;
            while let Some(next) = text_at(i) {
                let nt = next.trim_start();
                let same = if table {
                    nt.starts_with('|')
                } else if quote {
                    nt.starts_with('>') || !starts_block(nt)
                } else {
                    !starts_block(nt) && list_marker(next).is_none()
                };
                if !same {
                    break;
                }
                take(i);
                text.push(next.to_string());
                i += 1;
            }
            (
                BlockKind::Markdown {
                    text: text.join("\n"),
                    heading: None,
                },
                false,
                false,
            )
        };

        let is_heading = matches!(
            kind,
            BlockKind::Markdown {
                heading: Some(_),
                ..
            }
        );
        let gap = match prev {
            None => Gap::None,
            Some((true, _)) if list && !blank_before => Gap::Item,
            Some((_, true)) => Gap::Heading,
            _ => Gap::Paragraph,
        };
        if b.pause {
            b.top += 1;
            b.base = b.top;
            b.pause = false;
        }
        let builds = fragment || (list && (plus || incremental));
        let step = if builds {
            b.top += 1;
            b.top
        } else {
            b.base
        };
        let kind = match kind {
            BlockKind::Code(mut code) => {
                // The first highlight shows with the block; each further one is a step.
                for (n, h) in code.highlights.iter_mut().enumerate() {
                    h.0 = if n == 0 {
                        step
                    } else {
                        b.top += 1;
                        b.top
                    };
                }
                BlockKind::Code(code)
            }
            other => other,
        };
        container.push(Block { kind, step, gap });
        prev = Some((list, is_heading));
        blank_before = false;
    }
    match header {
        None => slide.header = container,
        Some(h) => {
            slide.header = h;
            columns.push(Column {
                weight,
                blocks: container,
            });
            columns.retain(|c| !c.blocks.is_empty());
            slide.columns = columns;
        }
    }
    slide.steps = b.top;
}

/// A fenced code block: plain-text code with line-highlight steps, or Markdown for fences the
/// text view draws itself (Mermaid, custom blocks).
fn code_block(open: &str, body: &[String]) -> BlockKind {
    let info = open.trim_start().trim_start_matches(['`', '~']).trim();
    let lang = info
        .split(|c: char| c.is_whitespace() || c == '{' || c == '[')
        .next()
        .unwrap_or_default()
        .to_string();
    if matches!(
        lang.to_ascii_lowercase().as_str(),
        "mermaid" | "block" | "input"
    ) {
        let fence: String = open
            .trim_start()
            .chars()
            .take_while(|c| *c == '`' || *c == '~')
            .collect();
        return BlockKind::Markdown {
            text: format!("{}\n{}\n{fence}", open.trim_start(), body.join("\n")),
            heading: None,
        };
    }
    let spec = info
        .find(['{', '['])
        .map(|start| {
            let close = if info[start..].starts_with('{') {
                '}'
            } else {
                ']'
            };
            let end = info[start..].find(close).map_or(info.len(), |e| start + e);
            &info[start + 1..end]
        })
        .unwrap_or("");
    let highlights = spec
        .split('|')
        .filter(|s| !s.trim().is_empty())
        .map(|part| (0, line_ranges(part)))
        .collect();
    BlockKind::Code(Code {
        lang,
        lines: body.to_vec(),
        highlights,
    })
}

/// `1,3-5` → [(1,1),(3,5)]; `all`/`*`/`none` → [] (no highlight).
fn line_ranges(spec: &str) -> Vec<(usize, usize)> {
    spec.split(',')
        .filter_map(|part| {
            let part = part.trim();
            match part.split_once('-') {
                Some((a, b)) => Some((a.trim().parse().ok()?, b.trim().parse().ok()?)),
                None => part.parse().ok().map(|n| (n, n)),
            }
        })
        .collect()
}

/// A list item's marker: (length including the space, is a `+` item).
fn list_marker(line: &str) -> Option<(usize, bool)> {
    let t = line.trim_start();
    for marker in ["- ", "* ", "+ "] {
        if t.starts_with(marker) {
            return Some((2, marker == "+ "));
        }
    }
    let digits = t.bytes().take_while(u8::is_ascii_digit).count();
    if digits > 0 && digits < 10 {
        let rest = &t[digits..];
        if rest.starts_with(". ") || rest.starts_with(") ") {
            return Some((digits + 2, false));
        }
    }
    None
}

/// Lines that end a paragraph: headings, fences, tables, quotes, images alone, HTML.
fn starts_block(t: &str) -> bool {
    heading(t).is_some()
        || t.starts_with("```")
        || t.starts_with("~~~")
        || t.starts_with('|')
        || t.starts_with('>')
        || single_image(t).is_some()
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

/// Headings only, or an H1 with at most two short plain lines under it.
fn is_title_like(blocks: &[Block]) -> bool {
    let heading_of = |b: &Block| match &b.kind {
        BlockKind::Markdown { heading, .. } => *heading,
        _ => None,
    };
    let Some(first) = blocks.first() else {
        return false;
    };
    if blocks.iter().all(|b| heading_of(b).is_some()) {
        return true;
    }
    heading_of(first) == Some(1)
        && blocks.len() <= 3
        && blocks[1..].iter().all(|b| match &b.kind {
            BlockKind::Markdown { text, heading } => {
                heading.is_some()
                    || (list_marker(text).is_none()
                        && !text.trim_start().starts_with(['|', '>', '`', '<'])
                        && text.lines().count() <= 2
                        && text.len() <= 160)
            }
            _ => false,
        })
}

fn strip_ci<'a>(s: &'a str, prefix: &str) -> Option<&'a str> {
    s.get(..prefix.len())
        .filter(|head| head.eq_ignore_ascii_case(prefix))
        .map(|_| &s[prefix.len()..])
}

fn normal_key(key: &str) -> String {
    key.trim()
        .trim_start_matches('_')
        .to_ascii_lowercase()
        .replace([' ', '_'], "-")
}

fn flag(value: &str) -> Option<bool> {
    match value.trim().to_ascii_lowercase().as_str() {
        "" | "true" | "yes" | "on" | "1" | "all" => Some(true),
        "false" | "no" | "off" | "0" | "none" => Some(false),
        _ => None,
    }
}

/// `20`, `20m`, `20 min`, `1h`, `1h30m`, `45:00` → minutes.
fn minutes(value: &str) -> Option<f32> {
    let v = value.trim().to_ascii_lowercase();
    if let Some((m, s)) = v.split_once(':') {
        return Some(m.trim().parse::<f32>().ok()? + s.trim().parse::<f32>().ok()? / 60.);
    }
    let mut total = 0.;
    let mut number = String::new();
    let mut any = false;
    for c in v.chars() {
        if c.is_ascii_digit() || c == '.' {
            number.push(c);
            continue;
        }
        if number.is_empty() {
            continue;
        }
        let n: f32 = number.parse().ok()?;
        number.clear();
        any = true;
        total += match c {
            'h' => n * 60.,
            's' => n / 60.,
            _ => n,
        };
    }
    if !number.is_empty() {
        total += number.parse::<f32>().ok()?;
        any = true;
    }
    (any && total > 0.).then_some(total)
}

/// `16:9`, `4/3`, `16x10` → width over height.
fn aspect(value: &str) -> Option<f32> {
    let (w, h) = value.trim().split_once([':', '/', 'x'])?;
    let (w, h) = (w.trim().parse::<f32>().ok()?, h.trim().parse::<f32>().ok()?);
    (w > 0. && h > 0.).then(|| (w / h).clamp(1., 3.))
}

/// A color a `bg:` names: `#hex`, `rgb(…)`, or a common CSS name.
pub fn is_color(value: &str) -> bool {
    let v = value.trim().to_ascii_lowercase();
    v.starts_with('#') || v.starts_with("rgb") || v.starts_with("hsl") || named_color(&v).is_some()
}

/// A few CSS color names, as RGB.
pub fn named_color(name: &str) -> Option<u32> {
    Some(match name {
        "black" => 0x000000,
        "white" => 0xffffff,
        "red" => 0xd64545,
        "green" => 0x2f9e58,
        "blue" => 0x2a76dd,
        "navy" => 0x1b2a4a,
        "teal" => 0x1f7a7a,
        "purple" => 0x6b48c8,
        "orange" => 0xe07b24,
        "yellow" => 0xf2c94c,
        "gray" | "grey" => 0x808080,
        "aquamarine" => 0x7fffd4,
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The prompt's example deck uses the features it teaches, and they parse as described.
    #[test]
    fn prompt_example_parses() {
        let example = PROMPT
            .split_once("## Example\n\n````markdown\n")
            .and_then(|(_, rest)| rest.rsplit_once("\n````"))
            .map(|(deck, _)| deck)
            .expect("an example deck at the end of the prompt");
        let deck = parse("Search revamp", example, []);
        let s = &deck.settings;
        assert_eq!(s.footer.as_deref(), Some("Search revamp · Q3"));
        assert_eq!(s.duration, Some(15.));
        let layouts: Vec<Layout> = deck.slides.iter().map(|s| s.layout).collect();
        use Layout::*;
        // The cover is the deck's own `#` slide: no generated title slide.
        assert_eq!(
            layouts,
            [
                Cover, Section, Default, Statement, Default, Default, Default, Default, Cover
            ]
        );
        let headings: Vec<&str> = deck.slides.iter().filter_map(Slide::heading).collect();
        assert_eq!(headings[0], "Search revamp");
        assert_eq!(headings[2], "Search is too slow");
        assert_eq!(deck.slides[2].steps, 3);
        assert!(deck.slides[2].notes.starts_with("Lead with"));
        assert_eq!(deck.slides[4].columns.len(), 2);
        assert!(deck.slides[5].blocks().any(|b| matches!(&b.kind,
            BlockKind::Markdown { text, .. } if text.starts_with("```mermaid"))));
        let code = deck.slides[6].blocks().find_map(|b| match &b.kind {
            BlockKind::Code(c) => Some(c),
            _ => None,
        });
        assert_eq!(code.map(|c| c.highlights.len()), Some(2));
        assert!(!deck.slides[6].notes.is_empty());
        assert_eq!(deck.slides[7].steps, 1);
    }

    #[test]
    fn prompt_with_user_instructions() {
        assert_eq!(prompt("  \n"), PROMPT);
        let full = prompt("Use the night theme.\n");
        assert!(full.starts_with(PROMPT.trim_end()));
        assert!(full.ends_with("## The user's own instructions\n\nFollow these too. Where they conflict with the guidance above, they win; the **Rule** items still hold.\n\nUse the night theme.\n"));
    }

    fn texts(blocks: &[Block]) -> Vec<String> {
        blocks
            .iter()
            .map(|b| match &b.kind {
                BlockKind::Markdown { text, .. } => text.clone(),
                BlockKind::Image(i) => format!("img:{}", i.src),
                BlockKind::Code(c) => format!("code:{}", c.lang),
            })
            .collect()
    }

    fn steps(blocks: &[Block]) -> Vec<usize> {
        blocks.iter().map(|b| b.step).collect()
    }

    #[test]
    fn splits_at_rules_outside_code() {
        let deck = parse(
            "Talk",
            "# Hello\n\n---\n\n## Two\n```\n---\n```\n---\nthree",
            [],
        );
        assert_eq!(deck.slides.len(), 3);
        assert_eq!(texts(&deck.slides[1].header), ["## Two", "code:"]);
        assert_eq!(texts(&deck.slides[2].header), ["three"]);
    }

    #[test]
    fn title_slide_from_settings() {
        let deck = parse(
            "Talk",
            "---\nsubtitle: A tour\nauthor: Sam\ndate: May 2\n---\n## Agenda\n- a",
            [],
        );
        assert_eq!(deck.slides[0].layout, Layout::Cover);
        assert_eq!(
            texts(&deck.slides[0].header),
            ["# Talk", "A tour", "Sam · May 2"]
        );
        let none = parse("Talk", "---\ntitle-slide: false\n---\n## A", []);
        assert_eq!(none.slides.len(), 1);
    }

    #[test]
    fn splits_at_headings_without_rules() {
        let deck = parse("Notes", "intro\n# One\ntext\n### sub\n## Two\nmore", []);
        assert_eq!(deck.slides.len(), 4);
        assert_eq!(texts(&deck.slides[2].header), ["# One", "text", "### sub"]);
    }

    #[test]
    fn notes_in_both_forms() {
        let deck = parse("T", "# Hi\n^ first\nbody\nNote: say hi\nand wave", []);
        assert_eq!(texts(&deck.slides[0].header), ["# Hi", "body"]);
        assert_eq!(deck.slides[0].notes, "first\nsay hi\nand wave");
    }

    #[test]
    fn plus_items_and_pauses_build() {
        let deck = parse(
            "T",
            "# A\n---\n## B\n+ one\n+ two\n  nested\n\ntext\n. . .\nlater\n- plain",
            [],
        );
        let s = &deck.slides[1];
        assert_eq!(
            texts(&s.header),
            [
                "## B",
                "- one",
                "- two\n  nested",
                "text",
                "later",
                "- plain"
            ]
        );
        assert_eq!(steps(&s.header), [0, 1, 2, 0, 3, 3]);
        assert_eq!(s.steps, 3);
        assert_eq!(s.header[2].gap, Gap::Item);
        assert_eq!(s.header[1].gap, Gap::Heading);
    }

    #[test]
    fn incremental_and_fragment_comments() {
        let deck = parse(
            "T",
            "---\nincremental: true\n---\n# A\n---\n- a\n- b\n\nshown <!-- .element: class=\"fragment\" -->",
            [],
        );
        let s = &deck.slides[1];
        assert_eq!(texts(&s.header), ["- a", "- b", "shown"]);
        assert_eq!(steps(&s.header), [1, 2, 3]);
        let off = parse("T", "# A\n---\n<!-- incremental -->\n- a\n- b", []);
        assert_eq!(off.slides[1].steps, 2);
    }

    #[test]
    fn columns_and_directives() {
        let deck = parse(
            "T",
            "# A\n---\n<!-- layout: section -->\n<!-- bg: #102030 -->\n<!-- hide -->\n## Two\n<!-- column: 2 -->\nleft\n[.column]\nright",
            [],
        );
        let s = &deck.slides[1];
        assert_eq!(s.layout, Layout::Section);
        assert_eq!(s.background.as_deref(), Some("#102030"));
        assert!(s.hidden);
        assert_eq!(texts(&s.header), ["## Two"]);
        assert_eq!(s.columns.len(), 2);
        assert_eq!(s.columns[0].weight, 2.);
        assert_eq!(texts(&s.columns[1].blocks), ["right"]);
    }

    #[test]
    fn images() {
        let deck = parse(
            "T",
            "# A\n---\n![bg right 40% dim](a.png)\n## Two\n![w:300 h:50%](b.png)\n![photo](c.png)",
            [],
        );
        let s = &deck.slides[1];
        let bg = s.image.as_ref().unwrap();
        assert_eq!((bg.side, bg.share, bg.dim), (Side::Right, 0.4, true));
        let BlockKind::Image(img) = &s.header[1].kind else {
            panic!()
        };
        assert_eq!(img.width, Some(Size::Points(300.)));
        assert_eq!(img.height, Some(Size::Percent(0.5)));
        assert_eq!(texts(&s.header)[2], "img:c.png");
    }

    #[test]
    fn code_highlight_steps() {
        let deck = parse(
            "T",
            "# A\n---\n## C\n```rust {1|2-3|all}\na\nb\nc\n```\nafter",
            [],
        );
        let s = &deck.slides[1];
        let BlockKind::Code(code) = &s.header[1].kind else {
            panic!()
        };
        assert_eq!(code.highlights[0], (0, vec![(1, 1)]));
        assert_eq!(code.highlights[1], (1, vec![(2, 3)]));
        assert_eq!(s.steps, 2);
        assert_eq!(code.highlight_at(2), None);
        assert_eq!(code.highlight_at(1), Some(&[(2, 3)][..]));
        // Mermaid stays Markdown for the text view.
        let m = parse("T", "# A\n```mermaid\ngraph LR\n```", []);
        assert!(texts(&m.slides[0].header)[1].starts_with("```mermaid"));
    }

    #[test]
    fn settings_parse() {
        let mut s = Settings::default();
        s.set("Duration", "1h30m");
        s.set("aspect", "4:3");
        s.set("paginate", "false");
        s.set("footer", "Acme · Q3");
        assert_eq!(s.duration, Some(90.));
        assert!((s.aspect - 4. / 3.).abs() < 1e-4);
        assert!(!s.numbers);
        assert_eq!(s.footer.as_deref(), Some("Acme · Q3"));
        assert_eq!(minutes("45:30"), Some(45.5));
        assert_eq!(minutes("20 min"), Some(20.));
        let deck = parse("T", "# a", [("Theme", "paper")]);
        assert_eq!(deck.settings.theme.as_deref(), Some("paper"));
    }

    #[test]
    fn title_like_slides_center() {
        let deck = parse("T", "# Big\nsub line\n---\n# Two\n- list", []);
        assert_eq!(deck.slides[0].layout, Layout::Cover);
        assert_eq!(deck.slides[1].layout, Layout::Default);
    }
}
