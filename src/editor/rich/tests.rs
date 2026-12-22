//! Mouse selection, replayed as real window events in a headless window; stepping out of
//! formatting with → and typing on.
//!
//! A real window draws a new frame only when something asked for one (an entity it drew
//! notified, or the window was refreshed). The kit's test helpers draw after every event,
//! which would hide a handler that changes state without asking; so these tests dispatch raw
//! events and draw only when the editor notified, as the platform would.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use gpui_kit::test::TestWindowExt;
use gpui_kit::{
    AppContext, Context, Entity, IntoElement, Modifiers, MouseButton, MouseDownEvent,
    MouseMoveEvent, MouseUpEvent, ParentElement, Pixels, Point, Render, Styled, Subscription,
    TestAppContext, Window, WindowHandle, base::Root, div, point, px, size,
};

use gpui_kit::EntityInputHandler;
use gpui_kit::component::input::MoveRight;

use super::{RichText, RichTextState};

/// What a frame showed: was the format toolbar drawn in it?
struct View {
    state: Entity<RichTextState>,
    bar_drawn: Rc<Cell<bool>>,
}

impl Render for View {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let s = self.state.read(cx);
        // The same test `RichText` uses to draw the bar.
        self.bar_drawn
            .set(s.focus_handle.is_focused(window) && s.format_bar().is_some());
        div()
            .size_full()
            // Room above the text for the toolbar, so it doesn't get pushed onto the text.
            .p(px(80.))
            .text_size(px(16.))
            .line_height(px(24.))
            .child(RichText::new(&self.state))
    }
}

struct Ed {
    cx: TestAppContext,
    window: WindowHandle<Root>,
    state: Entity<RichTextState>,
    bar_drawn: Rc<Cell<bool>>,
    /// The editor asked for a redraw since the last frame.
    dirty: Rc<Cell<bool>>,
    _watch: RefCell<Option<Subscription>>,
}

impl Ed {
    fn new(cx: &mut TestAppContext, text: &str) -> Self {
        cx.update(gpui_kit::init);
        let bar_drawn = Rc::new(Cell::new(false));
        let drawn = bar_drawn.clone();
        let (window, state) = cx.update(|cx| {
            let bounds = gpui_kit::Bounds {
                origin: Point::default(),
                size: size(px(600.), px(200.)),
            };
            let mut state = None;
            let (window, _) = gpui_kit::open_window(
                gpui_kit::WindowOptions {
                    window_bounds: Some(gpui_kit::WindowBounds::Windowed(bounds)),
                    ..Default::default()
                },
                cx,
                |window, cx| {
                    let s = cx.new(|cx| RichTextState::new(window, cx));
                    state = Some(s.clone());
                    cx.new(|_| View {
                        state: s,
                        bar_drawn: drawn,
                    })
                },
            )
            .expect("open test window");
            (window.downcast::<Root>().expect("root"), state.unwrap())
        });
        let dirty = Rc::new(Cell::new(false));
        let flag = dirty.clone();
        let watch = cx.update(|cx| cx.observe(&state, move |_, _| flag.set(true)));
        let mut ed = Self {
            cx: cx.clone(),
            window,
            state,
            bar_drawn,
            dirty,
            _watch: RefCell::new(Some(watch)),
        };
        // The front window, as in the app (focus events only fire in an active window).
        ed.cx
            .update_window(ed.window.into(), |_, window, _| window.activate_window())
            .unwrap();
        ed.cx.run_until_parked();
        let t = text.to_string();
        ed.with(|s, window, cx| {
            s.set_value(t, window, cx);
            s.focus(window, cx);
        });
        ed.force_frame();
        // Past "just opened" (where a click on a link follows it): a plain caret at the start.
        ed.with(|s, _, cx| s.move_to(0, cx));
        ed.force_frame();
        ed
    }

    fn with<R>(
        &mut self,
        f: impl FnOnce(&mut RichTextState, &mut Window, &mut Context<RichTextState>) -> R,
    ) -> R {
        let state = self.state.clone();
        self.cx
            .update_window(self.window.into(), |_, window, cx| {
                state.update(cx, |s, cx| f(s, window, cx))
            })
            .unwrap()
    }

    fn read<R>(&mut self, f: impl FnOnce(&RichTextState) -> R) -> R {
        let state = self.state.clone();
        self.cx.update(|cx| f(state.read(cx)))
    }

    fn force_frame(&mut self) {
        self.cx
            .update_window(self.window.into(), |_, window, cx| window.render_frame(cx))
            .unwrap();
        self.dirty.set(false);
    }

    /// The platform's next frame: drawn only if the editor asked for one.
    fn frame(&mut self) {
        self.cx.run_until_parked();
        if self.dirty.get() {
            self.force_frame();
        }
    }

    fn dispatch(&mut self, event: impl gpui_kit::InputEvent) {
        self.cx
            .update_window(self.window.into(), |_, window, cx| {
                window.dispatch_event(event.to_platform_input(), cx);
            })
            .unwrap();
        self.frame();
    }

    /// Middle of the glyph before display offset `d` (or after it, at 0), in window coords.
    fn at(&mut self, d: usize) -> Point<Pixels> {
        self.read(|s| {
            let lh = s.line_height();
            let p = s.position_of(d).expect("laid out");
            point(p.x + px(1.), p.y + lh / 2.)
        })
    }

    fn down(&mut self, at: Point<Pixels>, clicks: usize, modifiers: Modifiers) {
        self.dispatch(MouseDownEvent {
            button: MouseButton::Left,
            position: at,
            modifiers,
            click_count: clicks,
            first_mouse: false,
        });
    }

    fn drag_to(&mut self, at: Point<Pixels>) {
        self.dispatch(MouseMoveEvent {
            position: at,
            pressed_button: Some(MouseButton::Left),
            modifiers: Modifiers::default(),
        });
    }

    fn up(&mut self, at: Point<Pixels>, clicks: usize) {
        self.dispatch(MouseUpEvent {
            button: MouseButton::Left,
            position: at,
            modifiers: Modifiers::default(),
            click_count: clicks,
        });
    }

    /// Press at `from`, move through the points between in steps, release at `to`.
    fn drag(&mut self, from: Point<Pixels>, to: Point<Pixels>) {
        self.dispatch(MouseMoveEvent {
            position: from,
            pressed_button: None,
            modifiers: Modifiers::default(),
        });
        self.down(from, 1, Modifiers::default());
        for i in 1..=4 {
            let f = i as f32 / 4.;
            self.drag_to(point(
                from.x + (to.x - from.x) * f,
                from.y + (to.y - from.y) * f,
            ));
        }
        self.up(to, 1);
    }

    fn sel(&mut self) -> std::ops::Range<usize> {
        self.read(|s| s.sel.clone())
    }

    fn selecting(&mut self) -> bool {
        self.read(|s| s.selecting)
    }

    fn bar(&self) -> bool {
        self.bar_drawn.get()
    }

    fn caret_at(&mut self, d: usize) {
        self.with(|s, _, cx| s.move_to(d, cx));
        self.frame();
    }

    fn right(&mut self) {
        self.with(|s, window, cx| s.right(&MoveRight, window, cx));
        self.frame();
    }

    /// Typed text, as the platform delivers it.
    fn type_text(&mut self, text: &str) {
        for c in text.chars() {
            self.with(|s, window, cx| s.replace_text_in_range(None, &c.to_string(), window, cx));
        }
        self.frame();
    }

    fn value(&mut self) -> String {
        self.read(|s| s.value().to_string())
    }
}

const TEXT: &str = "hello brave new world";
// "brave" is display 6..11, "new" 12..15.

#[gpui_kit::test]
fn drag_shows_the_bar_on_release(cx: &mut TestAppContext) {
    let mut ed = Ed::new(cx, TEXT);
    let (a, b) = (ed.at(6), ed.at(11));
    ed.drag(a, b);
    assert_eq!(ed.sel(), 6..11);
    assert!(!ed.selecting());
    assert!(
        ed.bar(),
        "toolbar drawn right after release, with no further events"
    );
}

#[gpui_kit::test]
fn bar_waits_for_release(cx: &mut TestAppContext) {
    let mut ed = Ed::new(cx, TEXT);
    let (a, b) = (ed.at(6), ed.at(11));
    ed.down(a, 1, Modifiers::default());
    ed.drag_to(b);
    assert_eq!(ed.sel(), 6..11);
    assert!(!ed.bar(), "no toolbar while still dragging");
    ed.up(b, 1);
    assert!(ed.bar());
}

#[gpui_kit::test]
fn backwards_drag_shows_the_bar(cx: &mut TestAppContext) {
    let mut ed = Ed::new(cx, TEXT);
    let (a, b) = (ed.at(11), ed.at(6));
    ed.drag(a, b);
    assert_eq!(ed.sel(), 6..11);
    assert!(ed.bar());
}

#[gpui_kit::test]
fn release_past_the_last_move_selects_to_it(cx: &mut TestAppContext) {
    let mut ed = Ed::new(cx, TEXT);
    let (a, mid, end) = (ed.at(6), ed.at(9), ed.at(15));
    ed.down(a, 1, Modifiers::default());
    ed.drag_to(mid);
    // A quick flick: the release lands further than the last move reported.
    ed.up(end, 1);
    assert_eq!(ed.sel(), 6..15);
    assert!(ed.bar());
}

#[gpui_kit::test]
fn missed_release_ends_the_drag_on_the_next_move(cx: &mut TestAppContext) {
    let mut ed = Ed::new(cx, TEXT);
    let (a, b, far) = (ed.at(6), ed.at(11), ed.at(18));
    ed.down(a, 1, Modifiers::default());
    ed.drag_to(b);
    // Released outside the window: the next move arrives with no button down.
    ed.dispatch(MouseMoveEvent {
        position: far,
        pressed_button: None,
        modifiers: Modifiers::default(),
    });
    assert!(!ed.selecting());
    assert_eq!(
        ed.sel(),
        6..11,
        "a move after the release doesn't extend it"
    );
    assert!(ed.bar());
}

#[gpui_kit::test]
fn drag_back_to_start_shows_no_bar(cx: &mut TestAppContext) {
    let mut ed = Ed::new(cx, TEXT);
    let (a, b) = (ed.at(6), ed.at(11));
    ed.down(a, 1, Modifiers::default());
    ed.drag_to(b);
    ed.drag_to(a);
    ed.up(a, 1);
    assert!(ed.sel().is_empty());
    assert!(!ed.bar());
}

#[gpui_kit::test]
fn plain_click_places_the_caret_without_a_bar(cx: &mut TestAppContext) {
    let mut ed = Ed::new(cx, TEXT);
    let a = ed.at(6);
    ed.down(a, 1, Modifiers::default());
    ed.up(a, 1);
    assert_eq!(ed.sel(), 6..6);
    assert!(!ed.selecting());
    assert!(!ed.bar());
}

#[gpui_kit::test]
fn double_and_triple_click_show_the_bar(cx: &mut TestAppContext) {
    let mut ed = Ed::new(cx, TEXT);
    let a = ed.at(8);
    ed.down(a, 1, Modifiers::default());
    ed.up(a, 1);
    ed.down(a, 2, Modifiers::default());
    assert_eq!(ed.sel(), 6..11);
    ed.up(a, 2);
    assert!(ed.bar());
    ed.down(a, 3, Modifiers::default());
    ed.up(a, 3);
    assert_eq!(ed.sel(), 0..TEXT.len());
    assert!(ed.bar());
}

#[gpui_kit::test]
fn shift_click_extends_and_shows_the_bar(cx: &mut TestAppContext) {
    let mut ed = Ed::new(cx, TEXT);
    let (a, b) = (ed.at(6), ed.at(15));
    ed.down(a, 1, Modifiers::default());
    ed.up(a, 1);
    let shift = Modifiers {
        shift: true,
        ..Default::default()
    };
    ed.down(b, 1, shift);
    ed.up(b, 1);
    assert_eq!(ed.sel(), 6..15);
    assert!(ed.bar());
}

#[gpui_kit::test]
fn blur_mid_drag_ends_it(cx: &mut TestAppContext) {
    let mut ed = Ed::new(cx, TEXT);
    let (a, b) = (ed.at(6), ed.at(11));
    ed.down(a, 1, Modifiers::default());
    ed.drag_to(b);
    assert!(ed.selecting());
    ed.cx
        .update_window(ed.window.into(), |_, window, cx| window.blur(cx))
        .unwrap();
    // Blurring refreshes the window; focus listeners run with that frame.
    ed.force_frame();
    assert!(!ed.selecting());
}

#[gpui_kit::test]
fn drag_over_formatted_text_shows_its_marks(cx: &mut TestAppContext) {
    // Shown as "hello brave world", "brave" bold at 6..11.
    let mut ed = Ed::new(cx, "hello **brave** world");
    let (a, b) = (ed.at(6), ed.at(11));
    ed.drag(a, b);
    assert_eq!(ed.sel(), 6..11);
    assert!(ed.bar());
    let marks = ed.read(|s| s.format_bar().map(|(m, _)| m)).unwrap();
    assert!(marks.bold && !marks.italic);
}

#[gpui_kit::test]
fn drag_over_a_link_shows_the_bar(cx: &mut TestAppContext) {
    // Shown as "see the docs now", the link "the docs" at 4..12.
    let mut ed = Ed::new(cx, "see [the docs](https://example.com) now");
    let (a, b) = (ed.at(4), ed.at(12));
    ed.drag(a, b);
    assert_eq!(ed.sel(), 4..12);
    assert!(ed.bar());
    let marks = ed.read(|s| s.format_bar().map(|(m, _)| m)).unwrap();
    assert!(marks.link);
}

#[gpui_kit::test]
fn typing_at_the_end_of_bold_continues_it(cx: &mut TestAppContext) {
    let mut ed = Ed::new(cx, "**bold**");
    ed.caret_at(4);
    assert!(ed.read(|s| s.typing_marks().bold));
    ed.type_text("er");
    assert_eq!(ed.value(), "**bolder**");
}

#[gpui_kit::test]
fn right_at_the_end_of_bold_steps_out_of_it(cx: &mut TestAppContext) {
    let mut ed = Ed::new(cx, "**bold**");
    ed.caret_at(4);
    assert!(ed.read(|s| s.can_step_out()));
    ed.right();
    assert_eq!(ed.sel(), 4..4, "the caret stays put on screen");
    assert!(!ed.read(|s| s.typing_marks().bold));
    assert!(
        !ed.read(|s| s.can_step_out()),
        "a second → moves on (to the next block at the end)"
    );
    ed.type_text(" plain");
    assert_eq!(ed.value(), "**bold** plain");
    assert_eq!(ed.sel(), 10..10);
}

#[gpui_kit::test]
fn right_at_the_end_of_a_link_steps_out_of_it(cx: &mut TestAppContext) {
    // Shown as "see docs".
    let mut ed = Ed::new(cx, "see [docs](https://x.y)");
    ed.caret_at(8);
    ed.right();
    ed.type_text(" and more");
    assert_eq!(ed.value(), "see [docs](https://x.y) and more");
}

#[gpui_kit::test]
fn right_before_following_text_steps_out_then_moves(cx: &mut TestAppContext) {
    // Shown as "bold tail".
    let mut ed = Ed::new(cx, "**bold** tail");
    ed.caret_at(4);
    ed.right();
    assert_eq!(ed.sel(), 4..4);
    ed.type_text("x");
    assert_eq!(ed.value(), "**bold**x tail");
    ed.caret_at(4);
    ed.right();
    ed.right();
    assert_eq!(ed.sel(), 5..5, "already outside: → moves");
}

#[gpui_kit::test]
fn right_inside_a_format_just_moves(cx: &mut TestAppContext) {
    let mut ed = Ed::new(cx, "**bold**");
    ed.caret_at(2);
    assert!(!ed.read(|s| s.can_step_out()));
    ed.right();
    assert_eq!(ed.sel(), 3..3);
}

#[gpui_kit::test]
fn moving_away_after_stepping_out_cancels_it(cx: &mut TestAppContext) {
    let mut ed = Ed::new(cx, "**bold**");
    ed.caret_at(4);
    ed.right();
    ed.caret_at(2);
    ed.caret_at(4);
    ed.type_text("er");
    assert_eq!(ed.value(), "**bolder**");
}

#[gpui_kit::test]
fn right_steps_out_of_the_inner_format_only(cx: &mut TestAppContext) {
    // Shown as "a b c": italic throughout, "b" also bold.
    let mut ed = Ed::new(cx, "_a **b** c_");
    ed.caret_at(3);
    ed.right();
    let marks = ed.read(|s| s.typing_marks());
    assert!(marks.italic && !marks.bold);
    ed.type_text("x");
    assert_eq!(ed.value(), "_a **b**x c_");
}

#[gpui_kit::test]
fn turning_a_format_off_at_the_caret_types_without_it(cx: &mut TestAppContext) {
    // What ⌘B does with a caret in bold text.
    let mut ed = Ed::new(cx, "**bold**");
    ed.caret_at(2);
    ed.with(|s, _, cx| {
        let mut marks = s.typing_marks();
        assert!(marks.bold);
        marks.bold = false;
        s.set_typing_marks(marks, cx);
    });
    ed.type_text("xy");
    assert_eq!(ed.value(), "**bo**xy**ld**");
}

#[gpui_kit::test]
fn code_blocks_have_nothing_to_step_out_of(cx: &mut TestAppContext) {
    let mut ed = Ed::new(cx, "**x**");
    ed.with(|s, _, cx| s.set_plain(true, cx));
    ed.caret_at(4);
    assert!(!ed.read(|s| s.can_step_out()));
    ed.right();
    assert_eq!(ed.sel(), 5..5);
}
