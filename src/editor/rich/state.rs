//! The edited text: Markdown source plus a selection kept in display offsets (what the user
//! sees and moves through). Edits go to the source; `caret_src` remembers exactly where the
//! last one ended, so typing right after closing `**` isn't bold while typing at the end of
//! bold text (after a click or arrow) is; there, → first steps out of the formatting (`typing`).
//! Emits the kit's `InputEvent` so it slots in where a `TextareaState` was.

use std::ops::Range;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use gpui_kit::base::actions::{SelectDown, SelectLeft, SelectRight, SelectUp};
use gpui_kit::component::input::{
    Backspace, Copy, Cut, Delete, DeleteToBeginningOfLine, DeleteToEndOfLine, DeleteToNextWordEnd,
    DeleteToPreviousWordStart, Enter, IndentInline, InputEvent, MoveDown, MoveEnd, MoveHome,
    MoveLeft, MoveRight, MoveToEnd, MoveToEndOfLine, MoveToNextWord, MoveToPreviousWord,
    MoveToStart, MoveToStartOfLine, MoveUp, OutdentInline, Paste, Redo, SelectAll, SelectToEnd,
    SelectToEndOfLine, SelectToNextWordEnd, SelectToPreviousWordStart, SelectToStart,
    SelectToStartOfLine, ShowCharacterPalette, Undo,
};
use gpui_kit::{
    App, Bounds, ClipboardItem, Context, EntityInputHandler, EventEmitter, FocusHandle, Focusable,
    MouseButton, MouseDownEvent, MouseUpEvent, Pixels, Point, SharedString, TextLayout,
    UTF16Selection, Window, point, px, size,
};

use super::format;
use super::inline::{self, Bias, Inline, Pads};

/// Clipboard metadata prefix: the copied text's Markdown source.
const MARKDOWN: &str = "buffer-markdown:";

/// Typing within this long of the last edit undoes together.
const COALESCE: Duration = Duration::from_millis(800);

#[derive(Clone)]
struct Snapshot {
    source: String,
    sel: Range<usize>,
}

/// A visual row of the laid-out text, in display offsets.
#[derive(Clone, Copy, Debug)]
pub(super) struct Row {
    pub start: usize,
    pub end: usize,
    pub top: Pixels,
}

pub struct RichTextState {
    pub(super) focus_handle: FocusHandle,
    source: String,
    pub(super) inline: Inline,
    /// Code: shown as typed, no inline formatting.
    plain: bool,
    /// Code: the fence's language, for syntax colors (`None`: not code, or plain text).
    pub(super) code_lang: Option<String>,
    pub(super) placeholder: SharedString,
    /// Display offsets; `reversed` puts the caret at the start.
    pub(super) sel: Range<usize>,
    reversed: bool,
    /// Exact source caret after an edit (dropped when the caret is moved).
    caret_src: Option<usize>,
    /// Formatting the next typed text gets at source caret `.0` (→ stepped out of a format,
    /// or ⌘B turned one off): good while the caret stays there.
    typing: Option<(usize, inline::Marks)>,
    /// IME composition, display offsets.
    pub(super) marked: Option<Range<usize>>,
    /// Layout of the last frame, the display text it was made for, and the pads drawn around
    /// inline code in it (layout offsets are drawn offsets: map through them).
    pub(super) layout: Option<(TextLayout, String, Pads)>,
    pub(super) bounds: Option<Bounds<Pixels>>,
    pub(super) selecting: bool,
    /// No click or edit since the text was loaded: a click on a link follows it.
    fresh: bool,
    /// Link under the press that may be followed on release.
    press_link: Option<String>,
    /// Where relative link targets resolve.
    link_dir: PathBuf,
    /// x the caret keeps while moving up and down.
    goal_x: Option<Pixels>,
    undo: Vec<Snapshot>,
    redo: Vec<Snapshot>,
    last_edit: Option<Instant>,
}

impl EventEmitter<InputEvent> for RichTextState {}

/// The link card asked to edit its link.
pub struct EditLink;

impl EventEmitter<EditLink> for RichTextState {}

/// A button on the selection toolbar was pressed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Format {
    Bold,
    Italic,
    Strike,
    Code,
    Link,
}

impl EventEmitter<Format> for RichTextState {}

/// A link (or text to become one) to edit in the link editor.
pub struct LinkTarget {
    /// Source range replaced on save.
    pub range: Range<usize>,
    /// The label's Markdown.
    pub label: String,
    pub url: String,
    /// An existing link (it can be removed).
    pub existing: bool,
    /// Under its start, window coordinates (last frame's layout).
    pub at: Point<Pixels>,
}

impl Focusable for RichTextState {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl RichTextState {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let focus_handle = cx.focus_handle();
        cx.on_focus(&focus_handle, window, |_, _, cx| cx.emit(InputEvent::Focus))
            .detach();
        cx.on_blur(&focus_handle, window, |this, _, cx| {
            this.end_selecting(cx);
            this.marked = None;
            cx.emit(InputEvent::Blur);
            cx.notify();
        })
        .detach();
        Self {
            focus_handle,
            source: String::new(),
            inline: Inline::parse(""),
            plain: false,
            code_lang: None,
            placeholder: SharedString::default(),
            sel: 0..0,
            reversed: false,
            caret_src: None,
            typing: None,
            marked: None,
            layout: None,
            bounds: None,
            selecting: false,
            fresh: false,
            press_link: None,
            link_dir: PathBuf::new(),
            goal_x: None,
            undo: Vec::new(),
            redo: Vec::new(),
            last_edit: None,
        }
    }

    // ---- what the block editor uses (source offsets) ----

    pub fn value(&self) -> &str {
        &self.source
    }

    /// Replace the text without emitting `Change`; starts a fresh undo history.
    pub fn set_value(&mut self, text: impl Into<String>, _: &mut Window, cx: &mut Context<Self>) {
        self.source = text.into();
        self.reparse();
        let end = self.inline.display.len();
        self.sel = end..end;
        self.reversed = false;
        self.caret_src = None;
        self.marked = None;
        self.fresh = true;
        self.undo.clear();
        self.redo.clear();
        self.last_edit = None;
        cx.notify();
    }

    /// Where relative link targets resolve.
    pub fn set_link_dir(&mut self, dir: PathBuf) {
        self.link_dir = dir;
    }

    /// Code blocks: no inline formatting.
    pub fn set_plain(&mut self, plain: bool, cx: &mut Context<Self>) {
        if self.plain != plain {
            self.plain = plain;
            self.reparse();
            cx.notify();
        }
    }

    /// A code block's language, for syntax colors while it's edited.
    pub fn set_code_language(&mut self, lang: Option<String>, cx: &mut Context<Self>) {
        if self.code_lang != lang {
            self.code_lang = lang;
            cx.notify();
        }
    }

    pub fn set_placeholder(
        &mut self,
        text: impl Into<SharedString>,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.placeholder = text.into();
        cx.notify();
    }

    /// The selection in source offsets (just the visible text when it isn't empty).
    pub fn selected_range(&self) -> Range<usize> {
        if self.sel.is_empty() {
            let s = self.caret_source();
            return s..s;
        }
        self.inline.to_source_range(self.sel.clone())
    }

    pub fn set_selected_range(&mut self, range: Range<usize>, cx: &mut Context<Self>) {
        let (start, end) = (
            range.start.min(self.source.len()),
            range.end.min(self.source.len()),
        );
        self.caret_src = (start == end).then_some(start);
        self.typing = None;
        self.reparse();
        self.sel = self.inline.to_display(start)..self.inline.to_display(end);
        self.reversed = false;
        self.goal_x = None;
        cx.notify();
    }

    /// Replace the whole text as one undoable edit (emits `Change`).
    pub fn replace_all(&mut self, text: impl Into<String>, _: &mut Window, cx: &mut Context<Self>) {
        self.record(false);
        self.source = text.into();
        self.reparse();
        let end = self.inline.display.len();
        self.sel = self.sel.start.min(end)..self.sel.end.min(end);
        self.caret_src = None;
        cx.emit(InputEvent::Change);
        cx.notify();
    }

    pub fn focus(&self, window: &mut Window, cx: &mut App) {
        self.focus_handle.focus(window, cx);
    }

    /// Where the text was drawn last frame.
    pub fn text_bounds(&self) -> Option<Bounds<Pixels>> {
        self.bounds
    }

    pub fn at_start(&self) -> bool {
        self.sel == (0..0)
    }

    pub fn at_end(&self) -> bool {
        let end = self.inline.display.len();
        self.sel == (end..end)
    }

    pub fn all_selected(&self) -> bool {
        self.sel == (0..self.inline.display.len())
    }

    /// The text before and after the caret (the selection dropped), formatting balanced.
    pub fn split_at_caret(&self) -> (String, String) {
        let range = self.selected_range();
        let (before, _) = inline::split(&self.source, range.start);
        let (_, after) = inline::split(&self.source, range.end);
        (before, after)
    }

    /// The formatting text typed at the caret gets (none with a selection).
    pub fn typing_marks(&self) -> inline::Marks {
        if !self.sel.is_empty() || self.plain {
            return inline::Marks::default();
        }
        if let Some(marks) = self.pending_marks() {
            return marks;
        }
        let mut probe = self.source.clone();
        probe.insert(self.caret_source(), 'x');
        Inline::parse(&probe)
            .styles
            .iter()
            .find(|(r, _)| r.contains(&self.sel.start))
            .map_or_else(Default::default, |(_, m)| *m)
    }

    /// Text typed next at the caret gets `marks` (until the caret moves).
    pub fn set_typing_marks(&mut self, marks: inline::Marks, cx: &mut Context<Self>) {
        if self.plain || !self.sel.is_empty() {
            return;
        }
        let s = self.caret_source();
        self.caret_src = Some(s);
        self.typing = Some((s, marks));
        cx.notify();
    }

    /// → would step out of formatting ending at the caret rather than move.
    pub fn can_step_out(&self) -> bool {
        self.step_out_marks().is_some()
    }

    /// What typing at the caret would get after → steps out of the formatting that ends there:
    /// only what carries on past the caret. `None` when nothing ends there.
    fn step_out_marks(&self) -> Option<inline::Marks> {
        if self.plain || !self.sel.is_empty() || self.inline.revealed {
            return None;
        }
        if self.pending_marks().is_some() {
            return None;
        }
        let now = self.typing_marks();
        let next = self.marks_at(self.sel.start);
        let out = inline::Marks {
            bold: now.bold && next.bold,
            italic: now.italic && next.italic,
            code: now.code && next.code,
            strike: now.strike && next.strike,
            link: now.link && next.link,
            mention: now.mention && next.mention,
        };
        (out != now).then_some(out)
    }

    /// The typing override, while the caret is still where it was set.
    fn pending_marks(&self) -> Option<inline::Marks> {
        self.typing
            .filter(|(s, _)| self.sel.is_empty() && self.caret_src == Some(*s))
            .filter(|(s, _)| self.inline.to_display(*s) == self.sel.start)
            .map(|(_, m)| m)
    }

    /// Formatting of the character at display offset `d`.
    fn marks_at(&self, d: usize) -> inline::Marks {
        self.inline
            .styles
            .iter()
            .find(|(r, _)| r.contains(&d))
            .map_or_else(Default::default, |(_, m)| *m)
    }

    /// (visual row of the caret, rows) in the last layout.
    pub fn caret_row(&self) -> (usize, usize) {
        let rows = self.rows();
        let caret = self.cursor();
        let row = rows
            .iter()
            .position(|r| caret <= r.end)
            .unwrap_or(rows.len().saturating_sub(1));
        (row, rows.len().max(1))
    }

    // ---- internals ----

    fn reparse(&mut self) {
        self.inline = if self.plain {
            Inline::plain(&self.source)
        } else {
            Inline::parse_revealing(&self.source, self.caret_src)
        };
    }

    pub(super) fn display(&self) -> &str {
        &self.inline.display
    }

    pub(super) fn cursor(&self) -> usize {
        if self.reversed {
            self.sel.start
        } else {
            self.sel.end
        }
    }

    fn caret_source(&self) -> usize {
        self.caret_src
            .filter(|s| self.inline.to_display(*s) == self.sel.start)
            .unwrap_or_else(|| self.inline.to_source(self.sel.start, Bias::Left))
    }

    /// Save the state for ⌘Z; `typing` coalesces with the previous typing.
    fn record(&mut self, typing: bool) {
        let now = Instant::now();
        let coalesce = typing && self.last_edit.is_some_and(|t| now - t < COALESCE);
        if !coalesce {
            self.undo.push(Snapshot {
                source: self.source.clone(),
                sel: self.sel.clone(),
            });
            if self.undo.len() > 200 {
                self.undo.remove(0);
            }
        }
        self.last_edit = typing.then_some(now);
        self.redo.clear();
    }

    /// Replace display range `range` (the selection when `None`) with `text`.
    fn replace(&mut self, range: Option<Range<usize>>, text: &str, cx: &mut Context<Self>) {
        let mut range = range.unwrap_or(self.sel.clone());
        // Code: a closing bracket typed on a blank indented line steps back one level.
        if self.plain && range.is_empty() && matches!(text, "}" | ")" | "]") {
            range.start -= closer_dedent(&self.source, range.start);
        }
        let typing = self
            .pending_marks()
            .filter(|_| range == self.sel && !text.is_empty());
        self.typing = None;
        let src = if range == self.sel {
            self.selected_range()
        } else {
            self.inline.to_source_range(range.clone())
        };
        self.fresh = false;
        self.record(!text.is_empty() && !text.contains(char::is_whitespace));
        let typed = typing.and_then(|marks| format::insert(&self.source, range.start, text, marks));
        let (mut source, at) = if let Some(done) = typed {
            done
        } else if text.is_empty() {
            inline::delete(&self.source, src)
        } else {
            let mut s = self.source.clone();
            s.replace_range(src.clone(), text);
            (s, src.start + text.len())
        };
        let mut caret = at;
        // Code is kept as typed: `` or [] there aren't empty Markdown spans.
        if !text.is_empty() && !self.plain {
            (source, caret) = inline::tidy(&source, caret);
        }
        self.source = source;
        self.caret_src = Some(caret);
        self.reparse();
        let d = self.inline.to_display(caret);
        self.sel = d..d;
        self.reversed = false;
        self.goal_x = None;
        cx.emit(InputEvent::Change);
        cx.notify();
    }

    pub(super) fn move_to(&mut self, d: usize, cx: &mut Context<Self>) {
        self.fresh = false;
        let d = self.settle(self.clamp(d));
        self.sel = d..d;
        self.reversed = false;
        cx.notify();
    }

    pub(super) fn select_to(&mut self, d: usize, cx: &mut Context<Self>) {
        self.fresh = false;
        let anchor = if self.reversed {
            self.sel.end
        } else {
            self.sel.start
        };
        let (anchor, d) = if self.inline.revealed {
            let a = self.inline.to_source(anchor, Bias::Left);
            let h = self.inline.to_source(self.clamp(d), Bias::Left);
            self.caret_src = None;
            self.reparse();
            (self.inline.to_display(a), self.inline.to_display(h))
        } else {
            (anchor, self.clamp(d))
        };
        self.reversed = d < anchor;
        self.sel = anchor.min(d)..anchor.max(d);
        self.caret_src = None;
        cx.notify();
    }

    /// The caret leaves where the last edit put it: a link shown as typed (its target being
    /// edited) folds back to its label. Returns `d` in the new display offsets.
    fn settle(&mut self, d: usize) -> usize {
        let src = self.inline.to_source(d, Bias::Left);
        let revealed = self.inline.revealed;
        self.caret_src = None;
        if !revealed {
            return d;
        }
        self.reparse();
        self.inline.to_display(src)
    }

    /// What ⌘K (or the link card's edit) works on: the link holding the selection or caret
    /// (whole, so it's replaced), else the selection (a new link labelled with it).
    pub fn link_edit_target(&self) -> Option<LinkTarget> {
        if self.plain {
            return None;
        }
        let range = self.selected_range();
        let link =
            inline::link_span(&self.source, range.start).filter(|span| range.end <= span.close.end);
        let (range, label, url, existing, at) = match link {
            Some(span) => {
                let url = inline::target_url(&self.source, &span);
                // A bare URL is its own label.
                let label = self.source[span.content()].to_string();
                (
                    span.open.start..span.close.end,
                    label,
                    url,
                    true,
                    span.open.end,
                )
            }
            None => {
                let label = self.source[range.clone()].to_string();
                (range.clone(), label, String::new(), false, range.start)
            }
        };
        let at = self.position_of(self.inline.to_display(at))?;
        Some(LinkTarget {
            range,
            label,
            url,
            existing,
            at: point(at.x, at.y + self.line_height() + px(4.)),
        })
    }

    /// Replace source range `range` with `text` as one undoable edit; the caret goes after it.
    pub fn replace_source(&mut self, range: Range<usize>, text: &str, cx: &mut Context<Self>) {
        let range = range.start.min(self.source.len())..range.end.min(self.source.len());
        self.record(false);
        self.fresh = false;
        self.source.replace_range(range.clone(), text);
        let caret = range.start + text.len();
        self.caret_src = Some(caret);
        self.typing = None;
        self.reparse();
        let d = self.inline.to_display(caret);
        self.sel = d..d;
        self.reversed = false;
        self.goal_x = None;
        cx.emit(InputEvent::Change);
        cx.notify();
    }

    /// The link the caret is in (not at its edges, not while its target is shown as typed):
    /// its span and URL, for the link card.
    fn link_at_caret(&self) -> Option<(inline::Span, String)> {
        if self.plain || !self.sel.is_empty() || self.inline.revealed || self.selecting {
            return None;
        }
        let s = self.caret_source();
        let span = inline::link_span(&self.source, s)
            .filter(|span| span.open.start < s && s < span.close.end)?;
        let url = inline::target_url(&self.source, &span);
        Some((span, url))
    }

    /// Formatting toolbar over selected text, once the selection is made: (marks on all of
    /// it, where the toolbar's bottom-left goes in window coordinates).
    pub(super) fn format_bar(&self) -> Option<(inline::Marks, Point<Pixels>)> {
        if self.plain || self.sel.is_empty() || self.selecting || self.inline.revealed {
            return None;
        }
        let at = self.position_of(self.sel.start)?;
        let sel = self.sel.clone();
        // Spaces don't carry emphasis at a run's edges, so they don't count (as when toggling).
        let display = self.display();
        let all = sel
            .clone()
            .filter(|d| display.is_char_boundary(*d))
            .filter(|d| !display[*d..].starts_with(char::is_whitespace))
            .fold(None, |acc: Option<inline::Marks>, d| {
                let m = self.marks_at(d);
                Some(acc.map_or(m, |a| inline::Marks {
                    bold: a.bold && m.bold,
                    italic: a.italic && m.italic,
                    code: a.code && m.code,
                    strike: a.strike && m.strike,
                    link: a.link || m.link,
                    mention: a.mention || m.mention,
                }))
            });
        Some((all.unwrap_or_default(), point(at.x, at.y - px(6.))))
    }

    /// Link card under the link holding the caret: (URL, its label as shown, a bare URL, where
    /// the card goes in window coordinates). Positions come from the last frame's layout.
    pub(super) fn link_card(&self) -> Option<(String, String, bool, Point<Pixels>)> {
        let (span, url) = self.link_at_caret()?;
        let at = self.position_of(self.inline.to_display(span.open.end))?;
        let content = span.content();
        let label = self.display()
            [self.inline.to_display(content.start)..self.inline.to_display(content.end)]
            .to_string();
        Some((
            url,
            label,
            span.open.is_empty(),
            point(at.x, at.y + self.line_height() + px(4.)),
        ))
    }

    /// Just under source offset `s`, in window coordinates: where a popover for it goes. From
    /// the last frame's layout, which may predate text typed after `s` (that doesn't move it).
    pub fn point_below(&self, s: usize) -> Option<Point<Pixels>> {
        let d = self.inline.to_display(s.min(self.source.len()));
        let (layout, text, pads) = self.layout.as_ref()?;
        if text.get(..d)? != self.display().get(..d)? {
            return None;
        }
        let at = if text.is_empty() {
            self.bounds?.origin
        } else {
            layout.position_for_index(pads.to_drawn(d))?
        };
        Some(point(at.x, at.y + layout.line_height() + px(4.)))
    }

    /// Turn the link holding the caret back into its label.
    pub fn unlink(&mut self, cx: &mut Context<Self>) {
        let Some((span, _)) = self.link_at_caret().filter(|(s, _)| !s.open.is_empty()) else {
            return;
        };
        let caret = self.caret_source();
        self.record(false);
        self.fresh = false;
        let label = self.source[span.open.end..span.close.start].to_string();
        self.source
            .replace_range(span.open.start..span.close.end, &label);
        let caret = caret.clamp(span.open.end, span.close.start) - 1;
        self.caret_src = Some(caret);
        self.typing = None;
        self.reparse();
        let d = self.inline.to_display(caret);
        self.sel = d..d;
        self.reversed = false;
        cx.emit(InputEvent::Change);
        cx.notify();
    }

    /// Where relative link targets resolve.
    pub(super) fn link_dir(&self) -> PathBuf {
        self.link_dir.clone()
    }

    /// Enter while editing a link's target: put the caret after the link. False otherwise.
    pub fn finish_link(&mut self, cx: &mut Context<Self>) -> bool {
        let Some(end) = self
            .caret_src
            .filter(|_| self.inline.revealed)
            .and_then(|c| inline::link_end(&self.source, c))
        else {
            return false;
        };
        self.caret_src = Some(end);
        self.typing = None;
        self.reparse();
        let d = self.inline.to_display(end);
        self.sel = d..d;
        self.reversed = false;
        cx.notify();
        true
    }

    fn clamp(&self, d: usize) -> usize {
        let text = self.display();
        let mut d = d.min(text.len());
        while !text.is_char_boundary(d) {
            d -= 1;
        }
        d
    }

    fn prev_char(&self, d: usize) -> usize {
        self.display()[..d]
            .char_indices()
            .next_back()
            .map_or(0, |(i, _)| i)
    }

    fn next_char(&self, d: usize) -> usize {
        self.display()[d..]
            .chars()
            .next()
            .map_or(d, |c| d + c.len_utf8())
    }

    fn prev_word(&self, d: usize) -> usize {
        let text = &self.display()[..d];
        let trimmed = text.trim_end();
        let kind = trimmed.chars().next_back().map(word_char);
        trimmed
            .char_indices()
            .rev()
            .take_while(|(_, c)| Some(word_char(*c)) == kind && !c.is_whitespace())
            .last()
            .map_or(trimmed.len(), |(i, _)| i)
    }

    fn next_word(&self, d: usize) -> usize {
        let text = &self.display()[d..];
        let lead = text.len() - text.trim_start().len();
        let rest = &text[lead..];
        let kind = rest.chars().next().map(word_char);
        let len: usize = rest
            .chars()
            .take_while(|c| Some(word_char(*c)) == kind && !c.is_whitespace())
            .map(char::len_utf8)
            .sum();
        d + lead + len
    }

    /// Word at `d` (double click).
    fn word_at(&self, d: usize) -> Range<usize> {
        let text = self.display();
        let Some(c) = text[d..]
            .chars()
            .next()
            .or_else(|| text[..d].chars().next_back())
        else {
            return d..d;
        };
        let kind = word_char(c);
        let start = text[..d]
            .char_indices()
            .rev()
            .take_while(|(_, c)| word_char(*c) == kind)
            .last()
            .map_or(d, |(i, _)| i);
        let end = d + text[d..]
            .chars()
            .take_while(|c| word_char(*c) == kind)
            .map(char::len_utf8)
            .sum::<usize>();
        start..end
    }

    // ---- layout ----

    fn layout(&self) -> Option<&TextLayout> {
        self.laid_out().map(|(l, _)| l)
    }

    /// The last layout, if it's of the current text, and its pads.
    fn laid_out(&self) -> Option<(&TextLayout, &Pads)> {
        self.layout
            .as_ref()
            .filter(|(_, text, _)| *text == self.display() || self.display().is_empty())
            .map(|(l, _, p)| (l, p))
    }

    pub(super) fn rows(&self) -> Vec<Row> {
        let (Some((layout, pads)), Some(bounds)) = (self.laid_out(), self.bounds) else {
            return vec![Row {
                start: 0,
                end: self.display().len(),
                top: px(0.),
            }];
        };
        let lh = layout.line_height();
        let mut rows = Vec::new();
        let mut top = bounds.top();
        let mut line_start = 0;
        for line in layout.line_layouts() {
            let mut start = 0;
            for b in line.wrap_boundaries() {
                let ix = line.runs()[b.run_ix].glyphs[b.glyph_ix].index;
                rows.push(Row {
                    start: pads.to_display(line_start + start),
                    end: pads.to_display(line_start + ix),
                    top,
                });
                start = ix;
                top += lh;
            }
            rows.push(Row {
                start: pads.to_display(line_start + start),
                end: pads.to_display(line_start + line.len()),
                top,
            });
            top += lh;
            line_start += line.len() + 1;
        }
        let len = self.display().len();
        for r in &mut rows {
            r.start = r.start.min(len);
            r.end = r.end.min(len);
        }
        rows
    }

    pub(super) fn position_of(&self, d: usize) -> Option<Point<Pixels>> {
        let (layout, pads) = self.laid_out()?;
        if self.display().is_empty() {
            return Some(self.bounds?.origin);
        }
        layout.position_for_index(pads.to_drawn(d.min(self.display().len())))
    }

    /// Window top and bottom of the caret's line in the last layout.
    pub fn caret_span(&self) -> Option<(Pixels, Pixels)> {
        let top = self.position_of(self.cursor())?.y;
        Some((top, top + self.line_height()))
    }

    pub(super) fn line_height(&self) -> Pixels {
        self.layout().map_or(px(20.), TextLayout::line_height)
    }

    pub(super) fn index_at(&self, position: Point<Pixels>) -> usize {
        let Some((layout, pads)) = self.laid_out() else {
            return self.cursor();
        };
        if self.display().is_empty() {
            return 0;
        }
        let ix = match layout.index_for_position(position) {
            Ok(ix) | Err(ix) => ix,
        };
        self.clamp(pads.to_display(ix))
    }

    fn vertical(&mut self, step: isize, extend: bool, cx: &mut Context<Self>) {
        let rows = self.rows();
        let (row, _) = self.caret_row();
        let target = row as isize + step;
        let lh = self.line_height();
        let x = self
            .goal_x
            .or_else(|| self.position_of(self.cursor()).map(|p| p.x));
        let d = if target < 0 {
            0
        } else if target as usize >= rows.len() {
            self.display().len()
        } else {
            let r = rows[target as usize];
            match x {
                Some(x) => self.index_at(point(x, r.top + lh / 2.)),
                None => r.start,
            }
        };
        if extend {
            self.select_to(d, cx);
        } else {
            self.move_to(d, cx);
        }
        self.goal_x = x;
    }

    fn row_bounds(&self) -> (usize, usize) {
        let rows = self.rows();
        let (row, _) = self.caret_row();
        rows.get(row)
            .map_or((0, self.display().len()), |r| (r.start, r.end))
    }

    // ---- mouse ----

    pub(super) fn on_mouse_down(
        &mut self,
        event: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if event.button != MouseButton::Left {
            return;
        }
        self.focus(window, cx);
        let d = self.index_at(event.position);
        self.goal_x = None;
        // A plain click on a link follows it when the block was just opened by that click
        // (it looked like rendered text), or with ⌘ any time.
        self.press_link = (!self.plain
            && !event.modifiers.shift
            && event.click_count <= 1
            && (self.fresh || event.modifiers.secondary(cx)))
        .then(|| self.link_under(event.position, d))
        .flatten();
        if event.modifiers.shift {
            self.select_to(d, cx);
        } else {
            match event.click_count {
                2 => {
                    let w = self.word_at(d);
                    self.sel = w;
                    self.reversed = false;
                    self.caret_src = None;
                    cx.notify();
                }
                n if n >= 3 => {
                    self.sel = 0..self.display().len();
                    self.reversed = false;
                    self.caret_src = None;
                    cx.notify();
                }
                _ => self.move_to(d, cx),
            }
        }
        // Synthetic presses (a click replayed into a block just opened) can carry 0.
        self.selecting = event.click_count <= 1 && !event.modifiers.shift;
    }

    pub(super) fn on_mouse_up(
        &mut self,
        event: &MouseUpEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // The last move may not have reached where the press was released (a quick flick).
        if self.selecting && event.button == MouseButton::Left {
            self.on_drag(event.position, cx);
        }
        self.end_selecting(cx);
        if let Some(url) = self.press_link.take()
            && self.sel.is_empty()
            && event.button == MouseButton::Left
        {
            crate::components::open_link(&url, event.position, &self.link_dir, window, cx);
        }
    }

    pub(super) fn press_link_pending(&self) -> bool {
        self.press_link.is_some()
    }

    /// Target of the link drawn at `position` (display offset `d`), if any.
    fn link_under(&self, position: Point<Pixels>, d: usize) -> Option<String> {
        inline::link_at(&self.source, self.link_source_under(position, d)?)
    }

    /// A source offset inside the link drawn at window `position`, if any.
    pub fn link_source_at(&self, position: Point<Pixels>) -> Option<usize> {
        if self.plain {
            return None;
        }
        self.link_source_under(position, self.index_at(position))
    }

    fn link_source_under(&self, position: Point<Pixels>, d: usize) -> Option<usize> {
        let layout = self.layout()?;
        // `index_for_position` rounds to the nearest gap: only count a hit on a glyph.
        layout.index_for_position(position).ok()?;
        let on_link = |d: usize| {
            self.inline
                .styles
                .iter()
                .any(|(r, m)| m.link && r.start <= d && d < r.end)
        };
        let d = if on_link(d) {
            d
        } else {
            d.checked_sub(1).filter(|d| on_link(*d))?
        };
        Some(self.inline.to_source(d, Bias::Right))
    }

    pub fn has_selection(&self) -> bool {
        !self.sel.is_empty()
    }

    /// The press that started a drag selection is over: redraw, so what waits for the
    /// selection to be made (the format toolbar) shows now, not on some later frame.
    pub(super) fn end_selecting(&mut self, cx: &mut Context<Self>) {
        if self.selecting {
            self.selecting = false;
            cx.notify();
        }
    }

    pub(super) fn on_drag(&mut self, position: Point<Pixels>, cx: &mut Context<Self>) {
        if self.selecting {
            let d = self.index_at(position);
            self.select_to(d, cx);
        }
    }

    // ---- actions ----

    pub(super) fn backspace(&mut self, _: &Backspace, _: &mut Window, cx: &mut Context<Self>) {
        if self.sel.is_empty() {
            let d = self.sel.start;
            if d == 0 {
                return;
            }
            let prev = self.prev_char(d);
            self.replace(Some(prev..d), "", cx);
        } else {
            self.replace(None, "", cx);
        }
    }

    pub(super) fn delete(&mut self, _: &Delete, _: &mut Window, cx: &mut Context<Self>) {
        if self.sel.is_empty() {
            let d = self.sel.start;
            let next = self.next_char(d);
            if next > d {
                self.replace(Some(d..next), "", cx);
            }
        } else {
            self.replace(None, "", cx);
        }
    }

    fn delete_to(&mut self, d: usize, cx: &mut Context<Self>) {
        if !self.sel.is_empty() {
            self.replace(None, "", cx);
            return;
        }
        let c = self.sel.start;
        let range = c.min(d)..c.max(d);
        if !range.is_empty() {
            self.replace(Some(range), "", cx);
        }
    }

    pub(super) fn delete_to_line_start(
        &mut self,
        _: &DeleteToBeginningOfLine,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (start, _) = self.row_bounds();
        self.delete_to(start, cx);
    }

    pub(super) fn delete_to_line_end(
        &mut self,
        _: &DeleteToEndOfLine,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (_, end) = self.row_bounds();
        self.delete_to(end, cx);
    }

    pub(super) fn delete_word_back(
        &mut self,
        _: &DeleteToPreviousWordStart,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let d = self.prev_word(self.sel.start);
        self.delete_to(d, cx);
    }

    pub(super) fn delete_word_forward(
        &mut self,
        _: &DeleteToNextWordEnd,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let d = self.next_word(self.sel.end);
        self.delete_to(d, cx);
    }

    pub(super) fn left(&mut self, _: &MoveLeft, _: &mut Window, cx: &mut Context<Self>) {
        let d = if self.sel.is_empty() {
            self.prev_char(self.sel.start)
        } else {
            self.sel.start
        };
        self.move_to(d, cx);
        self.goal_x = None;
    }

    pub(super) fn right(&mut self, _: &MoveRight, _: &mut Window, cx: &mut Context<Self>) {
        if let Some(marks) = self.step_out_marks() {
            self.set_typing_marks(marks, cx);
            self.goal_x = None;
            return;
        }
        let d = if self.sel.is_empty() {
            self.next_char(self.sel.end)
        } else {
            self.sel.end
        };
        self.move_to(d, cx);
        self.goal_x = None;
    }

    pub(super) fn up(&mut self, _: &MoveUp, _: &mut Window, cx: &mut Context<Self>) {
        self.vertical(-1, false, cx);
    }

    pub(super) fn down(&mut self, _: &MoveDown, _: &mut Window, cx: &mut Context<Self>) {
        self.vertical(1, false, cx);
    }

    pub(super) fn select_left(&mut self, _: &SelectLeft, _: &mut Window, cx: &mut Context<Self>) {
        let d = self.prev_char(self.cursor());
        self.select_to(d, cx);
    }

    pub(super) fn select_right(&mut self, _: &SelectRight, _: &mut Window, cx: &mut Context<Self>) {
        let d = self.next_char(self.cursor());
        self.select_to(d, cx);
    }

    pub(super) fn select_up(&mut self, _: &SelectUp, _: &mut Window, cx: &mut Context<Self>) {
        self.vertical(-1, true, cx);
    }

    pub(super) fn select_down(&mut self, _: &SelectDown, _: &mut Window, cx: &mut Context<Self>) {
        self.vertical(1, true, cx);
    }

    pub(super) fn home(&mut self, _: &MoveHome, _: &mut Window, cx: &mut Context<Self>) {
        let (start, _) = self.row_bounds();
        self.move_to(start, cx);
    }

    pub(super) fn end(&mut self, _: &MoveEnd, _: &mut Window, cx: &mut Context<Self>) {
        let (_, end) = self.row_bounds();
        self.move_to(end, cx);
    }

    pub(super) fn line_start(
        &mut self,
        _: &MoveToStartOfLine,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (start, _) = self.row_bounds();
        self.move_to(start, cx);
    }

    pub(super) fn line_end(&mut self, _: &MoveToEndOfLine, _: &mut Window, cx: &mut Context<Self>) {
        let (_, end) = self.row_bounds();
        self.move_to(end, cx);
    }

    pub(super) fn to_start(&mut self, _: &MoveToStart, _: &mut Window, cx: &mut Context<Self>) {
        self.move_to(0, cx);
    }

    pub(super) fn to_end(&mut self, _: &MoveToEnd, _: &mut Window, cx: &mut Context<Self>) {
        self.move_to(self.display().len(), cx);
    }

    pub(super) fn word_left(
        &mut self,
        _: &MoveToPreviousWord,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let d = self.prev_word(self.cursor());
        self.move_to(d, cx);
    }

    pub(super) fn word_right(
        &mut self,
        _: &MoveToNextWord,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let d = self.next_word(self.cursor());
        self.move_to(d, cx);
    }

    pub(super) fn select_all(&mut self, _: &SelectAll, _: &mut Window, cx: &mut Context<Self>) {
        self.sel = 0..self.display().len();
        self.reversed = false;
        self.caret_src = None;
        cx.notify();
    }

    pub(super) fn select_line_start(
        &mut self,
        _: &SelectToStartOfLine,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (start, _) = self.row_bounds();
        self.select_to(start, cx);
    }

    pub(super) fn select_line_end(
        &mut self,
        _: &SelectToEndOfLine,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (_, end) = self.row_bounds();
        self.select_to(end, cx);
    }

    pub(super) fn select_start(
        &mut self,
        _: &SelectToStart,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.select_to(0, cx);
    }

    pub(super) fn select_end(&mut self, _: &SelectToEnd, _: &mut Window, cx: &mut Context<Self>) {
        self.select_to(self.display().len(), cx);
    }

    pub(super) fn select_word_left(
        &mut self,
        _: &SelectToPreviousWordStart,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let d = self.prev_word(self.cursor());
        self.select_to(d, cx);
    }

    pub(super) fn select_word_right(
        &mut self,
        _: &SelectToNextWordEnd,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let d = self.next_word(self.cursor());
        self.select_to(d, cx);
    }

    /// Copies Markdown, so formatting survives a paste back into a note.
    /// Copies the text as shown, with its Markdown attached so formatting survives a paste
    /// back into a note. With nothing selected the action goes on (block selection).
    pub fn copy(&mut self, _: &Copy, _: &mut Window, cx: &mut Context<Self>) {
        if self.sel.is_empty() {
            cx.propagate();
            return;
        }
        let shown = self.display()[self.sel.clone()].to_string();
        let markdown = inline::extract(&self.source, self.selected_range());
        cx.write_to_clipboard(if shown == markdown {
            ClipboardItem::new_string(shown)
        } else {
            ClipboardItem::new_string_with_metadata(shown, format!("{MARKDOWN}{markdown}"))
        });
    }

    pub fn cut(&mut self, _: &Cut, window: &mut Window, cx: &mut Context<Self>) {
        if !self.sel.is_empty() {
            self.copy(&Copy, window, cx);
            self.replace(None, "", cx);
        }
    }

    pub fn paste(&mut self, _: &Paste, _: &mut Window, cx: &mut Context<Self>) {
        let item = cx.read_from_clipboard();
        let markdown = item
            .as_ref()
            .and_then(|c| c.metadata())
            .and_then(|m| m.strip_prefix(MARKDOWN))
            .map(str::to_string);
        if let Some(mut text) = markdown.or_else(|| item.and_then(|c| c.text())) {
            // A URL pasted over selected text links it.
            let url = text.trim();
            if !self.plain
                && !self.sel.is_empty()
                && crate::tasks::is_url(url)
                && !url.contains(char::is_whitespace)
            {
                let label = &self.source[self.selected_range()];
                text = inline::link_markdown(label, url);
            }
            self.last_edit = None;
            self.typing = None;
            self.replace(None, &text, cx);
            self.last_edit = None;
        }
    }

    pub(super) fn undo(&mut self, _: &Undo, _: &mut Window, cx: &mut Context<Self>) {
        self.restore(false, cx);
    }

    pub(super) fn redo(&mut self, _: &Redo, _: &mut Window, cx: &mut Context<Self>) {
        self.restore(true, cx);
    }

    fn restore(&mut self, redo: bool, cx: &mut Context<Self>) {
        let (from, to) = if redo {
            (&mut self.redo, &mut self.undo)
        } else {
            (&mut self.undo, &mut self.redo)
        };
        let Some(snap) = from.pop() else { return };
        to.push(Snapshot {
            source: std::mem::take(&mut self.source),
            sel: self.sel.clone(),
        });
        self.source = snap.source;
        self.reparse();
        self.sel = self.clamp(snap.sel.start)..self.clamp(snap.sel.end);
        self.caret_src = None;
        self.last_edit = None;
        cx.emit(InputEvent::Change);
        cx.notify();
    }

    /// Enter that reaches the text (the editor takes it in text blocks): a line break.
    pub(super) fn enter(&mut self, action: &Enter, _: &mut Window, cx: &mut Context<Self>) {
        if !action.secondary {
            self.last_edit = None;
            let text = if self.plain {
                format!("\n{}", code_indent(&self.source, self.sel.start))
            } else {
                "\n".into()
            };
            self.replace(None, &text, cx);
        }
    }

    /// Code: a selection over several lines indents them all, else four spaces.
    pub(super) fn tab(&mut self, _: &IndentInline, _: &mut Window, cx: &mut Context<Self>) {
        if !self.plain {
            return;
        }
        if self.source[self.sel.clone()].contains('\n') {
            self.shift_lines(true, cx);
        } else {
            self.replace(None, CODE_INDENT, cx);
        }
    }

    /// Code: un-indent the lines under the caret or selection.
    pub(super) fn outdent(&mut self, _: &OutdentInline, _: &mut Window, cx: &mut Context<Self>) {
        if self.plain {
            self.shift_lines(false, cx);
        }
    }

    /// Indent (or un-indent) every line the selection touches, keeping it on the same text.
    fn shift_lines(&mut self, indent: bool, cx: &mut Context<Self>) {
        let (source, sel) = shift_lines(&self.source, self.sel.clone(), indent);
        if source == self.source {
            return;
        }
        self.fresh = false;
        self.record(false);
        self.source = source;
        self.caret_src = None;
        self.reparse();
        self.sel = sel;
        self.reversed = false;
        self.goal_x = None;
        cx.emit(InputEvent::Change);
        cx.notify();
    }

    pub(super) fn character_palette(
        &mut self,
        _: &ShowCharacterPalette,
        window: &mut Window,
        _: &mut Context<Self>,
    ) {
        window.show_character_palette();
    }

    // ---- UTF-16 (platform input) ----

    fn to_utf16(&self, d: usize) -> usize {
        self.display()[..d.min(self.display().len())]
            .encode_utf16()
            .count()
    }

    fn from_utf16(&self, u: usize) -> usize {
        let mut units = 0;
        for (i, c) in self.display().char_indices() {
            if units >= u {
                return i;
            }
            units += c.len_utf16();
        }
        self.display().len()
    }

    fn range_to_utf16(&self, r: &Range<usize>) -> Range<usize> {
        self.to_utf16(r.start)..self.to_utf16(r.end)
    }

    fn range_from_utf16(&self, r: &Range<usize>) -> Range<usize> {
        self.from_utf16(r.start)..self.from_utf16(r.end)
    }
}

impl EntityInputHandler for RichTextState {
    fn text_for_range(
        &mut self,
        range: Range<usize>,
        actual: &mut Option<Range<usize>>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<String> {
        let range = self.range_from_utf16(&range);
        actual.replace(self.range_to_utf16(&range));
        Some(self.display()[range].to_string())
    }

    fn selected_text_range(
        &mut self,
        _: bool,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<UTF16Selection> {
        Some(UTF16Selection {
            range: self.range_to_utf16(&self.sel),
            reversed: self.reversed,
        })
    }

    fn set_selected_text_range(
        &mut self,
        range: Range<usize>,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let r = self.range_from_utf16(&range);
        self.sel = r;
        self.reversed = false;
        self.caret_src = None;
        cx.notify();
    }

    fn text_length_utf16(&mut self, _: &mut Window, _: &mut Context<Self>) -> Option<usize> {
        Some(self.to_utf16(self.display().len()))
    }

    fn marked_text_range(&self, _: &mut Window, _: &mut Context<Self>) -> Option<Range<usize>> {
        self.marked.as_ref().map(|r| self.range_to_utf16(r))
    }

    fn unmark_text(&mut self, _: &mut Window, cx: &mut Context<Self>) {
        self.marked = None;
        cx.notify();
    }

    fn replace_text_in_range(
        &mut self,
        range: Option<Range<usize>>,
        text: &str,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let range = range
            .map(|r| self.range_from_utf16(&r))
            .or(self.marked.take());
        self.marked = None;
        self.replace(range, text, cx);
    }

    fn replace_and_mark_text_in_range(
        &mut self,
        range: Option<Range<usize>>,
        text: &str,
        selected: Option<Range<usize>>,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let range = range
            .map(|r| self.range_from_utf16(&r))
            .or(self.marked.take());
        let start = range.as_ref().map_or(self.sel.start, |r| r.start);
        self.replace(range, text, cx);
        if text.is_empty() {
            self.marked = None;
            return;
        }
        let end = self.sel.start;
        self.marked = Some(start..end);
        if let Some(sel) = selected {
            let base = self.to_utf16(start);
            let len = text.encode_utf16().count();
            let s = self.from_utf16(base + sel.start.min(len));
            let e = self.from_utf16(base + sel.end.min(len));
            self.sel = s..e;
        }
    }

    fn bounds_for_range(
        &mut self,
        range: Range<usize>,
        _: Bounds<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<Bounds<Pixels>> {
        let range = self.range_from_utf16(&range);
        let start = self.position_of(range.start)?;
        let end = self.position_of(range.end).unwrap_or(start);
        let width = if end.y == start.y {
            end.x - start.x
        } else {
            px(1.)
        };
        Some(Bounds::new(start, size(width, self.line_height())))
    }

    fn character_index_for_point(
        &mut self,
        point: Point<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<usize> {
        let d = self.index_at(point);
        Some(self.to_utf16(d))
    }
}

/// Word characters vs. punctuation vs. space, for word motion.
fn word_char(c: char) -> u8 {
    if c.is_alphanumeric() || c == '_' {
        0
    } else if c.is_whitespace() {
        1
    } else {
        2
    }
}

/// One indent level in code blocks.
const CODE_INDENT: &str = "    ";

/// The indent for a new line after offset `at` in code: the current line's, one level more
/// after a line that opens a block (`{`, `(`, `[`, `:`).
fn code_indent(source: &str, at: usize) -> String {
    let at = at.min(source.len());
    let line = &source[source[..at].rfind('\n').map_or(0, |i| i + 1)..at];
    let indent: String = line
        .chars()
        .take_while(|c| *c == ' ' || *c == '\t')
        .collect();
    if line.trim_end().ends_with(['{', '(', '[', ':']) {
        indent + CODE_INDENT
    } else {
        indent
    }
}

/// How many spaces before `at` a closing bracket typed there takes back: up to one level,
/// when the line holds only spaces so far.
fn closer_dedent(source: &str, at: usize) -> usize {
    let line = &source[source[..at].rfind('\n').map_or(0, |i| i + 1)..at];
    if !line.is_empty() && line.bytes().all(|b| b == b' ') {
        line.len().min(CODE_INDENT.len())
    } else {
        0
    }
}

/// `source` with the lines `sel` touches indented (or un-indented by up to one level), and
/// the selection moved with its text.
fn shift_lines(source: &str, sel: Range<usize>, indent: bool) -> (String, Range<usize>) {
    let first = source[..sel.start].rfind('\n').map_or(0, |i| i + 1);
    // A selection ending at a line's start doesn't take that line.
    let end = if sel.end > sel.start && source[..sel.end].ends_with('\n') {
        sel.end - 1
    } else {
        sel.end
    };
    let last = source[end..].find('\n').map_or(source.len(), |i| end + i);
    let mut out = String::new();
    let mut first_delta = 0isize;
    for (i, line) in source[first..last].split('\n').enumerate() {
        if i > 0 {
            out.push('\n');
        }
        let delta = if indent {
            out.push_str(CODE_INDENT);
            out.push_str(line);
            CODE_INDENT.len() as isize
        } else {
            let spaces = line
                .bytes()
                .take(CODE_INDENT.len())
                .take_while(|b| *b == b' ')
                .count();
            let cut = if spaces == 0 && line.starts_with('\t') {
                1
            } else {
                spaces
            };
            out.push_str(&line[cut..]);
            -(cut as isize)
        };
        if i == 0 {
            first_delta = delta;
        }
    }
    let total = out.len() as isize - (last - first) as isize;
    let mut text = source.to_string();
    text.replace_range(first..last, &out);
    let start = (sel.start as isize + first_delta).max(first as isize) as usize;
    let end = (sel.end as isize + total).max(start as isize) as usize;
    (text, start..end)
}

#[cfg(test)]
mod code_tests {
    use super::{closer_dedent, code_indent, shift_lines};

    #[test]
    fn closers_dedent_blank_lines() {
        assert_eq!(closer_dedent("a {\n        ", 12), 4);
        assert_eq!(closer_dedent("a {\n  ", 6), 2);
        assert_eq!(closer_dedent("a {\n    x", 9), 0);
    }

    #[test]
    fn new_lines_keep_indent() {
        assert_eq!(code_indent("fn a() {", 8), "    ");
        assert_eq!(code_indent("    let x = 1;", 14), "    ");
        assert_eq!(code_indent("if x:", 5), "    ");
        assert_eq!(code_indent("a\n  b", 5), "  ");
    }

    #[test]
    fn shifts_selected_lines() {
        let (t, s) = shift_lines("a\nb\nc", 0..3, true);
        assert_eq!(t, "    a\n    b\nc");
        assert_eq!(s, 4..11);
        let (t, s) = shift_lines(&t, s, false);
        assert_eq!(t, "a\nb\nc");
        assert_eq!(s, 0..3);
        // Caret only: its own line.
        let (t, s) = shift_lines("x\n      y", 9..9, false);
        assert_eq!(t, "x\n  y");
        assert_eq!(s, 5..5);
    }
}
