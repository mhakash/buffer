//! The presenter: a [`Show`] over the whole main window. Alone on one screen it shows the slide
//! full-screen; with an audience window (another display, or a window to share in a call) the
//! main window becomes the speaker console: current and next slide, notes, clocks. Keys arrive
//! through `Workspace`, which routes every key here while presenting ([`Presenter::key`]);
//! controls show on mouse movement and hide when it stops.

use std::{
    cell::Cell,
    rc::Rc,
    time::{Duration, Instant},
};

use chrono::Local;
use gpui_kit::component::{Icon, Sizable, h_flex, tooltip::Tooltip, v_flex};
use gpui_kit::{
    AnyElement, AnyWindowHandle, AppContext, Bounds, Context, Div, Entity, EventEmitter,
    FocusHandle, FontWeight, InteractiveElement, IntoElement, KeyDownEvent, ParentElement, Pixels,
    Render, SharedString, Stateful, StatefulInteractiveElement, Styled, Subscription, Task,
    TitlebarOptions, Window, WindowBounds, WindowOptions, assets::IconName, div,
    prelude::FluentBuilder, px, relative, rgb, size,
};

use super::{
    audience::Audience,
    render::{self, Frame},
    show::{Show, ShowEvent, key_name},
    theme::{self, Colors},
};
use crate::{
    components::{fx, surface_markdown_view},
    notes::{NoteId, NoteStore},
    prefs,
};

/// Controls hide this long after the pointer stops.
const IDLE: Duration = Duration::from_millis(2200);
const BAR: f32 = 56.;

pub enum PresentEvent {
    Close,
}

pub struct Presenter {
    show: Entity<Show>,
    controls: bool,
    over_controls: bool,
    last_move: Instant,
    hider: Option<Task<()>>,
    picker: bool,
    /// Speaker notes' text size in the console (`+`/`-`).
    notes_size: f32,
    /// Where the slide is drawn here (for the pointer and pen).
    bounds: Rc<Cell<Bounds<Pixels>>>,
    /// The window went full-screen for this presentation: leave it on close.
    entered_fullscreen: bool,
    audience: Option<AnyWindowHandle>,
    focus_handle: FocusHandle,
    _subs: Vec<Subscription>,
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
        let show = cx.new(|cx| Show::new(note, store, cx));
        let subs = vec![
            cx.observe(&show, |_, _, cx| cx.notify()),
            cx.subscribe_in(&show, window, |this, _, event, window, cx| match event {
                ShowEvent::Close => this.close(window, cx),
                ShowEvent::Fullscreen => this.toggle_fullscreen(window, cx),
                ShowEvent::Audience => this.toggle_audience(window, cx),
            }),
            // Closing the presentation any way closes its audience window too.
            cx.on_release(|this, cx| {
                if let Some(handle) = this.audience.take() {
                    let _ = handle.update(cx, |_, window, _| window.remove_window());
                }
            }),
        ];
        let focus_handle = cx.focus_handle();
        focus_handle.focus(window, cx);
        let mut this = Self {
            show,
            controls: false,
            over_controls: false,
            last_move: Instant::now(),
            hider: None,
            picker: false,
            notes_size: 22.,
            bounds: Rc::new(Cell::new(Bounds::default())),
            entered_fullscreen: false,
            audience: None,
            focus_handle,
            _subs: subs,
        };
        // Two displays: slides on the other one, the console here. One: full screen here.
        if cx.displays().len() > 1 {
            this.toggle_audience(window, cx);
        } else if !window.is_fullscreen() {
            this.entered_fullscreen = true;
            window.toggle_fullscreen();
        }
        this
    }

    fn toggle_fullscreen(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        window.toggle_fullscreen();
        // Going full-screen here (again) means leaving it on close; leaving it, staying out.
        self.entered_fullscreen = !self.entered_fullscreen;
        cx.notify();
    }

    /// Opens the audience window — full screen on another display if there is one, else a
    /// window to share in a call — or closes it.
    fn toggle_audience(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let open = self.show.read(cx).audience;
        if let Some(handle) = self.audience.take()
            && open
        {
            let _ = handle.update(cx, |_, window, _| window.remove_window());
            self.show.update(cx, |s, cx| {
                s.audience = false;
                cx.notify();
            });
            return;
        }
        let here = window.display(cx).map(|d| d.id());
        let other = cx.displays().into_iter().find(|d| Some(d.id()) != here);
        let bounds = match &other {
            Some(display) => display.bounds(),
            None => Bounds::centered(here, size(px(1280.), px(720.)), cx),
        };
        let fullscreen = other.is_some();
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            display_id: other.as_ref().map(|d| d.id()),
            titlebar: Some(TitlebarOptions {
                title: Some("Presentation".into()),
                ..Default::default()
            }),
            focus: false,
            ..Default::default()
        };
        let show = self.show.clone();
        match gpui_kit::open_window(options, cx, |window, cx| {
            cx.new(|cx| Audience::new(show, fullscreen, window, cx))
        }) {
            Ok((handle, _)) => {
                self.audience = Some(handle);
                self.show.update(cx, |s, cx| {
                    s.audience = true;
                    s.console = true;
                    cx.notify();
                });
            }
            Err(err) => eprintln!("failed to open the audience window: {err:?}"),
        }
    }

    pub fn close(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.entered_fullscreen && window.is_fullscreen() {
            window.toggle_fullscreen();
        }
        if let Some(handle) = self.audience.take() {
            let _ = handle.update(cx, |_, window, _| window.remove_window());
        }
        cx.emit(PresentEvent::Close);
    }

    /// Every key while presenting comes here (`Workspace` captures them).
    pub fn key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let k = &event.keystroke;
        if k.modifiers.secondary(cx) || k.modifiers.control {
            return;
        }
        let key = key_name(k);
        if key == "escape" && self.picker {
            self.picker = false;
            cx.notify();
            return;
        }
        if self.show.read(cx).console && matches!(key.as_str(), "=" | "+" | "-") {
            let by = if key == "-" { -2. } else { 2. };
            self.notes_size = (self.notes_size + by).clamp(14., 48.);
            cx.notify();
            return;
        }
        let cols = overview_cols(f32::from(window.viewport_size().width));
        self.show
            .update(cx, |s, cx| s.key(&key, k.modifiers.shift, cols, cx));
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

    fn render_overview(
        &self,
        show: &Show,
        chrome: &Colors,
        vw: f32,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        const PAD: f32 = 56.;
        const GAP: f32 = 28.;
        let cols = overview_cols(vw);
        let thumb_w = (vw - 2. * PAD - (cols as f32 - 1.) * GAP) / cols as f32;
        let weak = self.show.downgrade();
        div()
            .id("slides-overview")
            .size_full()
            .overflow_y_scroll()
            .p(px(PAD))
            .bg(chrome.bg)
            .child(div().grid().grid_cols(cols as u16).gap(px(GAP)).children(
                (0..show.count()).map(|ix| {
                    let slide = &show.deck.slides[ix];
                    let current = ix == show.index;
                    let label = slide.heading().unwrap_or("").to_string();
                    v_flex()
                        .id(("slide-thumb-card", ix as u64))
                        .gap_2()
                        .cursor_pointer()
                        .when(slide.hidden, |d| d.opacity(0.45))
                        .child(
                            div()
                                .rounded(px(10.))
                                .border_2()
                                .border_color(if current {
                                    chrome.accent
                                } else {
                                    chrome.border
                                })
                                .p(px(3.))
                                .child(render::slide(
                                    show,
                                    &weak,
                                    ix,
                                    Frame::thumb(thumb_w - 10., "slide-thumb"),
                                    cx,
                                )),
                        )
                        .child(
                            h_flex()
                                .gap_2()
                                .text_sm()
                                .text_color(if current { chrome.fg } else { chrome.muted })
                                .child(
                                    div()
                                        .flex_none()
                                        .font_features(fx::tabular())
                                        .child((ix + 1).to_string()),
                                )
                                .child(div().min_w_0().truncate().child(label))
                                .when(slide.hidden, |d| d.child(tag("Hidden", chrome))),
                        )
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.show.update(cx, |s, cx| {
                                s.overview = false;
                                s.go(ix, 0, cx);
                            });
                        }))
                }),
            ))
    }

    /// The speaker console: clocks above; the current slide (live: pointer and pen reach the
    /// audience) with the next one and the notes beside it.
    fn render_console(
        &self,
        show: &Show,
        chrome: &Colors,
        vw: f32,
        vh: f32,
        cx: &Context<Self>,
    ) -> Div {
        const PAD: f32 = 24.;
        let aspect = show.deck.settings.aspect;
        let body_h = vh - BAR - PAD * 2.;
        let left_w = ((vw - PAD * 3.) * 0.62).min(body_h * aspect);
        let left_h = left_w / aspect;
        let right_w = vw - PAD * 3. - left_w;
        let next_w = right_w.min((body_h * 0.42) * aspect);
        let slide = show.slide();

        let elapsed = show.elapsed().as_secs();
        let clock = |secs: u64| format!("{:02}:{:02}", secs / 60, secs % 60);
        let remaining = show.deck.settings.duration.map(|minutes| {
            let total = (minutes * 60.) as i64;
            let left = total - elapsed as i64;
            let text = if left >= 0 {
                format!("{} left", clock(left as u64))
            } else {
                format!("{} over", clock((-left) as u64))
            };
            (text, left < 0, left >= 0 && left < 120)
        });
        let build =
            (slide.steps > 0).then(|| format!("build {} of {}", show.step + 1, slide.steps + 1));
        let next: AnyElement = match show.upcoming() {
            Some((ix, step)) => v_flex()
                .gap_2()
                .child(label(
                    if ix == show.index {
                        "Next build"
                    } else {
                        "Next"
                    },
                    chrome,
                ))
                .child(
                    div()
                        .rounded(px(8.))
                        .border_1()
                        .border_color(chrome.border)
                        .overflow_hidden()
                        .child(render::slide(
                            show,
                            &self.show.downgrade(),
                            ix,
                            Frame {
                                width: next_w - 2.,
                                step,
                                id: "slide-next",
                                radius: 8.,
                                animate: false,
                                marks: false,
                                bounds: None,
                            },
                            cx,
                        )),
                )
                .into_any_element(),
            None => v_flex()
                .gap_2()
                .child(label("Next", chrome))
                .child(
                    div()
                        .w(px(next_w))
                        .h(px(next_w / aspect))
                        .rounded(px(8.))
                        .border_1()
                        .border_color(chrome.border)
                        .flex()
                        .items_center()
                        .justify_center()
                        .text_color(chrome.muted)
                        .child("End of presentation"),
                )
                .into_any_element(),
        };
        let notes: AnyElement = if slide.notes.is_empty() {
            div()
                .text_color(chrome.muted)
                .child("No notes for this slide")
                .into_any_element()
        } else {
            surface_markdown_view(
                ("slide-notes", show.index as u64),
                slide.notes.clone(),
                chrome.text_style(self.notes_size),
                NoteStore::dir(),
            )
            .into_any_element()
        };
        let top = h_flex()
            .h(px(BAR))
            .flex_none()
            .px(px(PAD))
            .gap_6()
            .border_b_1()
            .border_color(chrome.border)
            .child(
                v_flex()
                    .min_w_0()
                    .flex_1()
                    .child(
                        div()
                            .truncate()
                            .font_weight(FontWeight::MEDIUM)
                            .child(show.title.clone()),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(chrome.muted)
                            .font_features(fx::tabular())
                            .child(format!(
                                "Slide {} of {}{}",
                                show.index + 1,
                                show.count(),
                                build.map(|b| format!(" · {b}")).unwrap_or_default()
                            )),
                    ),
            )
            .child(
                div()
                    .id("slides-clock")
                    .text_size(px(26.))
                    .font_features(fx::tabular())
                    .cursor_pointer()
                    .child(clock(elapsed))
                    .tooltip(|window, cx| {
                        Tooltip::new("Elapsed · click to restart (R)").build(window, cx)
                    })
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.show.update(cx, |s, cx| s.restart_clock(cx));
                    })),
            )
            .when_some(remaining, |d, (text, over, close)| {
                d.child(
                    div()
                        .text_sm()
                        .font_features(fx::tabular())
                        .text_color(if over {
                            rgb(0xe5484d).into()
                        } else if close {
                            rgb(0xf5a524).into()
                        } else {
                            chrome.muted
                        })
                        .child(text),
                )
            })
            .child(
                div()
                    .text_sm()
                    .text_color(chrome.muted)
                    .font_features(fx::tabular())
                    .child(prefs::fmt_time(cx, Local::now())),
            );
        v_flex()
            .size_full()
            .bg(chrome.bg)
            .text_color(chrome.fg)
            .child(top)
            .child(
                h_flex()
                    .flex_1()
                    .min_h_0()
                    .items_start()
                    .gap(px(PAD))
                    .p(px(PAD))
                    .child(
                        v_flex()
                            .flex_none()
                            .gap_2()
                            .child(label("Current", chrome))
                            .child(
                                div()
                                    .w(px(left_w))
                                    .h(px(left_h))
                                    .rounded(px(8.))
                                    .overflow_hidden()
                                    .border_1()
                                    .border_color(chrome.border)
                                    .child(render::stage(
                                        show,
                                        &self.show,
                                        left_w,
                                        left_h,
                                        self.bounds.clone(),
                                        cx,
                                    )),
                            ),
                    )
                    .child(
                        v_flex()
                            .flex_1()
                            .min_w_0()
                            .h_full()
                            .gap_5()
                            .child(next)
                            .child(
                                v_flex()
                                    .flex_1()
                                    .min_h_0()
                                    .gap_2()
                                    .child(label("Notes", chrome))
                                    .child(
                                        div()
                                            .id("speaker-notes")
                                            .flex_1()
                                            .min_h_0()
                                            .overflow_y_scroll()
                                            .text_size(px(self.notes_size))
                                            .child(notes),
                                    ),
                            ),
                    ),
            )
    }

    fn render_controls(&self, show: &Show, chrome: &Colors, cx: &Context<Self>) -> Div {
        let button = |id: &'static str, icon: IconName, tip: &'static str, active: bool| {
            div()
                .id(id)
                .size(px(32.))
                .flex()
                .items_center()
                .justify_center()
                .rounded(px(8.))
                .cursor_pointer()
                .when(active, |d| d.bg(chrome.surface))
                .hover(|d| d.bg(chrome.surface))
                .child(Icon::new(icon).small().text_color(if active {
                    chrome.accent
                } else {
                    chrome.fg
                }))
                .tooltip(move |window, cx| Tooltip::new(tip).build(window, cx))
        };
        let act = |f: fn(&mut Show, &mut Context<Show>)| {
            cx.listener(move |this: &mut Self, _, _, cx| {
                this.show.update(cx, |s, cx| {
                    f(s, cx);
                    cx.notify();
                })
            })
        };
        let current = show.deck_theme(cx);
        let picker = self.picker.then(|| {
            h_flex()
                .id("slide-themes")
                .gap_2()
                .p_2()
                .rounded(px(14.))
                .bg(chrome.bg)
                .border_1()
                .border_color(chrome.border)
                .children(theme::ALL.into_iter().map(|t| {
                    let selected = t == current;
                    v_flex()
                        .id(SharedString::from(format!("slide-theme-{}", t.id)))
                        .w(px(104.))
                        .rounded(px(8.))
                        .overflow_hidden()
                        .border_1()
                        .border_color(if selected {
                            chrome.accent
                        } else {
                            chrome.border
                        })
                        .cursor_pointer()
                        .child(theme::preview(t, cx))
                        .child(
                            div()
                                .px_2()
                                .py_1()
                                .text_xs()
                                .text_color(chrome.fg)
                                .when(selected, |d| d.font_weight(FontWeight::MEDIUM))
                                .truncate()
                                .child(t.name),
                        )
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.show.update(cx, |s, cx| s.choose(t, cx));
                        }))
                }))
        });
        let has_ink = show.ink.get(&show.index).is_some_and(|i| !i.is_empty());
        let divider = || div().w(px(1.)).h(px(18.)).mx_1().bg(chrome.border);
        let bar = h_flex()
            .id("slide-controls")
            .gap_0p5()
            .p_1()
            .rounded(px(12.))
            .bg(chrome.bg)
            .text_color(chrome.fg)
            .border_1()
            .border_color(chrome.border)
            .on_hover(cx.listener(|this, hovered: &bool, _, _| this.over_controls = *hovered))
            .child(
                button("slide-prev", IconName::ChevronLeft, "Previous (←)", false)
                    .on_click(act(Show::prev)),
            )
            .child(
                div()
                    .px_2()
                    .min_w(px(64.))
                    .text_center()
                    .text_sm()
                    .font_features(fx::tabular())
                    .text_color(chrome.muted)
                    .child(format!("{} / {}", show.index + 1, show.count())),
            )
            .child(
                button("slide-next", IconName::ChevronRight, "Next (→)", false)
                    .on_click(act(Show::next)),
            )
            .child(divider())
            .child(
                button(
                    "slide-overview",
                    IconName::LayoutGrid,
                    "Overview (O)",
                    show.overview,
                )
                .on_click(act(|s, _| s.overview = !s.overview)),
            )
            .child(
                button(
                    "slide-console",
                    IconName::StickyNote,
                    "Presenter view (S)",
                    show.console,
                )
                .on_click(act(|s, _| s.console = !s.console)),
            )
            .child(
                button(
                    "slide-audience",
                    IconName::MonitorUp,
                    "Audience window (A)",
                    show.audience,
                )
                .on_click(cx.listener(|this, _, window, cx| this.toggle_audience(window, cx))),
            )
            .child(
                button("slide-theme", IconName::Palette, "Theme (T)", self.picker).on_click(
                    cx.listener(|this, _, _, cx| {
                        this.picker = !this.picker;
                        cx.notify();
                    }),
                ),
            )
            .child(divider())
            .child(
                button(
                    "slide-laser",
                    IconName::Crosshair,
                    "Laser pointer (L)",
                    show.laser,
                )
                .on_click(act(|s, _| {
                    s.laser = !s.laser;
                    s.pen = false;
                })),
            )
            .child(
                button("slide-pen", IconName::Pencil, "Draw (D)", show.pen).on_click(act(
                    |s, _| {
                        s.pen = !s.pen;
                        s.laser = false;
                    },
                )),
            )
            .when(has_ink, |d| {
                d.child(
                    button("slide-erase", IconName::Eraser, "Clear drawing (C)", false).on_click(
                        act(|s, _| {
                            s.ink.remove(&s.index);
                        }),
                    ),
                )
            })
            .child(divider())
            .child(
                button("slide-help", IconName::Keyboard, "Shortcuts (?)", show.help)
                    .on_click(act(|s, _| s.help = !s.help)),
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
                .on_click(cx.listener(|this, _, window, cx| this.toggle_fullscreen(window, cx))),
            )
            .child(
                button("slide-close", IconName::X, "End presentation (Esc)", false)
                    .on_click(cx.listener(|this, _, window, cx| this.close(window, cx))),
            );
        v_flex()
            .absolute()
            .left_0()
            .right_0()
            .bottom(px(24.))
            .items_center()
            .gap_2()
            .children(picker)
            .child(bar)
    }
}

impl Render for Presenter {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let show_entity = self.show.clone();
        let show = show_entity.read(cx);
        let chrome = theme::APP.colors(cx);
        let viewport = window.viewport_size();
        let (vw, vh) = (f32::from(viewport.width), f32::from(viewport.height));
        let colors = show.colors(show.index, cx);
        let progress = (show.index + 1) as f32 / show.count() as f32;
        let goto = (!show.goto.is_empty()).then(|| show.goto.clone());

        let body: AnyElement = if show.overview {
            self.render_overview(show, &chrome, vw, cx)
                .into_any_element()
        } else if show.console {
            self.render_console(show, &chrome, vw, vh, cx)
                .into_any_element()
        } else {
            div()
                .relative()
                .size_full()
                .child(render::stage(
                    show,
                    &self.show,
                    vw,
                    vh,
                    self.bounds.clone(),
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
                .into_any_element()
        };
        let help = show.help.then(|| help(&chrome));
        let controls =
            (self.controls || self.picker).then(|| self.render_controls(show, &chrome, cx));

        div()
            .id("presenter")
            .track_focus(&self.focus_handle)
            .absolute()
            .inset_0()
            .occlude()
            .bg(colors.bg)
            .text_color(chrome.fg)
            .font_family(chrome.font.clone())
            .on_mouse_move(cx.listener(|this, _, _, cx| this.poke(cx)))
            .child(body)
            .children(help)
            .when_some(goto, |d, goto| {
                d.child(
                    div()
                        .absolute()
                        .top(px(24.))
                        .right(px(24.))
                        .px_4()
                        .py_2()
                        .rounded(px(10.))
                        .bg(chrome.bg)
                        .border_1()
                        .border_color(chrome.border)
                        .text_size(px(22.))
                        .font_features(fx::tabular())
                        .child(format!("Go to {goto}")),
                )
            })
            .children(controls)
    }
}

fn overview_cols(width: f32) -> usize {
    match width {
        w if w > 1500. => 4,
        w if w > 900. => 3,
        _ => 2,
    }
}

fn label(text: &'static str, chrome: &Colors) -> Div {
    div()
        .text_xs()
        .font_weight(FontWeight::MEDIUM)
        .text_color(chrome.muted)
        .child(text)
}

fn tag(text: &'static str, chrome: &Colors) -> Div {
    div()
        .flex_none()
        .px_1p5()
        .rounded(px(4.))
        .text_xs()
        .bg(chrome.surface)
        .text_color(chrome.muted)
        .child(text)
}

/// Every presentation key, over the slide.
fn help(chrome: &Colors) -> Div {
    const KEYS: &[(&str, &str)] = &[
        ("→ Space N", "Next build or slide"),
        ("← ⇧Space P", "Previous"),
        ("⇧→ ⇧←", "Next / previous slide, skipping builds"),
        ("Home End", "First / last slide"),
        ("12 Enter", "Go to slide 12"),
        ("O", "Overview"),
        ("S", "Presenter view: notes, next slide, timer"),
        ("A", "Audience window (other display or for sharing)"),
        ("F", "Full screen"),
        ("T", "Next theme"),
        ("B W", "Black / white screen"),
        ("L", "Laser pointer"),
        ("D C", "Draw on the slide / clear it"),
        ("R", "Restart the timer"),
        ("+ −", "Notes text size (presenter view)"),
        ("Esc", "End presentation"),
    ];
    div()
        .absolute()
        .inset_0()
        .flex()
        .items_center()
        .justify_center()
        .bg(gpui_kit::black().opacity(0.45))
        .child(
            v_flex()
                .w(px(520.))
                .p_6()
                .gap_1p5()
                .rounded(px(14.))
                .bg(chrome.bg)
                .border_1()
                .border_color(chrome.border)
                .text_color(chrome.fg)
                .child(
                    div()
                        .mb_2()
                        .font_weight(FontWeight::MEDIUM)
                        .child("Presentation shortcuts"),
                )
                .children(KEYS.iter().map(|(keys, what)| {
                    h_flex()
                        .gap_4()
                        .text_sm()
                        .child(
                            div()
                                .w(px(140.))
                                .flex_none()
                                .text_color(chrome.muted)
                                .font_family(chrome.mono.clone())
                                .child(*keys),
                        )
                        .child(*what)
                })),
        )
}
