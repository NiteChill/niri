//! Liquid glass: the rounded rectangles ("lenses") a surface's blur region is made of.
//!
//! Clients send rounded shapes as a staircase of thin rects (Qt's QRegion, one row per logical
//! pixel along the corners). The glass shader needs the shape itself: each connected group of
//! rects becomes its bounding box plus the corner radius that best fits its stairs.

use smithay::utils::{Logical, Rectangle};

/// One lens, in the same (surface-local, logical) coordinates as the region's rects.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct GlassShape {
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
    pub radius: f64,
}

/// Recovers the rounded rectangles from non-overlapping region rects (as made by
/// `region_to_non_overlapping_rects`: bands sorted by y, each band's spans sorted by x).
pub fn shapes_from_rects(rects: &[Rectangle<i32, Logical>]) -> Vec<GlassShape> {
    // Union-find over rects that touch: one band directly above another with overlapping x.
    let n = rects.len();
    let mut parent: Vec<usize> = (0..n).collect();
    fn find(parent: &mut [usize], mut i: usize) -> usize {
        while parent[i] != i {
            parent[i] = parent[parent[i]];
            i = parent[i];
        }
        i
    }
    for i in 0..n {
        let a = rects[i];
        for j in (i + 1)..n {
            let b = rects[j];
            let touch_v = a.loc.y + a.size.h == b.loc.y || b.loc.y + b.size.h == a.loc.y;
            let overlap_x = a.loc.x < b.loc.x + b.size.w && b.loc.x < a.loc.x + a.size.w;
            // Side by side in one band (a span split by another shape's): touching edges.
            let touch_h = a.loc.y == b.loc.y
                && (a.loc.x + a.size.w == b.loc.x || b.loc.x + b.size.w == a.loc.x);
            if (touch_v && overlap_x) || touch_h {
                let (ra, rb) = (find(&mut parent, i), find(&mut parent, j));
                if ra != rb {
                    parent[ra] = rb;
                }
            }
        }
    }

    let mut groups: Vec<(usize, Vec<Rectangle<i32, Logical>>)> = Vec::new();
    for i in 0..n {
        let root = find(&mut parent, i);
        match groups.iter_mut().find(|(r, _)| *r == root) {
            Some((_, v)) => v.push(rects[i]),
            None => groups.push((root, vec![rects[i]])),
        }
    }

    groups.into_iter().map(|(_, g)| fit_shape(&g)).collect()
}

/// The bounding box of a group and the corner radius whose circle best matches its stairs.
fn fit_shape(group: &[Rectangle<i32, Logical>]) -> GlassShape {
    let x0 = group.iter().map(|r| r.loc.x).min().unwrap();
    let y0 = group.iter().map(|r| r.loc.y).min().unwrap();
    let x1 = group.iter().map(|r| r.loc.x + r.size.w).max().unwrap();
    let y1 = group.iter().map(|r| r.loc.y + r.size.h).max().unwrap();
    let (w, h) = ((x1 - x0) as f64, (y1 - y0) as f64);

    // Per row (1 logical px), how far the shape starts in from the left and ends in from the
    // right; rows measured from the nearer of the top or bottom edge.
    let mut samples: Vec<(f64, f64)> = Vec::new();
    for r in group {
        for row in r.loc.y..r.loc.y + r.size.h {
            let from_top = (row - y0) as f64 + 0.5;
            let from_bottom = (y1 - row) as f64 - 0.5;
            let d = from_top.min(from_bottom);
            // Spans of this row (a group can have more than one rect on a row only if split).
            let (mut lo, mut hi) = (i32::MAX, i32::MIN);
            for s in group {
                if s.loc.y <= row && row < s.loc.y + s.size.h {
                    lo = lo.min(s.loc.x);
                    hi = hi.max(s.loc.x + s.size.w);
                }
            }
            let inset = ((lo - x0) + (x1 - hi)) as f64 / 2.;
            samples.push((d, inset));
        }
    }

    let max_r = w.min(h) / 2.;
    let error = |radius: f64| -> f64 {
        samples
            .iter()
            .map(|&(d, inset)| {
                let ideal = if d < radius {
                    let dy = radius - d;
                    radius - (radius * radius - dy * dy).max(0.).sqrt()
                } else {
                    0.
                };
                // Rows are whole pixels: the client rounds the ideal inset.
                let e = inset - ideal.round();
                e * e
            })
            .sum()
    };

    let mut best = (0., error(0.));
    let mut radius = 0.5;
    while radius <= max_r + 1e-9 {
        let e = error(radius);
        if e < best.1 - 1e-9 {
            best = (radius, e);
        }
        radius += 0.5;
    }

    GlassShape {
        x: x0 as f64,
        y: y0 as f64,
        w,
        h,
        radius: best.0,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rect(x: i32, y: i32, w: i32, h: i32) -> Rectangle<i32, Logical> {
        Rectangle::new((x, y).into(), (w, h).into())
    }

    /// A rounded rect as a staircase, the way a client would send it.
    fn staircase(x: i32, y: i32, w: i32, h: i32, r: f64) -> Vec<Rectangle<i32, Logical>> {
        let mut out = Vec::new();
        for row in 0..h {
            let d = (row as f64 + 0.5).min(h as f64 - row as f64 - 0.5);
            let inset = if d < r {
                let dy = r - d;
                (r - (r * r - dy * dy).max(0.).sqrt()).round() as i32
            } else {
                0
            };
            out.push(rect(x + inset, y + row, w - 2 * inset, 1));
        }
        out
    }

    #[test]
    fn plain_rect() {
        let s = shapes_from_rects(&[rect(0, 0, 1536, 38)]);
        assert_eq!(s.len(), 1);
        assert_eq!(s[0].radius, 0.);
        assert_eq!((s[0].w, s[0].h), (1536., 38.));
    }

    #[test]
    fn rounded_rect_radius() {
        for r in [8., 14., 16., 28.] {
            let s = shapes_from_rects(&staircase(100, 50, 340, 70, r));
            assert_eq!(s.len(), 1);
            assert!((s[0].radius - r).abs() <= 1., "fitted {} for {}", s[0].radius, r);
            assert_eq!((s[0].x, s[0].y, s[0].w, s[0].h), (100., 50., 340., 70.));
        }
    }

    #[test]
    fn pill() {
        let s = shapes_from_rects(&staircase(0, 0, 440, 52, 26.));
        assert_eq!(s.len(), 1);
        assert!((s[0].radius - 26.).abs() <= 1., "fitted {}", s[0].radius);
    }

    #[test]
    fn two_shapes_apart() {
        let mut rects = staircase(0, 0, 200, 60, 14.);
        rects.extend(staircase(0, 100, 200, 60, 28.));
        let s = shapes_from_rects(&rects);
        assert_eq!(s.len(), 2);
    }

    #[test]
    fn real_dock_region() {
        // What the shell sent for the dock (wl_region.add rows, merged per band).
        let rows = [
            (611, 887, 314, 1), (608, 888, 320, 1), (607, 889, 323, 1), (605, 890, 326, 1),
            (604, 891, 328, 1), (603, 892, 330, 1), (602, 893, 332, 1), (601, 894, 334, 1),
            (601, 895, 335, 1), (600, 896, 337, 1), (599, 897, 338, 1), (599, 898, 339, 2),
            (598, 900, 340, 45), (599, 945, 339, 2), (599, 947, 338, 1), (600, 948, 337, 1),
            (601, 949, 335, 1), (601, 950, 334, 1), (602, 951, 332, 1), (603, 952, 330, 1),
            (604, 953, 328, 1), (605, 954, 326, 1), (607, 955, 323, 1), (608, 956, 320, 1),
        ];
        let rects: Vec<_> = rows.iter().map(|&(x, y, w, h)| rect(x, y, w, h)).collect();
        let s = shapes_from_rects(&rects);
        assert_eq!(s.len(), 1);
        assert!((s[0].radius - 16.).abs() <= 1.5, "fitted {}", s[0].radius);
    }
}
