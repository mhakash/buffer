//! Focus page: pomodoro ring, controls, session length, next task and today's focus stats.

use gpui_kit::component::{ActiveTheme, Icon, Sizable, Theme, h_flex, v_flex};
use gpui_kit::{
    AnyElement, Context, Entity, EventEmitter, FontWeight, Hsla, Subscription, Window,
    assets::IconName, div, prelude::*, px, rgb,
};

use super::OpenTask;
use crate::{
    components::{chip, fx, icon_button},
    focus::{FocusTimer, LENGTHS, Phase},
    tasks::{Task, TaskStore},
};

const RING: f32 = 300.;

pub struct FocusPage {
    timer: Entity<FocusTimer>,
    store: Entity<TaskStore>,
    _subscriptions: Vec<Subscription>,
}

impl FocusPage {
    pub fn new(
        timer: Entity<FocusTimer>,
        store: Entity<TaskStore>,
        cx: &mut Context<Self>,
    ) -> Self {
        Self {
            _subscriptions: vec![
                cx.observe(&timer, |_, _, cx| cx.notify()),
                cx.observe(&store, |_, _, cx| cx.notify()),
            ],
            timer,
            store,
        }
    }

    /// The dial's color: the accent while focusing, green on a break.
    fn color(phase: Phase, theme: &Theme) -> Hsla {
        if phase.is_break() {
            theme.success
        } else {
            theme.ring
        }
    }

    fn render_dial(&self, theme: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let timer = self.timer.read(cx);
        let phase = timer.phase();
        let running = timer.is_running();
        let color = Self::color(phase, theme);
        let progress = timer.progress();
        let clock = timer.clock();
        let total_min = timer.total().as_secs() / 60;

        let phase_icon = if phase.is_break() {
            IconName::Coffee
        } else {
            IconName::Brain
        };

        fx::ring_box(RING)
            .child(fx::ring("focus-ring", progress, RING, 8., color, theme))
            .child(
                v_flex()
                    .items_center()
                    .gap_1()
                    .child(
                        h_flex()
                            .gap_1p5()
                            .text_sm()
                            .text_color(theme.muted_foreground)
                            .child(
                                Icon::new(phase_icon)
                                    .small()
                                    .text_color(theme.muted_foreground),
                            )
                            .child(phase.label()),
                    )
                    .child(
                        div()
                            .text_size(px(64.))
                            .font_weight(FontWeight::MEDIUM)
                            .font_features(fx::tabular())
                            .line_height(px(76.))
                            .child(clock),
                    )
                    .child(
                        div()
                            .text_sm()
                            .text_color(theme.muted_foreground)
                            .child(if running {
                                format!("of {total_min} min")
                            } else {
                                format!("{total_min} min session")
                            }),
                    ),
            )
            .into_any_element()
    }

    fn render_controls(&self, theme: &Theme, cx: &mut Context<Self>) -> impl IntoElement {
        let timer = self.timer.read(cx);
        let running = timer.is_running();
        let active = timer.is_active();
        let (hover, pressed) = (theme.primary_hover, theme.primary_active);

        let play = h_flex()
            .id("focus-toggle")
            .h(px(44.))
            .px_6()
            .gap_2()
            .rounded(px(10.))
            .cursor_pointer()
            .bg(theme.primary)
            .hover(move |s| s.bg(hover))
            .active(move |s| s.bg(pressed))
            .text_color(theme.primary_foreground)
            .font_weight(FontWeight::MEDIUM)
            .child(
                Icon::new(if running {
                    IconName::Pause
                } else {
                    IconName::Play
                })
                .text_color(theme.primary_foreground),
            )
            .child(match (running, active) {
                (true, _) => "Pause",
                (false, true) => "Resume",
                (false, false) => "Start",
            })
            .on_click(cx.listener(|this, _, _, cx| {
                this.timer.update(cx, |t, cx| t.toggle(cx));
            }));

        h_flex()
            .gap_3()
            .items_center()
            .child(
                icon_button(
                    "focus-reset",
                    IconName::RotateCcw,
                    theme.muted_foreground,
                    "Reset",
                )
                .large()
                .on_click(cx.listener(|this, _, _, cx| {
                    this.timer.update(cx, |t, cx| t.reset(cx));
                })),
            )
            .child(play)
            .child(
                icon_button(
                    "focus-skip",
                    IconName::SkipForward,
                    theme.muted_foreground,
                    "Skip to next phase",
                )
                .large()
                .on_click(cx.listener(|this, _, _, cx| {
                    this.timer.update(cx, |t, cx| t.skip(cx));
                })),
            )
    }

    fn render_lengths(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let current = self.timer.read(cx).focus_minutes();
        h_flex().gap_1().children(LENGTHS.into_iter().map(|m| {
            chip(
                ("focus-len", m as u64),
                format!("{m} min"),
                None,
                m == current,
            )
            .on_click(cx.listener(move |this, _, _, cx| {
                this.timer.update(cx, |t, cx| t.set_focus_minutes(m, cx));
            }))
        }))
    }

    fn render_next(
        &self,
        theme: &Theme,
        cx: &mut Context<Self>,
    ) -> gpui_kit::Stateful<gpui_kit::Div> {
        let next: Option<Task> = {
            let mut open: Vec<&Task> = self
                .store
                .read(cx)
                .tasks()
                .iter()
                .filter(|t| !t.is_done())
                .collect();
            open.sort_by_key(|t| (t.priority, t.sort_order, t.created_at));
            open.first().map(|t| (*t).clone())
        };
        let next_id = next.as_ref().map(|t| t.id);

        h_flex()
            .id("focus-next")
            .when_some(next_id, |this, id| {
                this.cursor_pointer()
                    .hover(|s| s.bg(theme.secondary_active))
                    .on_click(cx.listener(move |_, _, _, cx| cx.emit(OpenTask(id))))
            })
            .w_full()
            .gap_3()
            .px_5()
            .py_4()
            .rounded(px(14.))
            .bg(theme.group_box)
            .border_1()
            .border_color(theme.border)
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .child(
                        div()
                            .text_xs()
                            .text_color(theme.muted_foreground)
                            .child("Up next"),
                    )
                    .child(
                        div().text_sm().font_weight(FontWeight::MEDIUM).child(
                            next.as_ref()
                                .map_or("Nothing open".to_string(), |t| t.title.clone()),
                        ),
                    ),
            )
            .when_some(next.as_ref(), |this, task| {
                let color: Hsla = rgb(task.priority.color()).into();
                this.child(
                    h_flex()
                        .flex_none()
                        .gap_1p5()
                        .text_xs()
                        .text_color(theme.muted_foreground)
                        .child(div().size_1p5().rounded_full().bg(color))
                        .child(task.priority.label()),
                )
            })
    }

    /// Today's figures in one quiet strip: label over number, no decoration.
    fn render_stats(&self, theme: &Theme, cx: &mut Context<Self>) -> gpui_kit::Div {
        let timer = self.timer.read(cx);
        let stats = [
            ("Sessions today", timer.sessions_today().to_string()),
            ("Focused today", format!("{} min", timer.minutes_today())),
            ("All-time sessions", timer.total_sessions().to_string()),
        ];
        let border = theme.border;
        h_flex()
            .w_full()
            .rounded(px(14.))
            .bg(theme.group_box)
            .border_1()
            .border_color(border)
            .children(stats.into_iter().enumerate().map(|(ix, (label, value))| {
                v_flex()
                    .flex_1()
                    .gap_1()
                    .px_5()
                    .py_4()
                    .when(ix > 0, |s| s.border_l_1().border_color(border))
                    .child(
                        div()
                            .text_xs()
                            .text_color(theme.muted_foreground)
                            .child(label),
                    )
                    .child(
                        div()
                            .text_2xl()
                            .font_weight(FontWeight::MEDIUM)
                            .font_features(fx::tabular())
                            .child(value),
                    )
            }))
    }
}

impl EventEmitter<OpenTask> for FocusPage {}

impl Render for FocusPage {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme().clone();

        v_flex()
            .gap_6()
            .child(
                v_flex()
                    .gap_1()
                    .child(
                        div()
                            .text_3xl()
                            .font_weight(FontWeight::MEDIUM)
                            .child("Focus"),
                    )
                    .child(div().text_sm().text_color(theme.muted_foreground).child(
                        crate::actions::keys("⌘⇧F starts or pauses the timer from anywhere"),
                    )),
            )
            .child(
                v_flex()
                    .items_center()
                    .gap_6()
                    .py_8()
                    .rounded(px(16.))
                    .bg(theme.group_box)
                    .border_1()
                    .border_color(theme.border)
                    .child(self.render_dial(&theme, cx))
                    .child(self.render_controls(&theme, cx))
                    .child(self.render_lengths(cx)),
            )
            .child(fx::enter(self.render_next(&theme, cx), "focus-next", 1))
            .child(fx::enter(self.render_stats(&theme, cx), "focus-stats", 2))
    }
}
