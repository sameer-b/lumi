//! Reference-compatible integer drawing with independent primitive/widget captures.
//! Upstream attribution is retained in ../NOTICE-Pillow.
// Exact equality and half sums deliberately follow the reference's raster rules.
#![allow(clippy::float_cmp, clippy::manual_midpoint)]
use super::Surface;

fn put(surface: &mut Surface, x: i32, y: i32, color: [u8; 4]) {
    if x < 0 || y < 0 || x >= surface.width as i32 || y >= surface.height as i32 {
        return;
    }
    let offset = (y as usize * surface.width as usize + x as usize) * 4;
    surface.pixels[offset..offset + 4].copy_from_slice(&color);
}
fn horizontal(surface: &mut Surface, left: i32, y: i32, right: i32, color: [u8; 4]) {
    if y < 0 || y >= surface.height as i32 {
        return;
    }
    for x in left.max(0)..=right.min(surface.width as i32 - 1) {
        put(surface, x, y, color);
    }
}
fn thin(surface: &mut Surface, a: (i32, i32), b: (i32, i32), color: [u8; 4]) {
    let (mut x, mut y) = a;
    let (x1, y1) = b;
    let (dx, dy) = ((x1 - x).abs(), (y1 - y).abs());
    let (xs, ys) = (if x1 < x { -1 } else { 1 }, if y1 < y { -1 } else { 1 });
    if dy == 0 {
        horizontal(surface, x.min(x1), y, x.max(x1), color);
        return;
    }
    if dx > dy {
        let mut error = 2 * dy - dx;
        for _ in 0..dx {
            put(surface, x, y, color);
            if error >= 0 {
                y += ys;
                error -= 2 * dx;
            }
            error += 2 * dy;
            x += xs;
        }
    } else {
        let mut error = 2 * dx - dy;
        for _ in 0..dy {
            put(surface, x, y, color);
            if error >= 0 {
                x += xs;
                error -= 2 * dy;
            }
            error += 2 * dx;
            y += ys;
        }
    }
    put(surface, x1, y1, color);
}
fn round_up(value: f64) -> i32 {
    value.round() as i32
}
fn round_down(value: f64) -> i32 {
    if value >= 0.0 {
        (value - 0.5).ceil() as i32
    } else {
        -((value.abs() - 0.5).ceil() as i32)
    }
}
#[derive(Clone, Copy)]
struct Edge {
    x0: i32,
    y0: i32,
    xmin: i32,
    xmax: i32,
    ymin: i32,
    ymax: i32,
    dx: f32,
}
impl Edge {
    fn new(a: (i32, i32), b: (i32, i32)) -> Self {
        Self {
            x0: a.0,
            y0: a.1,
            xmin: a.0.min(b.0),
            xmax: a.0.max(b.0),
            ymin: a.1.min(b.1),
            ymax: a.1.max(b.1),
            dx: if a.1 == b.1 {
                0.0
            } else {
                (b.0 - a.0) as f32 / (b.1 - a.1) as f32
            },
        }
    }
    fn at(self, y: i32) -> f32 {
        (y - self.y0) as f32 * self.dx + self.x0 as f32
    }
}
fn polygon_edges(surface: &mut Surface, edges: &[Edge], color: [u8; 4]) {
    let mut minimum = surface.height as i32 - 1;
    let mut maximum = 0;
    let mut active = Vec::new();
    for edge in edges {
        minimum = minimum.min(edge.ymin);
        maximum = maximum.max(edge.ymax);
        if edge.ymin == edge.ymax {
            horizontal(surface, edge.xmin, edge.ymin, edge.xmax, color);
        } else {
            active.push(*edge);
        }
    }
    minimum = minimum.max(0);
    maximum = maximum.min(surface.height as i32);
    for y in minimum..=maximum {
        let mut intersections = Vec::with_capacity(active.len() * 2);
        for (index, edge) in active.iter().enumerate() {
            if y < edge.ymin || y > edge.ymax {
                continue;
            }
            let mut x = edge.at(y);
            if y == edge.ymax && y < maximum {
                intersections.push(x);
            } else if (y == edge.ymin || y == edge.ymax) && edge.dx != 0.0 {
                for other in &active[..index] {
                    if (y != other.ymin && y != other.ymax)
                        || other.dx == 0.0
                        || x.round() != other.at(y).round()
                    {
                        continue;
                    }
                    let offset = if y == edge.ymax { -1 } else { 1 };
                    if y + offset < other.ymin || y + offset > other.ymax {
                        continue;
                    }
                    let (adjacent, other_adjacent) = (edge.at(y + offset), other.at(y + offset));
                    if x > adjacent + 1.0 && x > other_adjacent + 1.0 {
                        x = adjacent.max(other_adjacent).round() + 1.0;
                    } else if x < adjacent - 1.0 && x < other_adjacent - 1.0 {
                        x = adjacent.min(other_adjacent).round() - 1.0;
                    }
                    break;
                }
            }
            intersections.push(x);
        }
        intersections.sort_by(f32::total_cmp);
        for pair in intersections.as_chunks::<2>().0 {
            horizontal(
                surface,
                round_up(f64::from(pair[0])),
                y,
                round_down(f64::from(pair[1])),
                color,
            );
        }
    }
}
pub(super) fn polygon(surface: &mut Surface, points: &[(i32, i32)], color: [u8; 4]) {
    if points.len() < 2 || points.len() > 2048 {
        return;
    }
    let mut edges: Vec<Edge> = Vec::with_capacity(points.len());
    for (index, pair) in points.windows(2).enumerate() {
        let (a, b) = (pair[0], pair[1]);
        if a.1 == b.1 && index > 0 && a.1 == points[index - 1].1 {
            let last = edges.last_mut().expect("a previous segment exists");
            if b.0 > a.0 && a.0 > points[index - 1].0 {
                last.xmax = b.0;
                continue;
            }
            if b.0 < a.0 && a.0 < points[index - 1].0 {
                last.xmin = b.0;
                continue;
            }
        }
        edges.push(Edge::new(a, b));
    }
    if points.last() != points.first() {
        edges.push(Edge::new(*points.last().unwrap(), points[0]));
    }
    polygon_edges(surface, &edges, color);
}
fn wide(surface: &mut Surface, a: (i32, i32), b: (i32, i32), width: i32, color: [u8; 4]) {
    let (dx, dy) = (b.0 - a.0, b.1 - a.1);
    if dx == 0 && dy == 0 {
        put(surface, a.0, a.1, color);
        return;
    }
    let length = f64::from(dx).hypot(f64::from(dy));
    let half = f64::from(width - 1) / 2.0;
    let (minimum, maximum) = (
        f64::from(round_down(half)) / length,
        f64::from(round_up(half)) / length,
    );
    let (xmin, xmax) = (
        round_down(minimum * f64::from(dy)),
        round_down(maximum * f64::from(dy)),
    );
    let (ymin, ymax) = (
        round_down(minimum * f64::from(dx)),
        round_down(maximum * f64::from(dx)),
    );
    let vertices = [
        (a.0 - xmin, a.1 + ymax),
        (b.0 - xmin, b.1 + ymax),
        (b.0 + xmax, b.1 - ymin),
        (a.0 + xmax, a.1 - ymin),
    ];
    let edges = [
        Edge::new(vertices[0], vertices[1]),
        Edge::new(vertices[1], vertices[2]),
        Edge::new(vertices[2], vertices[3]),
        Edge::new(vertices[3], vertices[0]),
    ];
    polygon_edges(surface, &edges, color);
}
pub(super) fn lines(surface: &mut Surface, points: &[(f64, f64)], width: i32, color: [u8; 4]) {
    if points.is_empty()
        || points.len() > 2048
        || width == 0
        || points.iter().any(|(x, y)| !x.is_finite() || !y.is_finite())
    {
        return;
    }
    let coords: Vec<_> = points
        .iter()
        .map(|(x, y)| {
            (
                x.clamp(-65_536.0, 65_536.0) as i32,
                y.clamp(-65_536.0, 65_536.0) as i32,
            )
        })
        .collect();
    for pair in coords.windows(2) {
        if width <= 1 {
            thin(surface, pair[0], pair[1], color);
        } else {
            wide(surface, pair[0], pair[1], width.min(480), color);
        }
    }
    if width <= 1 {
        let last = coords.last().unwrap();
        put(surface, last.0, last.1, color);
    }
}
// Doubled integer coordinates keep odd and even diameters on the same grid.
fn quarter(a: i32, b: i32) -> Vec<(i32, i32)> {
    if a < 0 || b < 0 {
        return Vec::new();
    }
    let (mut x, mut y) = (a, b % 2);
    let mut result = Vec::new();
    let delta = |x: i32, y: i32| {
        let (a, b, x, y) = (i128::from(a), i128::from(b), i128::from(x), i128::from(y));
        (a * a * y * y + b * b * x * x - a * a * b * b).abs()
    };
    loop {
        result.push((x, y));
        if x == a % 2 && y == b {
            break;
        }
        let (mut nx, mut ny) = (x, y + 2);
        let mut error = delta(nx, ny);
        if nx > 1 {
            let candidate = delta(x - 2, y + 2);
            if error > candidate {
                nx = x - 2;
                ny = y + 2;
                error = candidate;
            }
            if error > delta(x - 2, y) {
                nx = x - 2;
                ny = y;
            }
        }
        (x, y) = (nx, ny);
    }
    result
}
fn ellipse_segments(diameter_x: i32, diameter_y: i32, width: i32) -> Vec<(i32, i32, i32)> {
    if diameter_x < 0
        || diameter_y < 0
        || diameter_x > 32768
        || diameter_y > 32768
        || !(1..=65536).contains(&width)
    {
        return Vec::new();
    }
    let outer = quarter(diameter_x, diameter_y);
    let inner = quarter(diameter_x - 2 * (width - 1), diameter_y - 2 * (width - 1));
    let (mut outer_index, mut inner_index) = (1, 0);
    let (mut right, mut py) = outer[0];
    let mut previous_left = diameter_x % 2;
    let mut result = Vec::new();
    loop {
        let row = py;
        let outer_right = right;
        let mut inner_left = previous_left;
        while outer_index < outer.len() && outer[outer_index].1 <= row {
            outer_index += 1;
        }
        let finished = outer_index == outer.len();
        if !finished {
            (right, py) = outer[outer_index];
            outer_index += 1;
        }
        while inner_index < inner.len() && inner[inner_index].1 <= row {
            inner_left = inner[inner_index].0;
            inner_index += 1;
        }
        previous_left = if inner_index == inner.len() {
            diameter_x % 2
        } else {
            let inner_x = inner[inner_index].0;
            inner_index += 1;
            inner_x
        };
        if (inner_left > 0 || inner_left < outer_right) && row > 0 {
            result.push((
                if inner_left == 0 { 2 } else { inner_left },
                row,
                outer_right,
            ));
        }
        if row > 0 {
            result.push((-outer_right, row, -inner_left));
        }
        if inner_left > 0 || inner_left < outer_right {
            result.push((
                if inner_left == 0 { 2 } else { inner_left },
                -row,
                outer_right,
            ));
        }
        result.push((-outer_right, -row, -inner_left));
        if finished {
            break;
        }
    }
    result
}
pub(super) fn ellipse(surface: &mut Surface, bounds: [f64; 4], width: Option<i32>, color: [u8; 4]) {
    if bounds.iter().any(|v| !v.is_finite() || v.abs() > 65536.0) {
        return;
    }
    let [x0, y0, x1, y1] = bounds.map(|v| v as i32);
    let (a, b) = (x1 - x0, y1 - y0);
    for (left, y, right) in ellipse_segments(a, b, width.unwrap_or(a + b)) {
        horizontal(
            surface,
            x0 + (left + a) / 2,
            y0 + (y + b) / 2,
            x0 + (right + a) / 2,
            color,
        );
    }
}
fn clip_half(left: i32, y: i32, right: i32, a: f64, b: f64) -> Option<(i32, i32)> {
    let (mut left, mut right) = (left, right);
    if a.abs() < 1e-9 {
        if b * f64::from(y) < -1e-9 {
            return None;
        }
    } else {
        let intersection = -b * f64::from(y) / a;
        if a * f64::from(left) + b * f64::from(y) < 1e-9 {
            left = f64::from(left).max(intersection).round() as i32;
        }
        if a * f64::from(right) + b * f64::from(y) < 1e-9 {
            right = f64::from(right).min(intersection).round() as i32;
        }
    }
    (left <= right).then_some((left, right))
}
fn pie_with_width(
    surface: &mut Surface,
    bounds: [f64; 4],
    start: f64,
    end: f64,
    color: [u8; 4],
    width: Option<i32>,
) {
    if bounds.iter().any(|v| !v.is_finite() || v.abs() > 65536.0)
        || !start.is_finite()
        || !end.is_finite()
    {
        return;
    }
    let (mut start, mut end) = (start as f32, end as f32);
    if end - start >= 360.0 {
        ellipse(surface, bounds, width, color);
        return;
    }
    start = if start < 0.0 {
        360.0 - (-start % 360.0)
    } else {
        start
    } % 360.0;
    end = start
        + if end < start {
            360.0 - (start - end) % 360.0
        } else {
            end - start
        } % 360.0;
    if start == end {
        return;
    }
    let [x0, y0, x1, y1] = bounds.map(|v| v as i32);
    let (a, b) = (x1 - x0, y1 - y0);
    let (sl, cl) = f64::from(start).to_radians().sin_cos();
    let (sr, cr) = f64::from(end).to_radians().sin_cos();
    let (xl, yl, xr, yr) = (
        f64::from(a) * cl,
        f64::from(b) * sl,
        f64::from(a) * cr,
        f64::from(b) * sr,
    );
    for (left, y, right) in ellipse_segments(a, b, width.unwrap_or(a + b)) {
        let l = clip_half(left, y, right, -yl, xl);
        let r = clip_half(left, y, right, yr, -xr);
        let segments = if end - start < 180.0 {
            match (l, r) {
                (Some((l0, l1)), Some((r0, r1))) if l0.max(r0) <= l1.min(r1) => {
                    vec![(l0.max(r0), l1.min(r1))]
                }
                _ => Vec::new(),
            }
        } else {
            l.into_iter().chain(r).collect()
        };
        for (mut left, mut right) in segments {
            if end - start < 90.0 {
                let Some(clipped) = clip_half(left, y, right, (xl + xr) / 2.0, (yl + yr) / 2.0)
                else {
                    continue;
                };
                (left, right) = clipped;
            }
            horizontal(
                surface,
                x0 + (left + a) / 2,
                y0 + (y + b) / 2,
                x0 + (right + a) / 2,
                color,
            );
        }
    }
}
fn pie(surface: &mut Surface, bounds: [f64; 4], start: f64, end: f64, color: [u8; 4]) {
    pie_with_width(surface, bounds, start, end, color, None);
}
pub(super) fn rounded_rectangle(
    surface: &mut Surface,
    rect: [i32; 4],
    radius: i32,
    fill: [u8; 4],
    outline: [u8; 4],
    width: i32,
) {
    let [x, y, box_width, box_height] = rect;
    if box_width < 1 || box_height < 1 || box_width > 8192 || box_height > 8192 {
        return;
    }
    let shape = super::rounded::RoundedRect::new(box_width, box_height, radius);
    for row in 0..box_height {
        if let Some((l, half)) = shape.span(row) {
            horizontal(surface, x + l, y + row, x + half, fill);
        }
    }
    if !(1..=480).contains(&width) {
        return;
    }
    let (x1, y1) = (x + box_width - 1, y + box_height - 1);
    let mut diameter = (box_width - 1)
        .min(box_height - 1)
        .min(radius.max(0).saturating_mul(2));
    let full_x = diameter >= box_width - 2;
    if full_x {
        diameter = box_width - 1;
    }
    let full_y = diameter >= box_height - 2;
    if full_y {
        diameter = box_height - 1;
    }
    if full_x && full_y {
        ellipse(
            surface,
            [f64::from(x), f64::from(y), f64::from(x1), f64::from(y1)],
            Some(width),
            outline,
        );
        return;
    }
    let mut rectangle = |bounds: [i32; 4]| {
        for row in bounds[1].min(bounds[3])..=bounds[1].max(bounds[3]) {
            horizontal(surface, bounds[0], row, bounds[2], outline);
        }
    };
    if diameter == 0 {
        for inset in 0..width {
            horizontal(surface, x, y + inset, x1, outline);
            horizontal(surface, x, y1 - inset, x1, outline);
            let (start, end) = (y + width, y1 - width + 1);
            let step = if end > start { 1 } else { -1 };
            let mut row = start;
            while row != end {
                put(surface, x + inset, row, outline);
                put(surface, x1 - inset, row, outline);
                row += step;
            }
        }
        return;
    }
    let half = diameter / 2;
    if !full_x {
        rectangle([x + half + 1, y, x1 - half - 1, y + width - 1]);
        rectangle([x + half + 1, y1 - width + 1, x1 - half - 1, y1]);
    }
    if !full_y {
        rectangle([x, y + half + 1, x + width - 1, y1 - half - 1]);
        rectangle([x1 - width + 1, y + half + 1, x1, y1 - half - 1]);
    }
    let parts = if full_x {
        vec![
            ([x, y, x + diameter, y + diameter], 180.0, 360.0),
            ([x, y1 - diameter, x + diameter, y1], 0.0, 180.0),
        ]
    } else if full_y {
        vec![
            ([x, y, x + diameter, y + diameter], 90.0, 270.0),
            ([x1 - diameter, y, x1, y + diameter], 270.0, 450.0),
        ]
    } else {
        vec![
            ([x, y, x + diameter, y + diameter], 180.0, 270.0),
            ([x1 - diameter, y, x1, y + diameter], 270.0, 360.0),
            ([x1 - diameter, y1 - diameter, x1, y1], 0.0, 90.0),
            ([x, y1 - diameter, x + diameter, y1], 90.0, 180.0),
        ]
    };
    for (bounds, start, end) in parts {
        pie_with_width(
            surface,
            bounds.map(f64::from),
            start,
            end,
            outline,
            Some(width),
        );
    }
}
pub(super) fn curved_lines(
    surface: &mut Surface,
    points: &[(f64, f64)],
    width: i32,
    color: [u8; 4],
) {
    lines(surface, points, width, color);
    if width <= 4 || width > 480 || points.len() > 2048 {
        return;
    }
    for triple in points.windows(3) {
        let point = triple[1];
        let angle = |a: (f64, f64), b: (f64, f64)| {
            (b.0 - a.0).atan2(a.1 - b.1).to_degrees().rem_euclid(360.0)
        };
        let (a, b) = (angle(triple[0], point), angle(point, triple[2]));
        if a == b {
            continue;
        }
        let flipped = (b > a && b - 180.0 > a) || (b < a && b + 180.0 > a);
        let half = f64::from(width) / 2.0 - 1.0;
        let bounds = [
            point.0 - half,
            point.1 - half,
            point.0 + half,
            point.1 + half,
        ];
        let (start, end) = if flipped {
            (b, a)
        } else {
            (a - 180.0, b - 180.0)
        };
        pie(surface, bounds, start, end, color);
        if width > 8 {
            let coord = |angle: f64| {
                let (sin, cos) = (angle - 90.0).to_radians().sin_cos();
                (
                    point.0 + (half * cos).trunc(),
                    point.1 + (half * sin).trunc(),
                )
            };
            let offset = if flipped { 90.0 } else { -90.0 };
            lines(
                surface,
                &[coord(a + offset), point, coord(b + offset)],
                3,
                color,
            );
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::Value;
    use sha2::{Digest, Sha256};
    fn points(case: &Value) -> Vec<(f64, f64)> {
        case["points"]
            .as_array()
            .unwrap()
            .iter()
            .map(|point| (point[0].as_f64().unwrap(), point[1].as_f64().unwrap()))
            .collect()
    }
    fn mask(surface: &Surface) -> Vec<u8> {
        surface
            .pixels
            .as_chunks::<4>()
            .0
            .iter()
            .map(|pixel| pixel[3])
            .collect()
    }
    #[test]
    fn rounded_borders_match_independent_reference_masks() {
        let cases: Vec<Value> =
            serde_json::from_str(include_str!("../fixtures/rounded-outlines-wide.json")).unwrap();
        for case in cases {
            let mut surface = Surface::new(64, 64).unwrap();
            rounded_rectangle(
                &mut surface,
                std::array::from_fn(|i| case["rect"][i].as_i64().unwrap() as i32),
                case["radius"].as_i64().unwrap() as i32,
                [0, 0, 0, 80],
                [255; 4],
                case["width"].as_i64().unwrap() as i32,
            );
            assert_eq!(
                format!("{:x}", Sha256::digest(mask(&surface))),
                case["sha256"].as_str().unwrap(),
                "{case}"
            );
        }
    }
    #[test]
    fn invalid_geometry_is_bounded_and_leaves_the_destination_unchanged() {
        let mut surface = Surface::new(16, 16).unwrap();
        for bounds in [
            [0.0, 0.0, f64::INFINITY, 4.0],
            [f64::NAN, 0.0, 1.0, 1.0],
            [0.0, 0.0, 1e12, 1e12],
            [8.0, 8.0, 2.0, 2.0],
        ] {
            ellipse(&mut surface, bounds, None, [255; 4]);
        }
        curved_lines(&mut surface, &[(f64::NAN, 0.0), (4.0, 4.0)], 12, [255; 4]);
        assert_eq!(ellipse_segments(i32::MAX, i32::MAX, 2), []);
        assert_eq!(ellipse_segments(2, 2, i32::MAX), []);
        assert!(surface.pixels.iter().all(|v| *v == 0));
        // A large but supported legacy circle requires only bounded scanlines.
        assert!(ellipse_segments(20000, 20000, 40000).len() <= 40004);
    }
    #[test]
    fn curved_joins_match_1024_independent_pillow_masks() {
        let cases: Vec<Value> =
            serde_json::from_str(include_str!("../fixtures/drawing-joins.json")).unwrap();
        for case in cases {
            let mut surface = Surface::new(64, 64).unwrap();
            curved_lines(
                &mut surface,
                &points(&case),
                case["width"].as_i64().unwrap() as i32,
                [255; 4],
            );
            assert_eq!(
                format!("{:x}", Sha256::digest(mask(&surface))),
                case["sha256"].as_str().unwrap(),
                "{case}"
            );
        }
    }
    #[test]
    fn ellipses_match_2048_independent_pillow_masks() {
        let cases: Vec<Value> =
            serde_json::from_str(include_str!("../fixtures/drawing-ellipses.json")).unwrap();
        for case in cases {
            let mut surface = Surface::new(64, 64).unwrap();
            let bounds = std::array::from_fn(|i| case["bounds"][i].as_f64().unwrap());
            ellipse(
                &mut surface,
                bounds,
                case["width"].as_i64().map(|v| v as i32),
                [255; 4],
            );
            assert_eq!(
                format!("{:x}", Sha256::digest(mask(&surface))),
                case["sha256"].as_str().unwrap(),
                "{case}"
            );
        }
    }
    #[test]
    fn line_segments_match_1024_independent_pillow_masks() {
        let cases: Vec<Value> =
            serde_json::from_str(include_str!("../fixtures/drawing-lines.json")).unwrap();
        for case in cases {
            let mut surface = Surface::new(64, 64).unwrap();
            lines(
                &mut surface,
                &points(&case),
                case["width"].as_i64().unwrap() as i32,
                [255; 4],
            );
            assert_eq!(
                format!("{:x}", Sha256::digest(mask(&surface))),
                case["sha256"].as_str().unwrap(),
                "{case}"
            );
        }
    }
    #[test]
    fn polygons_match_256_independent_pillow_masks() {
        let cases: Vec<Value> =
            serde_json::from_str(include_str!("../fixtures/drawing-polygons.json")).unwrap();
        for case in cases {
            let mut surface = Surface::new(64, 64).unwrap();
            let coords: Vec<_> = points(&case)
                .into_iter()
                .map(|(x, y)| (x as i32, y as i32))
                .collect();
            polygon(&mut surface, &coords, [255; 4]);
            assert_eq!(
                format!("{:x}", Sha256::digest(mask(&surface))),
                case["sha256"].as_str().unwrap(),
                "{case}"
            );
        }
    }
}
