//! Copy, cut and paste of blocks. The clipboard carries plain Markdown, so blocks paste into
//! other apps and Markdown from anywhere pastes as blocks.

use gpui_kit::{ClipboardItem, Context, Window};

use super::{
    BlockEditor, Caret, images,
    model::{self, Block, Kind},
    selection::Selection,
};

impl BlockEditor {
    /// ⌘C / ⌘X on selected blocks.
    pub(super) fn copy_blocks(&mut self, cut: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(range) = self.selection.map(|s| s.range()) else {
            return;
        };
        let markdown = self.doc.range_markdown(range.clone());
        cx.write_to_clipboard(ClipboardItem::new_string(markdown));
        if cut {
            self.delete_range(range, window, cx);
        }
    }

    /// The clipboard as blocks ready to insert (fresh ids).
    fn clipboard_blocks(&mut self, cx: &Context<Self>) -> Vec<Block> {
        let text = cx
            .read_from_clipboard()
            .and_then(|c| c.text())
            .unwrap_or_default();
        let blocks = model::parse(&text).blocks;
        self.doc.adopt(blocks)
    }

    /// ⌘V with blocks selected: paste after them (at the end when nothing is selected) and
    /// select what was pasted.
    pub(super) fn paste_blocks(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let at = self
            .selection
            .map_or(self.doc.blocks.len(), |s| s.range().end);
        if self.paste_images(super::files::Place::At(at), cx) {
            return;
        }
        let blocks = self.clipboard_blocks(cx);
        if blocks.is_empty() {
            return;
        }
        self.checkpoint();
        let range = self.insert_blocks(at, blocks);
        self.select(Selection::span(range), window, cx);
        self.changed(cx);
    }

    /// ⌘V while editing: Markdown that is a block of its own (see `pastes_as_blocks`) splits
    /// the block at the caret and goes in between; anything else is left to the textarea
    /// (pasted as text).
    pub(super) fn paste_into_block(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(ix) = self.active else { return };
        if self.menu_open() || !self.doc.blocks[ix].kind.is_text() {
            return;
        }
        let id = self.doc.blocks[ix].id;
        if self.paste_images(super::files::Place::Into(id), cx) {
            cx.stop_propagation();
            self.deactivate(cx);
            return;
        }
        let text = cx
            .read_from_clipboard()
            .and_then(|c| c.text())
            .unwrap_or_default();
        let parsed = model::parse(&text).blocks;
        let here_empty = self.text(cx).trim().is_empty();
        if !pastes_as_blocks(&parsed, here_empty) {
            return;
        }
        cx.stop_propagation();
        self.checkpoint();
        let blocks = self.doc.adopt(parsed);
        let current = self.text(cx);
        let sel = self.input.read(cx).selected_range();
        let (before, after) = (
            current[..sel.start].to_string(),
            current[sel.end..].to_string(),
        );
        // An empty block (or a paragraph empty before the caret) is replaced; otherwise its
        // text before the caret stays above.
        let at = if before.trim().is_empty()
            && (after.trim().is_empty() || self.doc.blocks[ix].kind == Kind::Paragraph)
        {
            self.doc.blocks.remove(ix);
            ix
        } else {
            self.doc.blocks[ix].set_text(before);
            ix + 1
        };
        let range = self.insert_blocks(at, blocks);
        let mut last = range.end - 1;
        if !after.is_empty() {
            let rest = self.doc.block(Kind::Paragraph, after);
            self.doc.blocks.insert(range.end, rest);
            last = range.end;
        }
        if !shown_rendered(&self.doc.blocks[last]) {
            self.activate(last, Caret::End, window, cx);
        } else {
            // A diagram, image or table shows rendered, selected like a block paste, rather
            // than opening its source.
            self.select(Selection::span(range), window, cx);
        }
        self.changed(cx);
    }
}

/// Whether Markdown pasted into a text block goes in as blocks rather than as text: several
/// blocks always do; a single one does when it can't live inline (a fence, table or divider)
/// or, for any other kind but a plain-text paragraph, when the block pasted into is empty (so
/// `## Title` mid-sentence stays text).
fn pastes_as_blocks(parsed: &[Block], here_empty: bool) -> bool {
    match parsed {
        [] => false,
        [one] => match one.kind {
            Kind::Code(_) | Kind::Table | Kind::Divider => true,
            Kind::Paragraph => here_empty && images::parse(&one.text).is_some(),
            _ => here_empty,
        },
        _ => true,
    }
}

/// Drawn as something other than its text (diagram, code, table, image row…).
fn shown_rendered(block: &Block) -> bool {
    !block.kind.is_text() || (block.kind == Kind::Paragraph && images::parse(&block.text).is_some())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pastes(md: &str, here_empty: bool) -> bool {
        pastes_as_blocks(&model::parse(md).blocks, here_empty)
    }

    #[test]
    fn single_blocks_that_cannot_be_inline_paste_as_blocks() {
        let diagram = "```mermaid\nflowchart LR\n  A --> B\n```";
        assert!(pastes(diagram, false));
        assert!(pastes(diagram, true));
        assert!(pastes("```rust\nfn main() {}\n```", false));
        assert!(pastes("| a | b |\n|---|---|\n| 1 | 2 |", false));
        assert!(pastes("---", false));
    }

    #[test]
    fn other_single_blocks_paste_as_blocks_only_into_an_empty_line() {
        for md in ["## Title", "- item", "- [ ] todo", "> quote"] {
            assert!(pastes(md, true), "{md}");
            assert!(!pastes(md, false), "{md}");
        }
        assert!(!pastes("plain words", true));
        assert!(pastes("![cat](files/cat.png)", true));
        assert!(!pastes("![cat](files/cat.png)", false));
        assert!(!pastes("", true));
    }

    #[test]
    fn several_blocks_always_paste_as_blocks() {
        assert!(pastes("one\n\ntwo", false));
    }
}
