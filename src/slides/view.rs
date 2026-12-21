//! The presentation: a note's [`Deck`] full-screen over the whole window, one 16:9 slide at a
//! time, scaled to the screen. Slides are laid out at 1280×720 points and scaled; a slide whose
//! content is taller than the slide shrinks its text until it fits (`fits`, measured after
//! layout). Keys arrive through `Workspace`, which routes every key here while presenting
//! ([`Presenter::key`]); controls show on mouse movement and hide when it stops.

use std::{
    collections::HashMap,
    time::{Duration, Instant},
};

use gpui_kit::component::{Icon, Sizable, h_flex, tooltip::Tooltip, v_flex};
use gpui_kit::{
    Animation, AnimationExt, AnyElement, App, Context, Div, Entity, EventEmitter, FocusHandle,
    FontWeight, InteractiveElement, IntoElement, KeyDownEvent, ParentElement, Render, SharedString,
    Stateful, StatefulInteractiveElement, Styled, Subscription, Task, Window, assets::IconName,
    canvas, div, ease_out_quint, prelude::FluentBuilder, px, relative,
};

use super::{
    Deck, Transition, parse,
    theme::{self, Colors, SlideTheme},
};
use crate::{
    components::{fx, surface_markdown_view},
    notes::{NoteId, NoteStore, split},
    prefs,
};

/// The slide's layout size; it is scaled to fit the screen.
const W: f32 = 1280.;
const H: f32 = 720.;
/// Body text size and padding on a 1280×720 slide.
const TEXT: f32 = 30.;
const PAD_X: f32 = 88.;
const PAD_Y: f32 = 60.;
/// The smallest a slide's text shrinks to fit (share of [`TEXT`]).
const MIN_FIT: f32 = 0.4;
/// Controls hide this long after the pointer stops.
const IDLE: Duration = Duration::from_millis(2200);
/// How far a slide slides in from.
const SLIDE: f32 = 56.;

pub enum PresentEvent {
    Close,
}

pub struct Presenter {
    note: NoteId,
    store: Entity<NoteStore>,
    /// The note's text the deck was made from (reparsed when the note changes).
    text: String,
    deck: Deck,
    index: usize,
    /// The last step's direction (-1, 1) and a counter keying its animation.
    dir: f32,
    generation: u64,
    /// A theme picked while presenting; else the note's own, else the Settings default.
    chosen: Option<SlideTheme>,
    overview: bool,
    notes: bool,
    black: bool,
    picker: bool,
    /// Text scale per slide, below 1 for slides too full to fit.
    fits: HashMap<usize, f32>,
    started: Instant,
    controls: bool,
    over_controls: bool,
    last_move: Instant,
    hider: Option<Task<()>>,
    clock: Option<Task<()>>,
    /// The window went full-screen for this presentation: leave it on close.
    entered_fullscreen: bool,
    focus_handle: FocusHandle,
    _store: Subscription,
}

impl EventEmitter<PresentEvent> for Presenter {}

impl Presenter {
    /// Presents note `note` (it must be the store's open note) from its first slide.
    pub fn new(
        note: NoteId,
        store: Entity<NoteStore>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let observe = cx.observe(&store, |this: &mut Self, _, cx| this.reload(cx));
        let entered_fullscreen = !window.is_fullscreen();
        if entered_fullscreen {
            window.toggle_fullscreen();
        }
        let focus_handle = cx.focus_handle();
        focus_handle.focus(window, cx);
        let mut this = Self {
            note,
            store,
            text: String::new(),
            deck: Deck::default(),
            index: 0,
            dir: 1.,
            generation: 0,
            chosen: None,
            overview: false,
            notes: false,
            black: false,
            picker: false,
            fits: HashMap::new(),
            started: Instant::now(),
            controls: false,
            over_controls: false,
            last_move: Instant::now(),
            hider: None,
            clock: None,
            entered_fullscreen,
            focus_handle,
            _store: observe,
        };
        this.reload(cx);
        this
    }

    /// Reparses the note when its text changed (edited elsewhere while presenting).
    fn reload(&mut self, cx: &mut Context<Self>) {
        let store = self.store.read(cx);
        let Some(text) = store.text(self.note) else {
            return;
        };
        if text == self.text && !self.deck.slides.is_empty() {
            return;
        }
        let props: Vec<(String, String)> = store
            .note(self.note)
            .map(|n| {
                n.props
                    .iter()
                    .map(|p| (p.name.clone(), p.value.clone()))
                    .collect()
            })
            .unwrap_or_default();
        let parts = split(text);
        self.deck = parse(
            &crate::notes::title_of(text),
            parts.content,
            props.iter().map(|(k, v)| (k.as_str(), v.as_str())),
        );
        self.text = text.to_string();
        self.index = self.index.min(self.deck.slides.len() - 1);
        self.fits.clear();
        cx.notify();
    }

    fn theme(&self, cx: &App) -> SlideTheme {
        self.chosen
            .or_else(|| self.deck.theme.as_deref().and_then(SlideTheme::find))
            .unwrap_or_else(|| SlideTheme::default(cx))
    }

    /// Picks `theme` for this presentation; a deck without its own theme also makes it the
    /// default for every deck.
    fn choose(&mut self, theme: SlideTheme, cx: &mut Context<Self>) {
        self.chosen = Some(theme);
        self.fits.clear();
        if self.deck.theme.is_none() {
            let id = (theme != theme::APP).then(|| theme.id.to_string());
            prefs::update(cx, |p| p.slide_theme = id);
        }
        cx.notify();
    }

    fn go(&mut self, index: usize, cx: &mut Context<Self>) {
        let index = index.min(self.deck.slides.len() - 1);
        self.black = false;
        if index != self.index {
            self.dir = if index > self.index { 1. } else { -1. };
            self.index = index;
            self.generation += 1;
        }
        cx.notify();
    }

    fn step(&mut self, by: isize, cx: &mut Context<Self>) {
        let index = self.index.saturating_add_signed(by);
        self.go(index, cx);
    }

    fn toggle_notes(&mut self, cx: &mut Context<Self>) {
        self.notes = !self.notes;
        self.clock = self.notes.then(|| {
            cx.spawn(async move |this, cx| {
                loop {
                    cx.background_executor().timer(Duration::from_secs(1)).await;
                    if this.update(cx, |_, cx| cx.notify()).is_err() {
                        return;
                    }
                }
            })
        });
        cx.notify();
    }

    fn toggle_fullscreen(&mut self, window: &mut Window) {
        window.toggle_fullscreen();
        // Going full-screen here (again) means leaving it on close; leaving it, staying out.
        self.entered_fullscreen = !self.entered_fullscreen;
    }

    pub fn close(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.entered_fullscreen && window.is_fullscreen() {
            window.toggle_fullscreen();
        }
        cx.emit(PresentEvent::Close);
    }

    /// Every key while presenting comes here (`Workspace` captures them).
    pub fn key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let shift = event.keystroke.modifiers.shift;
        let last = self.deck.slides.len() - 1;
        let key = event.keystroke.key.as_str();
        if self.overview {
            let cols = self.overview_cols(window) as isize;
            match key {
                "escape" | "o" | "enter" => self.overview = false,
                "left" | "h" => self.step(-1, cx),
                "right" | "l" => self.step(1, cx),
                "up" | "k" => self.step(-cols, cx),
                "down" | "j" => self.step(cols, cx),
                "home" => self.go(0, cx),
                "end" => self.go(last, cx),
                _ => return,
            }
            cx.notify();
            return;
        }
        match key {
            "right" | "down" | "pagedown" | "l" | "j" | "n" | "enter" => self.step(1, cx),
            "space" if shift => self.step(-1, cx),
            "space" => self.step(1, cx),
            "left" | "up" | "pageup" | "h" | "k" | "p" | "backspace" => self.step(-1, cx),
            "home" => self.go(0, cx),
            "end" => self.go(last, cx),
            "o" => {
                self.overview = true;
                self.picker = false;
            }
            "s" => self.toggle_notes(cx),
            "t" => {
                let next = self.theme(cx).next();
                self.choose(next, cx);
            }
            "f" => self.toggle_fullscreen(window),
            "b" | "." => self.black = !self.black,
            "escape" if self.picker => self.picker = false,
            "escape" => self.close(window, cx),
            _ => return,
        }
        cx.notify();
    }

    /// The pointer moved: show the controls until it rests for [`IDLE`].
    fn poke(&mut self, cx: &mut Context<Self>) {
        self.last_move = Instant::now();
        if !self.controls {
            self.controls = true;
            cx.notify();
        }
        if self.hider.is_some() {
            return;
        }
        self.hider = Some(cx.spawn(async move |this, cx| {
            loop {
                let Ok(wait) = this.read_with(cx, |p, _| IDLE.checked_sub(p.last_move.elapsed()))
                else {
                    return;
                };
                match wait {
                    Some(wait) if !wait.is_zero() => cx.background_executor().timer(wait).await,
                    _ => {
                        let _ = this.update(cx, |p, cx| {
                            p.hider = None;
                            if !p.over_controls && !p.picker {
                                p.controls = false;
                                cx.notify();
                            }
                        });
                        return;
                    }
                }
            }
        }));
    }

    fn overview_cols(&self, window: &Window) -> usize {
        match f32::from(window.viewport_size().width) {
            w if w > 1500. => 4,
            w if w > 900. => 3,
            _ => 2,
        }
    }

    /// Slide `ix` drawn `width` wide. `id` keeps its Markdown state apart per place shown.
    fn render_slide(
        &self,
        ix: usize,
        width: f32,
        id: &'static str,
        radius: f32,
        colors: &Colors,
        cx: &Context<Self>,
    ) -> Div {
        let slide = &self.deck.slides[ix];
        let s = width / W;
        let height = H * s;
        let fit = self.fits.get(&ix).copied().unwrap_or(1.);
        let text = TEXT * s * fit;
        let view = surface_markdown_view(
            (id, ix as u64),
            slide.body.clone(),
            colors.text_style(text),
            NoteStore::dir(),
        );

        // Too tall for the slide: shrink its text (once laid out) until it fits.
        let available = height - 2. * PAD_Y * s;
        let entity = cx.entity().downgrade();
        let measure = canvas(
            |bounds, _, _| f32::from(bounds.size.height),
            move |_, content, _, cx| {
                if content <= available + 1. || fit <= MIN_FIT + 0.001 {
                    return;
                }
                let next = (fit * available / content * 0.97).max(MIN_FIT);
                cx.defer(move |cx| {
                    let _ = entity.update(cx, |this, cx| {
                        if this.fits.get(&ix).copied().unwrap_or(1.) > next {
                            this.fits.insert(ix, next);
                            cx.notify();
                        }
                    });
                });
            },
        )
        .absolute()
        .inset_0();

        let content = div()
            .relative()
            .flex_none()
            .w_full()
            .text_size(px(text))
            .line_height(relative(1.4))
            .when(slide.centered, |c| c.text_center())
            .child(view)
            .child(measure);
        div()
            .flex_none()
            .w(px(width))
            .h(px(height))
            .overflow_hidden()
            .rounded(px(radius))
            .bg(colors.bg)
            .text_color(colors.fg)
            .font_family(colors.font.clone())
            .flex()
            .flex_col()
            .justify_center()
            .px(px(PAD_X * s))
            .py(px(PAD_Y * s))
            .child(content)
    }

    fn render_stage(
        &self,
        width: f32,
        height: f32,
        transition: Transition,
        colors: &Colors,
        cx: &Context<Self>,
    ) -> AnyElement {
        let slide_w = (width / W).min(height / H) * W;
        let slide = self.render_slide(self.index, slide_w, "slide", 0., colors, cx);
        let id = ("slide-in", self.generation);
        let ease = || Animation::new(Duration::from_millis(280)).with_easing(ease_out_quint());
        let dir = self.dir;
        let slide = match transition {
            Transition::None => slide.into_any_element(),
            Transition::Fade => slide
                .with_animation(id, ease(), |el, t| el.opacity(t))
                .into_any_element(),
            Transition::Slide => slide
                .with_animation(id, ease(), move |el, t| {
                    el.opacity(t).relative().left(px((1. - t) * dir * SLIDE))
                })
                .into_any_element(),
        };
        div()
            .w_full()
            .h(px(height))
            .flex()
            .items_center()
            .justify_center()
            .overflow_hidden()
            .child(slide)
            .into_any_element()
    }

    fn render_overview(
        &self,
        colors: &Colors,
        window: &Window,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        const PAD: f32 = 56.;
        const GAP: f32 = 28.;
        let cols = self.overview_cols(window);
        let vw = f32::from(window.viewport_size().width);
        let thumb_w = (vw - 2. * PAD - (cols as f32 - 1.) * GAP) / cols as f32;
        div()
            .id("slides-overview")
            .size_full()
            .overflow_y_scroll()
            .p(px(PAD))
            .child(div().grid().grid_cols(cols as u16).gap(px(GAP)).children(
                (0..self.deck.slides.len()).map(|ix| {
                    let current = ix == self.index;
                    v_flex()
                        .id(("slide-thumb-card", ix as u64))
                        .gap_2()
                        .cursor_pointer()
                        .child(
                            div()
                                .rounded(px(10.))
                                .border_2()
                                .border_color(if current {
                                    colors.accent
                                } else {
                                    colors.border
                                })
                                .p(px(3.))
                                .child(self.render_slide(
                                    ix,
                                    thumb_w - 10.,
                                    "slide-thumb",
                                    6.,
                                    colors,
                                    cx,
                                )),
                        )
                        .child(
                            div()
                                .text_sm()
                                .font_features(fx::tabular())
                                .text_color(if current { colors.fg } else { colors.muted })
                                .child((ix + 1).to_string()),
                        )
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.go(ix, cx);
                            this.overview = false;
                        }))
                }),
            ))
    }

    fn render_notes(&self, height: f32, colors: &Colors, cx: &Context<Self>) -> Div {
        let slide = &self.deck.slides[self.index];
        let next = self
            .deck
            .slides
            .get(self.index + 1)
            .map(|s| s.heading().unwrap_or("Untitled slide").to_string());
        let elapsed = self.started.elapsed().as_secs();
        let label = |text: &'static str| {
            div()
                .text_xs()
                .font_weight(FontWeight::MEDIUM)
                .text_color(colors.muted)
                .child(text)
        };
        let notes: AnyElement = if slide.notes.is_empty() {
            div()
                .text_color(colors.muted)
                .child("No notes for this slide")
                .into_any_element()
        } else {
            surface_markdown_view(
                ("slide-notes", self.index as u64),
                slide.notes.clone(),
                colors.text_style(18.),
                NoteStore::dir(),
            )
            .into_any_element()
        };
        h_flex()
            .h(px(height))
            .w_full()
            .flex_none()
            .items_start()
            .gap_10()
            .px_10()
            .py_6()
            .border_t_1()
            .border_color(colors.border)
            .bg(colors.surface)
            .text_color(colors.fg)
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .gap_2()
                    .child(label("Speaker notes"))
                    .child(
                        div()
                            .id("speaker-notes")
                            .flex_1()
                            .min_h_0()
                            .overflow_y_scroll()
                            .text_size(px(18.))
                            .child(notes),
                    ),
            )
            .child(
                v_flex()
                    .w(px(240.))
                    .flex_none()
                    .gap_4()
                    .child(
                        v_flex().gap_1().child(label("Elapsed")).child(
                            div()
                                .id("slides-clock")
                                .text_size(px(30.))
                                .font_features(fx::tabular())
                                .cursor_pointer()
                                .child(format!("{:02}:{:02}", elapsed / 60, elapsed % 60))
                                .tooltip(|window, cx| Tooltip::new("Restart").build(window, cx))
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.started = Instant::now();
                                    cx.notify();
                                })),
                        ),
                    )
                    .child(
                        v_flex().gap_1().child(label("Next")).child(
                            div()
                                .line_clamp(2)
                                .child(next.unwrap_or_else(|| "End of the deck".into())),
                        ),
                    ),
            )
    }

    fn render_controls(&self, bottom: f32, colors: &Colors, cx: &mut Context<Self>) -> Div {
        let count = self.deck.slides.len();
        let button = |id: &'static str, icon: IconName, tip: &'static str, active: bool| {
            div()
                .id(id)
                .size(px(32.))
                .flex()
                .items_center()
                .justify_center()
                .rounded(px(8.))
                .cursor_pointer()
                .when(active, |d| d.bg(colors.surface))
                .hover(|d| d.bg(colors.surface))
                .child(Icon::new(icon).small().text_color(colors.fg))
                .tooltip(move |window, cx| Tooltip::new(tip).build(window, cx))
        };
        let current = self.theme(cx);
        let picker = self.picker.then(|| {
            h_flex()
                .id("slide-themes")
                .gap_2()
                .p_2()
                .rounded(px(14.))
                .bg(colors.bg)
                .border_1()
                .border_color(colors.border)
                .children(theme::ALL.into_iter().map(|t| {
                    let selected = t == current;
                    v_flex()
                        .id(SharedString::from(format!("slide-theme-{}", t.id)))
                        .w(px(104.))
                        .rounded(px(8.))
                        .overflow_hidden()
                        .border_1()
                        .border_color(if selected {
                            colors.accent
                        } else {
                            colors.border
                        })
                        .cursor_pointer()
                        .child(theme::preview(t, cx))
                        .child(
                            div()
                                .px_2()
                                .py_1()
                                .text_xs()
                                .text_color(colors.fg)
                                .when(selected, |d| d.font_weight(FontWeight::MEDIUM))
                                .truncate()
                                .child(t.name),
                        )
                        .on_click(cx.listener(move |this, _, _, cx| this.choose(t, cx)))
                }))
        });
        let bar = h_flex()
            .id("slide-controls")
            .gap_0p5()
            .p_1()
            .rounded(px(12.))
            .bg(colors.bg)
            .border_1()
            .border_color(colors.border)
            .on_hover(cx.listener(|this, hovered: &bool, _, _| this.over_controls = *hovered))
            .child(
                button("slide-prev", IconName::ChevronLeft, "Previous (←)", false)
                    .on_click(cx.listener(|this, _, _, cx| this.step(-1, cx))),
            )
            .child(
                div()
                    .px_2()
                    .min_w(px(64.))
                    .text_center()
                    .text_sm()
                    .font_features(fx::tabular())
                    .text_color(colors.muted)
                    .child(format!("{} / {count}", self.index + 1)),
            )
            .child(
                button("slide-next", IconName::ChevronRight, "Next (→)", false)
                    .on_click(cx.listener(|this, _, _, cx| this.step(1, cx))),
            )
            .child(div().w(px(1.)).h(px(18.)).mx_1().bg(colors.border))
            .child(
                button(
                    "slide-overview",
                    IconName::LayoutGrid,
                    "Overview (O)",
                    self.overview,
                )
                .on_click(cx.listener(|this, _, _, cx| {
                    this.overview = !this.overview;
                    this.picker = false;
                    cx.notify();
                })),
            )
            .child(
                button(
                    "slide-notes",
                    IconName::StickyNote,
                    "Speaker notes (S)",
                    self.notes,
                )
                .on_click(cx.listener(|this, _, _, cx| this.toggle_notes(cx))),
            )
            .child(
                button("slide-theme", IconName::Palette, "Theme (T)", self.picker).on_click(
                    cx.listener(|this, _, _, cx| {
                        this.picker = !this.picker;
                        cx.notify();
                    }),
                ),
            )
            .child(
                button(
                    "slide-fullscreen",
                    if self.entered_fullscreen {
                        IconName::Minimize2
                    } else {
                        IconName::Maximize2
                    },
                    "Full screen (F)",
                    false,
                )
                .on_click(cx.listener(|this, _, window, cx| {
                    this.toggle_fullscreen(window);
                    cx.notify();
                })),
            )
            .child(
                button("slide-close", IconName::X, "End presentation (Esc)", false)
                    .on_click(cx.listener(|this, _, window, cx| this.close(window, cx))),
            );
        v_flex()
            .absolute()
            .left_0()
            .right_0()
            .bottom(px(bottom))
            .items_center()
            .gap_2()
            .children(picker)
            .child(bar)
    }
}

impl Render for Presenter {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = self.theme(cx);
        let colors = theme.colors(cx);
        let viewport = window.viewport_size();
        let (vw, vh) = (f32::from(viewport.width), f32::from(viewport.height));
        let notes_h = if self.notes {
            (vh * 0.3).clamp(170., 340.)
        } else {
            0.
        };
        let stage_h = vh - notes_h;
        let count = self.deck.slides.len();
        let progress = (self.index + 1) as f32 / count as f32;

        div()
            .id("presenter")
            .track_focus(&self.focus_handle)
            .absolute()
            .inset_0()
            .occlude()
            .bg(colors.bg)
            .text_color(colors.fg)
            .font_family(colors.font.clone())
            .on_mouse_move(cx.listener(|this, _, _, cx| this.poke(cx)))
            .child(
                v_flex()
                    .size_full()
                    .child(
                        div()
                            .relative()
                            .w_full()
                            .h(px(stage_h))
                            .flex_none()
                            .map(|d| {
                                if self.overview {
                                    d.child(self.render_overview(&colors, window, cx))
                                } else {
                                    d.child(self.render_stage(
                                        vw,
                                        stage_h,
                                        self.deck.transition,
                                        &colors,
                                        cx,
                                    ))
                                    .child(
                                        div()
                                            .absolute()
                                            .left_0()
                                            .bottom_0()
                                            .h(px(3.))
                                            .w(relative(progress))
                                            .bg(colors.accent),
                                    )
                                }
                            }),
                    )
                    .when(self.notes, |d| {
                        d.child(self.render_notes(notes_h, &colors, cx))
                    }),
            )
            .when(self.black, |d| {
                d.child(div().absolute().inset_0().bg(gpui_kit::black()))
            })
            .when(self.controls || self.picker, |d| {
                d.child(self.render_controls(notes_h + 24., &colors, cx))
            })
    }
}
