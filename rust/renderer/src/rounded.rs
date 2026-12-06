//! Integer scanline geometry matching the stable renderer's filled corners.
pub(super) struct RoundedRect {
    width: i32,
    height: i32,
    half: i32,
    full_y: bool,
    ellipse: bool,
    corners: Vec<(i32, i32)>,
    radius: i32,
    outline: std::cell::OnceCell<Vec<i32>>,
    geometric: bool,
}

impl RoundedRect {
    pub fn new(width: i32, height: i32, radius: i32) -> Self {
        let width = width.max(0);
        let height = height.max(0);
        let mut diameter = (width - 1)
            .min(height - 1)
            .min(radius.max(0).saturating_mul(2));
        let full_x = diameter >= width - 2;
        if full_x {
            diameter = width - 1;
        }
        let full_y = diameter >= height - 2;
        if full_y {
            diameter = height - 1;
        }
        let ellipse = full_x && full_y;
        let geometric = diameter > 8192;
        let corners = if width <= 0 || height <= 0 || diameter <= 0 || geometric {
            Vec::new()
        } else if ellipse {
            ellipse_spans(width, height)
        } else {
            ellipse_spans(diameter + 1, diameter + 1)
        };
        Self {
            outline: std::cell::OnceCell::new(),
            width,
            height,
            half: diameter / 2,
            full_y,
            ellipse,
            corners,
            radius: radius.clamp(0, width.min(height) / 2),
            geometric,
        }
    }

    pub fn border_one(&self, x: i32, y: i32) -> Option<bool> {
        if self.geometric {
            return None;
        }
        let outline = self.outline.get_or_init(|| {
            if self.corners.is_empty() {
                Vec::new()
            } else if self.ellipse {
                ellipse_outline(self.width, self.height)
            } else {
                let diameter = self.corners.len() as i32;
                ellipse_outline(diameter, diameter)
            }
        });
        if y == 0 || y == self.height - 1 {
            return Some(true);
        }
        if outline.is_empty() {
            return Some(x == 0 || x == self.width - 1);
        }
        let edge_y = y.min(self.height - 1 - y);
        if !self.ellipse && !self.full_y && edge_y > self.half {
            return Some(x == 0 || x == self.width - 1);
        }
        let row = if self.ellipse || self.full_y {
            y
        } else {
            edge_y
        };
        let edge = outline[row as usize];
        Some(x <= edge || x >= self.width - 1 - edge)
    }

    pub fn contains(&self, x: i32, y: i32) -> bool {
        if self.width == 1 && self.height == 1 {
            return false;
        }
        if x < 0 || y < 0 || x >= self.width || y >= self.height {
            return false;
        }
        // Legacy JSON may contain huge geometry. Keep its previous bounded
        // point predicate rather than allocating a source-sized scanline table.
        if self.geometric {
            let r = self.radius;
            if r == 0 || (x >= r && x < self.width - r) || (y >= r && y < self.height - r) {
                return true;
            }
            let cx = if x < r { r } else { self.width - r - 1 };
            let cy = if y < r { r } else { self.height - r - 1 };
            let dx = i64::from(x - cx);
            let dy = i64::from(y - cy);
            return dx * dx + dy * dy <= i64::from(r) * i64::from(r);
        }
        self.span(y)
            .is_some_and(|(left, right)| x >= left && x <= right)
    }

    pub fn span(&self, y: i32) -> Option<(i32, i32)> {
        if y < 0 || y >= self.height || self.width == 0 || (self.width == 1 && self.height == 1) {
            return None;
        }
        if self.geometric {
            let (mut left, mut right) = (0, self.width / 2);
            while left < right {
                let middle = i32::midpoint(left, right);
                if self.contains(middle, y) {
                    right = middle;
                } else {
                    left = middle + 1;
                }
            }
            return Some((left, self.width - 1 - left));
        }
        if self.corners.is_empty() {
            return Some((0, self.width - 1));
        }
        if self.ellipse {
            return Some(self.corners[y as usize]);
        }
        let edge_y = y.min(self.height - 1 - y);
        if !self.full_y && edge_y > self.half {
            return Some((0, self.width - 1));
        }
        let row = if self.full_y { y } else { edge_y };
        let left = self.corners[row as usize].0;
        Some((left, self.width - 1 - left))
    }
}

fn ellipse_spans(width: i32, height: i32) -> Vec<(i32, i32)> {
    let a = i64::from(width - 1);
    let b = i64::from(height - 1);
    let mut spans = vec![(width, -1); height as usize];
    if a == 0 || b == 0 {
        return vec![(0, width - 1); height as usize];
    }
    let (mut x, mut y) = (a, b % 2);
    loop {
        let left = ((a - x) / 2) as i32;
        let right = i64::midpoint(a, x) as i32;
        for row in [(b - y) / 2, i64::midpoint(b, y)] {
            let span = &mut spans[row as usize];
            span.0 = span.0.min(left);
            span.1 = span.1.max(right);
        }
        if x == a % 2 && y == b {
            break;
        }
        let deviation = |x: i64, y: i64| {
            (i128::from(x * x) * i128::from(b * b) + i128::from(y * y) * i128::from(a * a)
                - i128::from(a * a) * i128::from(b * b))
            .abs()
        };
        let mut best = None;
        for candidate in [(x, y + 2), (x - 2, y + 2), (x - 2, y)] {
            if candidate.0 < a % 2 || candidate.1 > b {
                continue;
            }
            let error = deviation(candidate.0, candidate.1);
            if best.is_none_or(|(_, previous)| error < previous) {
                best = Some((candidate, error));
            }
        }
        (x, y) = best.expect("ellipse path has a forward step").0;
    }
    spans
}

fn ellipse_outline(width: i32, height: i32) -> Vec<i32> {
    let a = i64::from(width - 1);
    let b = i64::from(height - 1);
    let mut spans = vec![-1; height as usize];
    if a == 0 || b == 0 {
        return vec![0; height as usize];
    }
    let (mut x, mut y) = (a, b % 2);
    loop {
        let left = ((a - x) / 2) as i32;

        for row in [(b - y) / 2, i64::midpoint(b, y)] {
            let span = &mut spans[row as usize];
            *span = (*span).max(left);
        }
        if x == a % 2 && y == b {
            break;
        }
        let deviation = |x: i64, y: i64| {
            (i128::from(x * x) * i128::from(b * b) + i128::from(y * y) * i128::from(a * a)
                - i128::from(a * a) * i128::from(b * b))
            .abs()
        };
        let mut best = None;
        for candidate in [(x, y + 2), (x - 2, y + 2), (x - 2, y)] {
            if candidate.0 < a % 2 || candidate.1 > b {
                continue;
            }
            let error = deviation(candidate.0, candidate.1);
            if best.is_none_or(|(_, previous)| error < previous) {
                best = Some((candidate, error));
            }
        }
        (x, y) = best.expect("ellipse path has a forward step").0;
    }
    spans
}

#[cfg(test)]
mod tests {
    use super::*;
    use sha2::{Digest, Sha256};
    #[test]
    fn one_pixel_outlines_match_2048_independent_pillow_shapes() {
        let cases: Vec<serde_json::Value> =
            serde_json::from_str(include_str!("../fixtures/rounded-outline-one.json")).unwrap();
        for case in cases {
            let width = case["width"].as_i64().unwrap() as i32;
            let height = case["height"].as_i64().unwrap() as i32;
            let shape = RoundedRect::new(width, height, case["radius"].as_i64().unwrap() as i32);
            let mut pixels = Vec::new();
            for y in 0..height {
                for x in 0..width {
                    pixels.push(if shape.contains(x, y) || (width == 1 && height == 1) {
                        if shape.border_one(x, y).unwrap() {
                            255_u8
                        } else {
                            80
                        }
                    } else {
                        0
                    });
                }
            }
            assert_eq!(
                format!("{:x}", Sha256::digest(pixels)),
                case["sha256"].as_str().unwrap(),
                "{case}"
            );
        }
    }
    #[test]
    fn malformed_and_huge_legacy_geometry_cannot_allocate_unbounded_span_tables() {
        for (width, height, radius) in [
            (i32::MAX, i32::MAX, i32::MAX),
            (i32::MIN, i32::MIN, i32::MAX),
            (0, 12, 0),
            (12, 0, 5),
        ] {
            let shape = RoundedRect::new(width, height, radius);
            assert!(shape.corners.len() <= 8193);
            assert!(!shape.contains(-1, -1));
            let _ = shape.contains(0, 0);
        }
    }
    #[test]
    fn filled_corner_spans_match_independent_pillow_captures() {
        let cases: Vec<serde_json::Value> =
            serde_json::from_str(include_str!("../fixtures/rounded-fill.json")).unwrap();
        for case in cases {
            let width = i32::try_from(case["width"].as_i64().unwrap()).unwrap();
            let height = i32::try_from(case["height"].as_i64().unwrap()).unwrap();
            let radius = i32::try_from(case["radius"].as_i64().unwrap()).unwrap();
            let shape = RoundedRect::new(width, height, radius);
            let pixels: Vec<u8> = (0..height)
                .flat_map(|y| (0..width).map(move |x| (x, y)))
                .map(|(x, y)| if shape.contains(x, y) { 255 } else { 0 })
                .collect();
            assert_eq!(
                format!("{:x}", Sha256::digest(pixels)),
                case["sha256"].as_str().unwrap(),
                "{width}x{height}, radius {radius}"
            );
        }
    }
}
