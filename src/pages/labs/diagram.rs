//! Diagram: Mermaid source and the diagram it draws (drawn exactly as a ```mermaid block in a
//! note is), as source only, preview only, or side by side with a draggable handle between.

use std::time::Duration;

use gpui_kit::component::{
    ActiveTheme, Icon, Sizable, h_flex,
    input::{Editor, EditorState, InputEvent},
    menu::PopupMenu,
    tab::{Tab, TabBar},
};
use gpui_kit::{
    AnyElement, ClickEvent, Context, DragMoveEvent, Entity, IntoElement, Render, Subscription,
    Task, Window, assets::IconName, div, prelude::*, px,
};

use super::TextFile;
use crate::{
    components::{
        AnchoredMenu, Look, diagram_download, diagram_look, diagram_preview, download_items,
        look_items, open_mermaid, set_diagram_look,
    },
    pages::ResizeGhost,
    prefs::{self, DiagramLabMode},
};

/// The modes of the header's control, in order.
const MODES: [(DiagramLabMode, &str); 3] = [
    (DiagramLabMode::Editor, "Editor"),
    (DiagramLabMode::Split, "Split"),
    (DiagramLabMode::Preview, "Preview"),
];
/// Each side of the split keeps at least this much width (px).
const MIN_PANE_W: f32 = 240.;
/// The strip between the panes that takes the drag.
const HANDLE_W: f32 = 12.;

/// Drag payload of the handle between source and preview; `DiagramView` tracks the move.
#[derive(Clone)]
struct ResizeSplit;

/// The source's share of `avail` (the room both panes share) for a handle at `x` from its
/// left edge, keeping each side at least [`MIN_PANE_W`] (halves when there isn't room).
fn split_fraction(x: f32, avail: f32) -> f32 {
    if avail <= 0. {
        return 0.5;
    }
    let min = (MIN_PANE_W / avail).min(0.5);
    (x / avail).clamp(min, 1. - min)
}

pub(super) const FILE: &str = "labs/diagram.mmd";
const GROUP: &str = "labs-diagram-preview";

/// How long after the last keystroke the preview is redrawn.
const PREVIEW_DELAY: Duration = Duration::from_millis(250);

pub struct DiagramView {
    source: Entity<EditorState>,
    /// The source the preview shows: the text as of the last pause in typing.
    preview: String,
    file: TextFile,
    _redraw: Option<Task<()>>,
    menu: Option<AnchoredMenu>,
    /// The split moved since the preferences were saved.
    split_dirty: bool,
    _subscriptions: Vec<Subscription>,
}

impl DiagramView {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let (file, saved) = TextFile::open(FILE);
        let source = cx.new(|cx| {
            EditorState::new(window, cx)
                .line_number(false)
                .placeholder("flowchart LR\n  A --> B")
                .default_value(saved.clone())
        });
        let subscriptions = vec![cx.subscribe(&source, |this, _, event: &InputEvent, cx| {
            if let InputEvent::Change = event {
                this.changed(cx);
            }
        })];
        // The page goes away with its workspace: keep what was typed in the last moment.
        cx.on_release(|this, cx| this.flush(cx)).detach();
        Self {
            source,
            preview: saved,
            file,
            _redraw: None,
            menu: None,
            split_dirty: false,
            _subscriptions: subscriptions,
        }
    }

    pub fn focus(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.source.update(cx, |s, cx| s.focus(window, cx));
    }

    fn value(&self, cx: &gpui_kit::App) -> String {
        self.source.read(cx).value().to_string()
    }

    /// The source was edited: save and redraw once typing pauses.
    fn changed(&mut self, cx: &mut Context<Self>) {
        self.file.touch(cx, Self::save);
        self._redraw = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(PREVIEW_DELAY).await;
            this.update(cx, |this, cx| {
                this.preview = this.value(cx);
                cx.notify();
            })
            .ok();
        }));
    }

    fn save(&mut self, cx: &mut Context<Self>) {
        self.write(cx);
    }

    fn write(&mut self, cx: &gpui_kit::App) {
        let text = self.value(cx);
        self.file.write(&text);
    }

    pub fn flush(&mut self, cx: &gpui_kit::App) {
        if self.file.dirty {
            self.write(cx);
        }
        if std::mem::take(&mut self.split_dirty) {
            prefs::save(cx);
        }
    }

    fn set_mode(&mut self, mode: DiagramLabMode, window: &mut Window, cx: &mut Context<Self>) {
        prefs::update(cx, |p| p.diagram_lab_mode = mode);
        if mode != DiagramLabMode::Preview {
            self.focus(window, cx);
        }
        cx.notify();
    }

    /// The header's control: Editor · Split · Preview.
    pub fn controls(&self, cx: &mut Context<Self>) -> AnyElement {
        let mode = prefs::get(cx).diagram_lab_mode;
        let selected = MODES.iter().position(|(m, _)| *m == mode).unwrap_or(1);
        let this = cx.entity().downgrade();
        div()
            .flex_none()
            .child(
                TabBar::new("diagram-mode")
                    .segmented()
                    .small()
                    .selected_index(selected)
                    .children(MODES.map(|(_, label)| Tab::new().label(label)))
                    .on_click(move |ix, window, cx| {
                        let mode = MODES[(*ix).min(MODES.len() - 1)].0;
                        this.update(cx, |view, cx| view.set_mode(mode, window, cx))
                            .ok();
                    }),
            )
            .into_any_element()
    }

    /// Rewrites the source's `%% theme:` line (`None` = the Settings default).
    fn set_look(&mut self, look: Option<Look>, window: &mut Window, cx: &mut Context<Self>) {
        let text = set_diagram_look(&self.value(cx), look);
        self.source
            .update(cx, |s, cx| s.set_value(text.clone(), window, cx));
        self.preview = text;
        self.file.touch(cx, Self::save);
        cx.notify();
    }

    fn open_menu(
        &mut self,
        menu: Entity<PopupMenu>,
        event: &ClickEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.menu = Some(AnchoredMenu::open(
            menu,
            event.position(),
            window,
            cx,
            |this, window, cx| {
                this.menu = None;
                this.focus(window, cx);
                cx.notify();
            },
        ));
    }

    fn open_theme_menu(&mut self, event: &ClickEvent, window: &mut Window, cx: &mut Context<Self>) {
        let own = diagram_look(&self.value(cx));
        let default = Look::default(cx);
        let this = cx.entity().downgrade();
        let menu = PopupMenu::build(window, cx, move |menu, _, _| {
            let this = this.clone();
            look_items(menu, own, default, move |look, window, cx| {
                this.update(cx, |view, cx| view.set_look(look, window, cx))
                    .ok();
            })
            .min_w(px(180.))
            .max_h(px(360.))
            .scrollable(true)
        });
        self.open_menu(menu, event, window, cx);
    }

    fn open_download_menu(
        &mut self,
        event: &ClickEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(download) = diagram_download(&self.value(cx), cx) else {
            return;
        };
        let menu = PopupMenu::build(window, cx, move |menu, _, _| {
            download_items(menu, &download).min_w(px(120.))
        });
        self.open_menu(menu, event, window, cx);
    }
}

impl Render for DiagramView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme().clone();
        let (preview, shown) = diagram_preview(&self.preview, cx);
        let action = |id: &'static str, icon: Icon, label: &'static str| {
            h_flex()
                .id(id)
                .gap_1()
                .items_center()
                .cursor_pointer()
                .hover(|s| s.text_color(theme.foreground))
                .child(icon.xsmall())
                .child(label)
        };
        let panel = || {
            div()
                .relative()
                .flex_1()
                .min_w_0()
                .h_full()
                .rounded_2xl()
                .border_1()
                .border_color(theme.border)
                .overflow_hidden()
        };
        let actions = (!self.preview.trim().is_empty()).then(|| {
            h_flex()
                .absolute()
                .top(px(10.))
                .right(px(12.))
                .gap_3()
                .text_xs()
                .text_color(theme.muted_foreground)
                .opacity(0.)
                .group_hover(GROUP, |s| s.opacity(1.))
                .child(
                    action(
                        "labs-diagram-theme",
                        Icon::empty().path("icons/palette.svg"),
                        "Theme",
                    )
                    .on_click(cx.listener(
                        |this, event: &ClickEvent, window, cx| {
                            this.open_theme_menu(event, window, cx)
                        },
                    )),
                )
                .when(shown, |bar| {
                    bar.child(
                        action(
                            "labs-diagram-download",
                            Icon::new(IconName::Download),
                            "Download",
                        )
                        .on_click(cx.listener(
                            |this, event: &ClickEvent, window, cx| {
                                this.open_download_menu(event, window, cx)
                            },
                        )),
                    )
                    .child(
                        action(
                            "labs-diagram-full",
                            Icon::new(IconName::Maximize2),
                            "Full view",
                        )
                        .on_click(cx.listener(|this, _, window, cx| {
                            let source = this.value(cx);
                            open_mermaid(&source, window, cx);
                        })),
                    )
                })
        });
        let mode = prefs::get(cx).diagram_lab_mode;
        let split = prefs::get(cx).diagram_lab_split.clamp(0.05, 0.95);
        let both = mode == DiagramLabMode::Split;
        let editor = panel()
            .bg(theme.group_box)
            .when(both, |p| p.min_w(px(MIN_PANE_W)).flex_grow(split))
            .child(
                div()
                    .size_full()
                    .px_3()
                    .py_2()
                    .font_family(theme.mono_font_family.clone())
                    .child(
                        Editor::new(&self.source)
                            .appearance(false)
                            .bordered(false)
                            .h_full()
                            .text_sm(),
                    ),
            );
        let preview = panel()
            .group(GROUP)
            .bg(theme.group_box)
            .when(both, |p| p.min_w(px(MIN_PANE_W)).flex_grow(1. - split))
            .child(preview)
            .children(actions)
            .children(self.menu.as_ref().map(|m| m.render()));
        let handle = div()
            .id("diagram-split")
            .group("diagram-split")
            .flex_none()
            .w(px(HANDLE_W))
            .h_full()
            .flex()
            .justify_center()
            .cursor_col_resize()
            .child(
                div()
                    .w(px(2.))
                    .h_full()
                    .rounded_full()
                    .bg(theme.ring.opacity(0.35))
                    .opacity(0.)
                    .group_hover("diagram-split", |s| s.opacity(1.)),
            )
            .on_drag(ResizeSplit, |_, _, _, cx| cx.new(|_| ResizeGhost));
        h_flex()
            .size_full()
            .items_stretch()
            .overflow_hidden()
            // The handle follows the pointer; the share is saved on drop (or leaving the page).
            .on_drag_move::<ResizeSplit>(cx.listener(
                |this, event: &DragMoveEvent<ResizeSplit>, _, cx| {
                    let avail = f32::from(event.bounds.size.width) - HANDLE_W;
                    let x =
                        f32::from(event.event.position.x - event.bounds.origin.x) - HANDLE_W / 2.;
                    let split = split_fraction(x, avail);
                    if (prefs::get(cx).diagram_lab_split - split).abs() >= 0.001 {
                        prefs::set_diagram_lab_split(cx, split);
                        this.split_dirty = true;
                        cx.notify();
                    }
                },
            ))
            .on_drop::<ResizeSplit>(cx.listener(|this, _, _, cx| {
                this.split_dirty = false;
                prefs::save(cx);
            }))
            .when(mode != DiagramLabMode::Preview, |row| row.child(editor))
            .when(both, |row| row.child(handle))
            .when(mode != DiagramLabMode::Editor, |row| row.child(preview))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn split_keeps_each_side_wide_enough() {
        // 1000 wide: 240 px is 24 %.
        assert_eq!(split_fraction(500., 1000.), 0.5);
        assert_eq!(split_fraction(10., 1000.), 0.24);
        assert_eq!(split_fraction(990., 1000.), 0.76);
        // No room for both minimums: halves.
        assert_eq!(split_fraction(10., 400.), 0.5);
        assert_eq!(split_fraction(10., 0.), 0.5);
    }
}
