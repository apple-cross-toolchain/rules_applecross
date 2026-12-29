//! What an SVG's clips and gradients leave behind for what is painted after
//! them.
//!
//! CoreGraphics' pictures of our own SVGs show that a rectangle once painted
//! through counts again for what is painted through one inside it. How it was
//! measured, and which kinds weren't settled, is in docs/clean-room/actool.md,
//! "Gradients through a clip". A PDF where this could show isn't drawn
//! (`clipped_twice` in pdf.rs), so nothing here is for those.

use crate::cgraster::{coverage_of_other, polygons, side, Element, Point, Rule};
use crate::pdf::Through;

/// A box: left, bottom, right and top, in pixels.
pub type Sides = [f64; 4];

/// What was painted through until now.
#[derive(Default)]
pub struct Painted {
    /// The rectangles that count again, each within the one before.
    rectangles: Vec<Sides>,
    /// How often something was painted through one since there was none.
    turns: usize,
    /// The paths a gradient was painted through.
    shaded: Vec<Vec<Element>>,
    /// The element whose path was clipped to last, and the pixels that was
    /// covered in.
    covered: Option<(u32, Sides)>,
    /// Whether what was painted then was beside the path.
    missed: bool,
}

/// What is painted next.
pub struct Next<'a> {
    pub clip: Option<&'a Through>,
    /// The clip's sides where it's a rectangle.
    pub of_clip: Option<Sides>,
    /// Those of a gradient whose shape is a rectangle.
    pub own: Option<Sides>,
    pub gradient: bool,
    /// Whether the shape and its clip meet.
    pub seen: bool,
    pub canvas: (usize, usize),
}

impl Next<'_> {
    /// The rectangle it's painted through: the clip's, the gradient's own, or
    /// what they share.
    pub fn sides(&self) -> Option<Sides> {
        match (self.of_clip, self.own) {
            (Some(a), Some(b)) => Some(shared(a, b)),
            (a, b) => a.or(b),
        }
    }
}

impl Painted {
    /// The rectangles around what is painted next that count again for it, and
    /// whether all of that is of a kind measured.
    pub fn around(&mut self, next: &Next) -> (Vec<Sides>, bool) {
        let mut sure = true;
        if let Some(clip) = next.clip.filter(|c| !c.rect) {
            match next.own {
                // (Within one that ends inside a pixel it seems to be cut by that
                // too: 2 of 1,600 pictures of ours.)
                Some(own) => sure = !self.rectangles.iter().any(|r| within(own, *r) && ends_inside(r)),
                None if next.gradient => self.covered = None,
                None => {
                    self.missed = !next.seen;
                    self.covered = Some((clip.of, [0.0, 0.0, next.canvas.0 as f64, next.canvas.1 as f64]));
                }
            }
            // (A second gradient through one path was a level off in 4 of some
            // 200 pictures of ours, for reasons not found.)
            if next.gradient {
                sure &= !self.shaded.contains(&clip.path);
                self.shaded.push(clip.path.clone());
            }
            self.forget();
            return (Vec::new(), sure);
        }
        self.covered = None;
        let Some(now) = next.sides() else {
            self.forget();
            return (Vec::new(), true);
        };
        while self.rectangles.last().is_some_and(|last| !within(now, *last)) {
            self.rectangles.pop();
        }
        // A gradient in another shape counts the clip itself again where that was
        // there before, and doesn't leave it for the next.
        let shaped = next.gradient && next.own.is_none();
        let around: Vec<Sides> = self.rectangles.iter().copied().filter(|r| shaped || *r != now).collect();
        if !shaped && self.rectangles.last() != Some(&now) {
            self.rectangles.push(now);
        }
        // (Where one of them ends inside a pixel and there were two before, or
        // the clip is a `rect`, a last bit seems to decide whether two that are
        // the same count as one: 5 of 1,200 pictures of ours.)
        if around.iter().any(ends_inside) {
            sure = self.turns < 2 && next.clip.is_none_or(|c| !c.element);
        }
        // (Such a shape through a clip in a larger one was off in 1 of some 100.)
        if shaped {
            sure &= around.iter().all(|r| *r == now);
        }
        self.turns += 1;
        (around, sure)
    }

    fn forget(&mut self) {
        self.rectangles.clear();
        self.turns = 0;
    }

    /// How a gradient's box through a path is covered by the path, whether that is
    /// certain, and the pixels it was covered in: those the box touches, or those
    /// of what was painted before through the same element's.
    pub fn inside(&mut self, path: &[Element], clip: &Through, own: Sides, (width, height): (usize, usize)) -> (Vec<Vec<u8>>, bool, Sides) {
        let mut pixels = [own[0].floor(), own[1].floor(), own[2].ceil().min(width as f64), own[3].ceil().min(height as f64)];
        let mut known = true;
        if let Some((_, before)) = self.covered.filter(|(of, before)| *of == clip.of && within(pixels, *before)) {
            // (Something beside the path leaves it in a way not found.)
            known = !self.missed;
            pixels = before;
        }
        self.covered = Some((clip.of, pixels));
        let (rows, certain) = covered_within(path, if clip.even_odd { Rule::EvenOdd } else { Rule::NonZero }, pixels, (width, height));
        (rows, known && certain, pixels)
    }
}

/// What two boxes share.
fn shared(a: Sides, b: Sides) -> Sides {
    [a[0].max(b[0]), a[1].max(b[1]), a[2].min(b[2]), a[3].min(b[3])]
}

/// Whether a box is in another.
fn within(a: Sides, b: Sides) -> bool {
    a[0] >= b[0] && a[1] >= b[1] && a[2] <= b[2] && a[3] <= b[3]
}

/// Whether a box ends inside a pixel.
fn ends_inside(sides: &Sides) -> bool {
    sides.iter().any(|v| (v - v.round()).abs() > 1.0 / 512.0)
}

/// How a rectangle and those around it cover the pixels: along each axis the
/// product of their starts and that of their ends, less 255, then the two axes',
/// each product over 255 and truncated.
pub fn boxes(now: Sides, around: &[Sides], (width, height): (usize, usize)) -> Vec<Vec<u8>> {
    let axis = |k: usize, n: usize| -> Vec<i64> {
        let all = |of: &dyn Fn(&Sides) -> i64| around.iter().fold(of(&now), |a, b| a * of(b) / 255);
        let covered = |i: usize| match around {
            [] => side(now[k], now[k + 2], i),
            _ => (all(&|b| side(b[k], n as f64, i)) + all(&|b| side(0.0, b[k + 2], i)) - 255).max(0),
        };
        (0..n).map(covered).collect()
    };
    let (x, y) = (axis(0, width), axis(1, height));
    y.iter().map(|b| x.iter().map(|a| (a * b / 255) as u8).collect()).collect()
}

/// Two coverages' product, truncated.
pub fn times(a: &[Vec<u8>], b: &[Vec<u8>]) -> Vec<Vec<u8>> {
    a.iter().zip(b).map(|(a, b)| a.iter().zip(b).map(|(a, b)| (*a as u16 * *b as u16 / 255) as u8).collect()).collect()
}

/// A path's coverage of the pixels of a box alone, whose corner is its origin,
/// and whether it's certain.
fn covered_within(path: &[Element], rule: Rule, [l, b, r, t]: Sides, (width, height): (usize, usize)) -> (Vec<Vec<u8>>, bool) {
    let mut rows = vec![vec![0; width]; height];
    if l >= r || b >= t {
        return (rows, true);
    }
    let moved: Vec<Vec<Point>> = polygons(path).iter().map(|p| p.iter().map(|p| Point { x: p.x - l, y: p.y - b }).collect()).collect();
    let (inside, certain) = coverage_of_other(&moved, (r - l) as usize, (t - b) as usize, rule);
    for (row, inside) in rows[b as usize..].iter_mut().zip(&inside) {
        row[l as usize..][..inside.len()].copy_from_slice(inside);
    }
    (rows, certain)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn through(sides: Sides) -> Next<'static> {
        Next { clip: None, of_clip: Some(sides), own: None, gradient: false, seen: true, canvas: (9, 9) }
    }

    /// Those around it count, itself not, and one that isn't around it no more.
    #[test]
    fn rectangles_count_again() {
        let [whole, inner, beside] = [[1.0, 1.0, 8.0, 8.0], [2.0, 2.0, 5.0, 5.0], [4.0, 2.0, 7.0, 5.0]];
        let mut painted = Painted::default();
        let mut around = |next: Next| painted.around(&next);
        assert_eq!(around(through(whole)), (vec![], true));
        assert_eq!(around(through(whole)), (vec![], true));
        assert_eq!(around(through(inner)), (vec![whole], true));
        assert_eq!(around(through(beside)), (vec![whole], true));
        // A gradient in another shape, through the same: that again.
        assert_eq!(around(Next { gradient: true, ..through(whole) }), (vec![whole], true));
        assert_eq!(around(Next { gradient: true, ..through(inner) }), (vec![whole], false));
        // Without a clip nothing is left.
        assert_eq!(around(Next { of_clip: None, ..through(whole) }), (vec![], true));
        assert_eq!(around(through(inner)), (vec![], true));
        // One that ends inside a pixel, once and later.
        let part = [0.5, 1.0, 8.0, 8.0];
        assert_eq!(around(Next { of_clip: None, ..through(whole) }), (vec![], true));
        assert_eq!(around(through(part)), (vec![], true));
        assert_eq!(around(through(inner)), (vec![part], true));
        assert_eq!(around(through(whole)), (vec![part], false));
    }

    /// A half and a half: together a quarter of each axis' level, and alone all.
    #[test]
    fn boxes_multiply() {
        let half = [0.5, 0.0, 2.0, 1.0];
        assert_eq!(boxes(half, &[], (3, 1)), [[127, 255, 0]]);
        assert_eq!(boxes(half, &[half], (3, 1)), [[63, 255, 0]]);
        assert_eq!(boxes([0.0, 0.0, 0.5, 1.0], &[half], (3, 1)), [[0, 0, 0]]);
        assert_eq!(times(&[vec![127, 255, 9]], &[vec![127, 3, 0]]), [[63, 3, 0]]);
    }
}
