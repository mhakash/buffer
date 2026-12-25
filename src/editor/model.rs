//! A Markdown body (note or task notes) as Notion-style blocks. `parse` cuts Markdown into blocks and
//! `Doc::to_markdown` writes them back; blocks that were never edited keep their source byte for
//! byte, so opening a note (or editing one block) never reformats the rest of the file.

use std::ops::Range;

/// What a block is. Text kinds (`is_text`) edit inline; `Code` and `Raw` edit their source.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Kind {
    Paragraph,
    /// Level 1–6 (the editor offers 1–3).
    Heading(u8),
    Bullet,
    Numbered,
    Todo(bool),
    Quote,
    /// Fenced code; the string is the info string (language), e.g. `mermaid`.
    Code(String),
    Divider,
    /// A Markdown table (GFM pipes); the text is its source, cells via `Table`.
    Table,
    /// Anything else (HTML, frontmatter, malformed tables): shown rendered, edited as Markdown.
    Raw,
    /// A sub-page: a line holding only `[Title](<note id>.md)`. The text is the title.
    Page(u64),
}

impl Kind {
    pub fn is_list(&self) -> bool {
        matches!(self, Kind::Bullet | Kind::Numbered | Kind::Todo(_))
    }

    /// Edited as inline Markdown with the block's own marker drawn by the editor.
    pub fn is_text(&self) -> bool {
        !matches!(
            self,
            Kind::Code(_) | Kind::Divider | Kind::Table | Kind::Raw | Kind::Page(_)
        )
    }

    /// A ```mermaid fence, rendered as a diagram.
    pub fn is_diagram(&self) -> bool {
        matches!(self, Kind::Code(lang) if lang.eq_ignore_ascii_case("mermaid"))
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Block {
    pub id: u64,
    pub kind: Kind,
    /// Nesting level of list items.
    pub indent: usize,
    /// Inline Markdown for text kinds; the code for `Code`; the source for `Raw`.
    pub text: String,
    /// Original source while untouched; written back verbatim.
    src: Option<String>,
    /// Blank lines before the block in the source; `None` for new blocks.
    gap: Option<usize>,
}

impl Block {
    pub fn new(id: u64, kind: Kind, text: impl Into<String>) -> Self {
        Self {
            id,
            kind,
            indent: 0,
            text: text.into(),
            src: None,
            gap: None,
        }
    }

    /// An empty paragraph: one extra blank line.
    fn is_spacer(&self) -> bool {
        self.kind == Kind::Paragraph && self.text.is_empty()
    }

    pub fn set_text(&mut self, text: impl Into<String>) {
        let text = text.into();
        if text != self.text {
            self.text = text;
            self.src = None;
        }
    }

    pub fn set_kind(&mut self, kind: Kind) {
        if kind != self.kind {
            if !kind.is_list() {
                self.indent = 0;
            }
            if kind == Kind::Divider {
                self.text.clear();
            }
            if kind == Kind::Table {
                // Any text becomes a valid table (a line per row); nothing, a 3×3 one.
                let table = if self.text.trim().is_empty() {
                    Table::new(3, 3)
                } else {
                    Table::parse(&self.text)
                };
                self.text = table.to_markdown();
            }
            self.kind = kind;
            self.src = None;
        }
    }

    /// Write the block from its fields on save (e.g. renumber after a move).
    pub fn touch(&mut self) {
        self.src = None;
    }

    pub fn set_indent(&mut self, indent: usize) {
        if indent != self.indent {
            self.indent = indent;
            self.src = None;
        }
    }

    /// Markdown for this block; `number` is its position in a numbered list.
    fn markdown(&self, number: usize) -> String {
        if let Some(src) = &self.src {
            return src.clone();
        }
        let pad = "  ".repeat(self.indent);
        let item = |marker: &str| {
            let cont = format!("\n{pad}{}", " ".repeat(marker.len()));
            format!("{pad}{marker}{}", self.text.replace('\n', &cont))
        };
        match &self.kind {
            Kind::Paragraph | Kind::Table | Kind::Raw => self.text.clone(),
            Kind::Heading(level) => format!(
                "{} {}",
                "#".repeat(*level as usize),
                self.text.replace('\n', " ")
            ),
            Kind::Bullet => item("- "),
            Kind::Numbered => item(&format!("{number}. ")),
            Kind::Todo(done) => item(if *done { "- [x] " } else { "- [ ] " }),
            Kind::Quote => self
                .text
                .lines()
                .map(|l| {
                    if l.is_empty() {
                        ">".into()
                    } else {
                        format!("> {l}")
                    }
                })
                .collect::<Vec<_>>()
                .join("\n"),
            Kind::Code(lang) => format!("```{lang}\n{}\n```", self.text),
            Kind::Divider => "---".into(),
            Kind::Page(id) => page_markdown(*id, &self.text),
        }
    }

    /// The block alone as Markdown, for rendering it (code fences, raw blocks).
    pub fn source(&self) -> String {
        self.markdown(1)
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Doc {
    pub blocks: Vec<Block>,
    /// Text after the last block (trailing newlines), kept as it was.
    tail: String,
    next_id: u64,
}

impl Doc {
    pub fn next_id(&mut self) -> u64 {
        self.next_id += 1;
        self.next_id
    }

    /// A new block, ready to insert.
    pub fn block(&mut self, kind: Kind, text: impl Into<String>) -> Block {
        Block::new(self.next_id(), kind, text)
    }

    /// 1-based position of each numbered item within its list (0 for other blocks).
    pub fn numbers(&self) -> Vec<usize> {
        let mut counters: Vec<usize> = Vec::new();
        self.blocks
            .iter()
            .map(|b| {
                if !b.kind.is_list() {
                    counters.clear();
                    return 0;
                }
                counters.truncate(b.indent + 1);
                counters.resize(b.indent + 1, 0);
                if b.kind == Kind::Numbered {
                    counters[b.indent] += 1;
                    counters[b.indent]
                } else {
                    counters[b.indent] = 0;
                    0
                }
            })
            .collect()
    }

    /// Each empty paragraph is one extra blank line: `parse` turns blank lines beyond the one
    /// Markdown needs between blocks into empty paragraphs, so deliberate spacing is kept (and
    /// shown) by the rich editor, and written back the same way.
    pub fn to_markdown(&self) -> String {
        self.write(None)
    }

    /// The Markdown and where each written block sits in it: (block index, byte range).
    pub fn to_markdown_spans(&self) -> (String, Vec<(usize, Range<usize>)>) {
        let mut spans = Vec::new();
        let out = self.write(Some(&mut spans));
        (out, spans)
    }

    /// Byte offset in `to_markdown()` of source offset `caret` in block `ix`'s text.
    pub fn source_offset(&self, ix: usize, caret: usize) -> Option<usize> {
        let (_, spans) = self.to_markdown_spans();
        let (_, span) = spans.iter().find(|(i, _)| *i == ix)?;
        let number = self.numbers()[ix];
        Some(span.start + caret_in_markdown(&self.blocks[ix], number, caret))
    }

    /// The block holding byte `offset` of `to_markdown()` (the next one when it falls between
    /// blocks) and the source offset in its text that lands there.
    pub fn block_at(&self, offset: usize) -> Option<(usize, usize)> {
        let (_, spans) = self.to_markdown_spans();
        let (ix, span) = spans
            .iter()
            .find(|(_, span)| offset <= span.end)
            .or(spans.last())?;
        let block = &self.blocks[*ix];
        let number = self.numbers()[*ix];
        let within = offset.saturating_sub(span.start);
        // The last caret whose Markdown position isn't past the offset (blocks are short).
        let caret = (0..=block.text.len())
            .filter(|c| block.text.is_char_boundary(*c))
            .take_while(|c| caret_in_markdown(block, number, *c) <= within)
            .last()
            .unwrap_or(0);
        Some((*ix, caret))
    }

    fn write(&self, mut spans: Option<&mut Vec<(usize, Range<usize>)>>) -> String {
        let numbers = self.numbers();
        let mut out = String::new();
        let mut prev: Option<&Block> = None;
        let mut extra = 0;
        for (ix, (block, number)) in self.blocks.iter().zip(numbers).enumerate() {
            if block.is_spacer() {
                extra += 1;
                continue;
            }
            if let Some(prev) = prev {
                // List items may sit on adjacent lines; anything else needs a blank line or
                // Markdown would merge it into the block above.
                let min = usize::from(!(prev.kind.is_list() && block.kind.is_list()));
                let gap = block.gap.map_or(min, |g| g.max(min));
                out.push('\n');
                out.push_str(&"\n".repeat(gap + extra));
            } else if let Some(gap) = block.gap {
                out.push_str(&"\n".repeat(gap + extra));
            } else {
                out.push_str(&"\n".repeat(extra));
            }
            extra = 0;
            let start = out.len();
            out.push_str(&block.markdown(number));
            if let Some(spans) = spans.as_deref_mut() {
                spans.push((ix, start..out.len()));
            }
            prev = Some(block);
        }
        if !self.blocks.is_empty() {
            out.push_str(&"\n".repeat(extra));
            out.push_str(&self.tail);
        }
        out
    }
}

/// Sub-page blocks, for the notes store (which keeps them in step with the notes they link).
impl Doc {
    /// Linked note ids, in order.
    pub fn page_ids(&self) -> Vec<u64> {
        self.blocks
            .iter()
            .filter_map(|b| match b.kind {
                Kind::Page(id) => Some(id),
                _ => None,
            })
            .collect()
    }

    pub fn page_index(&self, id: u64) -> Option<usize> {
        self.blocks.iter().position(|b| b.kind == Kind::Page(id))
    }

    /// Removes every block linking `id`; false when there was none.
    pub fn remove_page(&mut self, id: u64) -> bool {
        let before = self.blocks.len();
        self.blocks.retain(|b| b.kind != Kind::Page(id));
        let removed = self.blocks.len() != before;
        if removed {
            self.tidy();
        }
        removed
    }

    /// Removes the last run of blocks reading like `run` (page blocks: the same page, whatever
    /// its title shows now); false when there is none.
    pub fn remove_run(&mut self, run: &[Block]) -> bool {
        let same = |a: &Block, b: &Block| {
            a.kind == b.kind
                && (matches!(a.kind, Kind::Page(_)) || (a.indent, &a.text) == (b.indent, &b.text))
        };
        let n = run.len();
        if n == 0 || n > self.blocks.len() {
            return false;
        }
        let Some(at) = (0..=self.blocks.len() - n).rev().find(|&at| {
            self.blocks[at..at + n]
                .iter()
                .zip(run)
                .all(|(a, b)| same(a, b))
        }) else {
            return false;
        };
        self.blocks.drain(at..at + n);
        self.tidy();
        true
    }

    /// A page block for `id` at block index `at` (clamped).
    pub fn insert_page(&mut self, at: usize, id: u64, title: &str) {
        let block = self.block(Kind::Page(id), title);
        let at = at.min(self.blocks.len());
        self.blocks.insert(at, block);
        self.tidy();
    }

    /// Renames every block linking `id`; false when nothing changed.
    pub fn retitle_page(&mut self, id: u64, title: &str) -> bool {
        let mut changed = false;
        for block in &mut self.blocks {
            if block.kind == Kind::Page(id) && block.text != title {
                block.set_text(title);
                changed = true;
            }
        }
        changed
    }
}

/// `[Title](<id>.md)`, brackets in the title escaped (and a leading `@`, which would make it a
/// mention).
pub fn page_markdown(id: u64, title: &str) -> String {
    let title = title
        .replace('\\', "\\\\")
        .replace('[', "\\[")
        .replace(']', "\\]")
        .replace('\n', " ");
    let title = match title.strip_prefix('@') {
        Some(rest) => format!("\\@{rest}"),
        None => title,
    };
    format!("[{title}]({id}.md)")
}

/// A line that is only a link to `<id>.md`: (id, title). `[@Title](<id>.md)` is a mention, not
/// a page block.
pub fn page_link(line: &str) -> Option<(u64, String)> {
    let line = line.trim();
    let rest = line.strip_prefix('[')?.strip_suffix(".md)")?;
    let (title, id) = rest.rsplit_once("](")?;
    if id.is_empty() || !id.bytes().all(|b| b.is_ascii_digit()) || title.starts_with('@') {
        return None;
    }
    let mut out = String::new();
    let mut chars = title.chars();
    while let Some(c) = chars.next() {
        match c {
            '\\' => out.push(chars.next()?),
            '[' | ']' => return None,
            c => out.push(c),
        }
    }
    Some((id.parse().ok()?, out))
}

/// Range operations used by selection, clipboard and drag.
impl Doc {
    /// Markdown of `range` on its own (copying blocks); untouched blocks keep their source.
    pub fn range_markdown(&self, range: Range<usize>) -> String {
        let mut part = Doc {
            blocks: self.blocks[range].to_vec(),
            ..Doc::default()
        };
        if let Some(first) = part.blocks.first_mut() {
            first.gap = None;
        }
        part.to_markdown()
    }

    /// `blocks` (parsed elsewhere, or copies) with fresh ids, ready to insert here.
    pub fn adopt(&mut self, blocks: impl IntoIterator<Item = Block>) -> Vec<Block> {
        blocks
            .into_iter()
            .enumerate()
            .map(|(i, mut block)| {
                block.id = self.next_id();
                if i == 0 {
                    block.gap = None;
                }
                block
            })
            .collect()
    }

    /// Move `range` to insertion index `to` (counted before the move); returns where it landed.
    /// Dropping a range inside itself is a no-op.
    pub fn move_range(&mut self, range: Range<usize>, to: usize) -> Range<usize> {
        if to >= range.start && to <= range.end {
            return range;
        }
        let len = range.len();
        let moved: Vec<Block> = self.blocks.drain(range.clone()).collect();
        let at = if to > range.end { to - len } else { to };
        self.blocks.splice(at..at, moved);
        self.tidy();
        at..at + len
    }

    /// After blocks were moved, inserted or removed: numbered items are rewritten so their
    /// numbers follow their positions, and whatever is now first starts the body (no blank
    /// lines carried over from where it came from).
    pub fn tidy(&mut self) {
        for block in &mut self.blocks {
            if block.kind == Kind::Numbered {
                block.touch();
            }
        }
        if let Some(first) = self.blocks.first_mut() {
            first.gap = None;
        }
    }
}

/// `(kind, indent, marker length)` of a list item line.
fn list_marker(line: &str) -> Option<(Kind, usize, usize)> {
    let ws = line.len() - line.trim_start_matches([' ', '\t']).len();
    let indent = line[..ws]
        .chars()
        .map(|c| if c == '\t' { 2 } else { 1 })
        .sum::<usize>()
        / 2;
    let rest = &line[ws..];
    if let Some(after) = rest
        .strip_prefix("- ")
        .or_else(|| rest.strip_prefix("* "))
        .or_else(|| rest.strip_prefix("+ "))
    {
        for (box_, done) in [("[ ] ", false), ("[x] ", true), ("[X] ", true)] {
            if after.starts_with(box_) || after == box_.trim_end() {
                let len = (ws + 2 + box_.len()).min(line.len());
                return Some((Kind::Todo(done), indent, len));
            }
        }
        return Some((Kind::Bullet, indent, ws + 2));
    }
    let digits = rest.len() - rest.trim_start_matches(|c: char| c.is_ascii_digit()).len();
    if (1..=9).contains(&digits) {
        let after = &rest[digits..];
        if after.starts_with(". ") || after.starts_with(") ") {
            return Some((Kind::Numbered, indent, ws + digits + 2));
        }
    }
    None
}

fn heading(line: &str) -> Option<(u8, &str)> {
    let hashes = line.len() - line.trim_start_matches('#').len();
    let rest = &line[hashes..];
    ((1..=6).contains(&hashes) && (rest.is_empty() || rest.starts_with(' ')))
        .then(|| (hashes as u8, rest.trim()))
}

fn is_divider(line: &str) -> bool {
    let t: String = line.chars().filter(|c| !c.is_whitespace()).collect();
    t.len() >= 3
        && t.chars()
            .next()
            .is_some_and(|c| matches!(c, '-' | '*' | '_') && t.chars().all(|d| d == c))
}

fn fence(line: &str) -> Option<&str> {
    let t = line.trim_start();
    (t.starts_with("```") || t.starts_with("~~~")).then(|| &t[..3])
}

/// A line that ends a paragraph because it starts another block.
fn starts_block(line: &str) -> bool {
    let t = line.trim_start();
    heading(t).is_some()
        || fence(line).is_some()
        || list_marker(line).is_some()
        || t.starts_with('>')
        || t.starts_with('|')
        || is_divider(line)
}

pub fn parse(text: &str) -> Doc {
    let lines: Vec<&str> = text.split('\n').collect();
    let mut doc = Doc::default();
    let mut i = 0;
    let mut blank: usize = 0;
    while i < lines.len() {
        let line = lines[i].trim_end_matches('\r');
        if line.trim().is_empty() {
            blank += 1;
            i += 1;
            continue;
        }
        let start = i;
        i += 1;
        let (kind, indent, body) = if let Some(open) = fence(line) {
            let lang = line.trim_start()[3..].trim().to_string();
            while i < lines.len() && !lines[i].trim_start().starts_with(open) {
                i += 1;
            }
            let body = lines[start + 1..i].join("\n");
            i = (i + 1).min(lines.len());
            (Kind::Code(lang), 0, body)
        } else if doc.blocks.is_empty()
            && line == "---"
            && let Some(end) = lines[i..].iter().position(|l| l.trim_end() == "---")
        {
            i += end + 1;
            (Kind::Raw, 0, lines[start..i].join("\n"))
        } else if is_divider(line) {
            (Kind::Divider, 0, String::new())
        } else if let Some((level, title)) = heading(line.trim_start()) {
            (Kind::Heading(level), 0, title.to_string())
        } else if let Some((kind, indent, len)) = list_marker(line) {
            let mut body = line[len..].to_string();
            // Lazy and indented continuation lines belong to the item.
            while i < lines.len() && !lines[i].trim().is_empty() && !starts_block(lines[i]) {
                body.push('\n');
                body.push_str(lines[i].trim());
                i += 1;
            }
            (kind, indent, body)
        } else if line.trim_start().starts_with('>') {
            while i < lines.len() && lines[i].trim_start().starts_with('>') {
                i += 1;
            }
            let body = lines[start..i]
                .iter()
                .map(|l| {
                    let l = l.trim_start().trim_start_matches('>');
                    l.strip_prefix(' ').unwrap_or(l)
                })
                .collect::<Vec<_>>()
                .join("\n");
            (Kind::Quote, 0, body)
        } else if line.trim_start().starts_with('|') || line.trim_start().starts_with('<') {
            while i < lines.len() && !lines[i].trim().is_empty() {
                i += 1;
            }
            let table = line.trim_start().starts_with('|')
                && lines[start..i]
                    .iter()
                    .all(|l| l.trim_start().starts_with('|'))
                && lines.get(start + 1).is_some_and(|l| is_delimiter_row(l));
            let kind = if table { Kind::Table } else { Kind::Raw };
            (kind, 0, lines[start..i].join("\n"))
        } else {
            while i < lines.len() && !lines[i].trim().is_empty() && !starts_block(lines[i]) {
                i += 1;
            }
            match page_link(line).filter(|_| i == start + 1) {
                Some((id, title)) => (Kind::Page(id), 0, title),
                None => (Kind::Paragraph, 0, lines[start..i].join("\n")),
            }
        };
        // Leading blank lines stay as they are; later ones beyond the first become empty
        // paragraphs.
        let (gap, spacers) = if doc.blocks.is_empty() {
            (blank, 0)
        } else {
            (blank.min(1), blank.saturating_sub(1))
        };
        for _ in 0..spacers {
            let spacer = doc.block(Kind::Paragraph, "");
            doc.blocks.push(spacer);
        }
        let mut block = doc.block(kind, body);
        block.indent = indent;
        block.src = Some(lines[start..i].join("\n"));
        block.gap = Some(gap);
        doc.blocks.push(block);
        blank = 0;
    }
    if !doc.blocks.is_empty() {
        for _ in 1..blank {
            let spacer = doc.block(Kind::Paragraph, "");
            doc.blocks.push(spacer);
        }
        doc.tail = "\n".repeat(blank.min(1));
    }
    doc
}

/// Cells of a `Kind::Table` block. Rows are rectangular; row 0 is the header.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Table {
    pub rows: Vec<Vec<String>>,
    /// Delimiter cell per column (`---`, `:--`, `--:`, `:-:`), so alignment survives edits.
    delims: Vec<String>,
}

/// Cells of a table row: outer pipes dropped, split on unescaped `|`, `\|` unescaped.
fn split_row(line: &str) -> Vec<String> {
    let t = line.trim();
    let t = t.strip_prefix('|').unwrap_or(t);
    let t = match t.strip_suffix('|') {
        Some(rest) if !rest.ends_with('\\') => rest,
        _ => t,
    };
    let mut cells = vec![String::new()];
    let mut chars = t.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '\\' if chars.peek() == Some(&'|') => {
                chars.next();
                cells.last_mut().unwrap().push('|');
            }
            '|' => cells.push(String::new()),
            c => cells.last_mut().unwrap().push(c),
        }
    }
    cells.into_iter().map(|c| c.trim().to_string()).collect()
}

fn is_delimiter_cell(cell: &str) -> bool {
    let d = cell.trim();
    let d = d.strip_prefix(':').unwrap_or(d);
    let d = d.strip_suffix(':').unwrap_or(d);
    !d.is_empty() && d.chars().all(|c| c == '-')
}

/// `|---|:-:|` under a table's header.
fn is_delimiter_row(line: &str) -> bool {
    line.contains('-') && split_row(line).iter().all(|c| is_delimiter_cell(c))
}

impl Table {
    /// `cols` columns, a header and `rows - 1` body rows, all empty.
    pub fn new(rows: usize, cols: usize) -> Self {
        Self {
            rows: vec![vec![String::new(); cols.max(1)]; rows.max(1)],
            delims: Vec::new(),
        }
    }

    /// Lenient: any text is a table (a line per row); a delimiter row after the first is
    /// skipped.
    pub fn parse(text: &str) -> Self {
        let mut delims = Vec::new();
        let mut rows = Vec::new();
        for (i, line) in text.lines().filter(|l| !l.trim().is_empty()).enumerate() {
            if i == 1 && is_delimiter_row(line) {
                delims = split_row(line);
                continue;
            }
            rows.push(split_row(line));
        }
        if rows.is_empty() {
            rows.push(vec![String::new()]);
        }
        let cols = rows.iter().map(Vec::len).max().unwrap_or(1);
        for row in &mut rows {
            row.resize(cols, String::new());
        }
        Self { rows, delims }
    }

    pub fn cols(&self) -> usize {
        self.rows[0].len()
    }

    pub fn cell(&self, row: usize, col: usize) -> &str {
        self.rows
            .get(row)
            .and_then(|r| r.get(col))
            .map_or("", String::as_str)
    }

    /// Set a cell; it stays on one line.
    pub fn set_cell(&mut self, row: usize, col: usize, text: &str) {
        if let Some(cell) = self.rows.get_mut(row).and_then(|r| r.get_mut(col)) {
            *cell = text.replace(['\r', '\n'], " ");
        }
    }

    pub fn insert_row(&mut self, at: usize) {
        let at = at.min(self.rows.len());
        self.rows.insert(at, vec![String::new(); self.cols()]);
    }

    pub fn insert_col(&mut self, at: usize) {
        let at = at.min(self.cols());
        for row in &mut self.rows {
            row.insert(at, String::new());
        }
        if at <= self.delims.len() {
            self.delims.insert(at, "---".into());
        }
    }

    /// The last row and column stay.
    pub fn remove_row(&mut self, at: usize) {
        if self.rows.len() > 1 && at < self.rows.len() {
            self.rows.remove(at);
        }
    }

    pub fn remove_col(&mut self, at: usize) {
        if self.cols() > 1 && at < self.cols() {
            for row in &mut self.rows {
                row.remove(at);
            }
            if at < self.delims.len() {
                self.delims.remove(at);
            }
        }
    }

    /// GFM with columns padded to line up.
    pub fn to_markdown(&self) -> String {
        let cols = self.cols();
        let escaped: Vec<Vec<String>> = self
            .rows
            .iter()
            .map(|r| r.iter().map(|c| c.replace('|', "\\|")).collect())
            .collect();
        let delims: Vec<&str> = (0..cols)
            .map(|c| {
                self.delims
                    .get(c)
                    .map(|d| d.as_str())
                    .filter(|d| is_delimiter_cell(d))
                    .unwrap_or("---")
            })
            .collect();
        let widths: Vec<usize> = (0..cols)
            .map(|c| {
                escaped
                    .iter()
                    .map(|r| r[c].chars().count())
                    .chain([3])
                    .max()
                    .unwrap_or(3)
            })
            .collect();
        let line = |cells: Vec<String>| format!("| {} |", cells.join(" | "));
        let pad = |s: &str, w: usize| format!("{s}{}", " ".repeat(w - s.chars().count()));
        let delim = |d: &str, w: usize| {
            let (l, r) = (d.starts_with(':'), d.len() > 1 && d.ends_with(':'));
            let dashes = w - usize::from(l) - usize::from(r);
            format!(
                "{}{}{}",
                if l { ":" } else { "" },
                "-".repeat(dashes),
                if r { ":" } else { "" }
            )
        };
        let mut out = vec![line(
            escaped[0]
                .iter()
                .zip(&widths)
                .map(|(c, w)| pad(c, *w))
                .collect(),
        )];
        out.push(line(
            delims
                .iter()
                .zip(&widths)
                .map(|(d, w)| delim(d, *w))
                .collect(),
        ));
        for row in &escaped[1..] {
            out.push(line(
                row.iter().zip(&widths).map(|(c, w)| pad(c, *w)).collect(),
            ));
        }
        out.join("\n")
    }
}

/// Where source offset `caret` in `block`'s text lands in the block's Markdown.
pub fn caret_in_markdown(block: &Block, number: usize, caret: usize) -> usize {
    let text = &block.text;
    let mut caret = caret.min(text.len());
    while !text.is_char_boundary(caret) {
        caret -= 1;
    }
    let md = block.markdown(number);
    let generated = Block {
        src: None,
        ..block.clone()
    }
    .markdown(number);
    if md != generated {
        // Kept as written, which may differ (`*` bullets, `Title\n===`): find the caret's line.
        let before = &text[..caret];
        let line = before.rsplit('\n').next().unwrap_or("");
        return md.find(line).map_or(0, |at| at + line.len()).min(md.len());
    }
    let before = &text[..caret];
    let row = before.matches('\n').count();
    let col = caret - before.rfind('\n').map_or(0, |i| i + 1);
    match &block.kind {
        Kind::Heading(level) => *level as usize + 1 + caret,
        Kind::Bullet | Kind::Numbered | Kind::Todo(_) => {
            // Every line of an item is indented by its marker's width (`  - `, `10. `).
            let first_len = |t: &str| t.split('\n').next().unwrap_or("").len();
            let prefix = first_len(&md) - first_len(text);
            caret + (row + 1) * prefix
        }
        Kind::Quote => {
            // `> ` before each line, `>` alone on an empty one.
            let lines: Vec<&str> = text.split('\n').collect();
            let above: usize = lines[..row]
                .iter()
                .map(|l| l.len() + if l.is_empty() { 1 } else { 2 } + 1)
                .sum();
            above + if lines[row].is_empty() { 1 } else { 2 + col }
        }
        Kind::Code(lang) => 3 + lang.len() + 1 + caret,
        Kind::Page(_) => 1 + caret,
        Kind::Divider => 0,
        Kind::Paragraph | Kind::Table | Kind::Raw => caret,
    }
    .min(md.len())
}

/// Markdown typed at the start of a paragraph (Notion shortcuts): the kind it turns into and
/// how many bytes of marker to drop. List items only convert to to-dos (`[] `).
pub fn shortcut(kind: &Kind, text: &str) -> Option<(Kind, usize)> {
    if *kind == Kind::Bullet {
        return ["[] ", "[ ] "]
            .iter()
            .find(|p| text.starts_with(**p))
            .map(|p| (Kind::Todo(false), p.len()))
            .or_else(|| text.starts_with("[x] ").then_some((Kind::Todo(true), 4)));
    }
    if *kind != Kind::Paragraph {
        return None;
    }
    if text == "---" {
        return Some((Kind::Divider, 3));
    }
    if text == "```" {
        return Some((Kind::Code(String::new()), 3));
    }
    for (prefix, kind) in [
        ("# ", Kind::Heading(1)),
        ("## ", Kind::Heading(2)),
        ("### ", Kind::Heading(3)),
        ("- [ ] ", Kind::Todo(false)),
        ("[] ", Kind::Todo(false)),
        ("[ ] ", Kind::Todo(false)),
        ("- ", Kind::Bullet),
        ("* ", Kind::Bullet),
        ("1. ", Kind::Numbered),
        ("> ", Kind::Quote),
    ] {
        if text.starts_with(prefix) {
            return Some((kind, prefix.len()));
        }
    }
    None
}

/// Inline text shown through the Markdown renderer as a plain paragraph: a leading marker
/// (`#`, `-`, `1.`, `>`…) is escaped so it stays text.
pub fn inline_markdown(text: &str) -> String {
    let lead = text.trim_start();
    let ws = &text[..text.len() - lead.len()];
    let digits = lead.len() - lead.trim_start_matches(|c: char| c.is_ascii_digit()).len();
    if digits > 0 && lead[digits..].starts_with(['.', ')']) {
        // Backslash only escapes punctuation: escape the `.` of `1.`.
        format!("{ws}{}\\{}", &lead[..digits], &lead[digits..])
    } else if starts_block(lead) || lead.starts_with(['+', '#']) {
        format!("{ws}\\{lead}")
    } else {
        text.to_string()
    }
}

/// Toggle an inline `marker` (`**`, `_`, `` ` ``, `~~`) around `sel` in `text`. Returns the
/// new text and selection.
pub fn toggle_mark(
    text: &str,
    sel: std::ops::Range<usize>,
    marker: &str,
) -> (String, std::ops::Range<usize>) {
    let m = marker.len();
    let (start, end) = (sel.start.min(text.len()), sel.end.min(text.len()));
    let inner = &text[start..end];
    // Selection includes the markers.
    if inner.len() >= 2 * m && inner.starts_with(marker) && inner.ends_with(marker) {
        let new = format!(
            "{}{}{}",
            &text[..start],
            &inner[m..inner.len() - m],
            &text[end..]
        );
        return (new, start..end - 2 * m);
    }
    // Markers sit just outside the selection.
    if start >= m && text[..start].ends_with(marker) && text[end..].starts_with(marker) {
        let new = format!("{}{inner}{}", &text[..start - m], &text[end + m..]);
        return (new, start - m..end - m);
    }
    let new = format!("{}{marker}{inner}{marker}{}", &text[..start], &text[end..]);
    (new, start + m..end + m)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn remove_run_takes_the_last_match() {
        let mut doc = parse("a\n\n- b\n\n[Old](4.md)\n\na\n\n- b\n\n[Renamed](4.md)\n\nc");
        let run = parse("a\n\n- b\n\n[Old](4.md)").blocks;
        assert!(doc.remove_run(&run));
        assert_eq!(doc.to_markdown(), "a\n\n- b\n\n[Old](4.md)\n\nc");
        assert!(doc.remove_run(&run));
        assert_eq!(doc.to_markdown(), "c");
        assert!(!doc.remove_run(&run));
        assert!(!doc.remove_run(&[]));
    }

    #[test]
    fn page_blocks_round_trip() {
        let md = "Intro\n\n[Budget \\[2026\\]](6.md)\n\n[](7.md)\n\nSee [Budget](6.md) here";
        let mut doc = parse(md);
        let kinds: Vec<_> = doc.blocks.iter().map(|b| b.kind.clone()).collect();
        assert_eq!(
            kinds,
            vec![
                Kind::Paragraph,
                Kind::Page(6),
                Kind::Page(7),
                Kind::Paragraph
            ]
        );
        assert_eq!(doc.blocks[1].text, "Budget [2026]");
        assert_eq!(doc.to_markdown(), md);
        assert_eq!(doc.page_ids(), vec![6, 7]);
        // Escaped titles write and read back the same.
        for title in ["a](b", "x\\y", "[z]", "@home"] {
            assert_eq!(
                page_link(&page_markdown(3, title)),
                Some((3, title.to_string()))
            );
        }
        assert_eq!(page_link("[a](notes.md)"), None);
        assert_eq!(page_link("[a](5.md) more"), None);
        assert_eq!(page_link("[@a](5.md)"), None);

        assert!(doc.retitle_page(6, "Budget"));
        assert!(!doc.retitle_page(6, "Budget"));
        doc.insert_page(1, 8, "New");
        assert_eq!(doc.page_ids(), vec![8, 6, 7]);
        assert!(doc.remove_page(6) && !doc.remove_page(6));
        assert_eq!(
            doc.to_markdown(),
            "Intro\n\n[New](8.md)\n\n[](7.md)\n\nSee [Budget](6.md) here"
        );
    }

    const SAMPLE: &str = "Intro line\nstill intro\n\n## Section\n\n- one\n- two\n  - nested\n* star\n\n1. first\n2) second\n\n- [ ] todo\n- [x] done\n\n> quote\n> more\n\n```rust\nfn main() {}\n\n```\n\n---\n\n| a | b |\n|---|---|\n| 1 | 2 |\n\n![img](a.png)\n";

    #[test]
    fn untouched_documents_round_trip() {
        for text in [
            SAMPLE,
            "",
            "one",
            "\n\npara\n\n\n\nafter\n\n",
            "a\n\n\n\n\nb\n\n\n\n",
            "- a\n- b\n\n\n- c",
            "---\ntitle: x\n---\n\nbody",
            "```\nunclosed",
        ] {
            assert_eq!(parse(text).to_markdown(), text, "{text:?}");
        }
    }

    #[test]
    fn extra_blank_lines_are_empty_paragraphs() {
        let mut doc = parse("a\n\n\n\nb");
        assert_eq!(doc.blocks.len(), 4);
        assert!(doc.blocks[1].text.is_empty() && doc.blocks[2].text.is_empty());
        // Typing into a spacer turns it into a normal paragraph.
        doc.blocks[1].set_text("x");
        assert_eq!(doc.to_markdown(), "a\n\nx\n\n\nb");
        // A spacer made in the editor survives a save and reload.
        let mut doc = parse("a\n\nb");
        let spacer = doc.block(Kind::Paragraph, "");
        doc.blocks.insert(1, spacer);
        let text = doc.to_markdown();
        assert_eq!(text, "a\n\n\nb");
        assert_eq!(parse(&text).blocks.len(), 3);
    }

    #[test]
    fn parses_kinds() {
        let doc = parse(SAMPLE);
        let kinds: Vec<_> = doc
            .blocks
            .iter()
            .map(|b| (b.kind.clone(), b.indent))
            .collect();
        assert_eq!(
            kinds,
            [
                (Kind::Paragraph, 0),
                (Kind::Heading(2), 0),
                (Kind::Bullet, 0),
                (Kind::Bullet, 0),
                (Kind::Bullet, 1),
                (Kind::Bullet, 0),
                (Kind::Numbered, 0),
                (Kind::Numbered, 0),
                (Kind::Todo(false), 0),
                (Kind::Todo(true), 0),
                (Kind::Quote, 0),
                (Kind::Code("rust".into()), 0),
                (Kind::Divider, 0),
                (Kind::Table, 0),
                (Kind::Paragraph, 0),
            ]
        );
        assert_eq!(doc.blocks[0].text, "Intro line\nstill intro");
        assert_eq!(doc.blocks[1].text, "Section");
        assert_eq!(doc.blocks[10].text, "quote\nmore");
        assert_eq!(doc.blocks[11].text, "fn main() {}\n");
        assert_eq!(doc.blocks[8].text, "todo");
    }

    #[test]
    fn edited_blocks_are_rewritten() {
        let mut doc = parse("- a\n- b\n\ntext");
        doc.blocks[1].set_kind(Kind::Todo(true));
        doc.blocks[2].set_kind(Kind::Heading(1));
        assert_eq!(doc.to_markdown(), "- a\n- [x] b\n\n# text");

        let mut doc = parse("- a\n- b\n- c");
        doc.blocks[1].set_kind(Kind::Paragraph);
        assert_eq!(doc.to_markdown(), "- a\n\nb\n\n- c");
    }

    #[test]
    fn new_blocks_get_markdown_spacing_and_numbers() {
        let mut doc = Doc::default();
        for (kind, text) in [
            (Kind::Heading(1), "Title"),
            (Kind::Numbered, "a"),
            (Kind::Numbered, "b"),
            (Kind::Quote, "q\n\nr"),
            (Kind::Code("js".into()), "x"),
        ] {
            let block = doc.block(kind, text);
            doc.blocks.push(block);
        }
        assert_eq!(
            doc.to_markdown(),
            "# Title\n\n1. a\n2. b\n\n> q\n>\n> r\n\n```js\nx\n```"
        );
    }

    #[test]
    fn multi_line_items_indent_continuations() {
        let mut doc = Doc::default();
        let mut block = doc.block(Kind::Bullet, "a\nb");
        block.indent = 1;
        doc.blocks.push(block);
        assert_eq!(doc.to_markdown(), "  - a\n    b");
        assert_eq!(parse("  - a\n    b").blocks[0].text, "a\nb");
    }

    #[test]
    fn shortcuts() {
        assert_eq!(
            shortcut(&Kind::Paragraph, "## x"),
            Some((Kind::Heading(2), 3))
        );
        assert_eq!(shortcut(&Kind::Paragraph, "- "), Some((Kind::Bullet, 2)));
        assert_eq!(
            shortcut(&Kind::Paragraph, "[] "),
            Some((Kind::Todo(false), 3))
        );
        assert_eq!(shortcut(&Kind::Bullet, "[] "), Some((Kind::Todo(false), 3)));
        assert_eq!(shortcut(&Kind::Paragraph, "---"), Some((Kind::Divider, 3)));
        assert_eq!(shortcut(&Kind::Paragraph, "#hashtag"), None);
        assert_eq!(shortcut(&Kind::Heading(1), "- "), None);
    }

    #[test]
    fn inline_escapes_leading_markers() {
        assert_eq!(inline_markdown("# not a heading"), "\\# not a heading");
        assert_eq!(inline_markdown("1. no"), "1\\. no");
        assert_eq!(inline_markdown("**bold**"), "**bold**");
    }

    #[test]
    fn copies_ranges_verbatim() {
        let doc = parse("intro\n\n* star\n* two\n\n## H");
        assert_eq!(doc.range_markdown(1..3), "* star\n* two");
        assert_eq!(doc.range_markdown(2..4), "* two\n\n## H");
    }

    #[test]
    fn adopted_blocks_get_fresh_ids() {
        let mut doc = parse("a\n\nb");
        let pasted = parse("x\n\ny").blocks;
        let ids: Vec<u64> = doc.adopt(pasted).iter().map(|b| b.id).collect();
        assert_eq!(ids, [3, 4]);
    }

    #[test]
    fn moves_ranges() {
        let text = |d: &Doc| d.blocks.iter().map(|b| b.text.clone()).collect::<Vec<_>>();
        let mut doc = parse("a\n\nb\n\nc\n\nd");
        assert_eq!(doc.move_range(0..2, 4), 2..4);
        assert_eq!(text(&doc), ["c", "d", "a", "b"]);
        assert_eq!(doc.move_range(2..4, 0), 0..2);
        assert_eq!(text(&doc), ["a", "b", "c", "d"]);
        assert_eq!(doc.move_range(1..3, 2), 1..3, "inside itself");
        let mut doc = parse("1. a\n2. b");
        doc.move_range(1..2, 0);
        assert_eq!(doc.to_markdown(), "1. b\n2. a");
        let mut doc = parse("a\n\nb\n");
        doc.move_range(1..2, 0);
        assert_eq!(
            doc.to_markdown(),
            "b\n\na\n",
            "no blank line before the new first block"
        );
    }

    #[test]
    fn toggles_marks() {
        assert_eq!(toggle_mark("a b c", 2..3, "**"), ("a **b** c".into(), 4..5));
        assert_eq!(toggle_mark("a **b** c", 4..5, "**"), ("a b c".into(), 2..3));
        assert_eq!(toggle_mark("a **b** c", 2..7, "**"), ("a b c".into(), 2..3));
        assert_eq!(toggle_mark("ab", 1..1, "_"), ("a__b".into(), 2..2));
    }

    #[test]
    fn tables() {
        let t = Table::parse("| a | b \\| c |\n|:--|--:|\n| 1 |\n");
        assert_eq!(t.rows, [vec!["a", "b | c"], vec!["1", ""]]);
        assert_eq!(
            t.to_markdown(),
            "| a   | b \\| c |\n| :-- | -----: |\n| 1   |        |"
        );
        let mut t = Table::parse("hello");
        assert_eq!(t.rows, [vec!["hello"]]);
        t.insert_col(1);
        t.insert_row(1);
        t.set_cell(1, 1, "x\ny");
        assert_eq!(t.cell(1, 1), "x y");
        t.remove_col(0);
        t.remove_row(0);
        assert_eq!(t.rows, [vec!["x y"]]);
        t.remove_row(0);
        assert_eq!(t.rows.len(), 1, "the last row stays");
        assert_eq!(
            parse("| a |\n| b |").blocks[0].kind,
            Kind::Raw,
            "no delimiter row"
        );
        let mut doc = parse("text");
        doc.blocks[0].set_kind(Kind::Table);
        assert_eq!(doc.to_markdown(), "| text |\n| ---- |");
    }
}

#[cfg(test)]
mod position_tests {
    use super::*;

    const MD: &str = "# Title\n\nSome text\nmore\n\n  - nested **b**\n- [ ] todo\n2. two\n\n> q1\n>\n> q3\n\n```rust\nfn a() {}\n```";

    /// Each block's text at `caret` is what the Markdown has at the mapped offset.
    fn round_trip(doc: &Doc, ix: usize, caret: usize, expect: &str) {
        let md = doc.to_markdown();
        let at = doc.source_offset(ix, caret).unwrap();
        assert!(md[at..].starts_with(expect), "block {ix}: {:?}", &md[at..]);
        assert_eq!(doc.block_at(at), Some((ix, caret)), "back from {at}");
    }

    #[test]
    fn carets_map_both_ways() {
        let doc = parse(MD);
        assert_eq!(doc.to_markdown(), MD);
        let find = |k: fn(&Kind) -> bool| doc.blocks.iter().position(|b| k(&b.kind)).unwrap();
        round_trip(&doc, find(|k| *k == Kind::Heading(1)), 2, "tle");
        round_trip(&doc, find(|k| *k == Kind::Paragraph), 10, "more");
        round_trip(&doc, find(|k| *k == Kind::Bullet), 7, "**b**");
        round_trip(&doc, find(|k| matches!(k, Kind::Todo(_))), 0, "todo");
        round_trip(&doc, find(|k| *k == Kind::Numbered), 1, "wo");
        let quote = find(|k| *k == Kind::Quote);
        round_trip(&doc, quote, 3, "\n> q3");
        round_trip(&doc, quote, 4, "q3");
        round_trip(&doc, find(|k| matches!(k, Kind::Code(_))), 3, "a() {}");
    }

    #[test]
    fn edited_blocks_map_too() {
        let mut doc = parse("* star\n\nx");
        // Untouched: kept as `* star`; found by its text.
        assert_eq!(doc.source_offset(0, 2), Some(4));
        doc.blocks[0].set_text("stars");
        assert_eq!(doc.to_markdown(), "- stars\n\nx");
        assert_eq!(doc.source_offset(0, 5), Some(7));
        // Between blocks: the next one, at its start.
        assert_eq!(doc.block_at(8), Some((1, 0)));
    }
}
