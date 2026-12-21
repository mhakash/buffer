//! A running presentation: the deck, where it is (slide and build step), and what the presenter
//! has switched on (overview, console, laser, pen, a blanked screen). One `Show` drives every
//! window showing it; views observe it and send it keys ([`Show::key`]).

use std::{
    collections::HashMap,
    time::{Duration, Instant},
};

use gpui_kit::{App, Context, Entity, EventEmitter, Keystroke, Subscription, Task};

use super::{
    Deck, Slide, parse,
    theme::{self, Colors, SlideTheme},
};
use crate::{
    notes::{NoteId, NoteStore, split, title_of},
    prefs,
};

/// A stroke of the pen, in slide coordinates (0–1 across and down).
pub type Stroke = Vec<(f32, f32)>;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Blank {
    Black,
    White,
}

pub enum ShowEvent {
    Close,
    /// Toggle full screen for the window the key came from.
    Fullscreen,
    /// Open (or close) the audience window.
    Audience,
}

pub struct Show {
    note: NoteId,
    store: Entity<NoteStore>,
    text: String,
    /// The note's title.
    pub title: String,
    pub deck: Deck,
    pub index: usize,
    pub step: usize,
    /// The last move's direction (-1, 1) and a counter keying slide transitions.
    pub dir: f32,
    pub generation: u64,
    /// A theme picked while presenting; else the note's, else the Settings default.
    pub chosen: Option<SlideTheme>,
    pub overview: bool,
    /// Speaker console instead of the slide (main window).
    pub console: bool,
    pub help: bool,
    pub blank: Option<Blank>,
    pub laser: bool,
    pub pen: bool,
    /// The pointer over the slide (laser), in slide coordinates.
    pub pointer: Option<(f32, f32)>,
    pub ink: HashMap<usize, Vec<Stroke>>,
    /// Text scale per slide, below 1 for slides shrunk to fit.
    pub fits: HashMap<usize, f32>,
    pub started: Instant,
    /// Digits typed to jump to a slide (Enter goes).
    pub goto: String,
    /// An audience window is open on another display.
    pub audience: bool,
    _store: Subscription,
    _clock: Option<Task<()>>,
}

impl EventEmitter<ShowEvent> for Show {}

impl Show {
    pub fn new(note: NoteId, store: Entity<NoteStore>, cx: &mut Context<Self>) -> Self {
        let observe = cx.observe(&store, |this: &mut Self, _, cx| this.reload(cx));
        let mut this = Self {
            note,
            store,
            text: String::new(),
            title: String::new(),
            deck: Deck::default(),
            index: 0,
            step: 0,
            dir: 1.,
            generation: 0,
            chosen: None,
            overview: false,
            console: false,
            help: false,
            blank: None,
            laser: false,
            pen: false,
            pointer: None,
            ink: HashMap::new(),
            fits: HashMap::new(),
            started: Instant::now(),
            goto: String::new(),
            audience: false,
            _store: observe,
            _clock: None,
        };
        this.reload(cx);
        this.index = this.first_shown();
        // The console's clocks tick once a second.
        this._clock = Some(cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(Duration::from_secs(1)).await;
                let Ok(()) = this.update(cx, |s, cx| {
                    if s.console || s.audience {
                        cx.notify();
                    }
                }) else {
                    return;
                };
            }
        }));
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
        self.deck = deck_of(store, self.note, text);
        self.title = title_of(text);
        self.text = text.to_string();
        self.index = self.index.min(self.deck.slides.len() - 1);
        self.step = self.step.min(self.slide().steps);
        self.fits.clear();
        cx.notify();
    }

    pub fn slide(&self) -> &Slide {
        &self.deck.slides[self.index]
    }

    pub fn count(&self) -> usize {
        self.deck.slides.len()
    }

    /// The deck's look: picked while presenting, else the note's, else the Settings default.
    pub fn deck_theme(&self, cx: &App) -> SlideTheme {
        self.chosen.unwrap_or_else(|| deck_theme(&self.deck, cx))
    }

    /// Slide `ix`'s colors: its own theme and background over the deck's.
    pub fn colors(&self, ix: usize, cx: &App) -> Colors {
        slide_colors(&self.deck, ix, self.deck_theme(cx), cx)
    }

    fn first_shown(&self) -> usize {
        (0..self.count())
            .find(|ix| !self.deck.slides[*ix].hidden)
            .unwrap_or(0)
    }

    /// The next slide shown while presenting (hidden ones skipped).
    pub fn next_index(&self, from: usize) -> Option<usize> {
        (from + 1..self.count()).find(|ix| !self.deck.slides[*ix].hidden)
    }

    pub fn prev_index(&self, from: usize) -> Option<usize> {
        (0..from).rev().find(|ix| !self.deck.slides[*ix].hidden)
    }

    /// What comes next: (slide, step), or none at the end.
    pub fn upcoming(&self) -> Option<(usize, usize)> {
        if self.step < self.slide().steps {
            return Some((self.index, self.step + 1));
        }
        self.next_index(self.index).map(|ix| (ix, 0))
    }

    /// Shows slide `index` at `step`.
    pub fn go(&mut self, index: usize, step: usize, cx: &mut Context<Self>) {
        let index = index.min(self.count() - 1);
        let step = step.min(self.deck.slides[index].steps);
        self.blank = None;
        if index != self.index {
            self.dir = if index > self.index { 1. } else { -1. };
            self.generation += 1;
        } else if step != self.step {
            self.dir = if step > self.step { 1. } else { -1. };
        }
        self.index = index;
        self.step = step;
        cx.notify();
    }

    /// Next build step, else the next slide.
    pub fn next(&mut self, cx: &mut Context<Self>) {
        match self.upcoming() {
            Some((ix, step)) => self.go(ix, step, cx),
            None => self.blank_off(cx),
        }
    }

    /// Previous build step, else the previous slide fully built.
    pub fn prev(&mut self, cx: &mut Context<Self>) {
        if self.step > 0 {
            self.go(self.index, self.step - 1, cx);
        } else if let Some(ix) = self.prev_index(self.index) {
            let steps = self.deck.slides[ix].steps;
            self.go(ix, steps, cx);
        }
    }

    /// Whole slides, skipping builds.
    pub fn skip(&mut self, by: isize, cx: &mut Context<Self>) {
        let target = if by > 0 {
            self.next_index(self.index)
        } else {
            self.prev_index(self.index)
        };
        if let Some(ix) = target {
            self.go(ix, 0, cx);
        }
    }

    fn blank_off(&mut self, cx: &mut Context<Self>) {
        self.blank = None;
        cx.notify();
    }

    /// Picks `theme` for this presentation; a deck without its own theme also makes it the
    /// default for every deck.
    pub fn choose(&mut self, theme: SlideTheme, cx: &mut Context<Self>) {
        self.chosen = Some(theme);
        self.fits.clear();
        if self.deck.settings.theme.is_none() {
            let id = (theme != theme::APP).then(|| theme.id.to_string());
            prefs::update(cx, |p| p.slide_theme = id);
        }
        cx.notify();
    }

    pub fn set_fit(&mut self, ix: usize, fit: f32, cx: &mut Context<Self>) {
        if self.fits.get(&ix).copied().unwrap_or(1.) > fit {
            self.fits.insert(ix, fit);
            cx.notify();
        }
    }

    pub fn point(&mut self, at: Option<(f32, f32)>, cx: &mut Context<Self>) {
        if self.pointer != at {
            self.pointer = at;
            if self.laser || self.pen {
                cx.notify();
            }
        }
    }

    pub fn start_stroke(&mut self, at: (f32, f32), cx: &mut Context<Self>) {
        self.ink.entry(self.index).or_default().push(vec![at]);
        cx.notify();
    }

    pub fn extend_stroke(&mut self, at: (f32, f32), cx: &mut Context<Self>) {
        if let Some(stroke) = self.ink.get_mut(&self.index).and_then(|s| s.last_mut()) {
            stroke.push(at);
            cx.notify();
        }
    }

    pub fn elapsed(&self) -> Duration {
        self.started.elapsed()
    }

    pub fn restart_clock(&mut self, cx: &mut Context<Self>) {
        self.started = Instant::now();
        cx.notify();
    }

    /// Handles a key; `cols` = the overview's columns. False: not a presentation key.
    pub fn key(&mut self, key: &str, shift: bool, cols: usize, cx: &mut Context<Self>) -> bool {
        // Typing a number, then Enter, jumps to that slide.
        if key.len() == 1 && key.as_bytes()[0].is_ascii_digit() && !self.overview {
            self.goto.push_str(key);
            cx.notify();
            return true;
        }
        if !self.goto.is_empty() {
            match key {
                "enter" => {
                    let n: usize = self.goto.parse().unwrap_or(1);
                    self.goto.clear();
                    self.go(n.max(1) - 1, 0, cx);
                    return true;
                }
                "backspace" => {
                    self.goto.pop();
                    cx.notify();
                    return true;
                }
                "escape" => {
                    self.goto.clear();
                    cx.notify();
                    return true;
                }
                _ => self.goto.clear(),
            }
        }
        if self.help && key != "?" && key != "/" {
            self.help = false;
            cx.notify();
            if key == "escape" {
                return true;
            }
        }
        if self.overview {
            let cols = cols as isize;
            let last = self.count() - 1;
            let at = |by: isize, s: &Self| s.index.saturating_add_signed(by).min(last);
            match key {
                "escape" | "o" | "enter" | "space" => self.overview = false,
                "left" => self.go(at(-1, self), 0, cx),
                "right" => self.go(at(1, self), 0, cx),
                "up" => self.go(at(-cols, self), 0, cx),
                "down" => self.go(at(cols, self), 0, cx),
                "home" => self.go(0, 0, cx),
                "end" => self.go(last, 0, cx),
                _ => return false,
            }
            cx.notify();
            return true;
        }
        match key {
            "right" | "down" | "pagedown" | "n" | "enter" if shift => self.skip(1, cx),
            "left" | "up" | "pageup" | "p" if shift => self.skip(-1, cx),
            "right" | "down" | "pagedown" | "n" | "enter" => self.next(cx),
            "space" if shift => self.prev(cx),
            "space" => self.next(cx),
            "left" | "up" | "pageup" | "p" | "backspace" => self.prev(cx),
            "home" => {
                let first = self.first_shown();
                self.go(first, 0, cx)
            }
            "end" => {
                let last = (0..self.count())
                    .rev()
                    .find(|ix| !self.deck.slides[*ix].hidden)
                    .unwrap_or(0);
                self.go(last, 0, cx)
            }
            "o" | "g" => self.overview = true,
            "s" => self.console = !self.console,
            "t" => {
                let next = self.deck_theme(cx).next();
                self.choose(next, cx);
            }
            "b" | "." => {
                self.blank = (self.blank != Some(Blank::Black)).then_some(Blank::Black);
            }
            "w" | "," => {
                self.blank = (self.blank != Some(Blank::White)).then_some(Blank::White);
            }
            "l" => {
                self.laser = !self.laser;
                self.pen = false;
            }
            "d" => {
                self.pen = !self.pen;
                self.laser = false;
            }
            "c" | "e" => {
                self.ink.remove(&self.index);
            }
            "?" | "/" | "h" => self.help = !self.help,
            "f" => cx.emit(ShowEvent::Fullscreen),
            "a" => cx.emit(ShowEvent::Audience),
            "r" => self.started = Instant::now(),
            "escape" if self.pen || self.laser => {
                self.pen = false;
                self.laser = false;
            }
            "escape" if self.blank.is_some() => self.blank = None,
            "escape" => cx.emit(ShowEvent::Close),
            _ => return false,
        }
        cx.notify();
        true
    }
}

/// A key's name for [`Show::key`]: the character typed for printable keys (`?`, `+`, digits,
/// letters lowercased), else the key (`right`, `space`, `escape`, …).
pub fn key_name(k: &Keystroke) -> String {
    match k.key_char.as_deref() {
        Some(c) if c.chars().count() == 1 && !c.trim().is_empty() && k.key.chars().count() == 1 => {
            c.to_lowercase()
        }
        _ => k.key.clone(),
    }
}

/// Note `note`'s deck from its text (`text`) and properties.
pub fn deck_of(store: &NoteStore, note: NoteId, text: &str) -> Deck {
    let props: Vec<(String, String)> = store
        .note(note)
        .map(|n| {
            n.props
                .iter()
                .map(|p| (p.name.clone(), p.value.clone()))
                .collect()
        })
        .unwrap_or_default();
    parse(
        &title_of(text),
        split(text).content,
        props.iter().map(|(k, v)| (k.as_str(), v.as_str())),
    )
}

/// The look a deck shows in when not presenting: its own theme, else the Settings default.
pub fn deck_theme(deck: &Deck, cx: &App) -> SlideTheme {
    deck.settings
        .theme
        .as_deref()
        .and_then(SlideTheme::find)
        .unwrap_or_else(|| SlideTheme::default(cx))
}

/// Slide `ix`'s colors: its own theme and background over the deck's `theme`.
pub fn slide_colors(deck: &Deck, ix: usize, theme: SlideTheme, cx: &App) -> Colors {
    let slide = &deck.slides[ix];
    let theme = slide
        .theme
        .as_deref()
        .and_then(SlideTheme::find)
        .unwrap_or(theme);
    let mut colors = theme.colors(cx);
    if let Some(bg) = slide.background.as_deref().and_then(theme::parse_color) {
        colors = colors.on(bg);
    }
    if slide
        .image
        .as_ref()
        .is_some_and(|i| i.dim && i.side == super::Side::Full)
    {
        colors = colors.on(gpui_kit::black());
        colors.bg = colors.bg.opacity(0.);
    }
    colors
}
