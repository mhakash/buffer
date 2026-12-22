//! The block menu, opened by clicking a block's ⋮⋮ handle or right-clicking the block. It
//! acts on the selection when the block is part of it, else on that block alone. A right-click
//! on a link opens a link menu instead, on text selected in the block being edited a
//! cut / copy / paste menu, and on a table cell that cell's menu (row and column edits).

use std::ops::Range;
use std::rc::Rc;

use gpui_kit::component::{
    Icon,
    input::{Copy, Cut, Paste},
    menu::{PopupMenu, PopupMenuItem},
};
use gpui_kit::{
    Action, AnyElement, App, Bounds, ClickEvent, ClipboardItem, Context, DismissEvent, Entity,
    Focusable, Pixels, Point, Subscription, WeakEntity, Window, anchored, assets::IconName,
    deferred, prelude::*, px,
};

use super::{
    BlockEditor, Caret, display_text,
    model::{Kind, Table},
    rich::{LinkMenu, inline},
    selection::Selection,
    slash::block_types,
    table::cell_edits,
};
use crate::blocks::{
    self,
    model::{fence_type, parse_config},
};
use crate::components::{Download, Look, diagram_download, diagram_look, resolve_image};
use crate::deeplink::{Link, Route};
use crate::notes::mentions::sections;

pub(super) struct BlockMenu {
    menu: Entity<PopupMenu>,
    position: Point<Pixels>,
    /// The table cell it's open on: (block id, (row, col)).
    cell: Option<(u64, (usize, usize))>,
    _dismiss: Subscription,
}

type RangeOp = fn(&mut BlockEditor, Range<usize>, &mut Window, &mut Context<BlockEditor>);

/// Items for a menu on one block of a kind that needs them.
enum Single {
    /// "Edit config" and "Refresh": a custom block's output can be long, and the meta line
    /// under it far away.
    Custom,
    /// "Edit diagram" (it shows no source to click into) and "Download as" (if it parses).
    Diagram(Option<Download>),
    /// "Download as", for a row of one image.
    Image(Download),
    /// "Copy link to section": a heading, in a page with a link.
    Heading(Link),
    None,
}

impl BlockEditor {
    /// A right-click on block `ix` (on table cell `cell`): in the block or cell being edited,
    /// the link under the pointer or the selected text gets its own menu; else a cell gets the
    /// cell menu and a block the block menu. (Links in text not being edited are caught by
    /// `link_menu_handler`.)
    pub(super) fn open_context_menu(
        &mut self,
        ix: usize,
        cell: Option<(usize, usize)>,
        position: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.editing_at(ix, cell) && self.selection.is_none() {
            let input = self.input.read(cx);
            if let Some(s) = input.link_source_at(position) {
                return self.open_link_menu(ix, cell, s, position, window, cx);
            }
            if input.has_selection() {
                return self.open_text_menu(position, window, cx);
            }
        }
        match cell {
            Some(cell) => self.open_cell_menu(ix, cell, position, window, cx),
            None => self.open_block_menu(ix, position, window, cx),
        }
    }

    /// Block `ix` (its cell `cell`, for a table) is the text being edited.
    fn editing_at(&self, ix: usize, cell: Option<(usize, usize)>) -> bool {
        self.active == Some(ix) && cell.is_none_or(|c| c == self.cell)
    }

    /// For `rich_text_view`: a right-click on a link in block `id` (its cell `cell`) opens the
    /// link menu.
    pub(super) fn link_menu_handler(
        &self,
        id: u64,
        cell: Option<(usize, usize)>,
        cx: &Context<Self>,
    ) -> LinkMenu {
        let this = cx.entity().downgrade();
        Rc::new(move |s, position, window, cx| {
            this.update(cx, |editor, cx| {
                if editor.block_menu.is_none()
                    && let Some(ix) = editor.index_of(id)
                {
                    editor.open_link_menu(ix, cell, s, position, window, cx);
                }
            })
            .ok();
        })
    }

    /// Open, copy, edit or remove the link holding source offset `s` of block `ix` (its cell
    /// `cell`).
    fn open_link_menu(
        &mut self,
        ix: usize,
        cell: Option<(usize, usize)>,
        s: usize,
        position: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let editing = self.editing_at(ix, cell);
        let source = match cell {
            _ if editing => self.text(cx),
            Some((r, c)) => Table::parse(&self.doc.blocks[ix].text)
                .cell(r, c)
                .to_string(),
            None => self.doc.blocks[ix].text.clone(),
        };
        let Some(span) = inline::link_span(&source, s) else {
            return;
        };
        let url = inline::target_url(&source, &span);
        let bare = span.open.is_empty();
        let (id, dir) = (self.doc.blocks[ix].id, self.dir.clone());
        if !editing {
            self.deactivate(cx);
        }
        let this = cx.entity().downgrade();
        let restore = editing.then(|| self.input.focus_handle(cx));
        let menu = PopupMenu::build(window, cx, move |menu, _, _| {
            // Puts the caret in the link (opening the block if needed), then runs `then`.
            let at_link = |then: fn(&mut BlockEditor, &mut Window, &mut Context<BlockEditor>)| {
                let this = this.clone();
                move |_: &ClickEvent, window: &mut Window, cx: &mut App| {
                    this.update(cx, |editor, cx| {
                        editor.at_link(id, cell, s, then, window, cx)
                    })
                    .ok();
                }
            };
            let open = url.clone();
            let copy = url.clone();
            let dir = dir.clone();
            menu.when_some(restore.clone(), |menu, focus| menu.action_context(focus))
                .item(
                    PopupMenuItem::new("Open link")
                        .icon(Icon::new(IconName::ExternalLink))
                        .on_click(move |_, window, cx| {
                            crate::components::open_link(&open, position, &dir, window, cx);
                        }),
                )
                .item(
                    PopupMenuItem::new("Copy link")
                        .icon(Icon::new(IconName::Copy))
                        .on_click(move |_, _, cx| {
                            cx.write_to_clipboard(ClipboardItem::new_string(copy.clone()));
                        }),
                )
                .separator()
                .item(
                    PopupMenuItem::new("Edit link")
                        .icon(Icon::new(IconName::Pencil))
                        .on_click(at_link(|editor, window, cx| {
                            editor.open_link_edit(window, cx)
                        })),
                )
                .when(!bare, |menu| {
                    menu.item(
                        PopupMenuItem::new("Remove link")
                            .icon(Icon::new(IconName::Unlink))
                            .on_click(at_link(|editor, _, cx| {
                                editor.input.update(cx, |input, cx| input.unlink(cx));
                            })),
                    )
                })
                .min_w(px(180.))
        });
        self.show_menu(menu, position, window, cx);
    }

    /// Put the caret at source offset `s` of block `id` (its cell `cell`) and run `then` once
    /// the text is laid out for editing (the link editor is placed from the layout).
    fn at_link(
        &mut self,
        id: u64,
        cell: Option<(usize, usize)>,
        s: usize,
        then: fn(&mut BlockEditor, &mut Window, &mut Context<BlockEditor>),
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(ix) = self.index_of(id) else { return };
        if self.editing_at(ix, cell) {
            self.input.update(cx, |input, cx| {
                input.set_selected_range(s..s, cx);
                input.focus(window, cx);
            });
            return then(self, window, cx);
        }
        let stale = self.input.read(cx).text_bounds();
        match cell {
            Some(cell) => self.activate_cell(ix, cell, Caret::At(s), window, cx),
            None => self.activate(ix, Caret::At(s), window, cx),
        }
        when_laid_out(cx.entity().downgrade(), stale, 5, then, window);
    }

    /// Row and column edits for cell `cell` of table block `ix`, and copying its text. Only
    /// that cell is marked while the menu is open.
    fn open_cell_menu(
        &mut self,
        ix: usize,
        cell: (usize, usize),
        position: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.deactivate(cx);
        self.selection = None;
        let id = self.doc.blocks[ix].id;
        let text = display_text(Table::parse(&self.doc.blocks[ix].text).cell(cell.0, cell.1));
        let this = cx.entity().downgrade();
        let menu = PopupMenu::build(window, cx, move |mut menu, _, _| {
            let (row, col) = cell;
            for (label, icon, edit) in cell_edits() {
                let this = this.clone();
                menu = menu.item(PopupMenuItem::new(label).icon(Icon::new(icon)).on_click(
                    move |_, _, cx| {
                        this.update(cx, |editor, cx| {
                            editor.edit_table(id, |t| edit(t, row, col), cx);
                        })
                        .ok();
                    },
                ));
            }
            let text = text.clone();
            menu.separator()
                .item(
                    PopupMenuItem::new("Copy cell")
                        .icon(Icon::new(IconName::Copy))
                        .disabled(text.trim().is_empty())
                        .on_click(move |_, _, cx| {
                            cx.write_to_clipboard(ClipboardItem::new_string(text.clone()));
                        }),
                )
                .min_w(px(200.))
        });
        self.show_menu(menu, position, window, cx);
        if let Some(open) = &mut self.block_menu {
            open.cell = Some((id, cell));
        }
    }

    /// The table cell a right-click menu is open on: (block id, (row, col)).
    pub(super) fn menu_cell(&self) -> Option<(u64, (usize, usize))> {
        self.block_menu.as_ref()?.cell
    }

    /// Cut, copy and paste on the text selected in the block being edited.
    fn open_text_menu(
        &mut self,
        position: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let focus = self.input.focus_handle(cx);
        let menu = PopupMenu::build(window, cx, move |menu, _, _| {
            let run = |action: &'static dyn Action| {
                let focus = focus.clone();
                move |_: &ClickEvent, window: &mut Window, cx: &mut App| {
                    focus.dispatch_action(action, window, cx);
                }
            };
            menu.action_context(focus.clone())
                .item(
                    PopupMenuItem::new("Cut")
                        .icon(Icon::new(IconName::Scissors))
                        .on_click(run(&Cut)),
                )
                .item(
                    PopupMenuItem::new("Copy")
                        .icon(Icon::new(IconName::Copy))
                        .on_click(run(&Copy)),
                )
                .item(
                    PopupMenuItem::new("Paste")
                        .icon(Icon::new(IconName::ClipboardPaste))
                        .on_click(run(&Paste)),
                )
                .min_w(px(160.))
        });
        self.show_menu(menu, position, window, cx);
    }

    pub(super) fn open_block_menu(
        &mut self,
        ix: usize,
        position: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let range = match self.selection {
            Some(sel) if sel.contains(ix) => sel.range(),
            _ => ix..ix + 1,
        };
        let single = match &self.doc.blocks[range.start] {
            _ if range.len() != 1 => Single::None,
            b if b.kind.is_diagram() => Single::Diagram(diagram_download(&b.text, cx)),
            b if matches!(&b.kind, Kind::Code(lang) if fence_type(lang).is_some()) => {
                Single::Custom
            }
            b if matches!(b.kind, Kind::Heading(_)) => self
                .section_link(range.start)
                .map_or(Single::None, Single::Heading),
            b if b.kind == Kind::Paragraph => match super::images::parse(&b.text).as_deref() {
                Some([image]) => Download::of(&resolve_image(&image.url.clone().into(), &self.dir))
                    .map_or(Single::None, Single::Image),
                _ => Single::None,
            },
            _ => Single::None,
        };
        let images = self.image_menu(&range);
        self.select(Selection::span(range.clone()), window, cx);
        let ids: Vec<u64> = self.doc.blocks[range].iter().map(|b| b.id).collect();
        let this = cx.entity().downgrade();
        let menu = PopupMenu::build(window, cx, move |menu, window, cx| {
            build(menu, this, ids, &single, images, window, cx)
        });
        self.show_menu(menu, position, window, cx);
    }

    /// The page's link at heading `ix`'s section; `None` without a page link or for an empty
    /// heading.
    fn section_link(&self, ix: usize) -> Option<Link> {
        let link = self.link.clone()?;
        let Route::Note { id, .. } = link.route else {
            return None;
        };
        if display_text(&self.doc.blocks[ix].text).trim().is_empty() {
            return None;
        }
        // `sections` lists the non-empty headings in order, with unique slugs.
        let nth = self.doc.blocks[..ix]
            .iter()
            .filter(|b| {
                matches!(b.kind, Kind::Heading(_)) && !display_text(&b.text).trim().is_empty()
            })
            .count();
        let section = sections(&self.doc.to_markdown()).into_iter().nth(nth)?;
        Some(Link {
            route: Route::Note {
                id,
                section: Some(section.slug),
            },
            ..link
        })
    }

    /// The formats `download` saves as, from an image's or diagram's hover "Download".
    pub(super) fn open_download_menu(
        &mut self,
        download: Download,
        position: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let menu = PopupMenu::build(window, cx, move |menu, _, _| {
            download_items(menu, &download).min_w(px(120.))
        });
        self.show_menu(menu, position, window, cx);
    }

    /// A diagram's theme: the Settings default, or one of its own.
    pub(super) fn open_theme_menu(
        &mut self,
        id: u64,
        position: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(ix) = self.index_of(id) else { return };
        let own = diagram_look(&self.doc.blocks[ix].text);
        let default = Look::default(cx);
        let this = cx.entity().downgrade();
        let menu = PopupMenu::build(window, cx, move |menu, _, _| {
            let pick = |look: Option<Look>| {
                let this = this.clone();
                move |_: &ClickEvent, _: &mut Window, cx: &mut App| {
                    this.update(cx, |editor, cx| editor.set_diagram_look(id, look, cx))
                        .ok();
                }
            };
            let menu = menu
                .item(
                    PopupMenuItem::new(format!("Default · {}", default.name()))
                        .checked(own.is_none())
                        .on_click(pick(None)),
                )
                .separator();
            Look::all()
                .fold(menu, |menu, look| {
                    menu.item(
                        PopupMenuItem::new(look.name())
                            .checked(own == Some(look))
                            .on_click(pick(Some(look))),
                    )
                })
                .min_w(px(180.))
                .max_h(px(360.))
                .scrollable(true)
        });
        self.show_menu(menu, position, window, cx);
    }

    pub(super) fn show_menu(
        &mut self,
        menu: Entity<PopupMenu>,
        position: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let dismiss = cx.subscribe_in(&menu, window, |this, _, _: &DismissEvent, window, cx| {
            this.block_menu = None;
            if this.selection.is_some() {
                this.focus_handle.focus(window, cx);
            }
            cx.notify();
        });
        // Set before focusing the menu so the blur doesn't drop the selection.
        self.block_menu = Some(BlockMenu {
            menu: menu.clone(),
            position,
            cell: None,
            _dismiss: dismiss,
        });
        menu.focus_handle(cx).focus(window, cx);
        nudge(menu.downgrade(), 4, window);
        cx.notify();
    }

    pub(super) fn render_block_menu(&self) -> Option<AnyElement> {
        let open = self.block_menu.as_ref()?;
        Some(
            deferred(
                anchored()
                    .position(open.position)
                    .snap_to_window_with_margin(px(8.))
                    .child(open.menu.clone()),
            )
            .with_priority(2)
            .into_any_element(),
        )
    }
}

/// Run `then` once the editor's text input is laid out somewhere other than `stale` (in a block
/// just opened), or after `tries` frames (it was last laid out in that same place).
fn when_laid_out(
    this: WeakEntity<BlockEditor>,
    stale: Option<Bounds<Pixels>>,
    tries: u8,
    then: fn(&mut BlockEditor, &mut Window, &mut Context<BlockEditor>),
    window: &mut Window,
) {
    window.refresh();
    window.on_next_frame(move |window, cx| {
        let weak = this.clone();
        this.update(cx, |editor, cx| {
            let bounds = editor.input.read(cx).text_bounds();
            if tries == 0 || bounds.is_some_and(|b| Some(b) != stale) {
                then(editor, window, cx);
            } else {
                when_laid_out(weak, stale, tries - 1, then, window);
            }
        })
        .ok();
    });
}

/// Re-render a just-opened menu for the next `frames` frames. A scrollable menu scrolls to
/// its checked item once its items are measured, and asks for another frame from inside its
/// render; GPUI drops that notify, so without this the scroll waited for the first hover and
/// jumped the list under the pointer.
fn nudge(menu: WeakEntity<PopupMenu>, frames: u8, window: &mut Window) {
    if frames == 0 {
        return;
    }
    window.on_next_frame(move |window, cx| {
        if menu.update(cx, |_, cx| cx.notify()).is_ok() {
            nudge(menu, frames - 1, window);
        }
    });
}

fn build(
    menu: PopupMenu,
    this: WeakEntity<BlockEditor>,
    ids: Vec<u64>,
    single: &Single,
    (join, split): (bool, bool),
    window: &mut Window,
    cx: &mut Context<PopupMenu>,
) -> PopupMenu {
    // A menu item running `op` on the blocks the menu was opened for.
    let act = |op: RangeOp| {
        let (this, ids) = (this.clone(), ids.clone());
        move |_: &ClickEvent, window: &mut Window, cx: &mut App| {
            this.update(cx, |editor, cx| {
                if let Some(range) = editor.range_of_ids(&ids) {
                    op(editor, range, window, cx);
                }
            })
            .ok();
        }
    };
    let item = |label: &'static str, icon: IconName, op: RangeOp| {
        PopupMenuItem::new(label)
            .icon(Icon::new(icon))
            .on_click(act(op))
    };
    let download_as =
        |menu: PopupMenu, download: &Download, window: &mut Window, cx: &mut Context<PopupMenu>| {
            let download = download.clone();
            menu.submenu_with_icon(
                Some(Icon::new(IconName::Download)),
                "Download as",
                window,
                cx,
                move |menu, _, _| download_items(menu, &download),
            )
        };
    let menu = match single {
        Single::Custom => menu
            .item(item(
                "Edit config",
                IconName::Pencil,
                |editor, range, window, cx| editor.activate(range.start, Caret::End, window, cx),
            ))
            .item(item(
                "Refresh",
                IconName::RefreshCw,
                |editor, range, _, cx| {
                    let block = &editor.doc.blocks[range.start];
                    let Kind::Code(lang) = &block.kind else {
                        return;
                    };
                    let config = parse_config(&block.text);
                    if let Some(ty) = fence_type(lang)
                        .and_then(|name| blocks::find(name, cx))
                        .cloned()
                    {
                        blocks::refresh(&ty, &config, cx);
                    }
                },
            ))
            .separator(),
        Single::Diagram(download) => {
            let menu = menu.item(item(
                "Edit diagram",
                IconName::Pencil,
                |editor, range, window, cx| editor.activate(range.start, Caret::End, window, cx),
            ));
            match download {
                Some(download) => download_as(menu, download, window, cx),
                None => menu,
            }
            .separator()
        }
        Single::Image(download) => download_as(menu, download, window, cx).separator(),
        Single::Heading(link) => {
            let link = link.clone();
            menu.item(
                PopupMenuItem::new("Copy link to section")
                    .icon(Icon::new(IconName::Link))
                    .on_click(move |_, window, cx| crate::deeplink::copy(&link, window, cx)),
            )
            .separator()
        }
        Single::None => menu,
    };
    let menu = if join || split {
        let mut menu = menu;
        if join {
            menu = menu.item(item(
                "Images side by side",
                IconName::BetweenHorizontalStart,
                BlockEditor::join_images,
            ));
        }
        if split {
            menu = menu.item(item(
                "One image per line",
                IconName::BetweenVerticalStart,
                BlockEditor::split_images,
            ));
        }
        menu.separator()
    } else {
        menu
    };
    let (turn_this, turn_ids) = (this.clone(), ids.clone());
    menu.submenu("Turn into", window, cx, move |mut menu, _, _| {
        for block_type in block_types() {
            let (this, ids, kind) = (turn_this.clone(), turn_ids.clone(), block_type.kind);
            menu = menu.item(
                PopupMenuItem::new(block_type.label)
                    .icon(Icon::new(block_type.icon))
                    .on_click(move |_, window, cx| {
                        this.update(cx, |editor, cx| {
                            if let Some(range) = editor.range_of_ids(&ids) {
                                editor.turn_range_into(range, kind.clone(), window, cx);
                            }
                        })
                        .ok();
                    }),
            );
        }
        menu.min_w(px(200.))
    })
    .separator()
    .item(item("Copy", IconName::Copy, |editor, range, _, cx| {
        let markdown = editor.doc.range_markdown(range);
        cx.write_to_clipboard(ClipboardItem::new_string(markdown));
    }))
    .item(item(
        "Duplicate",
        IconName::CopyPlus,
        BlockEditor::duplicate_range,
    ))
    .item(item(
        "Move up",
        IconName::ArrowUp,
        |editor, range, window, cx| editor.move_by(range, -1, window, cx),
    ))
    .item(item(
        "Move down",
        IconName::ArrowDown,
        |editor, range, window, cx| editor.move_by(range, 1, window, cx),
    ))
    .separator()
    // Undoable with ⌘Z, like deleting text, so no confirmation.
    .item(item("Delete", IconName::Trash, BlockEditor::delete_range))
    .min_w(px(200.))
}

/// One item per file type `download` saves as.
fn download_items(menu: PopupMenu, download: &Download) -> PopupMenu {
    download.formats().iter().fold(menu, |menu, &format| {
        let download = download.clone();
        menu.item(
            PopupMenuItem::new(format.label()).on_click(move |_, _, cx| download.save(format, cx)),
        )
    })
}
