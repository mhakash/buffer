//! The Markdown source editor behind a note's or task note's **Markdown** button: the kit
//! textarea (it grows with the page) with syntax colors laid on as decorations, and Markdown
//! keys: Enter continues a list, to-do or quote; ⌘B ⌘I ⌘E ⌘⇧X wrap the selection in markers;
//! ⌘K makes it a link.
//!
//! Programmatic textarea edits are silent, so each one emits `InputEvent::Change` itself: the
//! page's save on change sees them like typing.

use std::{ops::Range, time::Duration};

use gpui_kit::component::{
    ActiveTheme, Theme,
    clipboard::Clipboard,
    h_flex,
    input::{Enter, InputEvent, TextDecoration, TextareaState},
    v_flex,
};
use gpui_kit::{
    App, Div, Entity, InteractiveElement, IntoElement, Pixels, ScrollHandle, Task, WeakEntity,
    Window, div, point, prelude::*, px,
};

use super::syntax;
use crate::editor::{Bold, InlineCode, Italic, Link, Strikethrough};

/// Key context of the wrapper; `editor::init` binds the formatting keys in it.
pub const CONTEXT: &str = "MarkdownSource";

/// Colors `state`'s Markdown, parsed off the main thread after a short pause. Keep the task:
/// dropping it (the next change) cancels a parse that would be stale. Decorations follow
/// edits made meanwhile, so colors stay on their text until the new ones land.
pub fn highlight(state: &Entity<TextareaState>, cx: &mut App) -> Task<()> {
    let text = state.read(cx).value().to_string();
    let colors = cx.theme().highlight_theme.style.syntax.clone();
    let state = state.downgrade();
    cx.spawn(async move |cx| {
        cx.background_executor()
            .timer(Duration::from_millis(40))
            .await;
        let source = text.clone();
        let names = cx
            .background_executor()
            .spawn(async move { syntax::names("markdown", &source) })
            .await;
        state
            .update(cx, |state, cx| {
                if state.value().as_ref() != text {
                    return;
                }
                let decorations = syntax::styles(&names, &colors)
                    .into_iter()
                    .map(|(range, style)| TextDecoration::new(range, style))
                    .collect();
                state.set_decorations(decorations, cx);
            })
            .ok();
    })
}

/// The source editor in a card like a code block's: a "Markdown" header with copy (on
/// hover) over `editor` (the textarea for `state`), with the Markdown keys.
pub fn card(state: &Entity<TextareaState>, theme: &Theme, editor: impl IntoElement) -> Div {
    let value = state.clone();
    keys(state, v_flex())
        .group("md-source")
        .w_full()
        .rounded_xl()
        .bg(theme.accent)
        .border_1()
        .border_color(theme.border)
        .child(
            h_flex()
                .h(px(30.))
                .pl_4()
                .pr_2()
                .justify_between()
                .items_center()
                .font_family(theme.font_family.clone())
                .text_xs()
                .text_color(theme.muted_foreground)
                .child("Markdown")
                .child(
                    div()
                        .opacity(0.)
                        .group_hover("md-source", |s| s.opacity(1.))
                        .child(
                            Clipboard::new("md-source-copy")
                                .tooltip("Copy Markdown")
                                .value_fn(move |_, cx| value.read(cx).value()),
                        ),
                ),
        )
        // The textarea pads 4px itself.
        .child(
            div()
                .px_3()
                .pb(px(12.))
                .font_family(theme.mono_font_family.clone())
                .child(editor),
        )
}

/// Puts `state`'s caret at byte `offset` and, once the text is laid out, scrolls `scroll` (the
/// page around the growing textarea) so the caret's line sits a third of the way down, unless
/// it's well in view already. For switching from the block editor at the same place.
pub fn place_caret(
    state: &Entity<TextareaState>,
    offset: usize,
    scroll: ScrollHandle,
    window: &mut Window,
    cx: &mut App,
) {
    state.update(cx, |s, cx| s.set_selected_range(offset..offset, cx));
    reveal_when_grown(state.downgrade(), offset, scroll, None, 0, window);
}

/// The textarea grows to its text over a few frames: wait until its height holds for a frame
/// (at most `MAX_FRAMES`), then scroll to the caret.
fn reveal_when_grown(
    state: WeakEntity<TextareaState>,
    offset: usize,
    scroll: ScrollHandle,
    last_height: Option<Pixels>,
    frame: usize,
    window: &mut Window,
) {
    const MAX_FRAMES: usize = 30;
    window.on_next_frame(move |window, cx| {
        let Some(entity) = state.upgrade() else {
            return;
        };
        let height = entity.read(cx).text_bounds().map(|b| b.size.height);
        if frame < MAX_FRAMES && (height.is_none() || height != last_height) {
            reveal_when_grown(state, offset, scroll, height, frame + 1, window);
            return;
        }
        let Some(caret) = entity.read(cx).range_to_bounds(&(offset..offset)) else {
            return;
        };
        let view = scroll.bounds();
        let margin = view.size.height / 4.;
        if caret.top() >= view.top() + margin && caret.bottom() <= view.bottom() - margin {
            return;
        }
        let delta = caret.top() - (view.top() + view.size.height / 3.);
        let current = scroll.offset();
        let y = (current.y - delta).max(-scroll.max_offset().y).min(px(0.));
        scroll.set_offset(point(current.x, y));
        window.refresh();
    });
}

/// `el` (holding the textarea for `state`) with the Markdown keys.
pub fn keys(state: &Entity<TextareaState>, el: Div) -> Div {
    let wrap = |marker: &'static str| {
        let state = state.clone();
        move |window: &mut Window, cx: &mut App| toggle_wrap(&state, marker, window, cx)
    };
    let (bold, italic, code, strike) = (wrap("**"), wrap("_"), wrap("`"), wrap("~~"));
    let enter = state.clone();
    let link = state.clone();
    el.key_context(CONTEXT)
        .capture_action(move |action: &Enter, window, cx| {
            if !action.secondary && !action.shift && continue_list(&enter, window, cx) {
                cx.stop_propagation();
            }
        })
        .on_action(move |_: &Bold, window, cx| bold(window, cx))
        .on_action(move |_: &Italic, window, cx| italic(window, cx))
        .on_action(move |_: &InlineCode, window, cx| code(window, cx))
        .on_action(move |_: &Strikethrough, window, cx| strike(window, cx))
        .on_action(move |_: &Link, window, cx| make_link(&link, window, cx))
}

/// Replaces `range` with `text`, selects `select` (offsets into the new text), and reports the
/// change.
fn edit(
    state: &Entity<TextareaState>,
    range: Range<usize>,
    text: &str,
    select: Range<usize>,
    window: &mut Window,
    cx: &mut App,
) {
    state.update(cx, |s, cx| {
        s.set_selected_range(range, cx);
        s.replace(text.to_string(), window, cx);
        s.set_selected_range(select, cx);
        cx.emit(InputEvent::Change);
    });
}

fn toggle_wrap(state: &Entity<TextareaState>, marker: &str, window: &mut Window, cx: &mut App) {
    let (text, sel) = {
        let s = state.read(cx);
        (s.value().to_string(), s.selected_range())
    };
    let (range, replacement, select) = wrap(&text, sel, marker);
    edit(state, range, &replacement, select, window, cx);
}

/// Wrapping `sel` of `text` in `marker`, or unwrapping it when it's wrapped already: the range
/// to replace, its replacement and the selection after (the same text, markers outside).
fn wrap(text: &str, sel: Range<usize>, marker: &str) -> (Range<usize>, String, Range<usize>) {
    let m = marker.len();
    let inner = &text[sel.clone()];
    let around = sel.start >= m
        && text[..sel.start].ends_with(marker)
        && text[sel.end..].starts_with(marker);
    if around {
        let start = sel.start - m;
        return (
            start..sel.end + m,
            inner.to_string(),
            start..start + inner.len(),
        );
    }
    // Spaces stay outside the markers (`** bold**` isn't bold).
    let lead = inner.len() - inner.trim_start().len();
    let trail = inner.len() - inner.trim_end().len();
    let core = inner.trim();
    let start = sel.start + lead;
    let end = sel.end - trail;
    (
        start..end,
        format!("{marker}{core}{marker}"),
        start + m..start + m + core.len(),
    )
}

/// ⌘K: `[selection](|)` with the caret in the URL; a selected URL becomes `[|](url)`.
fn make_link(state: &Entity<TextareaState>, window: &mut Window, cx: &mut App) {
    let (text, sel) = {
        let s = state.read(cx);
        (s.value().to_string(), s.selected_range())
    };
    let inner = &text[sel.clone()];
    let (replacement, caret) = if crate::tasks::is_url(inner.trim()) {
        (format!("[]({})", inner.trim()), 1)
    } else {
        (format!("[{inner}]()"), inner.len() + 3)
    };
    let at = sel.start + caret;
    edit(state, sel, &replacement, at..at, window, cx);
}

/// Enter in a list item, to-do or quote: the next line starts with the same marker (numbers
/// count up, to-dos start unchecked). On an item left empty, Enter ends the list instead.
fn continue_list(state: &Entity<TextareaState>, window: &mut Window, cx: &mut App) -> bool {
    let (text, sel) = {
        let s = state.read(cx);
        (s.value().to_string(), s.selected_range())
    };
    if !sel.is_empty() {
        return false;
    }
    let at = sel.start;
    let line_start = text[..at].rfind('\n').map_or(0, |i| i + 1);
    let line_end = text[at..].find('\n').map_or(text.len(), |i| at + i);
    if in_fence(&text[..line_start]) {
        return false;
    }
    let Some(next) = next_marker(&text[line_start..at], &text[at..line_end]) else {
        return false;
    };
    match next {
        Next::End => {
            // The empty item's marker goes; the line stays, empty.
            edit(
                state,
                line_start..at,
                "",
                line_start..line_start,
                window,
                cx,
            );
        }
        Next::Marker(marker) => {
            let insert = format!("\n{marker}");
            let caret = at + insert.len();
            edit(state, at..at, &insert, caret..caret, window, cx);
        }
    }
    true
}

#[derive(Debug, PartialEq, Eq)]
enum Next {
    /// Start the next line with this.
    Marker(String),
    /// The item is empty: drop its marker.
    End,
}

/// What Enter does after `before` (the line up to the caret), with `after` the rest of the
/// line: `None` when the line isn't a list item, to-do or quote.
fn next_marker(before: &str, after: &str) -> Option<Next> {
    let indent_len = before.len() - before.trim_start_matches([' ', '\t']).len();
    let (indent, rest) = before.split_at(indent_len);
    let (marker, body) = if let Some(body) = rest.strip_prefix("> ") {
        ("> ".to_string(), body)
    } else if let Some(body) = ["- ", "* ", "+ "]
        .iter()
        .find_map(|m| rest.strip_prefix(m).map(|b| (*m, b)))
    {
        let (bullet, body) = body;
        match ["[ ] ", "[x] ", "[X] "]
            .iter()
            .find_map(|b| body.strip_prefix(b))
        {
            Some(body) => (format!("{bullet}[ ] "), body),
            None => (bullet.to_string(), body),
        }
    } else {
        let digits = rest.len() - rest.trim_start_matches(|c: char| c.is_ascii_digit()).len();
        let n: usize = rest[..digits].parse().ok()?;
        let after_n = &rest[digits..];
        let sep = after_n.chars().next().filter(|c| *c == '.' || *c == ')')?;
        let body = after_n[1..].strip_prefix(' ')?;
        (format!("{}{sep} ", n + 1), body)
    };
    if body.trim().is_empty() && after.trim().is_empty() {
        return Some(Next::End);
    }
    Some(Next::Marker(format!("{indent}{marker}")))
}

/// Whether text ending at a line start leaves that line inside a ``` or ~~~ fence.
fn in_fence(before: &str) -> bool {
    before
        .lines()
        .filter(|l| {
            let t = l.trim_start();
            t.starts_with("```") || t.starts_with("~~~")
        })
        .count()
        % 2
        == 1
}

#[cfg(test)]
mod tests {
    use super::*;

    fn marker(s: &str) -> Option<Next> {
        Some(Next::Marker(s.into()))
    }

    #[test]
    fn lists_continue() {
        assert_eq!(next_marker("- item", ""), marker("- "));
        assert_eq!(next_marker("  * item", ""), marker("  * "));
        assert_eq!(next_marker("9. nine", ""), marker("10. "));
        assert_eq!(next_marker("1) one", ""), marker("2) "));
        assert_eq!(next_marker("- [x] done", ""), marker("- [ ] "));
        assert_eq!(next_marker("> quote", ""), marker("> "));
        assert_eq!(next_marker("- ", ""), Some(Next::End));
        assert_eq!(next_marker("- [ ] ", ""), Some(Next::End));
        // Caret before the item's text: split it.
        assert_eq!(next_marker("- ", "text"), marker("- "));
        assert_eq!(next_marker("plain", ""), None);
        assert_eq!(next_marker("2024 was", ""), None);
        assert_eq!(next_marker("-not a list", ""), None);
    }

    #[test]
    fn fences_are_left_alone() {
        assert!(in_fence("text\n```yaml\n"));
        assert!(!in_fence("```\ncode\n```\n"));
    }

    #[test]
    fn wraps_and_unwraps() {
        let (r, t, s) = wrap("a bold b", 2..6, "**");
        assert_eq!((r, t.as_str(), s), (2..6, "**bold**", 4..8));
        let (r, t, s) = wrap("a **bold** b", 4..8, "**");
        assert_eq!((r, t.as_str(), s), (2..10, "bold", 2..6));
        let (r, t, _) = wrap("a bold b", 1..7, "_");
        assert_eq!((r, t.as_str()), (2..6, "_bold_"));
        let (r, t, s) = wrap("ab", 1..1, "`");
        assert_eq!((r, t.as_str(), s), (1..1, "``", 2..2));
    }
}
