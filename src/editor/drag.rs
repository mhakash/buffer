//! Moving blocks by dragging the ⋮⋮ handle. Dragging a selected block carries the whole
//! selection; an accent line shows where they'll land. Clicking the handle opens its menu.

use gpui_kit::component::{ActiveTheme as _, Icon, Sizable, Theme, h_flex};
use gpui_kit::{
    AnyElement, ClickEvent, Context, DragMoveEvent, EntityId, Pixels, Render, SharedString, Window,
    assets::IconName, div, prelude::*, px,
};

use super::{
    BlockEditor, BlockEditorEvent,
    model::{Block, Kind},
};

/// What's being dragged: blocks of one editor.
#[derive(Clone)]
pub(super) struct DraggedBlocks {
    pub(super) editor: EntityId,
    pub(super) ids: Vec<u64>,
    pub(super) label: SharedString,
    /// Dragging one image (this index) out of the image row `ids[0]`, not whole blocks.
    pub(super) part: Option<usize>,
}

/// The chip that follows the pointer.
pub(super) struct DragPreview {
    label: SharedString,
    count: usize,
}

/// The chip for a drag of `drag`.
pub(super) fn drag_preview(
    drag: &DraggedBlocks,
    cx: &mut gpui_kit::App,
) -> gpui_kit::Entity<DragPreview> {
    cx.new(|_| DragPreview {
        label: drag.label.clone(),
        count: if drag.part.is_some() {
            1
        } else {
            drag.ids.len()
        },
    })
}

impl Render for DragPreview {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        h_flex()
            .gap_2()
            .max_w(px(360.))
            .px_3()
            .py_1p5()
            .rounded_lg()
            .bg(theme.popover)
            .border_1()
            .border_color(theme.ring.opacity(0.45))
            .text_sm()
            .opacity(0.92)
            .child(
                Icon::new(IconName::GripVertical)
                    .small()
                    .text_color(theme.muted_foreground),
            )
            .child(div().min_w_0().truncate().child(self.label.clone()))
            .when(self.count > 1, |this| {
                this.child(
                    div()
                        .flex_none()
                        .text_xs()
                        .text_color(theme.muted_foreground)
                        .child(format!("+{}", self.count - 1)),
                )
            })
    }
}

fn preview_label(block: &Block) -> SharedString {
    match &block.kind {
        Kind::Divider => "Divider".into(),
        Kind::Page(_) if block.text.trim().is_empty() => "Untitled".into(),
        Kind::Page(_) => block.text.clone().into(),
        k if k.is_diagram() => "Diagram".into(),
        Kind::Code(lang) if let Some(name) = crate::blocks::model::fence_type(lang) => {
            format!("Block · {name}").into()
        }
        Kind::Code(_) => "Code".into(),
        Kind::Table => "Table".into(),
        Kind::Raw => "Markdown".into(),
        _ => {
            let line = block.text.lines().next().unwrap_or("").trim();
            if line.is_empty() {
                "Empty block".into()
            } else {
                line.chars().take(60).collect::<String>().into()
            }
        }
    }
}

impl BlockEditor {
    pub(super) fn render_grip(&self, ix: usize, theme: &Theme, cx: &Context<Self>) -> AnyElement {
        let block = &self.doc.blocks[ix];
        let id = block.id;
        // Dragging a selected block drags the whole selection.
        let ids: Vec<u64> = match self.selection {
            Some(sel) if sel.contains(ix) => sel.range().map(|i| self.doc.blocks[i].id).collect(),
            _ => vec![id],
        };
        let drag = DraggedBlocks {
            editor: cx.entity_id(),
            ids,
            label: preview_label(block),
            part: None,
        };
        h_flex()
            .id(("blk-grip", id))
            .size(px(self.handle_size()))
            .flex_none()
            .items_center()
            .justify_center()
            .rounded(px(6.))
            .cursor_grab()
            .hover(|s| s.bg(theme.secondary))
            .child(
                Icon::new(IconName::GripVertical)
                    .small()
                    .text_color(theme.muted_foreground),
            )
            .on_drag(drag, |drag: &DraggedBlocks, _, _, cx| {
                drag_preview(drag, cx)
            })
            .on_click(cx.listener(move |this, event: &ClickEvent, window, cx| {
                // Not also a click on the block underneath (which would start editing it).
                cx.stop_propagation();
                if let Some(ix) = this.index_of(id) {
                    this.open_block_menu(ix, event.position(), window, cx);
                }
            }))
            .into_any_element()
    }

    /// Insertion index for a pointer at window `y`: before the first row whose middle is below.
    pub(super) fn drop_index(&self, y: Pixels) -> usize {
        let rows = self.row_bounds.borrow();
        rows.iter()
            .position(|b| y < b.center().y)
            .unwrap_or(rows.len())
    }

    pub(super) fn on_drag_move(
        &mut self,
        event: &DragMoveEvent<DraggedBlocks>,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(drag) = event.dragged_item().downcast_ref::<DraggedBlocks>() else {
            return;
        };
        if drag.editor != cx.entity_id() {
            return;
        }
        if self.dragging.is_none() && self.dragging_image.is_none() {
            match drag.part {
                Some(part) => self.dragging_image = Some((drag.ids[0], part)),
                None => self.dragging = Some(drag.ids.clone()),
            }
            self.deactivate(cx);
        }
        let pos = event.event.position;
        let inside = event.bounds.contains(&pos);
        // Over an image: land beside it.
        let side = inside.then(|| self.side_target(drag, pos)).flatten();
        let page = (inside && side.is_none())
            .then(|| self.page_target(drag, pos.y))
            .flatten();
        let at = (inside && side.is_none() && page.is_none()).then(|| self.drop_index(pos.y));
        if at != self.drop_at || side != self.side_drop || page != self.page_drop {
            self.drop_at = at;
            self.side_drop = side;
            self.page_drop = page;
            cx.notify();
        }
    }

    /// The page block whose middle is under window `y`, unless it's among the dragged blocks
    /// (its top and bottom edges still mean "before" and "after"). Notes only: task notes have
    /// no pages.
    fn page_target(&self, drag: &DraggedBlocks, y: Pixels) -> Option<u64> {
        if !self.pages || drag.part.is_some() {
            return None;
        }
        let rows = self.row_bounds.borrow();
        let ix = rows.iter().position(|b| y >= b.top() && y < b.bottom())?;
        let block = self.doc.blocks.get(ix)?;
        let edge = rows[ix].size.height / 4.;
        let middle = y >= rows[ix].top() + edge && y < rows[ix].bottom() - edge;
        (matches!(block.kind, Kind::Page(_)) && middle && !drag.ids.contains(&block.id))
            .then_some(block.id)
    }

    pub(super) fn is_page_drop(&self, id: u64) -> bool {
        self.page_drop == Some(id)
    }

    /// Takes the blocks `ids` out of this body and hands them to page block `target`'s note.
    fn move_into_page(
        &mut self,
        ids: &[u64],
        target: u64,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (Some(range), Some(ix)) = (self.range_of_ids(ids), self.index_of(target)) else {
            return;
        };
        let Kind::Page(note) = self.doc.blocks[ix].kind else {
            return;
        };
        if range.contains(&ix) {
            return;
        }
        let markdown = self.doc.range_markdown(range.clone());
        self.delete_range(range, window, cx);
        self.history.mark_moved(super::history::Moved {
            note,
            markdown: markdown.clone(),
        });
        cx.emit(BlockEditorEvent::MoveToPage(note, markdown));
    }

    pub(super) fn on_drop_blocks(
        &mut self,
        drag: &DraggedBlocks,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let at = self.drop_at.take();
        let side = self.side_drop.take();
        let page = self.page_drop.take();
        self.dragging = None;
        self.dragging_image = None;
        cx.notify();
        if drag.editor != cx.entity_id() {
            return;
        }
        if let Some(target) = page {
            self.move_into_page(&drag.ids, target, window, cx);
            return;
        }
        if let Some((target, pos)) = side {
            self.drop_beside(drag, target, pos, window, cx);
            return;
        }
        if drag.part.is_some() {
            if let Some(at) = at {
                self.drop_image_row(drag, at, window, cx);
            }
            return;
        }
        if let (Some(at), Some(range)) = (at, self.range_of_ids(&drag.ids)) {
            self.move_range_to(range, at, window, cx);
        }
    }

    pub(super) fn is_dragged(&self, id: u64) -> bool {
        self.dragging.as_ref().is_some_and(|ids| ids.contains(&id))
    }

    /// The accent line marking where dragged blocks will land (inside a `relative` parent).
    pub(super) fn drop_line(&self, left: f32, theme: &Theme) -> AnyElement {
        div()
            .absolute()
            .top(px(-1.))
            .left(px(left))
            .right_0()
            .h(px(2.))
            .rounded_full()
            .bg(theme.ring)
            .into_any_element()
    }
}
