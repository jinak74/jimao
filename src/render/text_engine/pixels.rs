use std::ops::Range;

use swash::scale::outline::Outline;
use swash::zeno::{Command, PathData as _};

use super::RasterGlyph;

const CURVE_STEPS: u8 = 8;

pub(super) struct LitPixels {
    points: Vec<(i32, i32)>,
}

pub(super) fn of_outline(outline: &Outline, phase: [f32; 2]) -> LitPixels {
    let mut segments = segments(outline);
    let (mut bottom, mut top) = (f32::MAX, f32::MIN);
    let (mut left, mut right) = (f32::MAX, f32::MIN);
    for segment in &mut segments {
        segment[0] += phase[0];
        segment[2] += phase[0];
        bottom = bottom.min(segment[1]).min(segment[3]);
        top = top.max(segment[1]).max(segment[3]);
        left = left.min(segment[0]).min(segment[2]);
        right = right.max(segment[0]).max(segment[2]);
    }
    if bottom > top {
        return LitPixels { points: Vec::new() };
    }
    let rows = (phase[1] - top).floor() as i32..(phase[1] - bottom).ceil() as i32;
    lit(&segments, rows, phase[1], left, right)
}

pub(super) fn scaled(lit: &LitPixels, scale: f32, phase: f32) -> Option<RasterGlyph> {
    if lit.points.is_empty() {
        return None;
    }
    let (mut first_column, mut last_column) = (i32::MAX, i32::MIN);
    let (mut first_row, mut last_row) = (i32::MAX, i32::MIN);
    for &(column, row) in &lit.points {
        first_column = first_column.min(column);
        last_column = last_column.max(column);
        first_row = first_row.min(row);
        last_row = last_row.max(row);
    }
    let left = (phase + first_column as f32 * scale).floor();
    let top = (first_row as f32 * scale).floor();
    let width = ((phase + (last_column + 1) as f32 * scale).ceil() - left) as usize;
    let height = (((last_row + 1) as f32 * scale).ceil() - top) as usize;
    let mut cover = vec![0.0f32; width * height];
    for &(column, row) in &lit.points {
        let x0 = phase + column as f32 * scale - left;
        let y0 = row as f32 * scale - top;
        let (x1, y1) = (x0 + scale, y0 + scale);
        for y in y0.floor() as usize..(y1.ceil() as usize).min(height) {
            let dy = y1.min(y as f32 + 1.0) - y0.max(y as f32);
            for x in x0.floor() as usize..(x1.ceil() as usize).min(width) {
                let dx = x1.min(x as f32 + 1.0) - x0.max(x as f32);
                cover[y * width + x] += dx * dy;
            }
        }
    }
    Some(RasterGlyph {
        size: [width as u32, height as u32],
        offset: [left as i32, top as i32],
        alpha: cover
            .iter()
            .map(|&a| (a.clamp(0.0, 1.0) * 255.0).round() as u8)
            .collect(),
    })
}

pub(super) fn segments(outline: &Outline) -> Vec<[f32; 4]> {
    let mut segments = Vec::new();
    let (mut start, mut pen) = ([0.0; 2], [0.0; 2]);
    for command in outline.path().commands() {
        match command {
            Command::MoveTo(p) => {
                close_contour(&mut segments, pen, start);
                (start, pen) = ([p.x, p.y], [p.x, p.y]);
            }
            Command::Close => {
                close_contour(&mut segments, pen, start);
                pen = start;
            }
            Command::LineTo(p) => {
                let end = [p.x, p.y];
                segments.push([pen[0], pen[1], end[0], end[1]]);
                pen = end;
            }
            Command::QuadTo(c, p) => {
                let origin = pen;
                for step in 1..=CURVE_STEPS {
                    let t = f32::from(step) / f32::from(CURVE_STEPS);
                    let u = 1.0 - t;
                    let at = |a: f32, b: f32, d: f32| u * u * a + 2.0 * u * t * b + t * t * d;
                    let end = [at(origin[0], c.x, p.x), at(origin[1], c.y, p.y)];
                    segments.push([pen[0], pen[1], end[0], end[1]]);
                    pen = end;
                }
            }
            Command::CurveTo(c1, c2, p) => {
                let origin = pen;
                for step in 1..=CURVE_STEPS {
                    let t = f32::from(step) / f32::from(CURVE_STEPS);
                    let u = 1.0 - t;
                    let at = |a: f32, b: f32, c: f32, d: f32| {
                        u * u * u * a + 3.0 * u * u * t * b + 3.0 * u * t * t * c + t * t * t * d
                    };
                    let end = [
                        at(origin[0], c1.x, c2.x, p.x),
                        at(origin[1], c1.y, c2.y, p.y),
                    ];
                    segments.push([pen[0], pen[1], end[0], end[1]]);
                    pen = end;
                }
            }
        }
    }
    close_contour(&mut segments, pen, start);
    segments
}

fn close_contour(segments: &mut Vec<[f32; 4]>, pen: [f32; 2], start: [f32; 2]) {
    if pen != start {
        segments.push([pen[0], pen[1], start[0], start[1]]);
    }
}

fn spans_at(
    segments: &[[f32; 4]],
    at: f32,
    row: bool,
    crossings: &mut Vec<(f32, i32)>,
    stretches: &mut Vec<[f32; 2]>,
) {
    crossings.clear();
    stretches.clear();
    for &[x0, y0, x1, y1] in segments {
        let ([a0, b0], [a1, b1]) = if row {
            ([y0, x0], [y1, x1])
        } else {
            ([x0, y0], [x1, y1])
        };
        let crosses = (a0 <= at && at < a1) || (a1 <= at && at < a0);
        if !crosses {
            continue;
        }
        let b = b0 + (at - a0) * (b1 - b0) / (a1 - a0);
        crossings.push((b, if a1 > a0 { 1 } else { -1 }));
    }
    crossings.sort_by(|a, b| a.0.total_cmp(&b.0));
    let (mut winding, mut start) = (0, 0.0);
    for &(b, direction) in crossings.iter() {
        if winding == 0 {
            start = b;
        }
        winding += direction;
        if winding == 0 {
            stretches.push([start, b]);
        }
    }
}

pub(super) fn lit(
    segments: &[[f32; 4]],
    rows: Range<i32>,
    baseline: f32,
    left: f32,
    right: f32,
) -> LitPixels {
    let mut points = Vec::new();
    let mut crossings = Vec::new();
    let mut stretches = Vec::new();
    for row in rows.clone() {
        let centre = baseline - row as f32 - 0.5;
        spans_at(segments, centre, true, &mut crossings, &mut stretches);
        for &[start, end] in &stretches {
            let (first, last) = ((start - 0.5).ceil() as i32, (end - 0.5).floor() as i32);
            if first <= last {
                points.extend((first..=last).map(|column| (column, row)));
            } else {
                points.push((((start + end) / 2.0).floor() as i32, row));
            }
        }
    }
    for column in left.floor() as i32..right.ceil() as i32 {
        spans_at(
            segments,
            column as f32 + 0.5,
            false,
            &mut crossings,
            &mut stretches,
        );
        for &[start, end] in &stretches {
            let (first, last) = (
                (baseline - 0.5 - end).ceil() as i32,
                (baseline - 0.5 - start).floor() as i32,
            );
            let row = (baseline - (start + end) / 2.0).floor() as i32;
            if first > last && rows.contains(&row) {
                points.push((column, row));
            }
        }
    }
    points.sort_unstable();
    points.dedup();
    LitPixels { points }
}
