//! Macumba core: black magic for silhouettes.
//!
//! Pure Rust, no IO. Callers decode the raster and pass RGBA pixels plus a
//! config; the core returns a clean, icon-ready SVG and a quality report.
//! The same code backs the CLI, the Python module (`macumba-svg` on PyPI)
//! and the WebAssembly package (`macumba` on npm).
//!
//! Stage 1 status: the Mono pipeline implements alpha compositing on white,
//! Otsu/fixed thresholding, small component/hole cleanup, exact pixel
//! boundary tracing, Douglas-Peucker simplification, Catmull-Rom cubic
//! smoothing, canvas/padding normalization and compact serialization.
//! The optimal-path DP, continuity and fair-curve stages of the Python
//! reference (Macumba Mono v2.4.0) are ported in the next stage, gated by
//! byte-identical output on the golden mono-24 fixture set. Color is a
//! typed stub returning [`Error::NotImplemented`] until its port stage.

use std::collections::HashMap;
use std::fmt;

pub const ALGORITHM_NAME: &str = "Macumba";
/// Public project version. The pre-publication Python engines were
/// Mono v2.4.0 and Color v0.1.0; public releases start at 0.1.0.
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

/// Borrowed RGBA raster, `width * height * 4` bytes, row-major.
#[derive(Debug, Clone, Copy)]
pub struct Image<'a> {
    pub width: u32,
    pub height: u32,
    pub rgba: &'a [u8],
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Engine {
    Mono,
    Color,
}

impl Engine {
    pub fn as_str(&self) -> &'static str {
        match self {
            Engine::Mono => "mono",
            Engine::Color => "color",
        }
    }
}

/// Mono config. Defaults match the Macumba Mono v2.4.0 preset.
#[derive(Debug, Clone, PartialEq)]
pub struct MonoConfig {
    pub canvas_size: u32,
    pub padding_ratio: f32,
    /// `None` = Otsu auto threshold.
    pub threshold: Option<u8>,
    pub min_component_area: u32,
    pub min_hole_area: u32,
    pub simplify_epsilon: f32,
    pub smooth: bool,
    pub corner_detection: bool,
    pub corner_angle: f32,
    pub limit_curve_offset: bool,
    pub max_curve_offset: f32,
    pub segment_length_smoothing: bool,
    pub bezier_fitting: bool,
    pub render_back_selection: bool,
    pub optimal_path: bool,
    pub optimal_path_penalty: f32,
    pub optimal_path_max_span: u32,
    pub optimal_curve_deviation: f32,
    pub continuity: bool,
    pub continuity_tolerance: f32,
    pub continuity_min_run: f32,
    pub compact_path: bool,
    pub compact_precision: f32,
    pub mdl_merge: bool,
    pub curve_fairness: bool,
    pub fairness_iou_budget: f32,
    pub intent_dp: bool,
    pub coverage_sdf: bool,
    pub semantic_detail_protection: bool,
    pub collection_grammar: bool,
    pub small_size_polish: bool,
    pub fair_curve: bool,
    pub fair_curve_tolerance: f32,
    pub fair_curve_window: f32,
}

impl Default for MonoConfig {
    fn default() -> Self {
        Self {
            canvas_size: 512,
            padding_ratio: 0.0625,
            threshold: None,
            min_component_area: 12,
            min_hole_area: 12,
            simplify_epsilon: 1.0,
            smooth: true,
            corner_detection: true,
            corner_angle: 115.0,
            limit_curve_offset: true,
            max_curve_offset: 2.0,
            segment_length_smoothing: true,
            bezier_fitting: true,
            render_back_selection: true,
            optimal_path: true,
            optimal_path_penalty: 1.1,
            optimal_path_max_span: 400,
            optimal_curve_deviation: 0.7,
            continuity: true,
            continuity_tolerance: 1.6,
            continuity_min_run: 10.0,
            compact_path: true,
            compact_precision: 0.1,
            mdl_merge: false,
            curve_fairness: true,
            fairness_iou_budget: 0.005,
            intent_dp: false,
            coverage_sdf: false,
            semantic_detail_protection: true,
            collection_grammar: false,
            small_size_polish: false,
            fair_curve: true,
            fair_curve_tolerance: 1.6,
            fair_curve_window: 12.0,
        }
    }
}

/// Color config. Defaults match the Macumba Color v0.1.0 prototype.
#[derive(Debug, Clone, PartialEq)]
pub struct ColorConfig {
    pub canvas_size: u32,
    pub padding_ratio: f32,
    pub max_colors: u32,
    pub min_region_area: u32,
    pub outline: bool,
}

impl Default for ColorConfig {
    fn default() -> Self {
        Self {
            canvas_size: 512,
            padding_ratio: 0.0625,
            max_colors: 14,
            min_region_area: 12,
            outline: true,
        }
    }
}

/// Quality report, identical across CLI, Python and WASM.
#[derive(Debug, Clone, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize))]
pub struct Report {
    pub algorithm: &'static str,
    pub algorithm_version: &'static str,
    pub engine: &'static str,
    pub width: u32,
    pub height: u32,
    pub canvas_size: u32,
    pub threshold: Option<u8>,
    pub foreground_ratio: f32,
    pub components: usize,
    pub holes: usize,
    pub removed_components: usize,
    pub removed_holes: usize,
    pub loops: usize,
    pub commands: usize,
    pub svg_bytes: usize,
    pub colors: usize,
    pub regions: usize,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Output {
    pub svg: String,
    pub report: Report,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Error {
    InvalidDimensions,
    InvalidPixelBuffer { expected: usize, actual: usize },
    InvalidConfig(&'static str),
    EmptyForeground,
    NotImplemented(&'static str),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::InvalidDimensions => write!(f, "image dimensions must be positive"),
            Error::InvalidPixelBuffer { expected, actual } => {
                write!(f, "RGBA buffer has {actual} bytes, expected {expected}")
            }
            Error::InvalidConfig(msg) => write!(f, "invalid config: {msg}"),
            Error::EmptyForeground => write!(f, "no foreground found after thresholding"),
            Error::NotImplemented(what) => write!(f, "not implemented yet: {what}"),
        }
    }
}

impl std::error::Error for Error {}

type Point = (f32, f32);

fn validate(image: &Image<'_>) -> Result<(), Error> {
    if image.width == 0 || image.height == 0 {
        return Err(Error::InvalidDimensions);
    }
    let expected = image.width as usize * image.height as usize * 4;
    if image.rgba.len() != expected {
        return Err(Error::InvalidPixelBuffer {
            expected,
            actual: image.rgba.len(),
        });
    }
    Ok(())
}

/// Composite RGBA on white and convert to grayscale (ITU-R BT.601 luma,
/// matching Pillow's `convert("L")` closely enough for thresholding).
#[allow(clippy::chunks_exact_to_as_chunks)]
fn to_gray(image: &Image<'_>) -> Vec<u8> {
    image
        .rgba
        .chunks_exact(4)
        .map(|px| {
            let a = px[3] as u32;
            let comp = |c: u8| (c as u32 * a + 255 * (255 - a)) / 255;
            let (r, g, b) = (comp(px[0]), comp(px[1]), comp(px[2]));
            ((r * 299 + g * 587 + b * 114 + 500) / 1000) as u8
        })
        .collect()
}

/// Otsu threshold, returned as the first foreground-exclusive level:
/// foreground is `gray < threshold`. Mirrors the Python reference.
fn otsu_threshold(gray: &[u8]) -> u8 {
    let mut histogram = [0f64; 256];
    for &v in gray {
        histogram[v as usize] += 1.0;
    }
    let total = gray.len() as f64;
    let mut best = (0usize, -1f64);
    let (mut omega, mut mean_acc) = (0f64, 0f64);
    let global_mean: f64 = histogram
        .iter()
        .enumerate()
        .map(|(i, &h)| i as f64 * h / total)
        .sum();
    for (i, &h) in histogram.iter().enumerate() {
        let p = h / total;
        omega += p;
        mean_acc += i as f64 * p;
        let denom = omega * (1.0 - omega);
        if denom > 0.0 {
            let between = (global_mean * omega - mean_acc).powi(2) / denom;
            if between > best.1 {
                best = (i, between);
            }
        }
    }
    (best.0 + 1).min(255) as u8
}

/// Label 4-connected components of `mask`. Returns labels (-1 = not in mask),
/// areas, and whether each component touches the image border.
fn label_components(mask: &[bool], w: usize, h: usize) -> (Vec<i32>, Vec<usize>, Vec<bool>) {
    let mut labels = vec![-1i32; w * h];
    let mut areas = Vec::new();
    let mut touches = Vec::new();
    let mut stack = Vec::new();
    for start in 0..w * h {
        if !mask[start] || labels[start] >= 0 {
            continue;
        }
        let id = areas.len() as i32;
        let (mut area, mut border) = (0usize, false);
        stack.push(start);
        labels[start] = id;
        while let Some(idx) = stack.pop() {
            area += 1;
            let (x, y) = (idx % w, idx / w);
            if x == 0 || y == 0 || x + 1 == w || y + 1 == h {
                border = true;
            }
            let neighbors = [
                (x > 0).then(|| idx - 1),
                (x + 1 < w).then(|| idx + 1),
                (y > 0).then(|| idx - w),
                (y + 1 < h).then(|| idx + w),
            ];
            for n in neighbors.into_iter().flatten() {
                if mask[n] && labels[n] < 0 {
                    labels[n] = id;
                    stack.push(n);
                }
            }
        }
        areas.push(area);
        touches.push(border);
    }
    (labels, areas, touches)
}

/// Remove foreground components smaller than `min_component_area` and fill
/// holes (background components not touching the border) smaller than
/// `min_hole_area`. Returns (components kept, holes kept, removed, filled).
fn clean_mask(
    mask: &mut [bool],
    w: usize,
    h: usize,
    min_component_area: u32,
    min_hole_area: u32,
) -> (usize, usize, usize, usize) {
    let (labels, areas, _) = label_components(mask, w, h);
    let mut removed = 0;
    let mut kept = 0;
    for (id, &area) in areas.iter().enumerate() {
        if (area as u32) < min_component_area {
            removed += 1;
            for (idx, &l) in labels.iter().enumerate() {
                if l == id as i32 {
                    mask[idx] = false;
                }
            }
        } else {
            kept += 1;
        }
    }
    let inverted: Vec<bool> = mask.iter().map(|&m| !m).collect();
    let (labels, areas, touches) = label_components(&inverted, w, h);
    let (mut holes, mut filled) = (0, 0);
    for (id, &area) in areas.iter().enumerate() {
        if touches[id] {
            continue;
        }
        if (area as u32) < min_hole_area {
            filled += 1;
            for (idx, &l) in labels.iter().enumerate() {
                if l == id as i32 {
                    mask[idx] = true;
                }
            }
        } else {
            holes += 1;
        }
    }
    (kept, holes, removed, filled)
}

/// Trace exact pixel-boundary loops of the mask. Vertices are integer grid
/// points; loops are closed (last point connects back to the first).
fn trace_loops(mask: &[bool], w: usize, h: usize) -> Vec<Vec<Point>> {
    // Directed boundary edges, foreground kept on the left while walking.
    // Key: start vertex; value: list of end vertices.
    let mut edges: HashMap<(i32, i32), Vec<(i32, i32)>> = HashMap::new();
    let fg = |x: i32, y: i32| -> bool {
        x >= 0
            && y >= 0
            && (x as usize) < w
            && (y as usize) < h
            && mask[y as usize * w + x as usize]
    };
    for y in 0..h as i32 {
        for x in 0..w as i32 {
            if !fg(x, y) {
                continue;
            }
            if !fg(x, y - 1) {
                edges.entry((x + 1, y)).or_default().push((x, y));
            }
            if !fg(x, y + 1) {
                edges.entry((x, y + 1)).or_default().push((x + 1, y + 1));
            }
            if !fg(x - 1, y) {
                edges.entry((x, y)).or_default().push((x, y + 1));
            }
            if !fg(x + 1, y) {
                edges.entry((x + 1, y + 1)).or_default().push((x + 1, y));
            }
        }
    }
    let mut loops = Vec::new();
    while let Some(&start) = edges.keys().next() {
        let mut loop_pts = vec![start];
        let mut current = start;
        let mut closed = false;
        while !closed {
            let Some(nexts) = edges.get_mut(&current) else {
                break;
            };
            let Some(next) = nexts.pop() else { break };
            if nexts.is_empty() {
                edges.remove(&current);
            }
            if next == start {
                closed = true;
            } else {
                loop_pts.push(next);
                current = next;
            }
        }
        if loop_pts.len() >= 4 {
            loops.push(
                loop_pts
                    .into_iter()
                    .map(|(x, y)| (x as f32, y as f32))
                    .collect(),
            );
        }
    }
    loops
}

fn point_line_distance(p: Point, a: Point, b: Point) -> f32 {
    let (dx, dy) = (b.0 - a.0, b.1 - a.1);
    let len2 = dx * dx + dy * dy;
    if len2 == 0.0 {
        return ((p.0 - a.0).powi(2) + (p.1 - a.1).powi(2)).sqrt();
    }
    ((p.0 - a.0) * dy - (p.1 - a.1) * dx).abs() / len2.sqrt()
}

fn simplify_open(points: &[Point], epsilon: f32, out: &mut Vec<Point>) {
    if points.len() <= 2 {
        out.extend_from_slice(points);
        return;
    }
    let (a, b) = (points[0], points[points.len() - 1]);
    let (mut max_d, mut max_i) = (0f32, 0usize);
    for (i, &p) in points.iter().enumerate().take(points.len() - 1).skip(1) {
        let d = point_line_distance(p, a, b);
        if d > max_d {
            max_d = d;
            max_i = i;
        }
    }
    if max_d <= epsilon {
        out.push(a);
        out.push(b);
    } else {
        let mut left = Vec::new();
        simplify_open(&points[..=max_i], epsilon, &mut left);
        out.extend_from_slice(&left[..left.len() - 1]);
        simplify_open(&points[max_i..], epsilon, out);
    }
}

/// Douglas-Peucker for a closed loop, split at the farthest point pair axis.
fn simplify_closed(points: &[Point], epsilon: f32) -> Vec<Point> {
    if points.len() <= 4 || epsilon <= 0.0 {
        return points.to_vec();
    }
    let anchor = points[0];
    let (mut far_i, mut far_d) = (0usize, 0f32);
    for (i, &p) in points.iter().enumerate() {
        let d = (p.0 - anchor.0).powi(2) + (p.1 - anchor.1).powi(2);
        if d > far_d {
            far_d = d;
            far_i = i;
        }
    }
    let mut chain_a: Vec<Point> = points[..=far_i].to_vec();
    let mut chain_b: Vec<Point> = points[far_i..].to_vec();
    chain_b.push(anchor);
    let (mut sa, mut sb) = (Vec::new(), Vec::new());
    simplify_open(&chain_a, epsilon, &mut sa);
    simplify_open(&chain_b, epsilon, &mut sb);
    chain_a.clear();
    chain_b.clear();
    sa.truncate(sa.len().saturating_sub(1));
    sb.truncate(sb.len().saturating_sub(1));
    sa.extend(sb);
    sa
}

fn fmt_num(v: f32) -> String {
    let r = (v * 10.0).round() / 10.0;
    if r == r.trunc() {
        format!("{}", r as i64)
    } else {
        format!("{r:.1}")
    }
}

/// Serialize one loop as compact path data. Smooth loops use Catmull-Rom
/// splines converted to cubic Beziers; sharp loops use straight lines.
fn loop_to_path(points: &[Point], smooth: bool, commands: &mut usize) -> String {
    let n = points.len();
    if n < 3 {
        return String::new();
    }
    let mut d = format!("M{} {}", fmt_num(points[0].0), fmt_num(points[0].1));
    *commands += 1;
    if smooth && n >= 4 {
        for i in 0..n {
            let p0 = points[(i + n - 1) % n];
            let p1 = points[i];
            let p2 = points[(i + 1) % n];
            let p3 = points[(i + 2) % n];
            let c1 = (p1.0 + (p2.0 - p0.0) / 6.0, p1.1 + (p2.1 - p0.1) / 6.0);
            let c2 = (p2.0 - (p3.0 - p1.0) / 6.0, p2.1 - (p3.1 - p1.1) / 6.0);
            d.push_str(&format!(
                "C{} {} {} {} {} {}",
                fmt_num(c1.0),
                fmt_num(c1.1),
                fmt_num(c2.0),
                fmt_num(c2.1),
                fmt_num(p2.0),
                fmt_num(p2.1)
            ));
            *commands += 1;
        }
    } else {
        for p in &points[1..] {
            d.push_str(&format!("L{} {}", fmt_num(p.0), fmt_num(p.1)));
            *commands += 1;
        }
    }
    d.push('Z');
    *commands += 1;
    d
}

/// Convert a black-and-white silhouette / mono-pictogram raster to SVG.
pub fn convert_mono(image: &Image<'_>, config: &MonoConfig) -> Result<Output, Error> {
    validate(image)?;
    if config.canvas_size == 0 {
        return Err(Error::InvalidConfig("canvas_size must be positive"));
    }
    if !(0.0..0.5).contains(&config.padding_ratio) {
        return Err(Error::InvalidConfig("padding_ratio must be in [0, 0.5)"));
    }
    let (w, h) = (image.width as usize, image.height as usize);
    let gray = to_gray(image);
    let threshold = config.threshold.unwrap_or_else(|| otsu_threshold(&gray));
    let mut mask: Vec<bool> = gray.iter().map(|&g| g < threshold).collect();
    let (components, holes, removed_components, removed_holes) = clean_mask(
        &mut mask,
        w,
        h,
        config.min_component_area,
        config.min_hole_area,
    );
    let foreground = mask.iter().filter(|&&m| m).count();
    if foreground == 0 {
        return Err(Error::EmptyForeground);
    }
    let loops = trace_loops(&mask, w, h);
    if loops.is_empty() {
        return Err(Error::EmptyForeground);
    }
    // Bounding box over all loops, normalized into canvas with padding.
    let (mut min_x, mut min_y, mut max_x, mut max_y) = (f32::MAX, f32::MAX, f32::MIN, f32::MIN);
    for lp in &loops {
        for &(x, y) in lp {
            min_x = min_x.min(x);
            min_y = min_y.min(y);
            max_x = max_x.max(x);
            max_y = max_y.max(y);
        }
    }
    let canvas = config.canvas_size as f32;
    let inner = canvas * (1.0 - 2.0 * config.padding_ratio);
    let scale = inner / (max_x - min_x).max(max_y - min_y).max(1.0);
    let offset_x = (canvas - (max_x - min_x) * scale) / 2.0;
    let offset_y = (canvas - (max_y - min_y) * scale) / 2.0;
    let epsilon = config.simplify_epsilon / scale.max(f32::EPSILON);

    let mut commands = 0usize;
    let mut path = String::new();
    for lp in &loops {
        let simplified = simplify_closed(lp, epsilon);
        let mapped: Vec<Point> = simplified
            .iter()
            .map(|&(x, y)| {
                (
                    (x - min_x) * scale + offset_x,
                    (y - min_y) * scale + offset_y,
                )
            })
            .collect();
        path.push_str(&loop_to_path(&mapped, config.smooth, &mut commands));
    }
    let svg = format!(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 {c} {c}\">\
         <path fill=\"currentColor\" fill-rule=\"evenodd\" d=\"{path}\"/></svg>",
        c = config.canvas_size
    );
    let report = Report {
        algorithm: ALGORITHM_NAME,
        algorithm_version: VERSION,
        engine: Engine::Mono.as_str(),
        width: image.width,
        height: image.height,
        canvas_size: config.canvas_size,
        threshold: Some(threshold),
        foreground_ratio: foreground as f32 / (w * h) as f32,
        components,
        holes,
        removed_components,
        removed_holes,
        loops: loops.len(),
        commands,
        svg_bytes: svg.len(),
        colors: 1,
        regions: components,
    };
    Ok(Output { svg, report })
}

/// Convert a flat color graphic to SVG. Stage 1 stub: the Color engine
/// port lands after Mono parity (see docs/roadmap.md).
pub fn convert_color(image: &Image<'_>, _config: &ColorConfig) -> Result<Output, Error> {
    validate(image)?;
    Err(Error::NotImplemented(
        "Macumba Color engine port (stage 3); Mono is available",
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn image_from_mask(w: u32, h: u32, fg: impl Fn(u32, u32) -> bool) -> Vec<u8> {
        let mut rgba = Vec::with_capacity((w * h * 4) as usize);
        for y in 0..h {
            for x in 0..w {
                let v = if fg(x, y) { 0 } else { 255 };
                rgba.extend_from_slice(&[v, v, v, 255]);
            }
        }
        rgba
    }

    #[test]
    fn default_config_matches_mono_v240_preset() {
        let c = MonoConfig::default();
        assert_eq!(c.canvas_size, 512);
        assert_eq!(c.padding_ratio, 0.0625);
        assert_eq!(c.min_component_area, 12);
        assert_eq!(c.min_hole_area, 12);
        assert_eq!(c.simplify_epsilon, 1.0);
        assert!(c.fair_curve && c.continuity && c.semantic_detail_protection);
        assert!(!c.mdl_merge && !c.intent_dp && !c.coverage_sdf);
    }

    #[test]
    fn otsu_separates_black_and_white() {
        let gray = vec![0u8; 50]
            .into_iter()
            .chain(vec![255u8; 50])
            .collect::<Vec<_>>();
        let t = otsu_threshold(&gray);
        assert!((1..=255).contains(&t));
        assert!(gray.iter().filter(|&&g| g < t).count() == 50);
    }

    #[test]
    fn square_becomes_current_color_svg() {
        let rgba = image_from_mask(64, 64, |x, y| {
            (16..48).contains(&x) && (16..48).contains(&y)
        });
        let out = convert_mono(
            &Image {
                width: 64,
                height: 64,
                rgba: &rgba,
            },
            &MonoConfig::default(),
        )
        .unwrap();
        assert!(out.svg.contains("viewBox=\"0 0 512 512\""));
        assert!(out.svg.contains("fill=\"currentColor\""));
        assert!(out.svg.contains("fill-rule=\"evenodd\""));
        assert_eq!(out.report.algorithm, "Macumba");
        assert_eq!(out.report.engine, "mono");
        assert_eq!(out.report.components, 1);
        assert_eq!(out.report.holes, 0);
        assert!(out.report.commands >= 5);
        assert_eq!(out.report.svg_bytes, out.svg.len());
    }

    #[test]
    fn ring_keeps_hole_as_negative_space() {
        let rgba = image_from_mask(64, 64, |x, y| {
            let outer = (8..56).contains(&x) && (8..56).contains(&y);
            let inner = (24..40).contains(&x) && (24..40).contains(&y);
            outer && !inner
        });
        let out = convert_mono(
            &Image {
                width: 64,
                height: 64,
                rgba: &rgba,
            },
            &MonoConfig::default(),
        )
        .unwrap();
        assert_eq!(out.report.holes, 1);
        assert_eq!(out.report.loops, 2);
    }

    #[test]
    fn cleanup_removes_small_specks() {
        let rgba = image_from_mask(64, 64, |x, y| {
            ((16..48).contains(&x) && (16..48).contains(&y)) || (x == 2 && y == 2)
        });
        let out = convert_mono(
            &Image {
                width: 64,
                height: 64,
                rgba: &rgba,
            },
            &MonoConfig::default(),
        )
        .unwrap();
        assert_eq!(out.report.removed_components, 1);
        assert_eq!(out.report.components, 1);
    }

    #[test]
    fn transparent_pixels_are_background() {
        let mut rgba = vec![0u8; 16 * 16 * 4]; // fully transparent black
        for y in 4..12 {
            for x in 4..12 {
                let i = (y * 16 + x) * 4;
                rgba[i + 3] = 255; // opaque black square
            }
        }
        let out = convert_mono(
            &Image {
                width: 16,
                height: 16,
                rgba: &rgba,
            },
            &MonoConfig::default(),
        )
        .unwrap();
        assert_eq!(out.report.components, 1);
    }

    #[test]
    fn invalid_inputs_are_errors() {
        assert_eq!(
            convert_mono(
                &Image {
                    width: 0,
                    height: 4,
                    rgba: &[]
                },
                &MonoConfig::default()
            ),
            Err(Error::InvalidDimensions)
        );
        assert!(matches!(
            convert_mono(
                &Image {
                    width: 2,
                    height: 2,
                    rgba: &[0; 3]
                },
                &MonoConfig::default()
            ),
            Err(Error::InvalidPixelBuffer { .. })
        ));
        let white = vec![255u8; 8 * 8 * 4];
        assert_eq!(
            convert_mono(
                &Image {
                    width: 8,
                    height: 8,
                    rgba: &white
                },
                &MonoConfig::default()
            ),
            Err(Error::EmptyForeground)
        );
    }

    #[test]
    fn color_is_a_typed_stub_for_now() {
        let rgba = image_from_mask(8, 8, |_, _| true);
        assert!(matches!(
            convert_color(
                &Image {
                    width: 8,
                    height: 8,
                    rgba: &rgba
                },
                &ColorConfig::default()
            ),
            Err(Error::NotImplemented(_))
        ));
    }
}
