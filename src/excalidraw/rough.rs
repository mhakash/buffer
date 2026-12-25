//! The hand-drawn look: a port of the parts of rough.js (the library Excalidraw draws with) that
//! Excalidraw uses: sketchy lines, ellipses, curves through points and paths, drawn twice with
//! small offsets, all from the element's seed so a drawing looks the same every time.

use std::f64::consts::PI;
use std::fmt::Write;

pub type P = [f64; 2];

/// One drawing command, as in an SVG path.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Op {
    Move(P),
    Line(P),
    Cubic(P, P, P),
}

/// A segment of a clean outline (what [`Rough::path`] roughens).
#[derive(Clone, Copy, Debug)]
pub enum Seg {
    Line(P, P),
    Cubic(P, P, P, P),
}

/// rough.js's seeded generator (a Park–Miller LCG), so shapes match their seed.
struct Rng(i32);

impl Rng {
    fn new(seed: i64) -> Self {
        // Excalidraw seeds are below 2^31; a zero seed would stay zero.
        let seed = (seed.rem_euclid(i32::MAX as i64)) as i32;
        Self(if seed == 0 { 1 } else { seed })
    }

    fn next(&mut self) -> f64 {
        self.0 = self.0.wrapping_mul(48271);
        ((i32::MAX & self.0) as f64) / 2f64.powi(31)
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Options {
    pub roughness: f64,
    pub bowing: f64,
    pub max_offset: f64,
    pub curve_fitting: f64,
    pub curve_tightness: f64,
    pub curve_step_count: f64,
    pub disable_multi_stroke: bool,
    pub preserve_vertices: bool,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            roughness: 1.,
            bowing: 1.,
            max_offset: 2.,
            curve_fitting: 0.95,
            curve_tightness: 0.,
            curve_step_count: 9.,
            disable_multi_stroke: false,
            preserve_vertices: false,
        }
    }
}

pub struct Rough {
    rng: Rng,
    pub o: Options,
}

impl Rough {
    pub fn new(seed: i64, o: Options) -> Self {
        Self {
            rng: Rng::new(seed),
            o,
        }
    }

    fn multi(&self) -> bool {
        !self.o.disable_multi_stroke && self.o.roughness > 0.
    }

    fn offset(&mut self, min: f64, max: f64, gain: f64) -> f64 {
        self.o.roughness * gain * (self.rng.next() * (max - min) + min)
    }

    fn offset_opt(&mut self, x: f64, gain: f64) -> f64 {
        self.offset(-x, x, gain)
    }

    /// A straight line, drawn twice unless multi-stroke is off.
    pub fn line(&mut self, a: P, b: P) -> Vec<Op> {
        let mut ops = self.line_once(a, b, true, false);
        if self.multi() {
            ops.extend(self.line_once(a, b, true, true));
        }
        ops
    }

    fn line_once(&mut self, [x1, y1]: P, [x2, y2]: P, mv: bool, overlay: bool) -> Vec<Op> {
        let length_sq = (x1 - x2).powi(2) + (y1 - y2).powi(2);
        let length = length_sq.sqrt();
        let gain = if length < 200. {
            1.
        } else if length > 500. {
            0.4
        } else {
            -0.0016668 * length + 1.233334
        };
        let mut offset = self.o.max_offset;
        if offset * offset * 100. > length_sq {
            offset = length / 10.;
        }
        let half = offset / 2.;
        let diverge = 0.2 + self.rng.next() * 0.2;
        let mid_x = self.o.bowing * self.o.max_offset * (y2 - y1) / 200.;
        let mid_y = self.o.bowing * self.o.max_offset * (x1 - x2) / 200.;
        let mid_x = self.offset_opt(mid_x, gain);
        let mid_y = self.offset_opt(mid_y, gain);
        let keep = self.o.preserve_vertices;
        let amount = if overlay { half } else { offset };
        let r = |this: &mut Self| this.offset_opt(amount, gain);
        let mut ops = Vec::with_capacity(2);
        if mv {
            let (dx, dy) = if keep { (0., 0.) } else { (r(self), r(self)) };
            ops.push(Op::Move([x1 + dx, y1 + dy]));
        }
        let c1 = [
            mid_x + x1 + (x2 - x1) * diverge + r(self),
            mid_y + y1 + (y2 - y1) * diverge + r(self),
        ];
        let c2 = [
            mid_x + x1 + 2. * (x2 - x1) * diverge + r(self),
            mid_y + y1 + 2. * (y2 - y1) * diverge + r(self),
        ];
        let (dx, dy) = if keep { (0., 0.) } else { (r(self), r(self)) };
        ops.push(Op::Cubic(c1, c2, [x2 + dx, y2 + dy]));
        ops
    }

    /// Straight segments through `points`, closed back to the first when `close`.
    pub fn linear_path(&mut self, points: &[P], close: bool) -> Vec<Op> {
        let mut ops = Vec::new();
        if points.len() < 2 {
            return ops;
        }
        for pair in points.windows(2) {
            ops.extend(self.line(pair[0], pair[1]));
        }
        if close && points.len() > 2 {
            ops.extend(self.line(points[points.len() - 1], points[0]));
        }
        ops
    }

    /// An ellipse centred at `c` with the given width and height.
    pub fn ellipse(&mut self, c: P, width: f64, height: f64) -> Vec<Op> {
        let (w, h) = (width.abs(), height.abs());
        let psq = (PI * 2. * (((w / 2.).powi(2) + (h / 2.).powi(2)) / 2.).sqrt()).sqrt();
        let steps = self
            .o
            .curve_step_count
            .max((self.o.curve_step_count / 200f64.sqrt()) * psq)
            .ceil();
        let increment = PI * 2. / steps;
        let fit = 1. - self.o.curve_fitting;
        let rx = w / 2. + self.offset_opt(w / 2. * fit, 1.);
        let ry = h / 2. + self.offset_opt(h / 2. * fit, 1.);
        let inner = self.offset(0.4, 1., 1.);
        let overlap = increment * self.offset(0.1, inner, 1.);
        let all = self.ellipse_points(increment, c, rx, ry, 1., overlap);
        let mut ops = self.curve_ops(&all);
        if self.multi() {
            let all = self.ellipse_points(increment, c, rx, ry, 1.5, 0.);
            ops.extend(self.curve_ops(&all));
        }
        ops
    }

    fn ellipse_points(
        &mut self,
        inc: f64,
        [cx, cy]: P,
        rx: f64,
        ry: f64,
        off: f64,
        overlap: f64,
    ) -> Vec<P> {
        let mut all = Vec::new();
        if self.o.roughness == 0. {
            let inc = inc / 4.;
            all.push([cx + rx * (-inc).cos(), cy + ry * (-inc).sin()]);
            let mut angle = 0.;
            while angle <= PI * 2. {
                all.push([cx + rx * angle.cos(), cy + ry * angle.sin()]);
                angle += inc;
            }
            all.push([cx + rx, cy]);
            all.push([cx + rx * inc.cos(), cy + ry * inc.sin()]);
            return all;
        }
        let rad = self.offset_opt(0.5, 1.) - PI / 2.;
        let o = |this: &mut Self| this.offset_opt(off, 1.);
        all.push([
            o(self) + cx + 0.9 * rx * (rad - inc).cos(),
            o(self) + cy + 0.9 * ry * (rad - inc).sin(),
        ]);
        let end = PI * 2. + rad - 0.01;
        let mut angle = rad;
        while angle < end {
            all.push([
                o(self) + cx + rx * angle.cos(),
                o(self) + cy + ry * angle.sin(),
            ]);
            angle += inc;
        }
        let a = rad + PI * 2. + overlap * 0.5;
        all.push([o(self) + cx + rx * a.cos(), o(self) + cy + ry * a.sin()]);
        let a = rad + overlap;
        all.push([
            o(self) + cx + 0.98 * rx * a.cos(),
            o(self) + cy + 0.98 * ry * a.sin(),
        ]);
        let a = rad + overlap * 0.5;
        all.push([
            o(self) + cx + 0.9 * rx * a.cos(),
            o(self) + cy + 0.9 * ry * a.sin(),
        ]);
        all
    }

    /// A Catmull–Rom curve through `points` (the first and last only steer it).
    fn curve_ops(&mut self, points: &[P]) -> Vec<Op> {
        let len = points.len();
        let mut ops = Vec::new();
        if len > 3 {
            let s = 1. - self.o.curve_tightness;
            ops.push(Op::Move(points[1]));
            for i in 1..len - 2 {
                let (p0, p1, p2, p3) = (points[i - 1], points[i], points[i + 1], points[i + 2]);
                let c1 = [
                    p1[0] + (s * p2[0] - s * p0[0]) / 6.,
                    p1[1] + (s * p2[1] - s * p0[1]) / 6.,
                ];
                let c2 = [
                    p2[0] + (s * p1[0] - s * p3[0]) / 6.,
                    p2[1] + (s * p1[1] - s * p3[1]) / 6.,
                ];
                ops.push(Op::Cubic(c1, c2, p2));
            }
        } else if len == 3 {
            ops.push(Op::Move(points[1]));
            ops.push(Op::Cubic(points[1], points[2], points[2]));
        } else if len == 2 {
            ops.extend(self.line(points[0], points[1]));
        }
        ops
    }

    /// A smooth curve through `points` (Excalidraw's rounded lines and arrows).
    pub fn curve(&mut self, points: &[P]) -> Vec<Op> {
        let r = self.o.roughness;
        let mut ops = self.curve_with_offset(points, 1. + r * 0.2);
        if self.multi() {
            ops.extend(self.curve_with_offset(points, 1.5 * (1. + r * 0.22)));
        }
        ops
    }

    fn curve_with_offset(&mut self, points: &[P], offset: f64) -> Vec<Op> {
        if points.is_empty() {
            return Vec::new();
        }
        let mut ps = Vec::with_capacity(points.len() + 2);
        let jitter = |this: &mut Self, p: P| {
            [
                p[0] + this.offset_opt(offset, 1.),
                p[1] + this.offset_opt(offset, 1.),
            ]
        };
        let first = jitter(self, points[0]);
        ps.push(first);
        ps.push(jitter(self, points[0]));
        for (i, &p) in points.iter().enumerate().skip(1) {
            ps.push(jitter(self, p));
            if i == points.len() - 1 {
                ps.push(jitter(self, p));
            }
        }
        self.curve_ops(&ps)
    }

    /// A clean outline made sketchy: lines as [`Rough::line`], curves with jittered controls.
    pub fn path(&mut self, segs: &[Seg]) -> Vec<Op> {
        let mut ops = Vec::new();
        for &seg in segs {
            match seg {
                Seg::Line(a, b) => ops.extend(self.line(a, b)),
                Seg::Cubic(from, c1, c2, to) => ops.extend(self.bezier(from, c1, c2, to)),
            }
        }
        ops
    }

    fn bezier(&mut self, from: P, c1: P, c2: P, to: P) -> Vec<Op> {
        let ros = [self.o.max_offset, self.o.max_offset + 0.3];
        let iterations = if self.multi() { 2 } else { 1 };
        let keep = self.o.preserve_vertices;
        let mut ops = Vec::new();
        for (i, &ro) in ros.iter().enumerate().take(iterations) {
            if i == 0 || keep {
                ops.push(Op::Move(from));
            } else {
                let p = [
                    from[0] + self.offset_opt(ros[0], 1.),
                    from[1] + self.offset_opt(ros[0], 1.),
                ];
                ops.push(Op::Move(p));
            }
            let end = if keep {
                to
            } else {
                [
                    to[0] + self.offset_opt(ro, 1.),
                    to[1] + self.offset_opt(ro, 1.),
                ]
            };
            let a = [
                c1[0] + self.offset_opt(ro, 1.),
                c1[1] + self.offset_opt(ro, 1.),
            ];
            let b = [
                c2[0] + self.offset_opt(ro, 1.),
                c2[1] + self.offset_opt(ro, 1.),
            ];
            ops.push(Op::Cubic(a, b, end));
        }
        ops
    }
}

/// A number for SVG: at most two decimals, no trailing zeros.
pub fn num(out: &mut String, v: f64) {
    let v = if v.is_finite() { v } else { 0. };
    let r = (v * 100.).round() / 100.;
    if r == r.trunc() {
        let _ = write!(out, "{}", r as i64);
    } else {
        let s = format!("{r:.2}");
        out.push_str(s.trim_end_matches('0'));
    }
}

fn point(out: &mut String, [x, y]: P) {
    num(out, x);
    out.push(' ');
    num(out, y);
}

/// SVG path data for `ops`.
pub fn path_data(ops: &[Op]) -> String {
    let mut d = String::with_capacity(ops.len() * 24);
    for op in ops {
        match *op {
            Op::Move(p) => {
                d.push('M');
                point(&mut d, p);
            }
            Op::Line(p) => {
                d.push('L');
                point(&mut d, p);
            }
            Op::Cubic(a, b, p) => {
                d.push('C');
                point(&mut d, a);
                d.push(' ');
                point(&mut d, b);
                d.push(' ');
                point(&mut d, p);
            }
        }
    }
    d
}

/// SVG path data for a clean outline (no roughness), closed when it ends where it started.
pub fn segs_data(segs: &[Seg]) -> String {
    let mut ops = Vec::with_capacity(segs.len() + 1);
    let mut at: Option<P> = None;
    for &seg in segs {
        let (from, op) = match seg {
            Seg::Line(a, b) => (a, Op::Line(b)),
            Seg::Cubic(a, c1, c2, b) => (a, Op::Cubic(c1, c2, b)),
        };
        if at != Some(from) {
            ops.push(Op::Move(from));
        }
        at = Some(match op {
            Op::Line(p) | Op::Cubic(_, _, p) | Op::Move(p) => p,
        });
        ops.push(op);
    }
    let mut d = path_data(&ops);
    if let (Some(Op::Move(start)), Some(end)) = (ops.first(), at)
        && (start[0] - end[0]).abs() < 1e-6
        && (start[1] - end[1]).abs() < 1e-6
    {
        d.push('Z');
    }
    d
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn same_seed_same_strokes() {
        let mut a = Rough::new(42, Options::default());
        let mut b = Rough::new(42, Options::default());
        assert_eq!(a.line([0., 0.], [100., 0.]), b.line([0., 0.], [100., 0.]));
        let mut c = Rough::new(43, Options::default());
        assert_ne!(a.line([0., 0.], [100., 0.]), c.line([0., 0.], [100., 0.]));
    }

    #[test]
    fn clean_when_roughness_is_zero() {
        let o = Options {
            roughness: 0.,
            ..Options::default()
        };
        let ops = Rough::new(7, o).line([0., 0.], [100., 50.]);
        // One stroke, ends exactly on the points.
        assert_eq!(ops.len(), 2);
        assert_eq!(ops[0], Op::Move([0., 0.]));
        assert!(matches!(ops[1], Op::Cubic(_, _, [100., 50.])));
        // A clean ellipse stays on its radii.
        let ops = Rough::new(7, o).ellipse([0., 0.], 100., 50.);
        for op in ops {
            if let Op::Cubic(_, _, [x, y]) = op {
                assert!(((x / 50.).powi(2) + (y / 25.).powi(2) - 1.).abs() < 1e-6);
            }
        }
    }

    #[test]
    fn rough_strokes_twice() {
        let ops = Rough::new(7, Options::default()).line([0., 0.], [100., 0.]);
        assert_eq!(ops.len(), 4);
        assert!(
            !Rough::new(7, Options::default())
                .ellipse([0., 0.], 80., 40.)
                .is_empty()
        );
    }

    #[test]
    fn numbers_and_path_data() {
        let mut s = String::new();
        num(&mut s, 1.0);
        s.push(',');
        num(&mut s, -2.504);
        s.push(',');
        num(&mut s, 0.1);
        assert_eq!(s, "1,-2.5,0.1");
        let d = segs_data(&[
            Seg::Line([0., 0.], [10., 0.]),
            Seg::Line([10., 0.], [0., 0.]),
        ]);
        assert_eq!(d, "M0 0L10 0L0 0Z");
    }
}
