//! The search panel (⌘P): one field over notes and tasks. Results on the left (title, where
//! it lives, the first matching line), the selected result's matching lines on the right,
//! grouped under their headings. Keyboard-first: ↑/↓ pick, ↵ opens (at the heading a line is
//! under), ⌘↵ opens in a new tab, ⇥/⇧⇥ switch scope, Esc closes. Workspace shows it as a modal
//! and handles [`SearchEvent`]. Matching is in [`crate::search`].

use std::{ops::Range, time::Duration};

use chrono::Local;
use gpui_kit::component::{
    ActiveTheme, Icon, Sizable, Theme, h_flex,
    input::{
        Enter, Escape, IndentInline, Input, InputEvent, InputState, MoveDown, MoveUp, OutdentInline,
    },
    v_flex,
};
use gpui_kit::{
    AnyElement, ClickEvent, Context, Entity, EventEmitter, FontWeight, HighlightStyle,
    ScrollHandle, SharedString, StyledText, Subscription, Task, Window, assets::IconName, div,
    point, prelude::*, px,
};

use crate::{
    notes::NoteStore,
    search::{self, Doc, Excerpt, Hit, Scope, Source},
    tasks::TaskStore,
};

/// Search starts this long after the last keystroke.
const DELAY: Duration = Duration::from_millis(60);
/// Shown with an empty query.
const RECENT: usize = 12;
/// Lines of a result's start shown when nothing in its body matched.
const OPENING_LINES: usize = 12;
/// Characters of the matching line on a result row.
const ROW_EXCERPT_CHARS: usize = 120;

pub enum SearchEvent {
    Open {
        source: Source,
        /// Heading slug to scroll to (notes).
        section: Option<String>,
        new_tab: bool,
    },
    Close,
}

pub struct SearchPanel {
    notes: Entity<NoteStore>,
    tasks: Entity<TaskStore>,
    input: Entity<InputState>,
    scope: Scope,
    hits: Vec<Hit>,
    /// The hits are recent items (empty query), not matches.
    recent: bool,
    selected: usize,
    /// Searching for the current query; the previous hits stay until it ends.
    pending: bool,
    /// Opening lines of the selected hit when nothing in its body matched.
    opening: Option<(Source, Vec<Excerpt>)>,
    list_scroll: ScrollHandle,
    preview_scroll: ScrollHandle,
    _searching: Option<Task<()>>,
    _subscriptions: Vec<Subscription>,
}

impl SearchPanel {
    pub fn new(
        notes: Entity<NoteStore>,
        tasks: Entity<TaskStore>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let input = cx.new(|cx| InputState::new(window, cx).placeholder("Search notes and tasks"));
        let subscriptions = vec![cx.subscribe(&input, |this, _, event: &InputEvent, cx| {
            if let InputEvent::Change = event {
                this.run(cx);
            }
        })];
        Self {
            notes,
            tasks,
            input,
            scope: Scope::All,
            hits: Vec::new(),
            recent: true,
            selected: 0,
            pending: false,
            opening: None,
            list_scroll: ScrollHandle::new(),
            preview_scroll: ScrollHandle::new(),
            _searching: None,
            _subscriptions: subscriptions,
        }
    }

    /// Shown again: the last query stays, selected, so typing replaces it.
    pub fn open(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.input.update(cx, |i, cx| {
            i.focus(window, cx);
            i.select_all(window, cx);
        });
        self.run(cx);
    }

    /// Searches for `query` (a `buffer://search` link).
    pub fn set_query(&mut self, query: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.input
            .update(cx, |i, cx| i.set_value(query.to_string(), window, cx));
        self.run(cx);
    }

    fn query(&self, cx: &Context<Self>) -> String {
        self.input.read(cx).value().trim().to_string()
    }

    fn snapshot(&self, cx: &Context<Self>) -> Vec<Doc> {
        search::snapshot(self.notes.read(cx), self.tasks.read(cx))
    }

    /// Recent items for an empty query (at once), else matches (off the UI thread).
    fn run(&mut self, cx: &mut Context<Self>) {
        let query = self.query(cx);
        let scope = self.scope;
        if query.is_empty() {
            self._searching = None;
            self.pending = false;
            let hits = self
                .snapshot(cx)
                .into_iter()
                .filter(|d| scope.covers(d.source) && !matches!(d.source, Source::Lab(_)))
                .take(RECENT)
                .map(|d| Hit {
                    source: d.source,
                    title: d.title,
                    title_ranges: Vec::new(),
                    trail: d.trail,
                    edited: d.edited,
                    excerpts: Vec::new(),
                    matches: 0,
                })
                .collect();
            self.show(hits, true, cx);
            return;
        }
        self.pending = true;
        self._searching = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(DELAY).await;
            let Ok(docs) = this.update(cx, |this, cx| this.snapshot(cx)) else {
                return;
            };
            let hits = cx
                .background_executor()
                .spawn(async move { search::search(&docs, &query, scope) })
                .await;
            this.update(cx, |this, cx| {
                this.pending = false;
                this.show(hits, false, cx);
            })
            .ok();
        }));
        cx.notify();
    }

    fn show(&mut self, hits: Vec<Hit>, recent: bool, cx: &mut Context<Self>) {
        self.hits = hits;
        self.recent = recent;
        self.select(0, cx);
    }

    fn select(&mut self, ix: usize, cx: &mut Context<Self>) {
        self.selected = ix.min(self.hits.len().saturating_sub(1));
        self.list_scroll.scroll_to_item(self.selected);
        self.preview_scroll.set_offset(point(px(0.), px(0.)));
        self.load_opening(cx);
        cx.notify();
    }

    fn step(&mut self, by: isize, cx: &mut Context<Self>) {
        if self.hits.is_empty() {
            return;
        }
        let n = self.hits.len() as isize;
        let ix = (self.selected as isize + by).rem_euclid(n) as usize;
        self.select(ix, cx);
    }

    fn cycle_scope(&mut self, by: isize, cx: &mut Context<Self>) {
        let all = Scope::ALL;
        let at = all.iter().position(|s| *s == self.scope).unwrap_or(0) as isize;
        self.set_scope(all[(at + by).rem_euclid(all.len() as isize) as usize], cx);
    }

    fn set_scope(&mut self, scope: Scope, cx: &mut Context<Self>) {
        if self.scope != scope {
            self.scope = scope;
            self.run(cx);
        }
    }

    /// The selected hit has no matching lines: read how it starts, for the preview.
    fn load_opening(&mut self, cx: &mut Context<Self>) {
        let Some(hit) = self.hits.get(self.selected) else {
            self.opening = None;
            return;
        };
        if !hit.excerpts.is_empty() || self.opening.as_ref().is_some_and(|(s, _)| *s == hit.source)
        {
            return;
        }
        let source = hit.source;
        let doc = self.snapshot(cx).into_iter().find(|d| d.source == source);
        self.opening = doc.map(|d| (source, search::opening(&d, OPENING_LINES)));
    }

    fn open_hit(
        &mut self,
        ix: usize,
        excerpt: Option<usize>,
        new_tab: bool,
        cx: &mut Context<Self>,
    ) {
        let Some(hit) = self.hits.get(ix) else {
            return;
        };
        // A line opens at its heading; the result itself at the first matching line's.
        let section = hit
            .excerpts
            .get(excerpt.unwrap_or(0))
            .and_then(|e| e.section.as_ref())
            .map(|s| s.slug.clone());
        cx.emit(SearchEvent::Open {
            source: hit.source,
            section,
            new_tab,
        });
    }
}

impl EventEmitter<SearchEvent> for SearchPanel {}

/// `text` with `ranges` drawn as matches.
fn marked(text: &str, ranges: &[Range<usize>], theme: &Theme) -> StyledText {
    let style = HighlightStyle {
        color: Some(theme.link),
        font_weight: Some(FontWeight::MEDIUM),
        background_color: Some(theme.link.opacity(0.12)),
        ..Default::default()
    };
    StyledText::new(text.to_string()).with_highlights(ranges.iter().map(|r| (r.clone(), style)))
}

fn icon(source: Source) -> IconName {
    match source {
        Source::Note(_) => IconName::FileText,
        Source::Task(_) => IconName::ListTodo,
        Source::Lab(tool) => tool.icon(),
    }
}

impl SearchPanel {
    fn render_header(&self, theme: &Theme, cx: &Context<Self>) -> impl IntoElement {
        let muted = theme.muted_foreground;
        let chips = Scope::ALL.into_iter().map(|scope| {
            let active = scope == self.scope;
            div()
                .id(("search-scope", scope as u64))
                .px_2()
                .py_0p5()
                .rounded(px(6.))
                .text_xs()
                .cursor_pointer()
                .when(active, |s| {
                    s.bg(theme.secondary_active)
                        .text_color(theme.foreground)
                        .font_weight(FontWeight::MEDIUM)
                })
                .when(!active, |s| {
                    s.text_color(muted).hover(|s| s.bg(theme.secondary))
                })
                .child(scope.label())
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.set_scope(scope, cx);
                    this.input.update(cx, |i, cx| i.focus(window, cx));
                }))
        });
        v_flex()
            .px_4()
            .pt_3()
            .pb_2()
            .gap_2()
            .border_b_1()
            .border_color(theme.border)
            .child(
                h_flex()
                    .gap_3()
                    .child(Icon::new(IconName::Search).text_color(muted))
                    .child(
                        div().flex_1().min_w_0().child(
                            Input::new(&self.input)
                                .appearance(false)
                                .large()
                                .px_0()
                                .cleanable(true),
                        ),
                    ),
            )
            .child(h_flex().gap_1().children(chips))
    }

    fn render_row(&self, ix: usize, hit: &Hit, theme: &Theme, cx: &Context<Self>) -> AnyElement {
        let selected = ix == self.selected;
        let muted = theme.muted_foreground;
        // A Labs tool that never saved anything has no edit time.
        let edited = (hit.edited.timestamp() > 0).then(|| {
            hit.edited
                .with_timezone(&Local)
                .format("Edited %b %-d, %Y")
                .to_string()
        });
        let trail = match edited {
            Some(edited) if !hit.trail.is_empty() => format!("{} · {edited}", hit.trail),
            Some(edited) => edited,
            None => hit.trail.clone(),
        };
        let line = hit.excerpts.first().map(|e| {
            let (text, ranges) = search::clip(&e.text, &e.ranges, ROW_EXCERPT_CHARS);
            h_flex()
                .gap_1p5()
                .text_xs()
                .text_color(theme.foreground.opacity(0.8))
                .child(
                    div()
                        .min_w_0()
                        .truncate()
                        .child(marked(&text, &ranges, theme)),
                )
                .when(hit.matches > 1, |d| {
                    d.child(
                        div()
                            .flex_none()
                            .text_color(muted)
                            .child(format!("+{}", hit.matches - 1)),
                    )
                })
        });
        h_flex()
            .id(("search-hit", ix))
            .items_start()
            .gap_2p5()
            .px_2p5()
            .py_2()
            .rounded_xl()
            .cursor_pointer()
            .when(selected, |s| s.bg(theme.secondary_active))
            .when(!selected, |s| s.hover(|s| s.bg(theme.secondary)))
            // Moving the pointer picks a row; scrolling with the keys under it doesn't.
            .on_mouse_move(cx.listener(move |this, _, _, cx| {
                if this.selected != ix {
                    this.select(ix, cx);
                }
            }))
            .on_click(cx.listener(move |this, e: &ClickEvent, _, cx| {
                this.open_hit(ix, None, e.modifiers().secondary(cx), cx)
            }))
            .child(
                div()
                    .pt_0p5()
                    .child(Icon::new(icon(hit.source)).small().text_color(muted)),
            )
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .gap_0p5()
                    .child(
                        div()
                            .text_sm()
                            .font_weight(FontWeight::MEDIUM)
                            .truncate()
                            .child(marked(&hit.title, &hit.title_ranges, theme)),
                    )
                    .child(div().text_xs().text_color(muted).truncate().child(trail))
                    .children(line),
            )
            .into_any_element()
    }

    fn render_preview(&self, theme: &Theme, cx: &Context<Self>) -> AnyElement {
        let muted = theme.muted_foreground;
        let Some(hit) = self.hits.get(self.selected) else {
            return div().into_any_element();
        };
        let ix = self.selected;
        let (excerpts, matched) = if hit.excerpts.is_empty() {
            let opening = self
                .opening
                .as_ref()
                .filter(|(s, _)| *s == hit.source)
                .map(|(_, e)| e.as_slice())
                .unwrap_or_default();
            (opening, false)
        } else {
            (hit.excerpts.as_slice(), true)
        };
        let mut body: Vec<AnyElement> = Vec::new();
        let mut last_section: Option<&str> = None;
        for (i, e) in excerpts.iter().enumerate() {
            let section = e.section.as_ref().map(|s| s.text.as_str());
            if section.is_some() && section != last_section {
                body.push(
                    h_flex()
                        .gap_1()
                        .mt_2()
                        .text_xs()
                        .text_color(muted)
                        .child(Icon::new(IconName::Hash).xsmall().text_color(muted))
                        .child(
                            div()
                                .truncate()
                                .child(section.unwrap_or_default().to_string()),
                        )
                        .into_any_element(),
                );
            }
            last_section = section;
            body.push(
                div()
                    .id(("search-line", i))
                    .px_2()
                    .py_1()
                    .rounded_lg()
                    .text_sm()
                    .line_height(px(20.))
                    .cursor_pointer()
                    .hover(|s| s.bg(theme.secondary))
                    .child(marked(&e.text, &e.ranges, theme))
                    .on_click(cx.listener(move |this, ev: &ClickEvent, _, cx| {
                        let line = matched.then_some(i);
                        this.open_hit(ix, line, ev.modifiers().secondary(cx), cx)
                    }))
                    .into_any_element(),
            );
        }
        let note = if matched && hit.matches > hit.excerpts.len() {
            Some(format!(
                "{} more matching lines",
                hit.matches - hit.excerpts.len()
            ))
        } else if !matched && !self.recent {
            Some("Matched in the title or properties".to_string())
        } else if excerpts.is_empty() {
            Some("Empty".to_string())
        } else {
            None
        };
        v_flex()
            .id("search-preview")
            .size_full()
            .overflow_y_scroll()
            .track_scroll(&self.preview_scroll)
            .px_5()
            .py_4()
            .gap_0p5()
            .child(
                div()
                    .text_xs()
                    .text_color(muted)
                    .truncate()
                    .child(hit.trail.clone()),
            )
            .child(
                div()
                    .text_lg()
                    .font_weight(FontWeight::SEMIBOLD)
                    .mb_1()
                    .child(marked(&hit.title, &hit.title_ranges, theme)),
            )
            .children(body)
            .children(note.map(|n| div().mt_2().px_2().text_xs().text_color(muted).child(n)))
            .into_any_element()
    }
}

impl Render for SearchPanel {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme().clone();
        let muted = theme.muted_foreground;
        let rows: Vec<AnyElement> = self
            .hits
            .iter()
            .enumerate()
            .map(|(i, h)| self.render_row(i, h, &theme, cx))
            .collect();
        let label: SharedString = if self.recent {
            "Recent".into()
        } else if self.pending && self.hits.is_empty() {
            "Searching…".into()
        } else {
            format!("Results ({})", self.hits.len()).into()
        };
        let empty = self.hits.is_empty() && !self.pending;
        let hint = crate::actions::keys("↑↓ select · ↵ open · ⌘↵ new tab · ⇥ scope · esc close");
        v_flex()
            .id("search-panel")
            .size_full()
            .text_color(theme.foreground)
            .capture_action(cx.listener(|this, _: &MoveUp, _, cx| {
                cx.stop_propagation();
                this.step(-1, cx);
            }))
            .capture_action(cx.listener(|this, _: &MoveDown, _, cx| {
                cx.stop_propagation();
                this.step(1, cx);
            }))
            .capture_action(cx.listener(|this, action: &Enter, _, cx| {
                cx.stop_propagation();
                this.open_hit(this.selected, None, action.secondary, cx);
            }))
            .capture_action(cx.listener(|this, _: &IndentInline, _, cx| {
                cx.stop_propagation();
                this.cycle_scope(1, cx);
            }))
            .capture_action(cx.listener(|this, _: &OutdentInline, _, cx| {
                cx.stop_propagation();
                this.cycle_scope(-1, cx);
            }))
            .capture_action(cx.listener(|_, _: &Escape, _, cx| {
                cx.stop_propagation();
                cx.emit(SearchEvent::Close);
            }))
            .child(self.render_header(&theme, cx))
            .child(
                h_flex()
                    .flex_1()
                    .min_h_0()
                    .items_stretch()
                    .child(
                        v_flex()
                            .w(px(0.))
                            .flex_grow(0.55)
                            .min_w_0()
                            .child(
                                div()
                                    .px_4()
                                    .pt_3()
                                    .pb_1()
                                    .text_xs()
                                    .text_color(muted)
                                    .child(label),
                            )
                            .child(
                                v_flex()
                                    .id("search-list")
                                    .flex_1()
                                    .min_h_0()
                                    .overflow_y_scroll()
                                    .track_scroll(&self.list_scroll)
                                    .px_2()
                                    .pb_2()
                                    .children(rows)
                                    .when(empty, |d| {
                                        d.child(
                                            div()
                                                .px_2()
                                                .py_2()
                                                .text_sm()
                                                .text_color(muted)
                                                .child("No results"),
                                        )
                                    }),
                            ),
                    )
                    .child(
                        div()
                            .w(px(0.))
                            .flex_grow(0.45)
                            .min_w_0()
                            .border_l_1()
                            .border_color(theme.border)
                            .bg(theme.group_box)
                            .child(self.render_preview(&theme, cx)),
                    ),
            )
            .child(
                div()
                    .px_4()
                    .py_2()
                    .border_t_1()
                    .border_color(theme.border)
                    .text_xs()
                    .text_color(muted)
                    .child(hint),
            )
    }
}
