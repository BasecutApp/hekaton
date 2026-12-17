//! Finding one thing again in fresh pictures, and where it will be a moment later (2026-12-17). The
//! model names a thing once, by a point on the picture it saw. From that picture [`Mark::learn`] takes
//! some pixels of the thing and some beside it; [`Mark::find`] looks for the same pattern in a fresh
//! picture, and [`Path`] keeps the last places and aims ahead. Nothing here sends input or asks a
//! model, and nothing is trained: it is colours in places.

use std::collections::VecDeque;

use crate::backend::{Image, Point, Rect};

/// The box around the named point that is searched for the thing's outline, in picture pixels.
const REACH: i32 = 90;
/// Two colours this close (largest channel difference) are the same colour.
const SAME: i32 = 34;
/// A pixel that differs more than this counts in full.
const CAP: i32 = 90;
/// A place with a worse score than this is not the thing.
const ACCEPT: f64 = 0.30;
/// Pixels of the thing and beside it that are compared.
const INSIDE: usize = 40;
const OUTSIDE: usize = 24;
/// Screen pixels: nothing narrower is a thing to press.
const THIN: f64 = 4.0;

type Rgb = [u8; 3];

fn far(a: Rgb, b: Rgb) -> i32 {
    (0..3)
        .map(|c| (i32::from(a[c]) - i32::from(b[c])).abs())
        .max()
        .unwrap_or(0)
}

fn pixel(img: &Image, x: i32, y: i32) -> Option<Rgb> {
    if x < 0 || y < 0 || x >= img.width() as i32 || y >= img.height() as i32 {
        return None;
    }
    let i = (y as usize * img.width() as usize + x as usize) * 4;
    let p = img.rgba().get(i..i + 3)?;
    Some([p[0], p[1], p[2]])
}

/// How one thing looks, in offsets from its middle in screen pixels.
#[derive(Debug, Clone)]
pub(crate) struct Mark {
    inside: Vec<(i32, i32, Rgb)>,
    /// Places just beside it, where its own colours must not be.
    outside: Vec<(i32, i32)>,
    palette: Vec<Rgb>,
    /// Half its width and height on the screen.
    pub half: (i32, i32),
    /// Its middle in the picture it was learned from, as a screen point.
    pub seen_at: Point,
}

/// Where the thing is in one picture, and how far it is from a perfect match (0 to 1).
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Found {
    pub at: Point,
    pub off: f64,
}

impl Mark {
    /// The thing at `p` in `view`, a picture of `area` of the screen at any size. `None` when there
    /// is nothing distinct there: an even background, or something larger than [`REACH`] both ways.
    pub(crate) fn learn(view: &Image, area: Rect, p: Point) -> Option<Mark> {
        let kx = f64::from(view.width()) / f64::from(area.width().max(1));
        let ky = f64::from(view.height()) / f64::from(area.height().max(1));
        let (cx, cy) = (
            (f64::from(p.x - area.left) * kx) as i32,
            (f64::from(p.y - area.top) * ky) as i32,
        );
        pixel(view, cx, cy)?;
        let body = outline(view, cx, cy)?;
        let (x0, x1) = (
            body.iter().map(|b| b.0).min()?,
            body.iter().map(|b| b.0).max()?,
        );
        let (y0, y1) = (
            body.iter().map(|b| b.1).min()?,
            body.iter().map(|b| b.1).max()?,
        );
        // a sliver is a streak of a rough background, not a thing
        if f64::from(x1 - x0 + 1) / kx < THIN || f64::from(y1 - y0 + 1) / ky < THIN {
            return None;
        }
        let (mx, my) = (f64::from(x0 + x1 + 1) / 2.0, f64::from(y0 + y1 + 1) / 2.0);
        let on_screen = |x: i32, y: i32| {
            (
                ((f64::from(x) + 0.5 - mx) / kx).round() as i32,
                ((f64::from(y) + 0.5 - my) / ky).round() as i32,
            )
        };
        // pixels whose neighbours look like them: an edge lands a little elsewhere in every picture
        let calm = |x: i32, y: i32| {
            let Some(c) = pixel(view, x, y) else {
                return false;
            };
            [(1, 0), (-1, 0), (0, 1), (0, -1)]
                .iter()
                .all(|(dx, dy)| pixel(view, x + dx, y + dy).is_some_and(|n| far(n, c) <= SAME))
        };
        let mut pick: Vec<(i32, i32)> = body.iter().copied().filter(|b| calm(b.0, b.1)).collect();
        if pick.len() < 4 {
            pick = body.clone();
        }
        let step = (pick.len() as f64 / INSIDE as f64).max(1.0);
        let mut inside = Vec::new();
        for n in 0..INSIDE.min(pick.len()) {
            let (x, y) = pick[(n as f64 * step) as usize];
            let (dx, dy) = on_screen(x, y);
            inside.push((dx, dy, pixel(view, x, y)?));
        }
        let mut palette: Vec<(Rgb, usize)> = Vec::new();
        for (_, _, c) in &inside {
            match palette.iter_mut().find(|(q, _)| far(*q, *c) <= SAME) {
                Some((_, n)) => *n += 1,
                None => palette.push((*c, 1)),
            }
        }
        palette.sort_by_key(|(_, n)| std::cmp::Reverse(*n));
        let palette: Vec<Rgb> = palette.into_iter().take(4).map(|(c, _)| c).collect();
        let (hw, hh) = (f64::from(x1 - x0 + 1) / 2.0, f64::from(y1 - y0 + 1) / 2.0);
        let mut outside = Vec::new();
        for n in 0..OUTSIDE {
            let a = n as f64 / OUTSIDE as f64 * std::f64::consts::TAU;
            // the nearest even spot that is surely not the thing itself; on a rough background any
            // spot a little further out
            let spot = |gap: f64| {
                let x = (mx + a.cos() * (hw * 1.1 + gap)).floor() as i32;
                let y = (my + a.sin() * (hh * 1.1 + gap)).floor() as i32;
                let c = pixel(view, x, y)?;
                palette.iter().all(|q| far(*q, c) > SAME).then_some((x, y))
            };
            let beside = [2.0, 3.0, 4.5]
                .iter()
                .find_map(|gap| spot(*gap).filter(|(x, y)| calm(*x, *y)))
                .or_else(|| spot(3.5));
            outside.extend(beside.map(|(x, y)| on_screen(x, y)));
        }
        if outside.len() < 4 {
            return None; // nothing tells where it ends
        }
        Some(Mark {
            inside,
            outside,
            palette,
            half: (
                ((hw / kx).round() as i32).max(1),
                ((hh / ky).round() as i32).max(1),
            ),
            seen_at: Point::new(
                area.left + (mx / kx).round() as i32,
                area.top + (my / ky).round() as i32,
            ),
        })
    }

    /// How badly the place (x, y) of `img` fits, 0 to 1, or a number above `limit` as soon as that is
    /// sure.
    fn off(&self, img: &Image, x: i32, y: i32, limit: f64) -> f64 {
        let per_in = 0.65 / self.inside.len() as f64 / f64::from(CAP);
        let per_out = 0.35 / self.outside.len() as f64;
        let mut sum = 0.0;
        for (dx, dy, want) in &self.inside {
            sum += pixel(img, x + dx, y + dy).map_or(f64::from(CAP), |c| {
                let d = far(c, *want);
                f64::from(if d <= SAME / 2 { 0 } else { d.min(CAP) })
            }) * per_in;
            if sum > limit {
                return sum;
            }
        }
        for (dx, dy) in &self.outside {
            let own = pixel(img, x + dx, y + dy)
                .is_some_and(|c| self.palette.iter().any(|q| far(*q, c) <= SAME));
            if own {
                sum += per_out;
                if sum > limit {
                    return sum;
                }
            }
        }
        sum
    }

    /// The best place for the thing in `img` (full size, with its origin), or `None`.
    pub(crate) fn find(&self, img: &Image) -> Option<Found> {
        let (w, h) = (img.width() as i32, img.height() as i32);
        let stride = (self.half.0.min(self.half.1) / 3).clamp(1, 8);
        let mut best: Option<(f64, i32, i32)> = None;
        // a little more than ACCEPT on the coarse grid: between two of its places the fit is worse
        let mut limit = ACCEPT + 0.2;
        let (mut y, first) = (stride / 2, self.inside[self.inside.len() / 2]);
        while y < h {
            let mut x = stride / 2;
            while x < w {
                // one pixel settles most places
                let hopeful = pixel(img, x + first.0, y + first.1)
                    .is_none_or(|c| far(c, first.2) < CAP || self.inside.len() < 8);
                if hopeful {
                    let off = self.off(img, x, y, limit);
                    if off < limit {
                        (limit, best) = (off, Some((off, x, y)));
                    }
                }
                x += stride;
            }
            y += stride;
        }
        let (mut off, mut x, mut y) = best?;
        // closer in, until no neighbour fits better; equal places are averaged below
        let mut step = stride;
        while step >= 1 {
            let (bx, by) = (x, y);
            for (dx, dy) in [
                (-1, -1),
                (0, -1),
                (1, -1),
                (-1, 0),
                (1, 0),
                (-1, 1),
                (0, 1),
                (1, 1),
            ] {
                let (nx, ny) = (bx + dx * step, by + dy * step);
                let o = self.off(img, nx, ny, off);
                if o < off {
                    (off, x, y) = (o, nx, ny);
                }
            }
            if (bx, by) == (x, y) {
                step /= 2;
            }
        }
        if off > ACCEPT {
            return None;
        }
        // the middle of the places that fit as well: a flat disc fits a pixel or two off just as good
        let reach = |dx: i32, dy: i32| {
            (1..=self.half.0.max(self.half.1).min(12))
                .take_while(|n| self.off(img, x + dx * n, y + dy * n, off + 1e-9) <= off + 1e-9)
                .count() as i32
        };
        let (right, left, down, up) = (reach(1, 0), reach(-1, 0), reach(0, 1), reach(0, -1));
        let o = img.origin();
        Some(Found {
            at: Point::new(o.x + x + (right - left) / 2, o.y + y + (down - up) / 2),
            off,
        })
    }
}

/// The picture pixels of the thing around (cx, cy): what stands out from an even background, else the
/// patch of one colour under the point.
fn outline(view: &Image, cx: i32, cy: i32) -> Option<Vec<(i32, i32)>> {
    for reach in [REACH / 2, REACH] {
        // the background: the colour most of the box's border has
        let mut border: Vec<(Rgb, usize)> = Vec::new();
        let mut total = 0;
        for n in -reach..=reach {
            for (x, y) in [(n, -reach), (n, reach), (-reach, n), (reach, n)] {
                if let Some(c) = pixel(view, cx + x, cy + y) {
                    total += 1;
                    match border.iter_mut().find(|(q, _)| far(*q, c) <= SAME / 2) {
                        Some((_, k)) => *k += 1,
                        None => border.push((c, 1)),
                    }
                }
            }
        }
        let common = border.iter().max_by_key(|(_, n)| *n);
        if let Some((back, n)) = common
            && *n * 10 >= total * 6
            && pixel(view, cx, cy).is_some_and(|c| far(c, *back) > SAME / 2)
            && let Some(body) = grown(view, cx, cy, reach, 2, |c| far(c, *back) > SAME / 2)
        {
            return Some(body);
        }
    }
    let seed = pixel(view, cx, cy)?;
    grown(view, cx, cy, REACH, 1, |c| far(c, seed) <= SAME)
}

/// The connected pixels around (cx, cy) that are `own`, over gaps of less than `gap` pixels. `None`
/// when there are too few, or when they run out of the box.
fn grown(
    view: &Image,
    cx: i32,
    cy: i32,
    reach: i32,
    gap: i32,
    own: impl Fn(Rgb) -> bool,
) -> Option<Vec<(i32, i32)>> {
    let side = (2 * reach + 1) as usize;
    let at = |x: i32, y: i32| ((y - cy + reach) as usize) * side + (x - cx + reach) as usize;
    let mut seen = vec![false; side * side];
    let mut open = vec![(cx, cy)];
    let mut body = Vec::new();
    let mut edge = 0;
    seen[at(cx, cy)] = true;
    while let Some((x, y)) = open.pop() {
        body.push((x, y));
        if (x - cx).abs() == reach || (y - cy).abs() == reach {
            edge += 1;
        }
        for dy in -gap..=gap {
            for dx in -gap..=gap {
                let (nx, ny) = (x + dx, y + dy);
                if (nx - cx).abs() > reach || (ny - cy).abs() > reach || seen[at(nx, ny)] {
                    continue;
                }
                seen[at(nx, ny)] = true;
                if pixel(view, nx, ny).is_some_and(&own) {
                    open.push((nx, ny));
                }
            }
        }
    }
    body.sort_by_key(|(x, y)| (*y, *x));
    // a few pixels at the border are something else that touches it; more and it has no end here
    (body.len() >= 12 && edge <= 4).then_some(body)
}

/// The last places of a thing, and where it is going.
#[derive(Debug, Default, Clone)]
pub(crate) struct Path {
    seen: VecDeque<(f64, f64, f64)>,
}

/// How far back the speed is taken from.
const SPAN_S: f64 = 0.12;
/// Screen pixels a second; what seems faster was a jump.
const FASTEST: f64 = 5000.0;

impl Path {
    /// Seen at `at` at time `t`. True when that does not fit where it was going (a bounce, a jump).
    pub(crate) fn add(&mut self, t: f64, at: Point, loose: f64) -> bool {
        let (x, y) = (f64::from(at.x), f64::from(at.y));
        let off = self.ahead(t).map_or(0.0, |(px, py)| (px - x).hypot(py - y));
        // until its speed is known it may have gone anywhere a fast thing can go
        let room = match self.seen.back() {
            Some((last, _, _)) if !self.steady() => loose + FASTEST * (t - last),
            _ => loose,
        };
        let broke = off > room;
        if broke {
            self.seen.clear();
        }
        self.seen.push_back((t, x, y));
        while self.seen.front().is_some_and(|(s, _, _)| t - s > SPAN_S) && self.seen.len() > 2 {
            self.seen.pop_front();
        }
        broke
    }

    pub(crate) fn clear(&mut self) {
        self.seen.clear();
    }

    pub(crate) fn last(&self) -> Option<(f64, Point)> {
        let (t, x, y) = self.seen.back()?;
        Some((*t, Point::new(x.round() as i32, y.round() as i32)))
    }

    /// Where it will be at `t`, by a straight line through its last places.
    pub(crate) fn ahead(&self, t: f64) -> Option<(f64, f64)> {
        let n = self.seen.len() as f64;
        let (lt, lx, ly) = *self.seen.back()?;
        if self.seen.len() < 2 {
            return Some((lx, ly));
        }
        let mean = |f: fn(&(f64, f64, f64)) -> f64| self.seen.iter().map(f).sum::<f64>() / n;
        let (mt, mx, my) = (mean(|s| s.0), mean(|s| s.1), mean(|s| s.2));
        let (mut tt, mut tx, mut ty) = (0.0, 0.0, 0.0);
        for (t, x, y) in &self.seen {
            tt += (t - mt) * (t - mt);
            tx += (t - mt) * (x - mx);
            ty += (t - mt) * (y - my);
        }
        if tt <= 0.0 {
            return Some((lx, ly));
        }
        let (vx, vy) = (tx / tt, ty / tt);
        let on = |v: f64, m: f64| m + v * (t - mt);
        // a thing that stands still is where it was last seen
        if vx.hypot(vy) * (lt - mt).max(0.016) < 0.5 {
            return Some((lx, ly));
        }
        Some((on(vx, mx), on(vy, my)))
    }

    /// Is its way known well enough to aim at it? Two looks for a thing that stands, three for one
    /// that moves.
    pub(crate) fn steady(&self) -> bool {
        match self.seen.len() {
            0 | 1 => false,
            2 => {
                let (a, b) = (self.seen[0], self.seen[1]);
                (a.1 - b.1).hypot(a.2 - b.2) < 1.5
            }
            _ => true,
        }
    }

    /// Screen pixels a second, across and down.
    pub(crate) fn velocity(&self) -> (f64, f64) {
        let Some((t, _, _)) = self.seen.back() else {
            return (0.0, 0.0);
        };
        match (self.ahead(*t), self.ahead(*t + 0.1)) {
            (Some(a), Some(b)) => ((b.0 - a.0) * 10.0, (b.1 - a.1) * 10.0),
            _ => (0.0, 0.0),
        }
    }

    /// Screen pixels a second.
    pub(crate) fn speed(&self) -> f64 {
        let (x, y) = self.velocity();
        x.hypot(y)
    }
}

/// Where a thing has been seen to turn round. A ball that bounces is not where a straight line says
/// just after the wall: it is as far back from it.
#[derive(Debug, Default, Clone)]
pub(crate) struct Walls {
    /// The least and the most it was ever seen at, across and down.
    span: Option<[(f64, f64); 2]>,
    /// It has turned round at the low end, at the high end.
    turns: [(bool, bool); 2],
}

/// Slower than this, pixels a second, it is not going anywhere.
const GOING: f64 = 30.0;

impl Walls {
    pub(crate) fn seen(&mut self, at: Point) {
        let p = [f64::from(at.x), f64::from(at.y)];
        let span = self.span.get_or_insert([(p[0], p[0]), (p[1], p[1])]);
        for (s, p) in span.iter_mut().zip(p) {
            *s = (s.0.min(p), s.1.max(p));
        }
    }

    /// It went `was` and now goes `now`: where it is furthest out on that side is a wall.
    pub(crate) fn turned(&mut self, was: (f64, f64), now: (f64, f64)) {
        for (turn, (w, n)) in self.turns.iter_mut().zip([(was.0, now.0), (was.1, now.1)]) {
            if w * n < 0.0 && w.abs().min(n.abs()) > GOING {
                if w > 0.0 {
                    turn.1 = true;
                } else {
                    turn.0 = true;
                }
            }
        }
    }

    /// The place `p` of a straight line, folded back at the walls.
    pub(crate) fn fold(&self, p: (f64, f64)) -> (f64, f64) {
        let Some(span) = self.span else {
            return p;
        };
        let one = |v: f64, i: usize| {
            let ((lo, hi), (at_lo, at_hi)) = (span[i], self.turns[i]);
            match () {
                () if at_hi && v > hi => 2.0 * hi - v,
                () if at_lo && v < lo => 2.0 * lo - v,
                () => v,
            }
        };
        (one(p.0, 0), one(p.1, 1))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_streak_of_a_rough_ground_is_no_thing() {
        // rows of grey that change from line to line: the patch under any point is one pixel high
        let img = scene(200, 120, |x, y| {
            let v = ((y * 96 + x / 2 * 7) % 256) as u8;
            [v, v, v]
        });
        assert!(Mark::learn(&img, Rect::new(0, 0, 200, 120), Point::new(80, 60)).is_none());
    }

    #[test]
    fn past_a_wall_it_has_turned_at_the_way_is_folded_back() {
        let mut walls = Walls::default();
        for x in [100, 200, 300] {
            walls.seen(Point::new(x, 50));
        }
        // no turn seen yet: a straight line
        assert_eq!(walls.fold((320.0, 50.0)), (320.0, 50.0));
        walls.turned((400.0, 0.0), (-400.0, 0.0));
        assert_eq!(walls.fold((320.0, 50.0)), (280.0, 50.0));
        assert_eq!(
            walls.fold((80.0, 50.0)),
            (80.0, 50.0),
            "it never turned on the left"
        );
        walls.turned((-400.0, 5.0), (400.0, 5.0));
        assert_eq!(walls.fold((80.0, 50.0)), (120.0, 50.0));
        // slowing to a stop is no turn
        let mut still = Walls::default();
        still.seen(Point::new(10, 10));
        still.turned((10.0, 0.0), (-10.0, 0.0));
        assert_eq!(still.fold((40.0, 10.0)), (40.0, 10.0));
    }

    /// A page of `back`, with whatever `draw` puts on it.
    fn scene(w: u32, h: u32, draw: impl Fn(i32, i32) -> Rgb) -> Image {
        let mut px = Vec::with_capacity((w * h * 4) as usize);
        for y in 0..h as i32 {
            for x in 0..w as i32 {
                let c = draw(x, y);
                px.extend_from_slice(&[c[0], c[1], c[2], 255]);
            }
        }
        Image::new(w, h, px).unwrap()
    }

    fn disc(x: i32, y: i32, at: (i32, i32), r: i32) -> bool {
        (x - at.0).pow(2) + (y - at.1).pow(2) <= r * r
    }

    /// Rings like an archery target.
    fn rings(x: i32, y: i32, at: (i32, i32), back: Rgb) -> Rgb {
        match () {
            () if disc(x, y, at, 8) => [220, 30, 30],
            () if disc(x, y, at, 16) => [250, 250, 250],
            () if disc(x, y, at, 24) => [220, 30, 30],
            () => back,
        }
    }

    fn photo(x: i32, y: i32) -> Rgb {
        let n = (x * 7 + y * 13 + (x / 40) * 31 + (y / 30) * 17) % 60;
        [40 + n as u8, 90 + (n / 2) as u8, 60 + (x / 12 % 40) as u8]
    }

    #[test]
    fn a_thing_is_found_again_wherever_it_went() {
        let area = Rect::new(0, 0, 900, 600);
        let white: Rgb = [245, 246, 248];
        let was = scene(900, 600, |x, y| rings(x, y, (200, 150), white));
        let m = Mark::learn(&was, area, Point::new(203, 146)).expect("something is there");
        assert!(
            (m.seen_at.x - 200).abs() <= 1 && (m.seen_at.y - 150).abs() <= 1,
            "{m:?}"
        );
        assert!(
            (m.half.0 - 9).abs() <= 1,
            "its innermost ring: {:?}",
            m.half
        );
        for at in [(640, 420), (210, 150), (27, 560), (873, 30)] {
            let now = scene(900, 600, |x, y| rings(x, y, at, white));
            let f = m.find(&now).unwrap_or_else(|| panic!("lost at {at:?}"));
            assert!(
                (f.at.x - at.0).abs() <= 2 && (f.at.y - at.1).abs() <= 2,
                "{at:?}: {f:?}"
            );
        }
        assert_eq!(m.find(&scene(900, 600, |_, _| white)), None, "gone");
    }

    #[test]
    fn it_is_found_in_a_full_picture_when_it_was_learned_in_a_smaller_one() {
        let white: Rgb = [245, 246, 248];
        let big = scene(1600, 900, |x, y| rings(x, y, (700, 500), white));
        let small = crate::imaging::resize(&big, 900, 506).unwrap();
        let area = Rect::new(100, 50, 1700, 950); // the window sits off the corner of the screen
        let m = Mark::learn(&small, area, Point::new(800, 550)).unwrap();
        assert!(
            (m.half.0 - 9).abs() <= 1,
            "its innermost ring: {:?}",
            m.half
        );
        let now = scene(1600, 900, |x, y| rings(x, y, (1200, 333), white))
            .with_origin(Point::new(100, 50));
        let f = m.find(&now).unwrap();
        assert!(
            (f.at.x - 1300).abs() <= 2 && (f.at.y - 383).abs() <= 2,
            "{f:?}"
        );
    }

    #[test]
    fn a_plain_disc_on_a_busy_background_among_other_shapes() {
        let ball: Rgb = [255, 210, 0];
        let draw = |at: (i32, i32)| {
            scene(800, 500, move |x, y| {
                // the ball, and a panel in the same colour
                if disc(x, y, at, 14) || (x > 600 && y > 380) {
                    ball
                } else {
                    photo(x, y)
                }
            })
        };
        let area = Rect::new(0, 0, 800, 500);
        let m = Mark::learn(&draw((120, 90)), area, Point::new(122, 92)).unwrap();
        for at in [(400, 300), (135, 90), (560, 60)] {
            let f = m.find(&draw(at)).unwrap();
            assert!(
                (f.at.x - at.0).abs() <= 2 && (f.at.y - at.1).abs() <= 2,
                "{at:?}: {f:?}"
            );
        }
    }

    #[test]
    fn empty_ground_is_no_thing() {
        let area = Rect::new(0, 0, 800, 500);
        let plain = scene(800, 500, |x, y| rings(x, y, (600, 400), [20, 20, 30]));
        assert!(Mark::learn(&plain, area, Point::new(100, 100)).is_none());
        assert!(Mark::learn(&plain, area, Point::new(600, 400)).is_some());
    }

    #[test]
    fn it_aims_ahead_on_a_straight_way_and_notices_a_bounce() {
        let mut p = Path::default();
        assert!(!p.steady());
        for i in 0..6 {
            let t = f64::from(i) * 0.016;
            let at = Point::new(100 + (t * 600.0) as i32, 200 - (t * 250.0) as i32);
            assert!(!p.add(t, at, 8.0), "step {i}");
        }
        assert!(p.steady());
        let (x, y) = p.ahead(0.08 + 0.05).unwrap();
        assert!(
            (x - 178.0).abs() < 2.0 && (y - 167.5).abs() < 2.0,
            "{x} {y}"
        );
        assert!((p.speed() - 650.0).abs() < 40.0, "{}", p.speed());
        // it turned round at the wall
        assert!(p.add(0.144, Point::new(120, 160), 8.0));
        assert!(
            !p.steady(),
            "one look after a bounce says nothing about where it goes"
        );
        // standing still: two looks are enough
        assert!(!p.add(0.160, Point::new(120, 160), 8.0));
        assert!(p.steady());
        assert_eq!(p.ahead(0.3), Some((120.0, 160.0)));
    }

    #[test]
    fn looking_is_quick_enough_to_do_it_sixty_times_a_second() {
        let white: Rgb = [245, 246, 248];
        let was = scene(2560, 1440, |x, y| rings(x, y, (200, 150), white));
        let m = Mark::learn(&was, Rect::new(0, 0, 2560, 1440), Point::new(200, 150)).unwrap();
        let now = scene(2560, 1440, |x, y| rings(x, y, (2000, 1200), white));
        let t = std::time::Instant::now();
        for _ in 0..5 {
            assert!(m.find(&now).is_some());
        }
        let each = t.elapsed() / 5;
        // a build without optimisation is about 20 times slower
        let most = if cfg!(debug_assertions) { 400 } else { 16 };
        assert!(each.as_millis() < most, "{each:?} for a whole screen");
        eprintln!("a whole 2560 x 1440 screen: {each:?}");
    }
}
