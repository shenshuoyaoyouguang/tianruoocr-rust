use image::{GrayImage, Luma, Rgb, RgbImage, imageops::interpolate_bilinear};
use imageproc::{
    contours::{BorderType, Contour, find_contours},
    geometry::{contour_area, min_area_rect},
    point::Point as Pixel,
};
use tianruo_core::{OcrControl, OcrError, OcrOptions, OcrStage, Point};
use tianruo_onnx::OnnxSession;

pub(super) fn normalize(
    image: &RgbImage,
    options: OcrOptions,
    input: &mut Vec<f32>,
) -> (usize, usize, f32, f32) {
    let width = image.width() as f32;
    let height = image.height() as f32;
    let scale = (options.det_limit_side_len.min(super::MAX_DETECTION_SIDE) as f32
        / width.max(height))
    .min(1.);
    let align = |side: f32| ((side * scale).floor() / 32.).round_ties_even().max(1.) as usize * 32;
    let w = align(width);
    let h = align(height);
    let dx = width / w as f32;
    let dy = height / h as f32;
    input.resize(3 * w * h, 0.);
    for y in 0..h {
        let sy = ((y as f32 + 0.5) * dy - 0.5).clamp(0., height - 1.);
        for x in 0..w {
            let sx = ((x as f32 + 0.5) * dx - 0.5).clamp(0., width - 1.);
            let pixel = interpolate_bilinear(image, sx, sy).unwrap_or(Rgb([255; 3]));
            for c in 0..3 {
                input[(c * h + y) * w + x] =
                    (pixel[c] as f32 / 255. - [0.485, 0.456, 0.406][c]) / [0.229, 0.224, 0.225][c];
            }
        }
    }
    (w, h, dx, dy)
}

pub(super) fn detect(
    session: &mut OnnxSession,
    image: &RgbImage,
    options: OcrOptions,
    input: &mut Vec<f32>,
    control: &OcrControl<'_>,
) -> Result<Vec<[Point; 4]>, OcrError> {
    let (w, h, dx, dy) = normalize(image, options, input);
    let candidates =
        session.with_first_output_with_control(&[1, 3, h, w], input, control, |shape, data| {
            if shape != [1, 1, h as i64, w as i64] {
                return Err(OcrError::at(
                    OcrStage::Detection,
                    format_args!("unexpected DB output shape {shape:?}"),
                ));
            }
            let mask = GrayImage::from_fn(w as u32, h as u32, |x, y| {
                Luma([u8::from(
                    data[y as usize * w + x as usize] > options.det_binary_threshold,
                )])
            });
            let mut candidates = Vec::new();
            for contour in candidate_contours(find_contours(&mask)) {
                let rect = min_area_rect(&contour.points);
                let Some(expanded) = expand(rect, options.det_unclip_ratio) else {
                    continue;
                };
                let score = score(rect, data, w, h);
                if !score.is_finite() || score < options.det_box_score_threshold {
                    continue;
                }
                let points = expanded.map(|p| Point {
                    x: (p.x * dx).round().clamp(0., (image.width() - 1) as f32) as i32,
                    y: (p.y * dy).round().clamp(0., (image.height() - 1) as f32) as i32,
                });
                if points[0] != points[1] && points[0] != points[3] {
                    candidates.push(Candidate::new(points, score));
                }
            }
            Ok(candidates)
        })?;
    let mut boxes = suppress_duplicates(candidates);
    reading_order(&mut boxes);
    Ok(boxes.into_iter().map(|b| b.points).collect())
}

fn candidate_contours(contours: Vec<Contour<i32>>) -> impl Iterator<Item = Contour<i32>> {
    contours
        .into_iter()
        .filter(|c| c.border_type == BorderType::Outer && c.points.len() >= 3)
        .take(3000)
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Candidate {
    points: [Point; 4],
    score: f32,
    left: i32,
    right: i32,
    top: i32,
    bottom: i32,
}

impl Candidate {
    fn new(points: [Point; 4], score: f32) -> Self {
        let xs = points.map(|p| p.x);
        let ys = points.map(|p| p.y);
        Self {
            points,
            score,
            left: *xs.iter().min().unwrap(),
            right: *xs.iter().max().unwrap(),
            top: *ys.iter().min().unwrap(),
            bottom: *ys.iter().max().unwrap(),
        }
    }

    fn overlaps(&self, other: &Self) -> bool {
        if self.right <= other.left
            || other.right <= self.left
            || self.bottom <= other.top
            || other.bottom <= self.top
        {
            return false;
        }
        let pixel = |p: Point| Pixel::new(f64::from(p.x), f64::from(p.y));
        let a = self.points.map(pixel);
        let b = other.points.map(pixel);
        let intersection = intersection_area(a, b);
        let union = contour_area(&a) + contour_area(&b) - intersection;
        union > 0. && intersection >= 0.5 * union
    }
}

// Clip against each clockwise edge so adjacent slanted text lines stay distinct.
fn intersection_area(a: [Pixel<f64>; 4], b: [Pixel<f64>; 4]) -> f64 {
    let mut polygon = Vec::with_capacity(8);
    polygon.extend(a);
    let mut clipped = Vec::with_capacity(8);
    for i in 0..4 {
        let origin = b[i];
        let edge = b[(i + 1) % 4] - origin;
        let side = |p: Pixel<f64>| edge.x * (p.y - origin.y) - edge.y * (p.x - origin.x);
        let Some(mut prev) = polygon.last().copied() else {
            return 0.;
        };
        let mut from = side(prev);
        for &curr in &polygon {
            let to = side(curr);
            if (from < 0.) != (to < 0.) {
                let t = from / (from - to);
                clipped.push(Pixel::new(
                    prev.x + t * (curr.x - prev.x),
                    prev.y + t * (curr.y - prev.y),
                ));
            }
            if to >= 0. {
                clipped.push(curr);
            }
            prev = curr;
            from = to;
        }
        std::mem::swap(&mut polygon, &mut clipped);
        clipped.clear();
    }
    contour_area(&polygon)
}

fn sort_by_confidence(candidates: &mut [Candidate]) {
    let corners = |b: &Candidate| b.points.map(|p| (p.y, p.x));
    candidates.sort_unstable_by(|a, b| {
        b.score
            .total_cmp(&a.score)
            .then_with(|| corners(a).cmp(&corners(b)))
    });
}

fn suppress_all_pairs(mut candidates: Vec<Candidate>) -> Vec<Candidate> {
    sort_by_confidence(&mut candidates);
    let mut kept = Vec::new();
    for candidate in candidates {
        if !kept.iter().any(|other| candidate.overlaps(other)) {
            kept.push(candidate);
        }
    }
    kept
}

fn suppress_duplicates(mut candidates: Vec<Candidate>) -> Vec<Candidate> {
    const BANDS: usize = 64;
    if candidates.len() <= BANDS {
        return suppress_all_pairs(candidates);
    }
    sort_by_confidence(&mut candidates);
    // Overlapping boxes can only start in the same or adjacent height bands.
    let band_height = candidates
        .iter()
        .map(|b| (b.bottom - b.top).max(b.bottom / BANDS as i32 + 1))
        .max()
        .unwrap_or(1);
    let mut bands = [const { Vec::new() }; BANDS];
    let mut kept = Vec::new();
    for candidate in candidates {
        let band = (candidate.top / band_height) as usize;
        let nearby = &bands[band.saturating_sub(1)..=(band + 1).min(BANDS - 1)];
        if !nearby
            .iter()
            .flatten()
            .any(|&i| candidate.overlaps(&kept[i]))
        {
            bands[band].push(kept.len());
            kept.push(candidate);
        }
    }
    kept
}

fn reading_order(boxes: &mut [Candidate]) {
    if boxes.len() < 2 {
        return;
    }
    // Measure row overlap perpendicular to the median text direction, not the screen.
    let mut slopes: Vec<_> = boxes
        .iter()
        .filter_map(|b| {
            let [a, b, ..] = b.points;
            let (dx, dy) = (b.x - a.x, b.y - a.y);
            (dx > 0 && dy.abs() <= dx).then(|| f64::from(dy) / f64::from(dx))
        })
        .collect();
    slopes.sort_unstable_by(f64::total_cmp);
    let slope = slopes.get(slopes.len() / 2).copied().unwrap_or(0.);
    let span = |b: &Candidate| {
        if slope == 0. {
            return (f64::from(b.top), f64::from(b.bottom));
        }
        let ys = b.points.map(|p| f64::from(p.y) - slope * f64::from(p.x));
        (
            ys.into_iter().fold(f64::INFINITY, f64::min),
            ys.into_iter().fold(f64::NEG_INFINITY, f64::max),
        )
    };
    boxes.sort_by(|a, b| span(a).0.total_cmp(&span(b).0).then(a.left.cmp(&b.left)));
    let mut start = 0;
    while start < boxes.len() {
        // A tall heading must not bridge separate lines beside it.
        let (top, mut bottom) = span(&boxes[start]);
        let mut min_height = bottom - top;
        let mut end = start + 1;
        while end < boxes.len() {
            let (top, next_bottom) = span(&boxes[end]);
            bottom = bottom.min(next_bottom);
            min_height = min_height.min(next_bottom - top);
            let overlap = bottom - top;
            if overlap <= 0. || 2. * overlap < min_height {
                break;
            }
            end += 1;
        }
        boxes[start..end].sort_by_key(|b| b.left);
        start = end;
    }
}

// The minimum rectangle of a round-offset rectangle extends each side by the same distance.
fn expand(rect: [Pixel<i32>; 4], ratio: f32) -> Option<[Pixel<f32>; 4]> {
    let a = rect[1] - rect[0];
    let b = rect[3] - rect[0];
    let w = (a.x as f32).hypot(a.y as f32);
    let h = (b.x as f32).hypot(b.y as f32);
    let distance = w * h * ratio / (2. * (w + h));
    if w.min(h) < 3. || w.min(h) + 2. * distance < 5. {
        return None;
    }
    Some(std::array::from_fn(|i| {
        let u = if i == 0 || i == 3 {
            -distance / w
        } else {
            distance / w
        };
        let v = if i < 2 { -distance / h } else { distance / h };
        Pixel::new(
            rect[i].x as f32 + u * a.x as f32 + v * b.x as f32,
            rect[i].y as f32 + u * a.y as f32 + v * b.y as f32,
        )
    }))
}

fn score(rect: [Pixel<i32>; 4], data: &[f32], w: usize, h: usize) -> f32 {
    let xs = rect.map(|p| p.x);
    let ys = rect.map(|p| p.y);
    let mut sum = 0.;
    let mut count = 0;
    for y in (*ys.iter().min().unwrap()).max(0)..=(*ys.iter().max().unwrap()).min(h as i32 - 1) {
        for x in (*xs.iter().min().unwrap()).max(0)..=(*xs.iter().max().unwrap()).min(w as i32 - 1)
        {
            let inside = (0..4).all(|i| {
                let edge = rect[(i + 1) % 4] - rect[i];
                edge.x * (y - rect[i].y) >= edge.y * (x - rect[i].x)
            });
            if inside {
                sum += data[y as usize * w + x as usize];
                count += 1;
            }
        }
    }
    sum / count.max(1) as f32
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rectangle(x: i32, y: i32, w: i32, h: i32, score: f32) -> Candidate {
        Candidate::new(
            [(x, y), (x + w, y), (x + w, y + h), (x, y + h)].map(|(x, y)| Point { x, y }),
            score,
        )
    }

    #[test]
    fn invalid_contours_do_not_consume_the_candidate_limit() {
        let contour = |x, n, border| Contour::new(vec![Pixel::new(x, 0); n], border, None);
        let mut contours = vec![contour(0, 3, BorderType::Hole); 1500];
        contours.extend(vec![contour(0, 2, BorderType::Outer); 1500]);
        contours.extend((1..=3001).map(|x| contour(x, 3, BorderType::Outer)));
        assert!(
            candidate_contours(contours)
                .map(|c| c.points[0].x)
                .eq(1..=3000)
        );
    }

    fn dense_page(count: i32) -> Vec<Candidate> {
        (0..count)
            .map(|i| {
                let x = (i % 30) * 80;
                let y = (i / 30) * 36;
                rectangle(x, y, 70, 20, ((i * 199) % 101) as f32 / 100.)
            })
            .collect()
    }

    #[test]
    fn spatial_suppression_matches_all_pairs_across_band_boundaries() {
        let mut page = dense_page(1500);
        page.extend((0..1500).map(|i| {
            rectangle(
                (i % 30) * 80 + i % 29,
                (i / 30) * 36 + i % 10,
                69,
                21 + i % 7,
                0.8,
            )
        }));
        assert_eq!(suppress_duplicates(page.clone()), suppress_all_pairs(page));
    }

    #[test]
    #[ignore = "release-mode timing comparison"]
    fn benchmark_suppression() {
        for n in [30, 300, 3000] {
            let page = dense_page(n);
            let runs = 30000 / n;
            for (name, f) in [
                ("all pairs", suppress_all_pairs as fn(_) -> _),
                ("bands", suppress_duplicates),
            ] {
                let start = std::time::Instant::now();
                for _ in 0..runs {
                    std::hint::black_box(f(page.clone()));
                }
                eprintln!("{n} {name}: {:?} per run", start.elapsed() / runs as u32);
            }
        }
    }

    #[test]
    fn suppression_includes_half_iou_and_keeps_the_best_score() {
        let first = rectangle(0, 0, 12, 8, 0.6);
        for offset in [0, 3, 4] {
            let better = rectangle(offset, 0, 12, 8, 0.9);
            assert_eq!(suppress_duplicates(vec![first, better]), [better]);
        }
        for offset in [5, 12, 13] {
            let next = rectangle(offset, 0, 12, 8, 0.9);
            assert_eq!(suppress_duplicates(vec![first, next]), [next, first]);
        }
    }

    #[test]
    fn suppression_breaks_ties_by_geometry_and_only_compares_survivors() {
        let [a, b, c] = [0, 4, 8].map(|x| rectangle(x, 0, 12, 8, 0.9));
        assert_eq!(suppress_duplicates(vec![a, b, c]), [a, c]);
        assert_eq!(suppress_duplicates(vec![c, b, a]), [a, c]);
    }

    #[test]
    fn adjacent_slanted_lines_have_overlapping_bounds_but_distinct_polygons() {
        let line = |y| {
            Candidate::new(
                [(2, 0), (22, 20), (20, 22), (0, 2)].map(|(x, dy)| Point { x, y: y + dy }),
                0.9,
            )
        };
        assert_eq!(
            suppress_duplicates(vec![line(0), line(5), line(0)]),
            [line(0), line(5)]
        );
    }

    #[test]
    fn slanted_rows_keep_their_order_and_group_words_along_the_baseline() {
        for slope in [-1, 1] {
            let word = |x, y| {
                let points = [(x, y), (x + 80, y), (x + 80, y + 10), (x, y + 10)];
                Candidate::new(
                    points.map(|(x, y)| Point {
                        x: 50 + x - slope * y / 2,
                        y: 100 + y + slope * x / 2,
                    }),
                    0.9,
                )
            };
            let expected = [word(0, 0), word(90, 0), word(0, 20), word(90, 20)];
            let mut boxes = expected;
            boxes.reverse();
            reading_order(&mut boxes);
            assert_eq!(boxes, expected);
        }
    }

    #[test]
    fn tall_heading_does_not_reorder_lines_beside_it() {
        let title = rectangle(12, 3, 327, 124, 0.9);
        let first = rectangle(547, 15, 142, 38, 0.9);
        let second = rectangle(521, 64, 188, 36, 0.9);
        let third = rectangle(494, 109, 154, 40, 0.9);
        let mut boxes = [third, title, second, first];
        reading_order(&mut boxes);
        assert_eq!(boxes, [title, first, second, third]);
    }

    #[test]
    fn row_requires_half_the_shortest_height_in_common() {
        let right = rectangle(20, 0, 10, 10, 0.9);
        for top in [4, 5, 6] {
            let left = rectangle(0, top, 10, 10, 0.9);
            let mut boxes = [right, left];
            reading_order(&mut boxes);
            assert_eq!(boxes[0], if top <= 5 { left } else { right });
        }
    }

    #[test]
    fn reading_order_is_independent_of_scale_and_input_order() {
        for scale in [1, 2, 10] {
            let [a, b, c, d] = [(1, 3), (25, 0), (0, 10), (20, 11)]
                .map(|(x, y)| rectangle(x * scale, y * scale, 12 * scale, 8 * scale, 0.9));
            for mut boxes in [[d, b, c, a], [b, a, d, c], [a, b, c, d]] {
                reading_order(&mut boxes);
                assert_eq!(boxes, [a, b, c, d]);
            }
        }
    }

    #[test]
    fn db_scores_and_expands_rectangle() {
        let rect = [(1, 1), (9, 1), (9, 5), (1, 5)].map(|(x, y)| Pixel::new(x, y));
        let mut map = [0.; 77];
        for y in 1..=5 {
            map[y * 11 + 1..=y * 11 + 9].fill(0.75);
        }
        assert_eq!(score(rect, &map, 11, 7), 0.75);
        let corners = expand(rect, 1.5).unwrap();
        assert_eq!(corners[0], Pixel::new(-1., -1.));
        assert_eq!(corners[2], Pixel::new(11., 7.));
    }
}
