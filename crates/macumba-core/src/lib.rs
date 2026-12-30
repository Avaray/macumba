//! Macumba core: black magic for silhouettes.
//!
//! Pure Rust, no IO. Callers decode the raster and pass RGBA pixels plus a
//! config; the core returns a clean, icon-ready SVG and a quality report.
//! The same code backs the CLI, the Python module (`macumba-svg` on PyPI)
//! and the WebAssembly package (`macumba` on npm).
//!
//! Macumba Mono is the v3.0.0 engine (Potrace-direction fitting,
//! accepted by Dawid on zoomed visual comparison 2026-12-30);
//! Macumba Color is the flat engine. Mono is gated by the golden
//! mono-24 fixture set; Color by the author's flat fixtures.

use std::fmt;

mod color;

#[allow(clippy::needless_range_loop)] // faithful port: index arithmetic mirrors Python
mod port_a;
#[allow(clippy::needless_range_loop)]
mod port_b;
#[allow(clippy::needless_range_loop)]
mod port_c;

pub const ALGORITHM_NAME: &str = "Macumba";
/// Public project version. The Mono engine is v3.0.0; the package
/// version is independent of engine versions.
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

/// Mono config. Defaults match the Macumba Mono v3.0.0 preset.
#[derive(Debug, Clone, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Deserialize))]
#[cfg_attr(
    feature = "serde",
    serde(default, rename_all = "camelCase", deny_unknown_fields)
)]
pub struct MonoConfig {
    pub canvas_size: u32,
    pub padding_ratio: f64,
    /// Keep the original image framing instead of cropping to the
    /// foreground bounding box and re-centering it in the safe zone.
    /// The whole raster is fitted into the canvas (padding ignored),
    /// so element positions match the source. Default `false`: icon
    /// normalization (bbox crop + `padding_ratio` safe zone).
    pub preserve_framing: bool,
    /// `None` = Otsu auto threshold.
    pub threshold: Option<u8>,
    pub min_component_area: u32,
    pub min_hole_area: u32,
    pub simplify_epsilon: f64,
    pub smooth: bool,
    pub corner_detection: bool,
    pub corner_angle: f64,
    pub limit_curve_offset: bool,
    pub max_curve_offset: f64,
    pub segment_length_smoothing: bool,
    pub bezier_fitting: bool,
    pub render_back_selection: bool,
    pub optimal_path: bool,
    pub optimal_path_penalty: f64,
    pub optimal_path_max_span: u32,
    pub optimal_curve_deviation: f64,
    pub continuity: bool,
    pub continuity_tolerance: f64,
    pub continuity_min_run: f64,
    pub compact_path: bool,
    pub compact_precision: f64,
    pub mdl_merge: bool,
    pub curve_fairness: bool,
    pub fairness_iou_budget: f64,
    pub intent_dp: bool,
    pub coverage_sdf: bool,
    pub semantic_detail_protection: bool,
    pub collection_grammar: bool,
    pub small_size_polish: bool,
    pub fair_curve: bool,
    pub fair_curve_tolerance: f64,
    pub fair_curve_window: f64,
    /// Potrace-style fitting (test branch): optimal polygon, vertex
    /// adjustment, corner detection on the simplified polygon,
    /// Catmull-Rom smoothing and opticurve merging refit to the
    /// boundary chain. Smoothness first; no IoU gate.
    pub potrace_fit: bool,
    pub mdl_merge_tolerance: f64,
    pub mdl_merge_weight: f64,
    pub intent_dp_byte_weight: f64,
    pub intent_dp_curvature_weight: f64,
    pub intent_dp_coverage: bool,
    pub collection_prior: Option<(f64, f64)>,
    /// Foreground (silhouette) paint: any CSS color value, inserted
    /// verbatim (`#111827`, `rgb(17 24 39)`, `oklch(...)`,
    /// `currentColor`). `None` keeps the default `currentColor`.
    /// Mutually exclusive with `foreground_class`.
    pub foreground: Option<String>,
    /// Background paint: any CSS color value, inserted verbatim as a
    /// full-canvas rect under the silhouette. `None` (or
    /// `transparent`) emits no rect. Mutually exclusive with
    /// `background_class`.
    pub background: Option<String>,
    /// CSS class for the silhouette instead of a color, e.g. a
    /// Tailwind `text-gray-950` (the path keeps `fill="currentColor"`,
    /// so the class only has to set `color`). Mutually exclusive with
    /// `foreground`.
    pub foreground_class: Option<String>,
    /// CSS class for the background rect instead of a color, e.g. a
    /// Tailwind `fill-gray-50`. Mutually exclusive with `background`.
    pub background_class: Option<String>,
}

impl Default for MonoConfig {
    fn default() -> Self {
        Self {
            canvas_size: 512,
            padding_ratio: 0.0625,
            preserve_framing: false,
            threshold: None,
            min_component_area: 12,
            min_hole_area: 12,
            simplify_epsilon: 1.0,
            smooth: true,
            corner_detection: true,
            corner_angle: 130.0,
            limit_curve_offset: true,
            max_curve_offset: 2.0,
            segment_length_smoothing: true,
            bezier_fitting: true,
            render_back_selection: true,
            optimal_path: true,
            optimal_path_penalty: 25.0,
            optimal_path_max_span: 400,
            optimal_curve_deviation: 0.7,
            continuity: true,
            continuity_tolerance: 1.6,
            continuity_min_run: 10.0,
            compact_path: true,
            compact_precision: 0.1,
            mdl_merge: true,
            curve_fairness: true,
            fairness_iou_budget: 0.005,
            intent_dp: false,
            coverage_sdf: false,
            semantic_detail_protection: true,
            collection_grammar: false,
            small_size_polish: false,
            fair_curve: true,
            fair_curve_tolerance: 3.2,
            fair_curve_window: 12.0,
            potrace_fit: true,
            mdl_merge_tolerance: 2.5,
            mdl_merge_weight: 0.2,
            intent_dp_byte_weight: 1.5,
            intent_dp_curvature_weight: 0.05,
            intent_dp_coverage: false,
            collection_prior: None,
            foreground: None,
            background: None,
            foreground_class: None,
            background_class: None,
        }
    }
}

/// Color config. Defaults match the Macumba Color v0.1.0 prototype.
#[derive(Debug, Clone, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Deserialize))]
#[cfg_attr(
    feature = "serde",
    serde(default, rename_all = "camelCase", deny_unknown_fields)
)]
pub struct ColorConfig {
    pub canvas_size: u32,
    pub padding_ratio: f64,
    /// See `MonoConfig::preserve_framing`.
    pub preserve_framing: bool,
    /// Palette quantization.
    pub max_colors: u32,
    pub merge_color_distance: f64,
    /// Outline separation: pixels whose brightest channel is at most
    /// `outline_threshold` and which are not strongly saturated count
    /// as outline.
    pub outline_detection: bool,
    pub outline_threshold: i32,
    pub outline_max_saturation: i32,
    /// Region cleanup.
    pub min_region_area: u32,
    /// Keep small high-contrast island details (eyes, dots) that region
    /// cleanup would otherwise merge away, and rescue dark fill islands
    /// (a grey eye patch with a black pupil) from the outline layer.
    pub semantic_detail_protection: bool,
    pub cleanup_area: u32,
    /// Pixels each fill is expanded into the outline / neighbouring
    /// fills before tracing, so fills tuck under the contour layer.
    pub tuck_pixels: u32,
    /// Shared-boundary (mosaic) tracing: every boundary chain between
    /// two regions is fitted once and reused by both neighbours, so
    /// regions tile exactly with no tuck, clip or layer peeking out
    /// from under the outline. `false` selects the legacy layered
    /// pipeline (independent per-region tracing) as a fallback.
    pub shared_boundaries: bool,
    /// Mono core settings used for tracing every region.
    pub mono: MonoConfig,
}

impl Default for ColorConfig {
    fn default() -> Self {
        Self {
            canvas_size: 512,
            padding_ratio: 0.0625,
            preserve_framing: false,
            max_colors: 14,
            merge_color_distance: 20.0,
            outline_detection: true,
            outline_threshold: 80,
            outline_max_saturation: 48,
            min_region_area: 100,
            semantic_detail_protection: true,
            cleanup_area: 12,
            tuck_pixels: 2,
            shared_boundaries: true,
            // Region boundaries are subpixel-smoothed before tracing
            // (see color::smooth_loop), so curve fitting can be a
            // little looser than Mono without cutting corners across
            // the pixel staircase.
            mono: MonoConfig {
                optimal_curve_deviation: 0.4,
                continuity_tolerance: 1.6,
                compact_precision: 0.1,
                ..MonoConfig::default()
            },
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
    pub foreground_ratio: f64,
    pub components: usize,
    pub holes: usize,
    pub removed_components: usize,
    pub removed_holes: usize,
    pub loops: usize,
    pub commands: usize,
    pub svg_bytes: usize,
    pub colors: usize,
    pub regions: usize,
    pub segment_count: usize,
    pub point_count: usize,
    pub render_back_iou: f64,
    pub continuity_accepted_loops: usize,
    pub continuity_repairs: usize,
    pub fair_accepted_loops: usize,
    pub protected_components: usize,
    pub protected_holes: usize,
    pub median_thickness_px: f64,
    pub median_gap_px: f64,
    /// Color engine: fill palette in layer order (empty for Mono).
    pub palette: Vec<String>,
    /// Color engine: outline layer color, if an outline was extracted.
    pub outline_color: Option<String>,
    /// Color engine: outline pixels as a fraction of the foreground.
    pub outline_ratio: f64,
    /// Color engine: traced layers (fills plus outline).
    pub layer_count: usize,
    /// Color engine: render-back mean absolute color error.
    pub color_mae: f64,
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

pub type Point = (f64, f64);

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Segment {
    Line(Point),
    Quad(Point, Point),
    Cubic(Point, Point, Point),
    /// Elliptical arc (SVG `A` command), produced by the Color
    /// primitive optimizer when a run of curve segments lies on one
    /// ellipse (egg, round head, eye patch, balloon).
    Arc {
        rx: f64,
        ry: f64,
        rotation_deg: f64,
        large_arc: bool,
        sweep: bool,
        end: Point,
    },
}

impl Segment {
    pub fn end(&self) -> Point {
        match *self {
            Segment::Line(p) | Segment::Quad(_, p) | Segment::Cubic(_, _, p) => p,
            Segment::Arc { end, .. } => end,
        }
    }
}

/// Center parameterization of an elliptical arc (SVG 1.1 F.6.5):
/// returns (center, start angle, sweep angle) in radians, or `None`
/// for a degenerate arc. Radii are scaled up when too small to reach
/// both endpoints, exactly like an SVG renderer.
pub(crate) fn arc_center(
    start: Point,
    rx: f64,
    ry: f64,
    rotation_deg: f64,
    large_arc: bool,
    sweep: bool,
    end: Point,
) -> Option<(Point, f64, f64)> {
    if rx <= 0.0 || ry <= 0.0 || start == end {
        return None;
    }
    let phi = rotation_deg.to_radians();
    let (sin_phi, cos_phi) = phi.sin_cos();
    let dx = (start.0 - end.0) / 2.0;
    let dy = (start.1 - end.1) / 2.0;
    let x1 = cos_phi * dx + sin_phi * dy;
    let y1 = -sin_phi * dx + cos_phi * dy;
    let (mut rx, mut ry) = (rx, ry);
    let lambda = x1 * x1 / (rx * rx) + y1 * y1 / (ry * ry);
    if lambda > 1.0 {
        let scale = lambda.sqrt();
        rx *= scale;
        ry *= scale;
    }
    let num = (rx * rx * ry * ry - rx * rx * y1 * y1 - ry * ry * x1 * x1).max(0.0);
    let den = rx * rx * y1 * y1 + ry * ry * x1 * x1;
    if den == 0.0 {
        return None;
    }
    let mut co = (num / den).sqrt();
    if large_arc == sweep {
        co = -co;
    }
    let cx1 = co * rx * y1 / ry;
    let cy1 = -co * ry * x1 / rx;
    let center = (
        cos_phi * cx1 - sin_phi * cy1 + (start.0 + end.0) / 2.0,
        sin_phi * cx1 + cos_phi * cy1 + (start.1 + end.1) / 2.0,
    );
    let angle = |ux: f64, uy: f64, vx: f64, vy: f64| {
        let dot = ux * vx + uy * vy;
        let len = (ux * ux + uy * uy).sqrt() * (vx * vx + vy * vy).sqrt();
        let mut a = (dot / len).clamp(-1.0, 1.0).acos();
        if ux * vy - uy * vx < 0.0 {
            a = -a;
        }
        a
    };
    let start_angle = angle(1.0, 0.0, (x1 - cx1) / rx, (y1 - cy1) / ry);
    let mut sweep_angle = angle(
        (x1 - cx1) / rx,
        (y1 - cy1) / ry,
        (-x1 - cx1) / rx,
        (-y1 - cy1) / ry,
    );
    if !sweep && sweep_angle > 0.0 {
        sweep_angle -= 2.0 * std::f64::consts::PI;
    } else if sweep && sweep_angle < 0.0 {
        sweep_angle += 2.0 * std::f64::consts::PI;
    }
    Some((center, start_angle, sweep_angle))
}

/// Point on an elliptical arc at parameter angle `theta` (radians,
/// in the ellipse's rotated frame).
pub(crate) fn arc_point(center: Point, rx: f64, ry: f64, rotation_deg: f64, theta: f64) -> Point {
    let phi = rotation_deg.to_radians();
    let (sin_phi, cos_phi) = phi.sin_cos();
    let (sin_t, cos_t) = theta.sin_cos();
    (
        center.0 + rx * cos_t * cos_phi - ry * sin_t * sin_phi,
        center.1 + rx * cos_t * sin_phi + ry * sin_t * cos_phi,
    )
}

pub(crate) fn validate(image: &Image<'_>) -> Result<(), Error> {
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

/// Composite RGBA on white (Pillow `alpha_composite` rounding) and convert
/// to grayscale with Pillow's ITU-R BT.601 fixed-point luma.
fn to_gray(image: &Image<'_>) -> Vec<u8> {
    image
        .rgba
        .as_chunks::<4>()
        .0
        .iter()
        .map(|px| {
            let a = px[3] as u32;
            let comp = |c: u8| (c as u32 * a + 255 * (255 - a) + 127) / 255;
            let (r, g, b) = (comp(px[0]), comp(px[1]), comp(px[2]));
            ((r * 19595 + g * 38470 + b * 7471 + 0x8000) >> 16) as u8
        })
        .collect()
}

fn round_to(value: f64, decimals: i32) -> f64 {
    let factor = 10f64.powi(decimals);
    (value * factor).round_ties_even() / factor
}

/// Framing transform: returns (origin_x, origin_y, scale, offset_x,
/// offset_y) mapping source pixels to canvas coordinates as
/// `(x - origin_x) * scale + offset_x`. Default icon normalization
/// crops to the foreground bbox and centers it inside the padding
/// safe zone, which deliberately reframes the composition (uniform
/// scale, so proportions are preserved, but positions relative to
/// the frame change). `preserve_framing` fits the whole raster into
/// the canvas instead, keeping the original composition.
pub(crate) fn framing(
    preserve_framing: bool,
    canvas_size: u32,
    padding_ratio: f64,
    image_w: usize,
    image_h: usize,
    bbox: (usize, usize, usize, usize),
) -> (f64, f64, f64, f64, f64) {
    let canvas = canvas_size as f64;
    let (origin_x, origin_y, source_width, source_height, available) = if preserve_framing {
        (0.0, 0.0, image_w as f64, image_h as f64, canvas)
    } else {
        let (min_x, min_y, max_x, max_y) = bbox;
        (
            min_x as f64,
            min_y as f64,
            (max_x - min_x) as f64,
            (max_y - min_y) as f64,
            canvas - 2.0 * canvas * padding_ratio,
        )
    };
    let scale = (available / source_width).min(available / source_height);
    let offset_x = (canvas - source_width * scale) / 2.0;
    let offset_y = (canvas - source_height * scale) / 2.0;
    (origin_x, origin_y, scale, offset_x, offset_y)
}

/// Light validation for user-supplied CSS color / class values: they
/// are inserted verbatim into SVG attributes, so reject anything that
/// could break out of the attribute or smuggle markup. The value
/// itself is not parsed; browsers understand hex, rgb(), hsl(),
/// oklab(), oklch(), currentColor and transparent.
fn validate_paint(value: &str, what: &'static str) -> Result<String, Error> {
    let v = value.trim();
    if v.is_empty()
        || v.chars()
            .any(|c| c.is_control() || matches!(c, '<' | '>' | '"' | '\''))
        || v.to_ascii_lowercase().contains("url(")
    {
        return Err(Error::InvalidConfig(what));
    }
    Ok(v.to_string())
}

/// Resolve foreground/background color-vs-class options into SVG
/// fragments. Returns (svg fill attribute value, optional svg class,
/// background rect element). Defaults reproduce the historical output
/// byte for byte: `currentColor`, no class, no rect.
fn mono_paint(config: &MonoConfig) -> Result<(String, Option<String>, String), Error> {
    if config.foreground.is_some() && config.foreground_class.is_some() {
        return Err(Error::InvalidConfig(
            "foreground and foreground_class are mutually exclusive",
        ));
    }
    if config.background.is_some() && config.background_class.is_some() {
        return Err(Error::InvalidConfig(
            "background and background_class are mutually exclusive",
        ));
    }
    let fill = match &config.foreground {
        Some(v) => validate_paint(v, "invalid foreground color")?,
        None => "currentColor".to_string(),
    };
    let class = match &config.foreground_class {
        Some(v) => Some(validate_paint(v, "invalid foreground_class")?),
        None => None,
    };
    let c = config.canvas_size;
    let rect = if let Some(v) = &config.background {
        let v = validate_paint(v, "invalid background color")?;
        if v.eq_ignore_ascii_case("transparent") {
            String::new()
        } else {
            format!("<rect width=\"{c}\" height=\"{c}\" fill=\"{v}\"/>")
        }
    } else if let Some(v) = &config.background_class {
        let v = validate_paint(v, "invalid background_class")?;
        // Presentation attribute loses to any CSS class rule, so a
        // Tailwind fill-* class paints the rect; without CSS the
        // background stays transparent instead of default black.
        format!("<rect width=\"{c}\" height=\"{c}\" fill=\"transparent\" class=\"{v}\"/>")
    } else {
        String::new()
    };
    Ok((fill, class, rect))
}

/// Convert a black-and-white silhouette / mono-pictogram raster to SVG.
/// Macumba Mono v3.0.0 engine, gated by
/// byte-identical output on the golden mono-24 fixture set. Opt-in
/// candidates that never passed their gate (intent DP, coverage/SDF,
/// collection grammar, small-size polish) return `NotImplemented`.
pub fn convert_mono(image: &Image<'_>, config: &MonoConfig) -> Result<Output, Error> {
    validate(image)?;
    let (fill, fg_class, bg_rect) = mono_paint(config)?;
    if config.intent_dp {
        return Err(Error::NotImplemented("intent DP candidate"));
    }
    if config.coverage_sdf {
        return Err(Error::NotImplemented("coverage/SDF candidate"));
    }
    if config.collection_grammar {
        return Err(Error::NotImplemented("collection grammar candidate"));
    }
    if config.small_size_polish {
        return Err(Error::NotImplemented("small-size polish candidate"));
    }
    if config.canvas_size == 0 {
        return Err(Error::InvalidConfig("canvas_size must be positive"));
    }
    if !(0.0..0.5).contains(&config.padding_ratio) {
        return Err(Error::InvalidConfig("padding_ratio must be in [0, 0.5)"));
    }
    if !(0.0 < config.corner_angle && config.corner_angle < 180.0) {
        return Err(Error::InvalidConfig(
            "corner_angle must be between 0 and 180",
        ));
    }
    for (value, name) in [
        (config.max_curve_offset, "max_curve_offset"),
        (config.optimal_path_penalty, "optimal_path_penalty"),
        (config.optimal_curve_deviation, "optimal_curve_deviation"),
        (config.continuity_tolerance, "continuity_tolerance"),
        (config.continuity_min_run, "continuity_min_run"),
        (config.mdl_merge_tolerance, "mdl_merge_tolerance"),
        (config.mdl_merge_weight, "mdl_merge_weight"),
        (config.fairness_iou_budget, "fairness_iou_budget"),
        (config.fair_curve_tolerance, "fair_curve_tolerance"),
    ] {
        if value < 0.0 {
            return Err(Error::InvalidConfig(match name {
                "max_curve_offset" => "max_curve_offset must not be negative",
                "optimal_path_penalty" => "optimal_path_penalty must not be negative",
                "optimal_curve_deviation" => "optimal_curve_deviation must not be negative",
                "continuity_tolerance" => "continuity_tolerance must not be negative",
                "continuity_min_run" => "continuity_min_run must not be negative",
                "mdl_merge_tolerance" => "mdl_merge_tolerance must not be negative",
                "mdl_merge_weight" => "mdl_merge_weight must not be negative",
                "fairness_iou_budget" => "fairness_iou_budget must not be negative",
                _ => "fair_curve_tolerance must not be negative",
            }));
        }
    }
    if config.optimal_path_max_span < 2 {
        return Err(Error::InvalidConfig(
            "optimal_path_max_span must be at least 2",
        ));
    }
    if config.compact_precision <= 0.0 {
        return Err(Error::InvalidConfig("compact_precision must be positive"));
    }
    if config.fair_curve_window <= 0.0 {
        return Err(Error::InvalidConfig("fair_curve_window must be positive"));
    }

    let (w, h) = (image.width as usize, image.height as usize);
    let gray = to_gray(image);
    let threshold = config
        .threshold
        .map(u32::from)
        .unwrap_or_else(|| port_a::otsu_threshold(&gray));
    let raw_mask: Vec<bool> = gray.iter().map(|&g| (g as u32) < threshold).collect();
    let (mask, cleanup) = port_a::clean_mask(
        &raw_mask,
        w,
        h,
        config.min_component_area,
        config.min_hole_area,
        config.semantic_detail_protection,
    );
    let foreground = mask.iter().filter(|&&m| m).count();
    if foreground == 0 {
        return Err(Error::EmptyForeground);
    }
    let (mut min_x, mut min_y, mut max_x, mut max_y) = (w, h, 0usize, 0usize);
    for y in 0..h {
        for x in 0..w {
            if mask[y * w + x] {
                min_x = min_x.min(x);
                min_y = min_y.min(y);
                max_x = max_x.max(x + 1);
                max_y = max_y.max(y + 1);
            }
        }
    }
    let (origin_x, origin_y, scale, offset_x, offset_y) = framing(
        config.preserve_framing,
        config.canvas_size,
        config.padding_ratio,
        w,
        h,
        (min_x, min_y, max_x, max_y),
    );

    let loops = if config.optimal_path {
        port_a::boundary_loops(&mask, w, h)
    } else {
        port_a::marching_squares(&mask, w, h)
    };
    let mut path_parts: Vec<String> = Vec::new();
    let mut point_count = 0usize;
    let mut segment_count = 0usize;
    let mut iou_total = 0.0f64;
    let mut continuity_accepted_loops = 0usize;
    let mut continuity_repairs = 0usize;
    let mut fair_accepted_loops = 0usize;
    for loop_pts in &loops {
        let scaled: Vec<Point> = loop_pts
            .iter()
            .map(|&(x, y)| {
                (
                    (x - origin_x) * scale + offset_x,
                    (y - origin_y) * scale + offset_y,
                )
            })
            .collect();
        let (mut start, mut segments, simplified, iou) = if config.optimal_path
            && config.potrace_fit
        {
            let (start, segments, simplified) = port_b::potrace_loop_path(&scaled, config);
            let iou = if config.render_back_selection {
                port_b::loop_iou(
                    &scaled,
                    &port_b::sample_segments(start, &segments),
                    config.canvas_size,
                )
            } else {
                1.0
            };
            (start, segments, simplified, iou)
        } else if config.optimal_path {
            let (start, segments, simplified, info) = port_b::optimal_loop_path(&scaled, config);
            continuity_accepted_loops += usize::from(info.continuity_accepted);
            continuity_repairs += info.continuity_repairs;
            fair_accepted_loops += usize::from(info.fair_accepted);
            let iou = if config.render_back_selection {
                port_b::loop_iou(
                    &scaled,
                    &port_b::sample_segments(start, &segments),
                    config.canvas_size,
                )
            } else {
                1.0
            };
            (start, segments, simplified, iou)
        } else {
            let simplified = port_a::simplify_closed(&scaled, config.simplify_epsilon);
            let (start, segments, _mode, iou) =
                port_b::choose_loop_path(&scaled, &simplified, config);
            (start, segments, simplified, iou)
        };
        if config.mdl_merge && !config.potrace_fit {
            let (s, segs, _merges) = port_c::mdl_merge_loop(&scaled, start, segments, config);
            start = s;
            segments = segs;
        }
        point_count += simplified.len();
        segment_count += segments.len();
        iou_total += iou;
        if config.compact_path {
            let mut path_data = None;
            for step in [
                config.compact_precision,
                config.compact_precision / 2.0,
                0.01,
            ] {
                let (q_start, q_segments) = port_c::quantize_segments(start, &segments, step);
                let q_iou = port_b::loop_iou(
                    &scaled,
                    &port_b::sample_segments(q_start, &q_segments),
                    config.canvas_size,
                );
                if q_iou >= iou - 0.0005 || step == 0.01 {
                    path_data = Some(port_c::compact_path_data(q_start, &q_segments, step));
                    break;
                }
            }
            path_parts.push(path_data.expect("compact path always produced"));
        } else {
            path_parts.push(port_c::segments_path_data(start, &segments));
        }
    }
    let path = path_parts.concat();
    let class_attr = match &fg_class {
        Some(v) => format!(" class=\"{v}\""),
        None => String::new(),
    };
    let svg = format!(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 {c} {c}\" \
         fill=\"{fill}\" fill-rule=\"evenodd\"{class_attr}>{bg_rect}<path d=\"{path}\"/></svg>\n",
        c = config.canvas_size
    );
    let thickness = if config.semantic_detail_protection {
        port_c::thickness_stats(&mask, w, h)
    } else {
        (0.0, 0.0)
    };
    let report = Report {
        algorithm: ALGORITHM_NAME,
        algorithm_version: VERSION,
        engine: Engine::Mono.as_str(),
        width: image.width,
        height: image.height,
        canvas_size: config.canvas_size,
        threshold: u8::try_from(threshold).ok(),
        foreground_ratio: round_to(foreground as f64 / (w * h) as f64, 6),
        components: cleanup.component_count,
        holes: cleanup.hole_count,
        removed_components: cleanup.removed_component_count,
        removed_holes: cleanup.filled_hole_count,
        loops: loops.len(),
        commands: segment_count + loops.len() * 2,
        svg_bytes: svg.len(),
        colors: 1,
        regions: cleanup.component_count,
        segment_count,
        point_count,
        render_back_iou: if loops.is_empty() {
            1.0
        } else {
            round_to(iou_total / loops.len() as f64, 6)
        },
        continuity_accepted_loops,
        continuity_repairs,
        fair_accepted_loops,
        protected_components: cleanup.protected_component_count,
        protected_holes: cleanup.protected_hole_count,
        median_thickness_px: round_to(thickness.0, 2),
        median_gap_px: round_to(thickness.1, 2),
        palette: Vec::new(),
        outline_color: None,
        outline_ratio: 0.0,
        layer_count: 1,
        color_mae: 0.0,
    };
    Ok(Output { svg, report })
}

/// Convert a flat color graphic to SVG. Faithful Rust port of the
/// Python Macumba Color v0.1.0 prototype.
pub fn convert_color(image: &Image<'_>, config: &ColorConfig) -> Result<Output, Error> {
    color::convert_color(image, config)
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
    fn default_config_matches_fewer_commands_preset() {
        let c = MonoConfig::default();
        assert_eq!(c.canvas_size, 512);
        assert_eq!(c.padding_ratio, 0.0625);
        assert_eq!(c.min_component_area, 12);
        assert_eq!(c.min_hole_area, 12);
        assert_eq!(c.simplify_epsilon, 1.0);
        assert!(c.fair_curve && c.continuity && c.semantic_detail_protection);
        assert!(c.mdl_merge && !c.intent_dp && !c.coverage_sdf);
        assert_eq!(c.optimal_path_penalty, 25.0);
        assert!(c.potrace_fit);
    }

    #[test]
    fn otsu_separates_black_and_white() {
        let gray = vec![0u8; 50]
            .into_iter()
            .chain(vec![255u8; 50])
            .collect::<Vec<_>>();
        let t = port_a::otsu_threshold(&gray);
        assert!((1..=256).contains(&t));
        assert!(gray.iter().filter(|&&g| (g as u32) < t).count() == 50);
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
    fn color_traces_flat_graphic_with_outline() {
        // Red square with a black border on white background.
        let mut rgba = Vec::new();
        for y in 0..64u32 {
            for x in 0..64u32 {
                let inside = (8..56).contains(&x) && (8..56).contains(&y);
                let border = inside && (!(12..52).contains(&x) || !(12..52).contains(&y));
                let px: [u8; 4] = if border {
                    [10, 10, 10, 255]
                } else if inside {
                    [220, 60, 60, 255]
                } else {
                    [255, 255, 255, 255]
                };
                rgba.extend_from_slice(&px);
            }
        }
        let out = convert_color(
            &Image {
                width: 64,
                height: 64,
                rgba: &rgba,
            },
            &ColorConfig::default(),
        )
        .unwrap();
        assert_eq!(out.report.engine, "color");
        assert_eq!(out.report.algorithm, "Macumba Color");
        assert_eq!(out.report.colors, 1);
        assert_eq!(out.report.palette, vec!["#dc3c3c".to_string()]);
        assert_eq!(out.report.outline_color.as_deref(), Some("#0a0a0a"));
        assert_eq!(out.report.layer_count, 2);
        assert!(out.svg.contains("viewBox=\"0 0 512 512\""));
        assert!(out.svg.contains("fill=\"#dc3c3c\""));
        assert!(out.report.render_back_iou > 0.95);
        assert!(out.report.color_mae < 5.0);
    }

    #[test]
    fn color_rejects_empty_foreground() {
        let rgba = vec![0u8; 8 * 8 * 4]; // fully transparent
        assert_eq!(
            convert_color(
                &Image {
                    width: 8,
                    height: 8,
                    rgba: &rgba
                },
                &ColorConfig::default()
            ),
            Err(Error::EmptyForeground)
        );
    }

    #[test]
    fn preserve_framing_keeps_original_positions() {
        // Asymmetric composition in a 512 frame: default normalization
        // crops to the bbox and re-centers (reframing), preserve_framing
        // must keep the rectangle at its source coordinates.
        let rgba = image_from_mask(512, 512, |x, y| {
            (50..200).contains(&x) && (80..280).contains(&y)
        });
        let image = Image {
            width: 512,
            height: 512,
            rgba: &rgba,
        };
        let preserved = convert_mono(
            &image,
            &MonoConfig {
                preserve_framing: true,
                ..MonoConfig::default()
            },
        )
        .unwrap();
        assert!(preserved.svg.contains("M50 80"), "{}", preserved.svg);
        let normalized = convert_mono(&image, &MonoConfig::default()).unwrap();
        assert!(!normalized.svg.contains("M50 80"), "{}", normalized.svg);
    }
    #[test]
    fn mono_foreground_background_colors_and_classes() {
        let rgba = image_from_mask(64, 64, |x, y| {
            (16..48).contains(&x) && (16..48).contains(&y)
        });
        let image = Image {
            width: 64,
            height: 64,
            rgba: &rgba,
        };
        // Default output is unchanged: currentColor, no rect, no class.
        let out = convert_mono(&image, &MonoConfig::default()).unwrap();
        assert!(!out.svg.contains("<rect"));
        assert!(!out.svg.contains("class="));
        // CSS colors pass through verbatim, background becomes a rect.
        let cfg = MonoConfig {
            foreground: Some("oklch(0.21 0.03 265)".into()),
            background: Some("#f9fafb".into()),
            ..MonoConfig::default()
        };
        let out = convert_mono(&image, &cfg).unwrap();
        assert!(out.svg.contains("fill=\"oklch(0.21 0.03 265)\""));
        assert!(out
            .svg
            .contains("<rect width=\"512\" height=\"512\" fill=\"#f9fafb\"/><path"));
        // Explicit transparent background emits no rect.
        let cfg = MonoConfig {
            background: Some("transparent".into()),
            ..MonoConfig::default()
        };
        assert!(!convert_mono(&image, &cfg).unwrap().svg.contains("<rect"));
        // Tailwind-style classes land in class attributes.
        let cfg = MonoConfig {
            foreground_class: Some("text-gray-950".into()),
            background_class: Some("fill-gray-50".into()),
            ..MonoConfig::default()
        };
        let out = convert_mono(&image, &cfg).unwrap();
        assert!(out.svg.contains("fill=\"currentColor\""));
        assert!(out.svg.contains("class=\"text-gray-950\""));
        assert!(out.svg.contains("class=\"fill-gray-50\""));
        // Color and class are mutually exclusive; markup is rejected.
        for cfg in [
            MonoConfig {
                foreground: Some("#000".into()),
                foreground_class: Some("text-black".into()),
                ..MonoConfig::default()
            },
            MonoConfig {
                background: Some("#fff".into()),
                background_class: Some("fill-white".into()),
                ..MonoConfig::default()
            },
            MonoConfig {
                foreground: Some("\"><script>".into()),
                ..MonoConfig::default()
            },
            MonoConfig {
                background: Some("url(evil)".into()),
                ..MonoConfig::default()
            },
        ] {
            assert!(matches!(
                convert_mono(&image, &cfg),
                Err(Error::InvalidConfig(_))
            ));
        }
    }
}
