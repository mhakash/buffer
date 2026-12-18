//! Motion and drawn marks: the logo, progress ring and bar, entrance animations, live pulses.
//!
//! Colors come from the theme (`themes/buffer.json`); the accent is `theme.ring`. Every
//! animation goes through `with_animation`/`with_spring`, which honour `App::reduce_motion`.

use std::{f32::consts::TAU, time::Duration};

use gpui_kit::component::Theme;
use gpui_kit::{
    Animation, AnimationExt, AnyElement, App, Div, ElementId, Hsla, IntoElement, ParentElement,
    PathBuilder, SpringAnimation, SpringConfig, Styled, canvas, div, ease_out_quint, point, px,
};

/// Critically damped spring for UI that tracks state (indicators, rings, bars): no overshoot.
pub const SPRING: SpringConfig = SpringConfig::new(220., 30., 1.);

/// The Buffer mark: the app icon's 2x2 tile grid (`scripts/make_icon.swift`), `size` px square,
/// one solid tile and three faded ones in `color`.
pub fn logo(size: f32, color: Hsla) -> Div {
    let unit = size / 22.;
    let gap = px(2.8 * unit);
    let tile = |solid: bool| {
        div()
            .size(px(9.6 * unit))
            .rounded(px(2.4 * unit))
            .bg(color.opacity(if solid { 1. } else { 0.55 }))
    };
    div()
        .flex_none()
        .flex()
        .flex_col()
        .gap(gap)
        .child(div().flex().gap(gap).child(tile(true)).child(tile(false)))
        .child(div().flex().gap(gap).child(tile(false)).child(tile(false)))
}

/// Whether ambient (looping) motion should run: the user's setting, and only while the window is
/// focused — every looping frame re-renders its view, so a window in the background stays still.
pub fn ambient(cx: &App) -> bool {
    crate::prefs::get(cx).ambient
        && !cx.reduce_motion()
        && cx.try_global::<WindowActive>().is_none_or(|a| a.0)
        && !cx.try_global::<TitleBarHovered>().is_some_and(|h| h.0)
}

/// Whether the main window is focused; set by `Workspace` on activation changes.
pub struct WindowActive(pub bool);
impl gpui_kit::Global for WindowActive {}

/// Pointer over the title bar (Windows only; set by `workspace::watch_title_bar`): ambient
/// motion pauses there.
/// GPUI answers Windows' caption hit test only between frames, so a looping redraw makes the
/// window buttons, title-bar drag and double-click miss most presses.
pub struct TitleBarHovered(pub bool);
impl gpui_kit::Global for TitleBarHovered {}

/// Easing for the `ix`-th item of a staggered list: waits, then eases out.
pub fn stagger(ix: usize) -> (Duration, impl Fn(f32) -> f32) {
    const STEP_MS: u64 = 35;
    const BASE_MS: u64 = 380;
    let delay = STEP_MS * ix.min(12) as u64;
    let total = BASE_MS + delay;
    let start = delay as f32 / total as f32;
    let ease = ease_out_quint();
    (Duration::from_millis(total), move |t: f32| {
        ease(((t - start) / (1. - start)).clamp(0., 1.))
    })
}

/// Fade + rise into place on first render. `ix` staggers siblings.
pub fn enter<E: IntoElement + Styled + 'static>(
    el: E,
    id: impl Into<ElementId>,
    ix: usize,
) -> impl IntoElement {
    let (duration, easing) = stagger(ix);
    el.with_animation(id, Animation::new(duration).with_easing(easing), |el, t| {
        el.opacity(t).relative().top(px((1. - t) * 10.))
    })
}

/// Circular progress: a track plus a `color` arc. `progress` springs to new values.
pub fn ring(
    id: impl Into<ElementId>,
    progress: f32,
    diameter: f32,
    stroke: f32,
    color: Hsla,
    theme: &Theme,
) -> impl IntoElement {
    let track = theme.muted_foreground.opacity(0.14);
    div().absolute().inset_0().size(px(diameter)).with_spring(
        id,
        SpringAnimation::new(SPRING)
            .to(progress.clamp(0., 1.))
            .from(0.),
        move |el, value| el.child(ring_canvas(value, stroke, track, color)),
    )
}

fn ring_canvas(value: f32, stroke: f32, track: Hsla, color: Hsla) -> impl IntoElement {
    canvas(
        |_, _, _| {},
        move |bounds, _, window, _| {
            let r = (bounds.size.width.min(bounds.size.height) - px(stroke)) / 2.;
            let c = bounds.center();
            let at = |turn: f32| {
                let a = turn * TAU - TAU / 4.;
                point(c.x + r * a.cos(), c.y + r * a.sin())
            };
            let radii = point(r, r);

            let mut full = PathBuilder::stroke(px(stroke));
            full.move_to(at(0.));
            full.arc_to(radii, px(0.), false, true, at(0.5));
            full.arc_to(radii, px(0.), false, true, at(0.9999));
            if let Ok(path) = full.build() {
                window.paint_path(path, track);
            }

            let value = value.clamp(0., 0.9999);
            if value > 0.002 {
                let mut arc = PathBuilder::stroke(px(stroke));
                arc.move_to(at(0.));
                arc.arc_to(radii, px(0.), value > 0.5, true, at(value));
                if let Ok(path) = arc.build() {
                    window.paint_path(path, color);
                }
                // Rounded cap at the head of the arc.
                let head = at(value);
                let cap = px(stroke);
                window.paint_quad(
                    gpui_kit::fill(
                        gpui_kit::Bounds::new(
                            point(head.x - cap / 2., head.y - cap / 2.),
                            gpui_kit::size(cap, cap),
                        ),
                        color,
                    )
                    .corner_radii(cap / 2.),
                );
                let start = at(0.);
                window.paint_quad(
                    gpui_kit::fill(
                        gpui_kit::Bounds::new(
                            point(start.x - cap / 2., start.y - cap / 2.),
                            gpui_kit::size(cap, cap),
                        ),
                        color,
                    )
                    .corner_radii(cap / 2.),
                );
            }
        },
    )
    .size_full()
}

/// Square container sized for `ring`, with centered children on top.
pub fn ring_box(diameter: f32) -> Div {
    div()
        .relative()
        .flex_none()
        .size(px(diameter))
        .flex()
        .items_center()
        .justify_center()
}

/// Horizontal bar that springs to `fraction` of its track width.
pub fn progress_bar(id: impl Into<ElementId>, fraction: f32, theme: &Theme) -> impl IntoElement {
    div()
        .h(px(6.))
        .w_full()
        .rounded_full()
        .bg(theme.muted_foreground.opacity(0.14))
        .child(
            div().h_full().rounded_full().bg(theme.ring).with_spring(
                id,
                SpringAnimation::new(SPRING)
                    .to(fraction.clamp(0., 1.))
                    .from(0.),
                |el, v| el.w(gpui_kit::relative(v.max(0.))),
            ),
        )
}

/// Ambient gentle pulse (opacity between `min` and 1) for "live" indicators.
pub fn pulse<E: IntoElement + Styled + 'static>(
    el: E,
    id: impl Into<ElementId>,
    animate: bool,
    min: f32,
) -> AnyElement {
    if !animate {
        return el.into_any_element();
    }
    el.with_animation(
        id,
        Animation::new(Duration::from_millis(1600))
            .repeat()
            .with_max_fps(10.)
            .with_easing(gpui_kit::pulsating_between(min, 1.)),
        |el, t| el.opacity(t),
    )
    .into_any_element()
}

/// Tabular figures (`tnum`), so digits keep one width: clocks, counts, stats.
pub fn tabular() -> gpui_kit::FontFeatures {
    gpui_kit::FontFeatures(std::sync::Arc::new(vec![("tnum".into(), 1)]))
}
