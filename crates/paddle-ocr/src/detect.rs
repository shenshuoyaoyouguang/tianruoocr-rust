use image::{GrayImage, Luma, Rgb, RgbImage, imageops::interpolate_bilinear};
use imageproc::{
    contours::{BorderType, find_contours},
    geometry::min_area_rect,
    point::Point as Pixel,
};
use tianruo_core::{OcrError, OcrOptions, Point};
use tianruo_onnx::OnnxSession;

pub(super) fn detect(
    session: &mut OnnxSession,
    image: &RgbImage,
    options: OcrOptions,
) -> Result<Vec<[Point; 4]>, OcrError> {
    let width = image.width() as f32;
    let height = image.height() as f32;
    let scale = (options.det_limit_side_len.min(4000) as f32 / width.max(height)).min(1.);
    let align = |side: f32| ((side * scale).floor() / 32.).round_ties_even().max(1.) as usize * 32;
    let w = align(width);
    let h = align(height);
    let dx = width / w as f32;
    let dy = height / h as f32;
    let mut input = vec![0.; 3 * w * h];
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
    let output = super::infer(session, h, w, &input)?;
    if output.shape != [1, 1, h as i64, w as i64] {
        return Err(OcrError::Backend(format!(
            "unexpected DB output shape {:?}",
            output.shape
        )));
    }
    let mask = GrayImage::from_fn(w as u32, h as u32, |x, y| {
        Luma([u8::from(
            output.data[y as usize * w + x as usize] > options.det_binary_threshold,
        )])
    });
    let mut boxes = Vec::new();
    for contour in find_contours::<i32>(&mask).into_iter().take(3000) {
        if contour.border_type == BorderType::Hole || contour.points.len() < 3 {
            continue;
        }
        let rect = min_area_rect(&contour.points);
        let Some(expanded) = expand(rect, options.det_unclip_ratio) else {
            continue;
        };
        if score(rect, &output.data, w, h) < options.det_box_score_threshold {
            continue;
        }
        let points = expanded.map(|p| Point {
            x: (p.x * dx).round().clamp(0., (image.width() - 1) as f32) as i32,
            y: (p.y * dy).round().clamp(0., (image.height() - 1) as f32) as i32,
        });
        if points[0] != points[1] && points[0] != points[3] {
            boxes.push(points);
        }
    }
    boxes.sort_by_key(|b| (b[0].y, b[0].x));
    for i in 1..boxes.len() {
        for j in (1..=i).rev() {
            let prev = boxes[j - 1][0];
            let curr = boxes[j][0];
            if curr.y.abs_diff(prev.y) >= 10 || curr.x >= prev.x {
                break;
            }
            boxes.swap(j - 1, j);
        }
    }
    Ok(boxes)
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
