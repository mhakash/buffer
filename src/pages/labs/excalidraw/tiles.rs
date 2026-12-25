//! What the canvas shows and what it asks to be rendered next, so panning and zooming never
//! reveal blank space:
//!
//! - a **base**: the whole drawing at a modest resolution, drawn under everything, so any part
//!   of it shows at once (soft when zoomed in) until sharp tiles land on top;
//! - **tiles**: [`TILE`]-pixel squares at the current zoom ("level"), the visible ones first,
//!   then a ring around the view so a pan finds them ready; kept while they're near, so
//!   panning back costs nothing;
//! - while the zoom moves, tiles of the old level are stretched and nothing new is asked for;
//!   once it rests for [`SETTLE`] the new level is rendered and the old one dropped.
//!
//! No GPUI here besides the image type: the view runs the [`Job`]s on background threads and
//! hands back the results with [`Tiles::done`].

use std::{
    collections::{HashMap, HashSet},
    sync::Arc,
    time::{Duration, Instant},
};

use gpui_kit::RenderImage;

use crate::excalidraw::{Drawing, Rect, Rendered};

/// Side of a tile, in device pixels.
pub const TILE: u32 = 512;
/// Tiles around the view rendered ahead of a pan.
const RING: i64 = 1;
/// Longest side of the base, in device pixels.
const BASE_SIDE: f64 = 2048.;
/// How long the zoom must rest before tiles at it are rendered.
pub const SETTLE: Duration = Duration::from_millis(120);
/// Tiles kept beyond what the view and its ring need.
const SPARE: usize = 48;

/// A tile: its level (the scale's bits) and position in tiles at that level.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Key {
    level: u64,
    i: i64,
    j: i64,
}

/// A render to run: scene `origin` at the top-left, `scale` device px per scene unit.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Job {
    /// `None`: the base.
    pub key: Option<Key>,
    pub origin: (f64, f64),
    pub scale: f64,
    pub size: (u32, u32),
    pub generation: u64,
}

impl Job {
    pub fn run(&self, drawing: &Drawing) -> Option<Rendered> {
        drawing.render(self.origin, self.scale, self.size)
    }
}

/// The part of the scene in view, and the device scale it's seen at.
#[derive(Clone, Copy, Debug)]
pub struct View {
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
    pub scale: f64,
}

#[derive(Default)]
pub struct Tiles {
    generation: u64,
    /// The scale tiles are made at; `None` until the first plan.
    level: Option<f64>,
    /// When the zoom first differed from `level` (it's moving).
    moved: Option<Instant>,
    base: Option<Rendered>,
    tiles: HashMap<Key, Rendered>,
    /// The previous drawing's images, shown until the new one covers the view.
    old: Vec<Rendered>,
    pending: HashSet<Option<Key>>,
    /// Images no longer shown, for the window to free.
    pub stale: Vec<Arc<RenderImage>>,
}

/// How many renders run at once.
fn parallel() -> usize {
    std::thread::available_parallelism()
        .map(|n| n.get().saturating_sub(1))
        .unwrap_or(2)
        .clamp(1, 6)
}

impl Tiles {
    /// A new drawing: everything is redrawn. With `keep`, the current images stay visible
    /// beneath until the new ones cover the view (a reload or a theme change), else they go.
    pub fn reset(&mut self, keep: bool) {
        self.generation += 1;
        self.pending.clear();
        self.level = None;
        self.moved = None;
        let current = self
            .base
            .take()
            .into_iter()
            .chain(self.tiles.drain().map(|(_, r)| r));
        if keep {
            self.old.extend(current);
        } else {
            self.stale.extend(current.map(|r| r.image));
            self.stale.extend(self.old.drain(..).map(|r| r.image));
        }
    }

    fn range(view: View, level: f64, ring: i64) -> (Range2, (f64, f64)) {
        let t = TILE as f64;
        let i0 = (view.x * level / t).floor() as i64 - ring;
        let j0 = (view.y * level / t).floor() as i64 - ring;
        let i1 = ((view.x + view.w) * level / t).floor() as i64 + ring;
        let j1 = ((view.y + view.h) * level / t).floor() as i64 + ring;
        let center = (
            (view.x + view.w / 2.) * level / t,
            (view.y + view.h / 2.) * level / t,
        );
        ((i0, j0, i1, j1), center)
    }

    fn key(level: f64, i: i64, j: i64) -> Key {
        Key {
            level: level.to_bits(),
            i,
            j,
        }
    }

    /// Renders to start for `view` of `content` (none when enough are running), and when to
    /// look again if the zoom is still settling.
    pub fn plan(
        &mut self,
        view: View,
        content: Rect,
        now: Instant,
    ) -> (Vec<Job>, Option<Duration>) {
        let mut wake = None;
        // Follow the zoom once it rests.
        match self.level {
            None => self.level = Some(view.scale),
            Some(level) if ((level - view.scale) / view.scale).abs() < 1e-3 => self.moved = None,
            Some(_) => {
                let since = *self.moved.get_or_insert(now);
                let waited = now.saturating_duration_since(since);
                if waited >= SETTLE {
                    self.level = Some(view.scale);
                    self.moved = None;
                } else {
                    wake = Some(SETTLE - waited);
                }
            }
        }
        let level = self.level.unwrap_or(view.scale);
        let settled = self.moved.is_none();
        let mut jobs = Vec::new();
        let room = parallel().saturating_sub(self.pending.len());

        if self.base.is_none() && !self.pending.contains(&None) && content.w > 0. && content.h > 0.
        {
            let scale = (BASE_SIDE / content.w.max(content.h)).min(2.);
            jobs.push(Job {
                key: None,
                origin: (content.x, content.y),
                scale,
                size: (
                    (content.w * scale).ceil() as u32,
                    (content.h * scale).ceil() as u32,
                ),
                generation: self.generation,
            });
        }

        let ((i0, j0, i1, j1), center) = Self::range(view, level, RING);
        let ((v0, w0, v1, w1), _) = Self::range(view, level, 0);
        if settled {
            // Only where the drawing is.
            let ((c0, d0, c1, d1), _) = Self::range(
                View {
                    x: content.x,
                    y: content.y,
                    w: content.w,
                    h: content.h,
                    scale: level,
                },
                level,
                0,
            );
            let mut wanted: Vec<(bool, f64, Key)> = Vec::new();
            for j in j0.max(d0)..=j1.min(d1) {
                for i in i0.max(c0)..=i1.min(c1) {
                    let key = Self::key(level, i, j);
                    if self.tiles.contains_key(&key) || self.pending.contains(&Some(key)) {
                        continue;
                    }
                    let visible = (v0..=v1).contains(&i) && (w0..=w1).contains(&j);
                    let d =
                        (i as f64 + 0.5 - center.0).powi(2) + (j as f64 + 0.5 - center.1).powi(2);
                    wanted.push((!visible, d, key));
                }
            }
            wanted.sort_by(|a, b| a.0.cmp(&b.0).then(a.1.total_cmp(&b.1)));
            let t = TILE as f64;
            for (_, _, key) in wanted {
                if jobs.len() >= room {
                    break;
                }
                jobs.push(Job {
                    key: Some(key),
                    origin: (key.i as f64 * t / level, key.j as f64 * t / level),
                    scale: level,
                    // One pixel over, so neighbors overlap and no seam shows.
                    size: (TILE + 1, TILE + 1),
                    generation: self.generation,
                });
            }
        }
        jobs.truncate(room.max(usize::from(self.base.is_none())));
        for job in &jobs {
            self.pending.insert(job.key);
        }

        self.evict(view, level, settled, (i0, j0, i1, j1));
        (jobs, wake)
    }

    /// Drops what's no longer needed: other levels and the old drawing once the view is
    /// covered at this one, and the farthest tiles past the budget.
    fn evict(&mut self, view: View, level: f64, settled: bool, ring: Range2) {
        let ((v0, w0, v1, w1), center) = Self::range(view, level, 0);
        let lbits = level.to_bits();
        let covered = settled
            && self.base.is_some()
            && (w0..=w1).all(|j| {
                (v0..=v1).all(|i| {
                    let key = Self::key(level, i, j);
                    self.tiles.contains_key(&key) || !self.tile_has_content(key)
                })
            });
        if covered {
            self.stale.extend(self.old.drain(..).map(|r| r.image));
            let others: Vec<Key> = self
                .tiles
                .keys()
                .filter(|k| k.level != lbits)
                .copied()
                .collect();
            for k in others {
                if let Some(r) = self.tiles.remove(&k) {
                    self.stale.push(r.image);
                }
            }
        }
        let (i0, j0, i1, j1) = ring;
        let budget = ((i1 - i0 + 1) * (j1 - j0 + 1)) as usize + SPARE;
        if self.tiles.len() > budget {
            let mut far: Vec<(f64, Key)> = self
                .tiles
                .keys()
                .filter(|k| k.level == lbits)
                .map(|k| {
                    let d = (k.i as f64 + 0.5 - center.0).powi(2)
                        + (k.j as f64 + 0.5 - center.1).powi(2);
                    (d, *k)
                })
                .collect();
            far.sort_by(|a, b| b.0.total_cmp(&a.0));
            let extra = self.tiles.len() - budget;
            for (_, k) in far.into_iter().take(extra) {
                if let Some(r) = self.tiles.remove(&k) {
                    self.stale.push(r.image);
                }
            }
        }
    }

    /// Tiles outside the base's area are blank: never wait on them. (Planning skips them too.)
    fn tile_has_content(&self, key: Key) -> bool {
        let Some(base) = &self.base else {
            return true;
        };
        let level = f64::from_bits(key.level);
        let t = TILE as f64;
        let (x, y) = (key.i as f64 * t / level, key.j as f64 * t / level);
        let (w, h) = (t / level, t / level);
        let (bx, by) = base.origin;
        let (bw, bh) = (
            base.size.0 as f64 / base.scale,
            base.size.1 as f64 / base.scale,
        );
        x < bx + bw && x + w > bx && y < by + bh && y + h > by
    }

    /// A render finished (`None`: it failed).
    pub fn done(&mut self, job: Job, rendered: Option<Rendered>) {
        if job.generation != self.generation {
            self.stale.extend(rendered.map(|r| r.image));
            return;
        }
        self.pending.remove(&job.key);
        let Some(rendered) = rendered else {
            return;
        };
        let replaced = match job.key {
            None => self.base.replace(rendered),
            Some(key) => self.tiles.insert(key, rendered),
        };
        self.stale.extend(replaced.map(|r| r.image));
    }

    /// Images to paint, bottom first: the old drawing, the base, tiles of other levels, tiles
    /// of the current one.
    pub fn layers(&self) -> Vec<&Rendered> {
        let lbits = self.level.map(f64::to_bits);
        let mut out: Vec<&Rendered> = self.old.iter().collect();
        out.extend(self.base.iter());
        out.extend(
            self.tiles
                .iter()
                .filter(|(k, _)| Some(k.level) != lbits)
                .map(|(_, r)| r),
        );
        out.extend(
            self.tiles
                .iter()
                .filter(|(k, _)| Some(k.level) == lbits)
                .map(|(_, r)| r),
        );
        out
    }

    #[cfg(test)]
    fn busy(&self) -> bool {
        !self.pending.is_empty()
    }
}

/// Tile ranges, inclusive: `(i0, j0, i1, j1)`.
type Range2 = (i64, i64, i64, i64);

#[cfg(test)]
mod tests {
    use super::*;
    use crate::excalidraw;

    fn drawing() -> Drawing {
        let file = excalidraw::parse(
            br#"{"elements":[{"type":"rectangle","x":0,"y":0,"width":4000,"height":3000}]}"#,
        )
        .unwrap();
        Drawing::new(&file, false).unwrap()
    }

    /// Runs every job planned, until nothing more is asked for.
    fn settle(t: &mut Tiles, d: &Drawing, view: View, now: Instant) -> usize {
        let mut ran = 0;
        loop {
            let (jobs, _) = t.plan(view, d.content, now);
            if jobs.is_empty() {
                return ran;
            }
            for job in jobs {
                let r = job.run(d);
                t.done(job, r);
                ran += 1;
            }
        }
    }

    fn view(x: f64, y: f64, scale: f64) -> View {
        View {
            x,
            y,
            w: 800. / scale * 2.,
            h: 600. / scale * 2.,
            scale,
        }
    }

    #[test]
    fn base_first_then_visible_tiles_then_the_ring() {
        let d = drawing();
        let mut t = Tiles::default();
        let now = Instant::now();
        let v = view(1000., 1000., 4.);
        let (jobs, _) = t.plan(v, d.content, now);
        assert_eq!(jobs[0].key, None, "the base comes first");
        assert!(jobs.len() <= parallel().max(1));
        for job in jobs {
            let r = job.run(&d);
            t.done(job, r);
        }
        settle(&mut t, &d, v, now);
        // 1600×1200 device px at 512: 4×3 visible (+1 when unaligned), plus a ring.
        let current = t.tiles.len();
        assert!(current >= 12 && current <= 7 * 6, "{current}");
        assert!(t.base.is_some() && !t.busy());
        // A small pan is already covered: only the ring moves ahead of it.
        let panned = view(1000. + 100. / 4., 1000., 4.);
        let ((v0, w0, v1, w1), _) = Tiles::range(panned, 4., 0);
        let (jobs, _) = t.plan(panned, d.content, now);
        assert!(!jobs.is_empty());
        for job in jobs {
            let k = job.key.unwrap();
            assert!(
                !((v0..=v1).contains(&k.i) && (w0..=w1).contains(&k.j)),
                "{k:?}"
            );
        }
    }

    #[test]
    fn zoom_waits_to_settle_and_then_replaces_the_level() {
        let d = drawing();
        let mut t = Tiles::default();
        let now = Instant::now();
        settle(&mut t, &d, view(1000., 1000., 2.), now);
        let before = t.tiles.len();
        // Zooming: nothing asked for yet, the old tiles stay.
        let (jobs, wake) = t.plan(view(1000., 1000., 3.), d.content, now);
        assert!(jobs.is_empty() && wake.is_some());
        assert_eq!(t.tiles.len(), before);
        // Rested: the new level is rendered; the old one goes once the view is covered.
        let later = now + SETTLE;
        settle(&mut t, &d, view(1000., 1000., 3.), later);
        let level = 3f64.to_bits();
        assert!(t.tiles.keys().all(|k| k.level == level));
        assert!(!t.stale.is_empty());
    }

    #[test]
    fn a_new_drawing_keeps_the_old_one_until_covered() {
        let d = drawing();
        let mut t = Tiles::default();
        let now = Instant::now();
        let v = view(0., 0., 1.);
        settle(&mut t, &d, v, now);
        t.reset(true);
        assert!(!t.old.is_empty() && t.tiles.is_empty());
        // Results of the old generation are thrown away.
        let stale_job = Job {
            key: None,
            origin: (0., 0.),
            scale: 1.,
            size: (4, 4),
            generation: 0,
        };
        t.done(stale_job, stale_job.run(&d));
        assert!(t.base.is_none());
        settle(&mut t, &d, v, now);
        assert!(t.old.is_empty());
        t.reset(false);
        assert!(t.old.is_empty() && t.base.is_none());
    }

    #[test]
    fn tiles_stay_within_budget() {
        let d = drawing();
        let mut t = Tiles::default();
        let now = Instant::now();
        for step in 0..30 {
            settle(
                &mut t,
                &d,
                view(step as f64 * 120., step as f64 * 80., 4.),
                now,
            );
        }
        let ((i0, j0, i1, j1), _) = Tiles::range(view(0., 0., 4.), 4., RING);
        let budget = ((i1 - i0 + 1) * (j1 - j0 + 1)) as usize + SPARE;
        assert!(t.tiles.len() <= budget + parallel());
    }
}
