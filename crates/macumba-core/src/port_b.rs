//! Faithful port of the middle of the Python Macumba Mono reference
//! (`stylo_vectorize/mono.py`, lines 1250-2238): the optimal-loop path
//! assembly with its per-loop fair-curve gate, the continuity /
//! fair-curve refit machinery (predicted tangents, smoothed and fair
//! anchors, predictive Hermite spans, glitch-join repair and glitch
//! vertex pruning), the tangent-jump and heading-fairness scores, and
//! the render-back helpers (`sample_segments`, `loop_iou`,
//! `loop_topology`, `choose_loop_path`).
//!
//! Porting notes:
//! - All arithmetic is `f64`, with operation order kept as in the
//!   Python / NumPy original wherever practical (sequential sums,
//!   first-maximum `argmax` / first-minimum `argmin` tie-breaking).
//!   Python scalar `x ** 2` goes through C `pow`, so it is ported as
//!   `powf(2.0)`; NumPy array `** 2` is a plain multiplication and is
//!   ported as `x * x`, while NumPy `** 3` is `powf(3.0)` (the same
//!   conventions as `port_a`).
//! - `math.dist` / `math.hypot` are ported as `f64::hypot`.
//! - The Intent DP stage is not ported: [`optimal_loop_path`] skips
//!   the `intent_dp` branch entirely (the caller returns
//!   `NotImplemented` when `intent_dp` is enabled), and the Python
//!   `coverage` parameter is dropped.
//! - `loop_iou` / `loop_topology` rasterise polygons exactly the way
//!   Pillow's `ImageDraw.polygon` fill does (see
//!   `rasterize_polygon`): coordinates are truncated toward zero to
//!   integers, horizontal edges are drawn as inclusive spans, and
//!   each scanline collects the `f32` edge intersections (duplicating
//!   an edge's intersection on its bottom row, with the
//!   discontiguous-corner adjustment), sorts them and fills pairs
//!   from `ROUND_UP` of the left intersection to `ROUND_DOWN` of the
//!   right one, both inclusive. It is *not* a pixel-centre rule.

use crate::port_a::*;
use crate::{MonoConfig, Point, Segment};
use std::collections::{HashMap, HashSet};

/// Euclidean distance, the port of `math.dist(a, b)`.
fn dist(a: Point, b: Point) -> f64 {
    (a.0 - b.0).hypot(a.1 - b.1)
}

/// Per-loop outcome flags of [`optimal_loop_path`] (the Python `info`
/// dict, minus `intent_accepted`, which belongs to the unported
/// Intent DP stage).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) struct LoopInfo {
    pub(crate) continuity_accepted: bool,
    pub(crate) continuity_repairs: usize,
    pub(crate) fair_accepted: bool,
}

/// Optimal-polygon path for one exact boundary loop.
///
/// Straight polygon edges stay lines; an edge becomes a cubic only when the
/// boundary deviates from the chord by more than
/// `optimal_curve_deviation` and the edge is long enough for a curve to
/// help, which keeps file size and command count down.
///
/// Returns `(start, segments, vertices, info)`. The Python original
/// additionally runs the Intent DP candidate when `config.intent_dp`
/// is set; that stage is not ported and the branch is skipped here.
pub(crate) fn optimal_loop_path(
    loop_pts: &[Point],
    config: &MonoConfig,
) -> (Point, Vec<Segment>, Vec<Point>, LoopInfo) {
    let scale = config.canvas_size as f64 / 512.0;
    // The penalty was tuned for boundary steps of about one canvas pixel.
    // Squared-deviation sums grow with step length, so scale the penalty by
    // the mean step to keep behaviour stable for smaller source rasters.
    let steps: Vec<f64> = (0..loop_pts.len())
        .map(|index| dist(loop_pts[index], loop_pts[(index + 1) % loop_pts.len()]))
        .collect();
    let mean_step = if steps.is_empty() {
        1.0
    } else {
        steps.iter().sum::<f64>() / steps.len() as f64
    };
    let penalty = config.optimal_path_penalty * scale * scale * mean_step;
    let indices = optimal_polygon_indices(loop_pts, penalty, config.optimal_path_max_span as usize);
    let mut vertices: Vec<Point> = indices.iter().map(|&index| loop_pts[index]).collect();
    let mut edge_cache: Option<HashMap<(usize, usize), Segment>> = Some(HashMap::new());
    let mut segments: Vec<Segment> = (0..indices.len())
        .map(|position| {
            cached_edge_segment(
                loop_pts,
                indices[position],
                indices[(position + 1) % indices.len()],
                config,
                &mut edge_cache,
            )
        })
        .collect();
    let mut info = LoopInfo::default();
    let mut start = vertices[0];
    if config.continuity && config.smooth {
        let (accepted, repairs);
        if config.fair_curve {
            // Per-loop fair-curve gate: the fair candidate must earn its
            // smoothing.  It wins only when heading fairness improves
            // materially (or the loop simplifies a lot without getting
            // less fair), topology is unchanged and render-back IoU
            // stays within a small explicit budget versus the standard
            // continuity path.  Detailed small loops where smoothing
            // would erase intended structure keep the standard path.
            let pruned = prune_glitch_vertices(loop_pts, &indices, config, &mut edge_cache);
            let std_config = MonoConfig {
                fair_curve: false,
                ..config.clone()
            };
            let std = continuity_refit(
                loop_pts,
                &indices,
                vertices.clone(),
                segments.clone(),
                &std_config,
                Some(pruned.clone()),
                &mut edge_cache,
            );
            let fair = continuity_refit(
                loop_pts,
                &indices,
                vertices.clone(),
                segments.clone(),
                config,
                Some(pruned),
                &mut edge_cache,
            );
            let std_fairness = fairness_score(std.0, &std.1);
            let fair_fairness = fairness_score(fair.0, &fair.1);
            let earns = (fair_fairness <= std_fairness * 0.92
                || (fair.1.len() as f64 <= 0.85 * std.1.len() as f64
                    && fair_fairness <= std_fairness))
                && fair.1.len() <= std.1.len() + (std.1.len() / 10).max(2);
            // Pre-gate: raster IoU/topology only when fairness already earns
            // the smoothing; the acceptance outcome is unchanged.
            let mut topology_same = false;
            let (mut fair_iou, mut std_iou) = (0.0, 0.0);
            if earns {
                let std_sampled = sample_segments(std.0, &std.1);
                let fair_sampled = sample_segments(fair.0, &fair.1);
                std_iou = loop_iou(loop_pts, &std_sampled, config.canvas_size);
                fair_iou = loop_iou(loop_pts, &fair_sampled, config.canvas_size);
                topology_same = loop_topology(&fair_sampled, config.canvas_size)
                    == loop_topology(&std_sampled, config.canvas_size);
            }
            if topology_same && earns && fair_iou >= std_iou - 0.0035 {
                (start, segments, vertices, accepted, repairs) = fair;
                info.fair_accepted = true;
            } else {
                (start, segments, vertices, accepted, repairs) = std;
            }
        } else {
            (start, segments, vertices, accepted, repairs) = continuity_refit(
                loop_pts,
                &indices,
                vertices,
                segments,
                config,
                None,
                &mut edge_cache,
            );
        }
        info.continuity_accepted = accepted;
        info.continuity_repairs = repairs;
    }
    // The Intent DP branch (`config.intent_dp`) is intentionally not
    // ported; the caller rejects that configuration up front.
    (start, segments, vertices, info)
}

/// Heading of `vector` in degrees, the port of
/// `math.degrees(math.atan2(vector[1], vector[0]))`.
pub(crate) fn direction_angle(vector: Point) -> f64 {
    vector.1.atan2(vector.0).to_degrees()
}

/// Smallest absolute difference between two headings, in degrees.
pub(crate) fn angle_difference(first: f64, second: f64) -> f64 {
    let difference = (first - second).abs() % 360.0;
    difference.min(360.0 - difference)
}

/// Return vertices, incoming/outgoing tangent angles and chord lengths.
///
/// `vertices` has one more entry than `segments` (the start plus every
/// segment end); `incoming[i]` / `outgoing[i]` are the tangent angles
/// at the end / start of segment `i`, and `lengths[i]` is its chord
/// length.
pub(crate) fn segment_endpoint_tangents(
    start: Point,
    segments: &[Segment],
) -> (Vec<Point>, Vec<f64>, Vec<f64>, Vec<f64>) {
    let mut vertices = vec![start];
    let mut incoming: Vec<f64> = Vec::new();
    let mut outgoing: Vec<f64> = Vec::new();
    let mut lengths: Vec<f64> = Vec::new();
    let mut current = start;
    for &segment in segments {
        let (out_vector, in_vector, end) = match segment {
            Segment::Line(end) => {
                let vector = (end.0 - current.0, end.1 - current.1);
                (vector, vector, end)
            }
            Segment::Quad(control, end) => (
                (control.0 - current.0, control.1 - current.1),
                (end.0 - control.0, end.1 - control.1),
                end,
            ),
            Segment::Cubic(control1, control2, end) => (
                (control1.0 - current.0, control1.1 - current.1),
                (end.0 - control2.0, end.1 - control2.1),
                end,
            ),
            Segment::Arc {
                rx,
                ry,
                rotation_deg,
                large_arc,
                sweep,
                end,
            } => {
                let sampled =
                    crate::arc_center(current, rx, ry, rotation_deg, large_arc, sweep, end)
                        .map(|(center, start_angle, sweep_angle)| {
                            (
                                crate::arc_point(
                                    center,
                                    rx,
                                    ry,
                                    rotation_deg,
                                    start_angle + sweep_angle * 0.05,
                                ),
                                crate::arc_point(
                                    center,
                                    rx,
                                    ry,
                                    rotation_deg,
                                    start_angle + sweep_angle * 0.95,
                                ),
                            )
                        })
                        .unwrap_or((end, current));
                (
                    (sampled.0 .0 - current.0, sampled.0 .1 - current.1),
                    (end.0 - sampled.1 .0, end.1 - sampled.1 .1),
                    end,
                )
            }
        };
        outgoing.push(direction_angle(out_vector));
        incoming.push(direction_angle(in_vector));
        lengths.push(dist(current, end));
        vertices.push(end);
        current = end;
    }
    (vertices, incoming, outgoing, lengths)
}

/// Turn measured over a boundary window, in boundary steps.
pub(crate) fn boundary_turn(loop_pts: &[Point], index: usize, window: usize) -> f64 {
    let count = loop_pts.len();
    if count < 5 {
        return 0.0;
    }
    let window = window.min(count / 2).max(1);
    let point = loop_pts[index];
    let before = loop_pts[(index + count - window) % count];
    let after = loop_pts[(index + window) % count];
    angle_difference(
        direction_angle((point.0 - before.0, point.1 - before.1)),
        direction_angle((after.0 - point.0, after.1 - point.1)),
    )
}

/// Distinguish a designed corner from an isolated staircase glitch.
///
/// A designed corner keeps turning when the measurement window grows.  A
/// one-pixel offset or dot turns sharply only at the smallest scale and
/// then the boundary resumes its earlier heading, so its turn decays.
pub(crate) fn persistent_corner(loop_pts: &[Point], index: usize) -> bool {
    let turn8 = boundary_turn(loop_pts, index, 8);
    let turn16 = boundary_turn(loop_pts, index, 16);
    let turn32 = boundary_turn(loop_pts, index, 32);
    (turn16 >= 50.0 && turn32 >= 38.0) || (turn8 >= 75.0 && turn16 >= 55.0)
}

/// Estimate the intended heading from several boundary scales.
///
/// Headings from short, medium and long chords around the anchor are
/// averaged as unit vectors.  The long chords predict where the stroke was
/// going before a one-pixel interruption; the short chord keeps genuine
/// local curvature.  At run ends only the available side is used, which
/// preserves the corner at the boundary of a smooth run.
pub(crate) fn predicted_tangent(chain: &[Point], position: usize, scale: f64) -> Point {
    let count = chain.len();
    if count < 2 {
        return (1.0, 0.0);
    }

    fn at_distance(chain: &[Point], position: usize, direction: isize, target: f64) -> Point {
        let count = chain.len() as isize;
        let mut travelled = 0.0;
        let mut index = position as isize;
        while 0 <= index + direction && index + direction < count {
            let nxt = index + direction;
            let step = dist(chain[index as usize], chain[nxt as usize]);
            if travelled + step >= target {
                let ratio = if step != 0.0 {
                    (target - travelled) / step
                } else {
                    0.0
                };
                return (
                    chain[index as usize].0
                        + ratio * (chain[nxt as usize].0 - chain[index as usize].0),
                    chain[index as usize].1
                        + ratio * (chain[nxt as usize].1 - chain[index as usize].1),
                );
            }
            travelled += step;
            index = nxt;
        }
        chain[index as usize]
    }

    let mut weighted: Point = (0.0, 0.0);
    for (window, weight) in [(6.0, 1.0), (12.0, 2.0), (24.0, 2.0)] {
        let before = at_distance(chain, position, -1, window * scale);
        let after = at_distance(chain, position, 1, window * scale);
        let vector = (after.0 - before.0, after.1 - before.1);
        let norm = vector.0.hypot(vector.1);
        if norm > 1e-9 {
            // weighted += weight * vector / norm
            weighted.0 += weight * vector.0 / norm;
            weighted.1 += weight * vector.1 / norm;
        }
    }
    if weighted.0.hypot(weighted.1) < 1e-9 {
        let before = chain[position.saturating_sub(1)];
        let after = chain[(position + 1).min(count - 1)];
        return unit((after.0 - before.0, after.1 - before.1));
    }
    unit(weighted)
}

/// Move an interior anchor a little toward its local boundary centroid.
///
/// This removes the residual one-pixel sideways offset of a restarted
/// stroke.  Movement is capped, and run endpoints (persistent corners) are
/// never moved by the caller.
pub(crate) fn smoothed_anchor(chain: &[Point], position: usize, scale: f64) -> Point {
    let point = chain[position];
    let neighbours = &chain[position.saturating_sub(3)..(position + 4).min(chain.len())];
    let centroid = (
        neighbours.iter().map(|item| item.0).sum::<f64>() / neighbours.len() as f64,
        neighbours.iter().map(|item| item.1).sum::<f64>() / neighbours.len() as f64,
    );
    let mut offset = (centroid.0 - point.0, centroid.1 - point.1);
    let distance = offset.0.hypot(offset.1);
    let cap = 0.7 * scale;
    if distance > cap && distance > 0.0 {
        offset = (offset.0 * cap / distance, offset.1 * cap / distance);
    }
    (point.0 + offset.0, point.1 + offset.1)
}

/// Quadratic local estimate of the intended stroke at an anchor.
///
/// A weighted quadratic fit of x(s), y(s) over +/- `window` px of arc
/// (Savitzky-Golay) preserves genuine curvature trend while averaging
/// out the one-pixel raster noise that otherwise becomes a visible
/// bump at every continuity split anchor.  Movement is capped.
pub(crate) fn fair_anchor(chain: &[Point], position: usize, scale: f64, window: f64) -> Point {
    let point = chain[position];
    let limit = window * scale;
    let mut offsets: Vec<f64> = vec![0.0];
    let mut points: Vec<Point> = vec![point];
    for direction in [-1isize, 1] {
        let mut travelled = 0.0;
        let mut index = position as isize;
        while 0 <= index + direction && index + direction < chain.len() as isize {
            let nxt = index + direction;
            let step = dist(chain[index as usize], chain[nxt as usize]);
            travelled += step;
            if travelled > limit {
                break;
            }
            offsets.push(direction as f64 * travelled);
            points.push(chain[nxt as usize]);
            index = nxt;
        }
    }
    if points.len() < 7 {
        return smoothed_anchor(chain, position, scale);
    }
    // weights = maximum(0.05, 1.0 - abs(s) / max(limit, 1e-9));
    // design = [1, s, s**2] (NumPy `** 2` is a plain multiplication);
    // coeffs = lstsq(design * sqrt(weights), coords * sqrt(weights)).
    // NumPy's gelsd SVD is replaced by Householder QR least squares
    // (both backward stable; the normal equations squared the
    // condition number and flipped 0.1 px quantization on the former flat fixture set).
    // Only coeffs[0] (the estimate at s = 0) is used.  Python falls
    // back to the smoothed anchor on LinAlgError, mirrored here by an
    // exactly singular system.
    let sqrt_weights: Vec<f64> = offsets
        .iter()
        .map(|&s| (1.0 - s.abs() / limit.max(1e-9)).max(0.05).sqrt())
        .collect();
    let mut a: Vec<[f64; 3]> = offsets
        .iter()
        .zip(&sqrt_weights)
        .map(|(&s, &w)| [w, s * w, s * s * w])
        .collect();
    let mut b: Vec<[f64; 2]> = points
        .iter()
        .zip(&sqrt_weights)
        .map(|(point, &w)| [point.0 * w, point.1 * w])
        .collect();
    let n = a.len();
    for k in 0..3 {
        let norm = (k..n).map(|i| a[i][k] * a[i][k]).sum::<f64>().sqrt();
        if norm == 0.0 {
            return smoothed_anchor(chain, position, scale);
        }
        let alpha = if a[k][k] >= 0.0 { -norm } else { norm };
        let mut v: Vec<f64> = (k..n).map(|i| a[i][k]).collect();
        v[0] -= alpha;
        let v_norm = v.iter().map(|x| x * x).sum::<f64>().sqrt();
        if v_norm == 0.0 {
            continue;
        }
        for slot in &mut v {
            *slot /= v_norm;
        }
        for j in k..3 {
            let dot: f64 = (0..n - k).map(|i| v[i] * a[k + i][j]).sum();
            for i in 0..n - k {
                a[k + i][j] -= 2.0 * v[i] * dot;
            }
        }
        for j in 0..2 {
            let dot: f64 = (0..n - k).map(|i| v[i] * b[k + i][j]).sum();
            for i in 0..n - k {
                b[k + i][j] -= 2.0 * v[i] * dot;
            }
        }
    }
    let mut coeffs = [[0.0f64; 2]; 3];
    for k in (0..3).rev() {
        if a[k][k] == 0.0 {
            return smoothed_anchor(chain, position, scale);
        }
        for j in 0..2 {
            let rest: f64 = (k + 1..3).map(|m| a[k][m] * coeffs[m][j]).sum();
            coeffs[k][j] = (b[k][j] - rest) / a[k][k];
        }
    }
    let estimate = (coeffs[0][0], coeffs[0][1]);
    let mut offset = (estimate.0 - point.0, estimate.1 - point.1);
    let distance = offset.0.hypot(offset.1);
    let cap = 1.6 * scale;
    if distance > cap && distance > 0.0 {
        offset = (offset.0 * cap / distance, offset.1 * cap / distance);
    }
    (point.0 + offset.0, point.1 + offset.1)
}

/// Fit one smooth run as G1 cubic Hermite spans with predicted tangents.
///
/// The whole run is fitted jointly instead of segment by segment: every
/// interior anchor receives one predicted tangent, estimated from the full
/// run on both sides of the anchor, shared by the cubic before and after
/// it, so tangent continuity is exact there by construction.  Control-point
/// distances along those tangents are fitted by least squares.  A span is
/// split at its largest geometric error when a single cubic cannot follow
/// the boundary within the tolerance, which keeps genuine curvature.
///
/// `end_position` defaults to the last chain index when `None`
/// (Python's `end_position: int | None = None`).
#[allow(clippy::too_many_arguments)]
pub(crate) fn fit_predictive_span(
    chain: &[Point],
    config: &MonoConfig,
    scale: f64,
    start_position: usize,
    end_position: Option<usize>,
    move_start: bool,
    move_end: bool,
    depth: usize,
) -> Vec<Segment> {
    let end_position = end_position.unwrap_or(chain.len() - 1);
    let span = &chain[start_position..=end_position];
    if span.len() < 2 {
        return Vec::new();
    }
    let fair = config.fair_curve;
    let start = if move_start && fair {
        fair_anchor(chain, start_position, scale, config.fair_curve_window)
    } else if move_start {
        smoothed_anchor(chain, start_position, scale)
    } else {
        chain[start_position]
    };
    let end = if move_end && fair {
        fair_anchor(chain, end_position, scale, config.fair_curve_window)
    } else if move_end {
        smoothed_anchor(chain, end_position, scale)
    } else {
        chain[end_position]
    };
    let chord = dist(start, end);
    let arc: f64 = span.windows(2).map(|pair| dist(pair[0], pair[1])).sum();

    // A run that is already straight within a sub-pixel band becomes one
    // line; this is what removes restarted-stroke offsets on long straights.
    if chord > 0.0 {
        let direction = ((end.0 - start.0) / chord, (end.1 - start.1) / chord);
        // deviations.max(initial=0.0)
        let mut max_deviation = 0.0f64;
        for point in span {
            let deviation =
                ((point.0 - start.0) * direction.1 - (point.1 - start.1) * direction.0).abs();
            if deviation > max_deviation {
                max_deviation = deviation;
            }
        }
        if max_deviation <= (if fair { 1.1 } else { 0.8 }) * scale {
            return vec![Segment::Line(end)];
        }
    }

    let start_tangent = predicted_tangent(chain, start_position, scale);
    let end_tangent = predicted_tangent(chain, end_position, scale);
    // Least-squares control distances along the predicted tangents, with
    // chord-length parameterisation of the boundary span.
    let mut params = vec![0.0f64];
    for pair in span.windows(2) {
        let step = (pair[1].0 - pair[0].0).hypot(pair[1].1 - pair[0].1);
        params.push(params[params.len() - 1] + step);
    }
    // params = params / (params[-1] or 1.0)
    let total = if params[params.len() - 1] == 0.0 {
        1.0
    } else {
        params[params.len() - 1]
    };
    for param in &mut params {
        *param /= total;
    }
    // basis1 = 3 * rest**2 * params, basis2 = 3 * rest * params**2
    // (NumPy array `** 2` is a plain multiplication);
    // rhs = points - (rest**3 + basis1) * start - (basis2 + params**3) * end
    // (NumPy `** 3` goes through pow).
    let mut basis1 = Vec::with_capacity(span.len());
    let mut basis2 = Vec::with_capacity(span.len());
    let mut rhs: Vec<Point> = Vec::with_capacity(span.len());
    for (point, &param) in span.iter().zip(&params) {
        let rest = 1.0 - param;
        let b1 = 3.0 * (rest * rest) * param;
        let b2 = 3.0 * rest * (param * param);
        basis1.push(b1);
        basis2.push(b2);
        rhs.push((
            point.0 - (rest.powf(3.0) + b1) * start.0 - (b2 + param.powf(3.0)) * end.0,
            point.1 - (rest.powf(3.0) + b1) * start.1 - (b2 + param.powf(3.0)) * end.1,
        ));
    }
    // Dot products, summed sequentially (NumPy `@` may use BLAS
    // pairwise/FMA summation; sequential is the documented choice).
    let (mut b1_b1, mut b1_b2, mut b2_b2) = (0.0, 0.0, 0.0);
    let (mut b1_rhs_t1, mut b2_rhs_t2) = (0.0, 0.0);
    for i in 0..span.len() {
        b1_b1 += basis1[i] * basis1[i];
        b1_b2 += basis1[i] * basis2[i];
        b2_b2 += basis2[i] * basis2[i];
        b1_rhs_t1 += basis1[i] * (rhs[i].0 * start_tangent.0 + rhs[i].1 * start_tangent.1);
        b2_rhs_t2 += basis2[i] * (rhs[i].0 * end_tangent.0 + rhs[i].1 * end_tangent.1);
    }
    let tangent_dot = start_tangent.0 * end_tangent.0 + start_tangent.1 * end_tangent.1;
    let mut matrix = [[b1_b1, -b1_b2 * tangent_dot], [-b1_b2 * tangent_dot, b2_b2]];
    let mut vector = [b1_rhs_t1, -b2_rhs_t2];
    if fair {
        // Clothoid prior: control distances near chord/3 give near-
        // constant curvature; penalise wild asymmetry that reads as
        // heading wiggle even when endpoints and tangents are fair.
        let ridge = [0.20 * matrix[0][0], 0.20 * matrix[1][1]];
        matrix[0][0] += ridge[0];
        matrix[1][1] += ridge[1];
        vector[0] += ridge[0] * (chord / 3.0);
        vector[1] += ridge[1] * (chord / 3.0);
    }
    // np.linalg.solve via LU with partial pivoting; on an exactly
    // singular matrix Python raises LinAlgError and both control
    // distances fall back to chord / 3.
    let (mut alpha1, mut alpha2) = match solve_2x2(matrix, vector) {
        Some([a1, a2]) => (a1, a2),
        None => (chord / 3.0, chord / 3.0),
    };
    let limit = (chord * 0.75).max(1.0);
    alpha1 = alpha1.min(limit).max(0.0);
    alpha2 = alpha2.min(limit).max(0.0);
    let control1 = (
        start.0 + start_tangent.0 * alpha1,
        start.1 + start_tangent.1 * alpha1,
    );
    let control2 = (
        end.0 - end_tangent.0 * alpha2,
        end.1 - end_tangent.1 * alpha2,
    );
    let samples = cubic_samples(start, control1, control2, end, 40);
    // distances_sq = min over samples of the squared distance from
    // each span point (NumPy `** 2` is a plain multiplication);
    // split = argmax(distances_sq), first maximum on ties.
    let mut split = 0usize;
    let mut split_distance_sq = f64::NEG_INFINITY;
    for (index, point) in span.iter().enumerate() {
        let mut nearest_sq = f64::INFINITY;
        for sample in &samples {
            let dx = point.0 - sample.0;
            let dy = point.1 - sample.1;
            let distance_sq = dx * dx + dy * dy;
            if distance_sq < nearest_sq {
                nearest_sq = distance_sq;
            }
        }
        if nearest_sq > split_distance_sq {
            split_distance_sq = nearest_sq;
            split = index;
        }
    }
    let tolerance = (if fair {
        config.continuity_tolerance.max(config.fair_curve_tolerance)
    } else {
        config.continuity_tolerance
    }) * scale;
    if split_distance_sq.sqrt() > tolerance
        && arc > 12.0 * scale
        && (1..=span.len() - 2).contains(&split)
        && depth < 10
    {
        let middle = start_position + split;
        let mut segments = fit_predictive_span(
            chain,
            config,
            scale,
            start_position,
            Some(middle),
            move_start,
            fair,
            depth + 1,
        );
        segments.extend(fit_predictive_span(
            chain,
            config,
            scale,
            middle,
            Some(end_position),
            fair,
            move_end,
            depth + 1,
        ));
        return segments;
    }
    vec![Segment::Cubic(control1, control2, end)]
}

/// Solve a 2x2 system by LU with partial pivoting; `None` on an
/// exactly zero pivot (Python's `LinAlgError` case).
fn solve_2x2(matrix: [[f64; 2]; 2], vector: [f64; 2]) -> Option<[f64; 2]> {
    let [[mut a00, mut a01], [mut a10, mut a11]] = matrix;
    let [mut r0, mut r1] = vector;
    if a10.abs() > a00.abs() {
        std::mem::swap(&mut a00, &mut a10);
        std::mem::swap(&mut a01, &mut a11);
        std::mem::swap(&mut r0, &mut r1);
    }
    if a00 == 0.0 {
        return None;
    }
    let multiplier = a10 / a00;
    a11 -= multiplier * a01;
    r1 -= multiplier * r0;
    if a11 == 0.0 {
        return None;
    }
    let x1 = r1 / a11;
    let x0 = (r0 - a01 * x1) / a00;
    Some([x0, x1])
}

/// Weighted tangent-jump score outside persistent corners.
///
/// `corner_vertices` holds segment indices whose start vertex is a
/// persistent corner; the join before segment `index` is scored for
/// every other index (index 0 wraps to the last segment).
pub(crate) fn continuity_score(
    start: Point,
    segments: &[Segment],
    corner_vertices: &HashSet<usize>,
) -> f64 {
    let (_, incoming, outgoing, lengths) = segment_endpoint_tangents(start, segments);
    let count = segments.len();
    let mut score = 0.0;
    for index in 0..count {
        if corner_vertices.contains(&index) {
            continue;
        }
        let previous = (index + count - 1) % count;
        let jump = angle_difference(incoming[previous], outgoing[index]);
        let weight = lengths[previous].min(lengths[index]).min(20.0) / 20.0;
        score += (jump - 12.0).max(0.0) * (0.25 + weight);
    }
    score
}

/// Tangent-jump score of the interior joins of one open run.
pub(crate) fn open_run_score(start: Point, segments: &[Segment]) -> f64 {
    if segments.len() < 2 {
        return 0.0;
    }
    let (_, incoming, outgoing, lengths) = segment_endpoint_tangents(start, segments);
    let mut score = 0.0;
    for index in 1..segments.len() {
        let jump = angle_difference(incoming[index - 1], outgoing[index]);
        let weight = lengths[index - 1].min(lengths[index]).min(20.0) / 20.0;
        score += (jump - 12.0).max(0.0) * (0.25 + weight);
    }
    score
}

/// Heading-wiggle score: deviation from locally smoothed heading.
///
/// Tangent-jump scores are blind to low-frequency waviness whose joins
/// each turn by only a few degrees, yet the eye reads that waviness as a
/// ragged line.  Sampling the path every few pixels and comparing each
/// heading with a circular moving average over roughly +/-16 px measures
/// exactly that oscillation, while a genuinely turning smooth curve
/// stays close to its local average heading.
pub(crate) fn fairness_score(start: Point, segments: &[Segment]) -> f64 {
    let points = sample_segments(start, segments);
    if points.len() < 3 {
        return 0.0;
    }
    let mut resampled = vec![points[0]];
    let mut travelled = 0.0;
    for pair in points.windows(2) {
        travelled += dist(pair[0], pair[1]);
        if travelled >= 4.0 {
            resampled.push(pair[1]);
            travelled = 0.0;
        }
    }
    if resampled.len() < 3 {
        return 0.0;
    }
    let headings: Vec<f64> = resampled
        .windows(2)
        .map(|pair| (pair[1].1 - pair[0].1).atan2(pair[1].0 - pair[0].0))
        .collect();
    let mut total = 0.0;
    for (index, &heading) in headings.iter().enumerate() {
        let window = &headings[index.saturating_sub(4)..(index + 5).min(headings.len())];
        let average = window
            .iter()
            .map(|item| item.sin())
            .sum::<f64>()
            .atan2(window.iter().map(|item| item.cos()).sum::<f64>());
        // abs((heading - average + pi) % (2 * pi) - pi); Python's float
        // modulo takes the divisor's sign, like rem_euclid here.
        total += ((heading - average + std::f64::consts::PI)
            .rem_euclid(2.0 * std::f64::consts::PI)
            - std::f64::consts::PI)
            .abs();
    }
    total.to_degrees()
}

/// Worst distance from the boundary `chain` points to the sampled
/// polyline of `segments` (distance to the polyline, not merely to
/// its sample points: point-to-point distance overestimates deviation
/// on long spans).
///
/// With `cap`, returns early once a 64-point chunk's worst squared
/// distance exceeds `cap * cap`, exactly like the Python chunking;
/// the returned value is then that chunk's worst distance, not the
/// global one.
pub(crate) fn chain_deviation(
    chain: &[Point],
    start: Point,
    segments: &[Segment],
    cap: Option<f64>,
) -> f64 {
    let sampled = sample_segments(start, segments);
    if sampled.len() < 2 || chain.is_empty() {
        return f64::INFINITY;
    }
    let mut worst_sq = 0.0f64;
    for chunk in chain.chunks(64) {
        let mut chunk_worst_sq = 0.0f64;
        for point in chunk {
            let mut nearest_sq = f64::INFINITY;
            for pair in sampled.windows(2) {
                let (seg_start, seg_end) = (pair[0], pair[1]);
                let vector = (seg_end.0 - seg_start.0, seg_end.1 - seg_start.1);
                let length_sq = vector.0 * vector.0 + vector.1 * vector.1;
                let relative = (point.0 - seg_start.0, point.1 - seg_start.1);
                let ratio = if length_sq > 0.0 {
                    ((relative.0 * vector.0 + relative.1 * vector.1) / length_sq.max(1e-12))
                        .clamp(0.0, 1.0)
                } else {
                    0.0
                };
                let projection = (
                    seg_start.0 + ratio * vector.0,
                    seg_start.1 + ratio * vector.1,
                );
                let dx = point.0 - projection.0;
                let dy = point.1 - projection.1;
                let distance_sq = dx * dx + dy * dy;
                if distance_sq < nearest_sq {
                    nearest_sq = distance_sq;
                }
            }
            if nearest_sq > chunk_worst_sq {
                chunk_worst_sq = nearest_sq;
            }
        }
        // worst_sq = max(worst_sq, float(nearest_sq.max()))
        if chunk_worst_sq > worst_sq {
            worst_sq = chunk_worst_sq;
        }
        if let Some(cap) = cap {
            if worst_sq > cap * cap {
                return worst_sq.sqrt();
            }
        }
    }
    worst_sq.sqrt()
}

/// Index of the loop point nearest to `vertex` (squared distance,
/// first minimum on ties; Python's `np.argmin`).
fn nearest_loop_index(loop_pts: &[Point], vertex: Point) -> usize {
    let mut best_index = 0usize;
    let mut best_distance_sq = f64::INFINITY;
    for (index, point) in loop_pts.iter().enumerate() {
        let dx = point.0 - vertex.0;
        let dy = point.1 - vertex.1;
        let distance_sq = dx * dx + dy * dy;
        if distance_sq < best_distance_sq {
            best_distance_sq = distance_sq;
            best_index = index;
        }
    }
    best_index
}

/// Locally refit spans around isolated tangent breaks.
///
/// A glitch is a join whose tangent jump is much larger than the turn the
/// boundary itself makes over a long window: the stroke was heading one
/// way, interrupted, and resumed slightly displaced.  The four segments
/// around such a join are replaced by a predictive-tangent refit of the
/// underlying boundary chain, with tangents estimated from boundary
/// context beyond the span so the repair does not move the break to its
/// own endpoints.  Persistent corners are never repaired away.
///
/// `anchor_vertices` are the persistent-corner vertices (Python's
/// `set[Point]`; a slice with exact point equality here, since
/// `(f64, f64)` is not `Hash`).  Returns
/// `(start, segments, vertices, repairs)`.
pub(crate) fn repair_glitch_joins(
    loop_pts: &[Point],
    mut start: Point,
    mut segments: Vec<Segment>,
    mut vertices: Vec<Point>,
    anchor_vertices: &[Point],
    config: &MonoConfig,
) -> (Point, Vec<Segment>, Vec<Point>, usize) {
    let scale = config.canvas_size as f64 / 512.0;
    let mut repairs = 0usize;
    let mut failed: Vec<Point> = Vec::new();
    for _ in 0..24 {
        let count = segments.len();
        if count < 8 {
            break;
        }
        let (_, incoming, outgoing, lengths) = segment_endpoint_tangents(start, &segments);
        let mut worst_index: Option<usize> = None;
        let mut worst_excess = 20.0;
        for (index, &vertex) in vertices.iter().enumerate() {
            if anchor_vertices.contains(&vertex) || failed.contains(&vertex) {
                continue;
            }
            let previous = (index + count - 1) % count;
            let jump = angle_difference(incoming[previous], outgoing[index]);
            if jump <= 25.0 || lengths[previous].max(lengths[index]) < 10.0 * scale {
                continue;
            }
            let nearest = nearest_loop_index(loop_pts, vertex);
            let predicted_turn = boundary_turn(loop_pts, nearest, 32);
            let excess = jump - predicted_turn;
            if excess > worst_excess {
                worst_excess = excess;
                worst_index = Some(index);
            }
        }
        let Some(mut worst_index) = worst_index else {
            break;
        };
        // Rotate the ring so the repair span does not wrap.
        if worst_index < 2 || worst_index >= count - 2 {
            let shift = count / 2;
            segments.rotate_left(shift);
            vertices.rotate_left(shift);
            start = vertices[0];
            worst_index = (worst_index + count - shift) % count;
        }
        let first = worst_index - 2;
        let last = worst_index + 2;
        let span_start = vertices[first];
        let span_end = vertices[last % count];
        let start_index = nearest_loop_index(loop_pts, span_start);
        let end_index = nearest_loop_index(loop_pts, span_end);
        let chain: Vec<Point> = if end_index > start_index {
            loop_pts[start_index..=end_index].to_vec()
        } else {
            let mut chain = loop_pts[start_index..].to_vec();
            chain.extend_from_slice(&loop_pts[..=end_index]);
            chain
        };
        if chain.len() < 8 {
            failed.push(vertices[worst_index]);
            continue;
        }
        // Boundary context on both sides for tangent prediction.
        let context = 40isize;
        let loop_len = loop_pts.len() as isize;
        let extended: Vec<Point> = (0..chain.len() as isize + 2 * context)
            .map(|offset| {
                loop_pts[(start_index as isize - context + offset).rem_euclid(loop_len) as usize]
            })
            .collect();
        let replacement = fit_predictive_span(
            &extended,
            config,
            scale,
            context as usize,
            Some(context as usize + chain.len() - 1),
            false,
            false,
            0,
        );
        if replacement.is_empty() || replacement.len() > 6 {
            failed.push(vertices[worst_index]);
            continue;
        }
        // Local fidelity guard: the repaired span must stay near the
        // boundary chain it replaces.
        if chain_deviation(&chain, span_start, &replacement, Some(3.0 * scale)) > 3.0 * scale {
            failed.push(vertices[worst_index]);
            continue;
        }
        let mut new_vertices: Vec<Point> = vertices[..=first].to_vec();
        let mut current;
        let _ = span_start;
        for segment in &replacement[..replacement.len() - 1] {
            current = segment.end();
            new_vertices.push(current);
        }
        if last < count {
            new_vertices.extend_from_slice(&vertices[last % count..]);
        } else {
            new_vertices.extend_from_slice(&vertices[..last - count + 1]);
        }
        // When last == count the end vertex is vertices[0], already the
        // ring start; the slice above would duplicate it.  (The Python
        // rebuild below is kept literally; it reassembles the same
        // list.)
        if last == count {
            let tail = new_vertices[first + 1..].to_vec();
            new_vertices.truncate(first + 1);
            new_vertices.extend_from_slice(&tail);
        }
        let mut new_segments: Vec<Segment> = segments[..first].to_vec();
        new_segments.extend_from_slice(&replacement);
        new_segments.extend_from_slice(&segments[last.min(count)..]);
        segments = new_segments;
        new_vertices.truncate(segments.len());
        vertices = new_vertices;
        start = vertices[0];
        repairs += 1;
    }
    (start, segments, vertices, repairs)
}

/// Remove vertices that interrupt an otherwise predictable stroke.
///
/// A vertex is pruned when its tangent jump far exceeds the turn the
/// boundary makes over a long window and the merged boundary chain can be
/// represented within a small deviation.  This is the restarted-pencil
/// case: the vertex exists because the raster stroke shifted by a pixel,
/// not because the intended line turned there.  Persistent corners are
/// never pruned.
pub(crate) fn prune_glitch_vertices(
    loop_pts: &[Point],
    indices: &[usize],
    config: &MonoConfig,
    edge_cache: &mut Option<HashMap<(usize, usize), Segment>>,
) -> Vec<usize> {
    let scale = config.canvas_size as f64 / 512.0;
    let mut indices = indices.to_vec();
    let max_removals = (indices.len() / 3).max(1);
    let mut removals = 0usize;
    while removals < max_removals && indices.len() > 6 {
        let vertices: Vec<Point> = indices.iter().map(|&index| loop_pts[index]).collect();
        let segments: Vec<Segment> = (0..indices.len())
            .map(|position| {
                cached_edge_segment(
                    loop_pts,
                    indices[position],
                    indices[(position + 1) % indices.len()],
                    config,
                    edge_cache,
                )
            })
            .collect();
        let (_, incoming, outgoing, _) = segment_endpoint_tangents(vertices[0], &segments);
        let mut best_position: Option<usize> = None;
        let mut best_excess = 15.0;
        for (position, &index) in indices.iter().enumerate() {
            if persistent_corner(loop_pts, index) {
                continue;
            }
            let previous = (position + indices.len() - 1) % indices.len();
            let jump = angle_difference(incoming[previous], outgoing[position]);
            if jump <= 25.0 {
                continue;
            }
            let excess = jump - boundary_turn(loop_pts, index, 32);
            if excess <= best_excess {
                continue;
            }
            let previous_index = indices[previous];
            let next_index = indices[(position + 1) % indices.len()];
            let chain = chain_between(loop_pts, previous_index, next_index);
            if chain.len() < 3 {
                continue;
            }
            let merged =
                cached_edge_segment(loop_pts, previous_index, next_index, config, edge_cache);
            let deviation = chain_deviation(&chain, chain[0], &[merged], Some(1.6 * scale));
            if deviation <= 1.6 * scale {
                best_excess = excess;
                best_position = Some(position);
            }
        }
        let Some(best_position) = best_position else {
            break;
        };
        indices.remove(best_position);
        removals += 1;
    }
    indices
}

/// One polygon edge in Pillow's scanline filler (`Edge` in
/// `libImaging/Draw.c`): integer endpoints, `dx` the `f32` x-slope
/// per scanline.
struct PillowEdge {
    xmin: i32,
    xmax: i32,
    ymin: i32,
    ymax: i32,
    x0: i32,
    y0: i32,
    dx: f32,
}

impl PillowEdge {
    fn new(x0: i32, y0: i32, x1: i32, y1: i32) -> Self {
        Self {
            xmin: x0.min(x1),
            xmax: x0.max(x1),
            ymin: y0.min(y1),
            ymax: y0.max(y1),
            x0,
            y0,
            dx: if y0 == y1 {
                0.0
            } else {
                (x1 - x0) as f32 / (y1 - y0) as f32
            },
        }
    }

    /// Intersection x at scanline `y`: `(y - y0) * dx + x0` in `f32`.
    fn x_at(&self, y: i32) -> f32 {
        (y - self.y0) as f32 * self.dx + self.x0 as f32
    }
}

/// Pillow's `ROUND_UP`: round half away from zero.
fn pillow_round_up(f: f32) -> i32 {
    if f >= 0.0 {
        (f + 0.5).floor() as i32
    } else {
        -((f.abs() + 0.5).floor() as i32)
    }
}

/// Pillow's `ROUND_DOWN`: round half toward zero.
fn pillow_round_down(f: f32) -> i32 {
    if f >= 0.0 {
        (f - 0.5).ceil() as i32
    } else {
        -((f.abs() - 0.5).ceil() as i32)
    }
}

/// Rasterise a filled polygon exactly like Pillow's
/// `ImageDraw.polygon(..., fill=255)` on an `L` image of size
/// `width` x `height` (verified empirically against Pillow: a
/// 2.9 coordinate behaves as 2, a square `(2,2)-(5,5)` fills the
/// inclusive 4x4 block `2..=5`, and slanted edges follow the
/// scanline rule below, not a pixel-centre rule).
///
/// The algorithm (`ImagingDrawPolygon` + `polygon_generic` in
/// Pillow's `Draw.c`):
/// - coordinates are truncated toward zero to integers;
/// - edges join consecutive points, plus a closing edge when the
///   last point differs from the first; a horizontal edge that
///   immediately follows another horizontal edge in the same
///   direction is merged into it;
/// - horizontal edges are drawn at once as inclusive spans;
/// - for each scanline from the polygon's `ymin` to `ymax`
///   (clamped to the image), every non-horizontal edge covering the
///   scanline contributes its `f32` intersection
///   `(y - y0) * dx + x0`; an edge ending on this scanline (but not
///   on the polygon's bottom row) contributes its intersection
///   twice, and an endpoint intersection may be shifted by the
///   discontiguous-corner adjustment;
/// - intersections are sorted and filled in pairs, from
///   `ROUND_UP` (half away from zero) of the left one to
///   `ROUND_DOWN` (half toward zero) of the right one, inclusive,
///   clipped to the image.
pub(crate) fn rasterize_polygon(points: &[Point], width: usize, height: usize) -> Vec<bool> {
    let mut mask = vec![false; width * height];
    if points.is_empty() || width == 0 || height == 0 {
        return mask;
    }
    // Coordinates truncated toward zero, as Pillow's C conversion.
    let xy: Vec<(i32, i32)> = points.iter().map(|&(x, y)| (x as i32, y as i32)).collect();

    let mut edges: Vec<PillowEdge> = Vec::new();
    for i in 0..xy.len() - 1 {
        let (x0, y0) = xy[i];
        let (x1, y1) = xy[i + 1];
        if y0 == y1 && i != 0 && y0 == xy[i - 1].1 {
            // A horizontal line that immediately follows another
            // horizontal line in the same direction extends it.
            let last = edges.last_mut().expect("previous edge exists");
            if x1 > x0 && x0 > xy[i - 1].0 {
                last.xmax = x1;
                continue;
            } else if x1 < x0 && x0 < xy[i - 1].0 {
                last.xmin = x1;
                continue;
            }
        }
        edges.push(PillowEdge::new(x0, y0, x1, y1));
    }
    if xy[xy.len() - 1] != xy[0] {
        let (x0, y0) = xy[xy.len() - 1];
        edges.push(PillowEdge::new(x0, y0, xy[0].0, xy[0].1));
    }

    // hline8 clipping: rows outside the image are dropped, the span
    // is clamped to the image width, empty spans draw nothing.
    let hline = |mask: &mut Vec<bool>, mut x0: i32, y: i32, mut x1: i32| {
        if y < 0 || y >= height as i32 {
            return;
        }
        if x0 < 0 {
            x0 = 0;
        } else if x0 >= width as i32 {
            return;
        }
        if x1 < 0 {
            return;
        } else if x1 >= width as i32 {
            x1 = width as i32 - 1;
        }
        for x in x0..=x1 {
            mask[y as usize * width + x as usize] = true;
        }
    };

    let mut ymin = height as i32 - 1;
    let mut ymax = 0i32;
    let mut edge_table: Vec<&PillowEdge> = Vec::new();
    for edge in &edges {
        ymin = ymin.min(edge.ymin);
        ymax = ymax.max(edge.ymax);
        if edge.ymin == edge.ymax {
            hline(&mut mask, edge.xmin, edge.ymin, edge.xmax);
            continue;
        }
        edge_table.push(edge);
    }
    ymin = ymin.max(0);
    ymax = ymax.min(height as i32);

    let mut xx: Vec<f32> = Vec::new();
    for y in ymin..=ymax {
        xx.clear();
        for (i, edge) in edge_table.iter().enumerate() {
            if y < edge.ymin || y > edge.ymax {
                continue;
            }
            xx.push(edge.x_at(y));
            if y == edge.ymax && y < ymax {
                // Needed to draw consistent polygons.
                let last = xx[xx.len() - 1];
                xx.push(last);
            } else if (y == edge.ymin || y == edge.ymax) && edge.dx != 0.0 {
                // Connect discontiguous corners: if an earlier edge
                // also ends/starts at this vertex, and both edges
                // head away from it in the same x direction by more
                // than a pixel, shift this intersection one pixel
                // past the nearer adjacent-row intersection so the
                // spans on the two rows touch.
                for other in &edge_table[..i] {
                    if (y != other.ymin && y != other.ymax) || other.dx == 0.0 {
                        continue;
                    }
                    let last = xx[xx.len() - 1];
                    if last.round() == other.x_at(y).round() {
                        let offset = if y == edge.ymax { -1 } else { 1 };
                        let adjacent = edge.x_at(y + offset);
                        if other.ymin <= y + offset && y + offset <= other.ymax {
                            let adjacent_other = other.x_at(y + offset);
                            if last > adjacent + 1.0 && last > adjacent_other + 1.0 {
                                let shifted = adjacent.max(adjacent_other).round() + 1.0;
                                *xx.last_mut().expect("intersection exists") = shifted;
                            } else if last < adjacent - 1.0 && last < adjacent_other - 1.0 {
                                let shifted = adjacent.min(adjacent_other).round() - 1.0;
                                *xx.last_mut().expect("intersection exists") = shifted;
                            }
                        }
                        break;
                    }
                }
            }
        }
        xx.sort_by(|a, b| a.partial_cmp(b).expect("intersections are finite"));
        let mut i = 1;
        while i < xx.len() {
            hline(
                &mut mask,
                pillow_round_up(xx[i - 1]),
                y,
                pillow_round_down(xx[i]),
            );
            i += 2;
        }
    }
    mask
}

/// Component/hole counts of a sampled closed loop rasterised alone.
///
/// Only components and holes of at least 4 pixels count.  Returns
/// `(components, holes)`.
pub(crate) fn loop_topology(points: &[Point], canvas_size: u32) -> (usize, usize) {
    if points.len() < 3 {
        return (0, 0);
    }
    let min_x = ((points
        .iter()
        .map(|point| point.0)
        .fold(f64::INFINITY, f64::min)
        .floor() as i64)
        - 2)
    .max(0);
    let min_y = ((points
        .iter()
        .map(|point| point.1)
        .fold(f64::INFINITY, f64::min)
        .floor() as i64)
        - 2)
    .max(0);
    let max_x = ((points
        .iter()
        .map(|point| point.0)
        .fold(f64::NEG_INFINITY, f64::max)
        .ceil() as i64)
        + 3)
    .min(canvas_size as i64);
    let max_y = ((points
        .iter()
        .map(|point| point.1)
        .fold(f64::NEG_INFINITY, f64::max)
        .ceil() as i64)
        + 3)
    .min(canvas_size as i64);
    let width = (max_x - min_x).max(1) as usize;
    let height = (max_y - min_y).max(1) as usize;
    let shifted: Vec<Point> = points
        .iter()
        .map(|&(x, y)| (x - min_x as f64, y - min_y as f64))
        .collect();
    let mask = rasterize_polygon(&shifted, width, height);
    let (areas, _) = component_stats(&mask, width, height);
    let inverted: Vec<bool> = mask.iter().map(|&value| !value).collect();
    let (background_areas, touches) = component_stats(&inverted, width, height);
    let holes = background_areas
        .iter()
        .zip(&touches)
        .filter(|(&area, &border)| !border && area >= 4)
        .count();
    (areas.iter().filter(|&&area| area >= 4).count(), holes)
}

/// Refit smooth runs between persistent corners with predicted tangents.
///
/// Returns the original v2.0.0 path unchanged when the candidate does not
/// improve continuity without a meaningful render-back IoU loss.
///
/// `pruned_indices` may carry the result of an earlier
/// [`prune_glitch_vertices`] call (the fair-curve gate prunes once
/// for both candidates); `None` prunes here.  Returns
/// `(start, segments, vertices, accepted, repairs)`.
pub(crate) fn continuity_refit(
    loop_pts: &[Point],
    indices: &[usize],
    vertices: Vec<Point>,
    segments: Vec<Segment>,
    config: &MonoConfig,
    pruned_indices: Option<Vec<usize>>,
    edge_cache: &mut Option<HashMap<(usize, usize), Segment>>,
) -> (Point, Vec<Segment>, Vec<Point>, bool, usize) {
    let scale = config.canvas_size as f64 / 512.0;
    let original_vertices = vertices.clone();
    let original_segments = segments.clone();
    let mut indices = indices.to_vec();
    let mut vertices = vertices;
    let mut segments = segments;
    if indices.len() < 4 || loop_pts.len() < 24 {
        return (vertices[0], segments, vertices, false, 0);
    }
    let pruned_indices = match pruned_indices {
        Some(pruned) => pruned,
        None => prune_glitch_vertices(loop_pts, &indices, config, edge_cache),
    };
    if pruned_indices != indices {
        indices = pruned_indices;
        vertices = indices.iter().map(|&index| loop_pts[index]).collect();
        segments = (0..indices.len())
            .map(|position| {
                cached_edge_segment(
                    loop_pts,
                    indices[position],
                    indices[(position + 1) % indices.len()],
                    config,
                    edge_cache,
                )
            })
            .collect();
    }
    let count = indices.len();
    let mut anchors: Vec<usize> = (0..count)
        .filter(|&position| persistent_corner(loop_pts, indices[position]))
        .collect();
    // A completely smooth loop still needs one seam; put it at the strongest
    // multiscale turn so the seam is the least surprising place.
    if anchors.is_empty() {
        // max(range(count), key=boundary_turn 16), first maximum.
        let mut best_position = 0usize;
        let mut best_turn = boundary_turn(loop_pts, indices[0], 16);
        for position in 1..count {
            let turn = boundary_turn(loop_pts, indices[position], 16);
            if turn > best_turn {
                best_turn = turn;
                best_position = position;
            }
        }
        anchors = vec![best_position];
    }
    if anchors.len() == count {
        return (vertices[0], segments, vertices, false, 0);
    }

    let mut candidate: Vec<Segment> = Vec::new();
    let mut candidate_vertices: Vec<Point> = Vec::new();
    // Walk runs in the original vertex order, starting at the first anchor,
    // then rotate the finished ring back to the original start vertex.
    let mut ordered_anchors = anchors.clone();
    ordered_anchors.push(anchors[0] + count);
    for anchor_number in 0..anchors.len() {
        let first_position = ordered_anchors[anchor_number];
        let last_position = ordered_anchors[anchor_number + 1];
        let first_index = indices[first_position % count];
        let last_index = indices[last_position % count];
        let chain: Vec<Point> = if last_index > first_index {
            loop_pts[first_index..=last_index].to_vec()
        } else {
            let mut chain = loop_pts[first_index..].to_vec();
            chain.extend_from_slice(&loop_pts[..=last_index]);
            chain
        };
        let arc: f64 = chain.windows(2).map(|pair| dist(pair[0], pair[1])).sum();
        let original_run: Vec<Segment> = (first_position..last_position)
            .map(|position| segments[position % count])
            .collect();
        let mut run_segments = original_run.clone();
        if arc >= config.continuity_min_run * scale && chain.len() >= 12 {
            let fitted = fit_predictive_span(&chain, config, scale, 0, None, false, false, 0);
            let run_start = vertices[first_position % count];
            let original_score = open_run_score(run_start, &original_run);
            let fitted_score = open_run_score(run_start, &fitted);
            let deviation = chain_deviation(&chain, run_start, &fitted, Some(3.5 * scale));
            // Per-run acceptance: continuity must improve (or the run must
            // become simpler without getting worse) while staying close to
            // the boundary chain it replaces.
            if deviation <= 3.5 * scale
                && (fitted_score < original_score * 0.95
                    || (fitted.len() < original_run.len() && fitted_score <= original_score))
            {
                run_segments = fitted;
            }
        }
        candidate.extend_from_slice(&run_segments);
        candidate_vertices.push(vertices[first_position % count]);
        // Interior vertices of a refitted run are its segment endpoints.
        let mut current;
        for segment in &run_segments[..run_segments.len() - 1] {
            current = segment.end();
            candidate_vertices.push(current);
        }
    }

    // The candidate ring starts at the first anchor; rotate segment order so
    // it starts at the original first vertex when that vertex survived.
    let mut start_vertex = vertices[0];
    let candidate_start = candidate_vertices.first().copied().unwrap_or(start_vertex);
    if candidate_start != start_vertex {
        // Rotation is only a representation change; keeping the anchor as
        // the path start is simpler and geometrically identical.
        start_vertex = candidate_start;
    }

    let anchor_vertex_set: Vec<Point> = anchors.iter().map(|&anchor| vertices[anchor]).collect();
    let (start_vertex, candidate, candidate_vertices, repairs) = repair_glitch_joins(
        loop_pts,
        start_vertex,
        candidate,
        candidate_vertices,
        &anchor_vertex_set,
        config,
    );
    let corner_vertices: HashSet<usize> = candidate_vertices
        .iter()
        .enumerate()
        .filter(|(_, vertex)| anchor_vertex_set.contains(vertex))
        .map(|(position, _)| position)
        .collect();
    let original_corners: HashSet<usize> = anchors.iter().copied().collect();
    let mut original_score =
        continuity_score(original_vertices[0], &original_segments, &original_corners);
    let mut candidate_score = continuity_score(start_vertex, &candidate, &corner_vertices);
    if config.curve_fairness {
        // Fairness is part of the objective, not a tie-breaker: a candidate
        // that removes heading wiggle wins even when its tangent-jump
        // score merely ties, and it may spend a small explicit IoU budget
        // to stop following pixel staircases.
        original_score += 0.05 * fairness_score(original_vertices[0], &original_segments);
        candidate_score += 0.05 * fairness_score(start_vertex, &candidate);
    }
    if candidate_score >= original_score {
        if vertices != original_vertices {
            return (vertices[0], segments, vertices, true, repairs);
        }
        return (
            original_vertices[0],
            original_segments,
            original_vertices,
            false,
            0,
        );
    }
    let original_iou = loop_iou(
        loop_pts,
        &sample_segments(original_vertices[0], &original_segments),
        config.canvas_size,
    );
    let candidate_iou = loop_iou(
        loop_pts,
        &sample_segments(start_vertex, &candidate),
        config.canvas_size,
    );
    let mut iou_budget = if config.curve_fairness {
        config.fairness_iou_budget
    } else {
        0.0025
    };
    if candidate.len() as f64 > 0.7 * original_segments.len() as f64 {
        // The full fairness budget is earned only by a candidate that
        // genuinely simplifies the loop; a marginal refit may not spend it.
        iou_budget = iou_budget.min(0.002);
    }
    if candidate_iou < original_iou - iou_budget
        || loop_topology(
            &sample_segments(start_vertex, &candidate),
            config.canvas_size,
        ) != loop_topology(
            &sample_segments(original_vertices[0], &original_segments),
            config.canvas_size,
        )
    {
        if vertices != original_vertices {
            return (vertices[0], segments, vertices, true, repairs);
        }
        return (
            original_vertices[0],
            original_segments,
            original_vertices,
            false,
            0,
        );
    }
    (start_vertex, candidate, candidate_vertices, true, repairs)
}

/// Sample a closed segment ring into a dense polyline: line endpoints,
/// 16 steps per quadratic, 24 steps per cubic (the Python
/// `_CUBIC_BASIS_24` sampling, via `port_a::cubic_samples`).
pub(crate) fn sample_segments(start: Point, segments: &[Segment]) -> Vec<Point> {
    let mut points = vec![start];
    let mut current = start;
    for &segment in segments {
        match segment {
            Segment::Line(end) => {
                points.push(end);
                current = end;
            }
            Segment::Quad(control, end) => {
                for step in 1..=16 {
                    let t = step as f64 / 16.0;
                    let mt = 1.0 - t;
                    points.push((
                        mt.powf(2.0) * current.0 + 2.0 * mt * t * control.0 + t.powf(2.0) * end.0,
                        mt.powf(2.0) * current.1 + 2.0 * mt * t * control.1 + t.powf(2.0) * end.1,
                    ));
                }
                current = end;
            }
            Segment::Cubic(control1, control2, end) => {
                let sampled = cubic_samples(current, control1, control2, end, 24);
                points.extend_from_slice(&sampled[1..]);
                current = end;
            }
            Segment::Arc {
                rx,
                ry,
                rotation_deg,
                large_arc,
                sweep,
                end,
            } => {
                if let Some((center, start_angle, sweep_angle)) =
                    crate::arc_center(current, rx, ry, rotation_deg, large_arc, sweep, end)
                {
                    let steps = ((sweep_angle.abs() / std::f64::consts::PI * 32.0).ceil() as usize)
                        .clamp(8, 64);
                    for step in 1..=steps {
                        let theta = start_angle + sweep_angle * step as f64 / steps as f64;
                        points.push(crate::arc_point(center, rx, ry, rotation_deg, theta));
                    }
                } else {
                    points.push(end);
                }
                current = end;
            }
        }
    }
    points
}

/// Render-back IoU of two closed loops rasterised Pillow-style on a
/// shared bounding box (padded by 2 px, clamped to the canvas).
pub(crate) fn loop_iou(dense: &[Point], sampled: &[Point], canvas_size: u32) -> f64 {
    if dense.is_empty() && sampled.is_empty() {
        return 1.0;
    }
    let all_points = dense.iter().chain(sampled.iter());
    let (mut min_x_f, mut min_y_f) = (f64::INFINITY, f64::INFINITY);
    let (mut max_x_f, mut max_y_f) = (f64::NEG_INFINITY, f64::NEG_INFINITY);
    for point in all_points {
        min_x_f = min_x_f.min(point.0);
        min_y_f = min_y_f.min(point.1);
        max_x_f = max_x_f.max(point.0);
        max_y_f = max_y_f.max(point.1);
    }
    let min_x = ((min_x_f.floor() as i64) - 2).max(0);
    let min_y = ((min_y_f.floor() as i64) - 2).max(0);
    let max_x = ((max_x_f.ceil() as i64) + 3).min(canvas_size as i64);
    let max_y = ((max_y_f.ceil() as i64) + 3).min(canvas_size as i64);
    let width = (max_x - min_x).max(1) as usize;
    let height = (max_y - min_y).max(1) as usize;

    let mask = |points: &[Point]| -> Vec<bool> {
        if points.len() >= 3 {
            let shifted: Vec<Point> = points
                .iter()
                .map(|&(x, y)| (x - min_x as f64, y - min_y as f64))
                .collect();
            rasterize_polygon(&shifted, width, height)
        } else {
            vec![false; width * height]
        }
    };
    let reference = mask(dense);
    let candidate = mask(sampled);
    let mut union = 0usize;
    let mut intersection = 0usize;
    for (a, b) in reference.iter().zip(&candidate) {
        if *a || *b {
            union += 1;
        }
        if *a && *b {
            intersection += 1;
        }
    }
    if union == 0 {
        return 1.0;
    }
    intersection as f64 / union as f64
}

/// Choose among the polygon / adaptive / legacy / bezier smoothings
/// of a simplified loop by render-back IoU.
///
/// Returns `(start, segments, name, iou)`; the IoU is 1.0 when
/// render-back selection is off or smoothing is disabled.
pub(crate) fn choose_loop_path(
    dense: &[Point],
    simplified: &[Point],
    config: &MonoConfig,
) -> (Point, Vec<Segment>, &'static str, f64) {
    if !config.smooth || simplified.len() < 4 {
        let (start, segments) = polygon_segments(simplified);
        return (start, segments, "polygon", 1.0);
    }

    if !config.render_back_selection {
        let name = if config.bezier_fitting {
            "bezier"
        } else {
            "adaptive"
        };
        let (start, segments) = if config.bezier_fitting {
            bezier_segments(dense, simplified, config)
        } else {
            adaptive_smooth_segments(simplified, config)
        };
        return (start, segments, name, 1.0);
    }

    // Candidate insertion order matches the Python dict: polygon,
    // adaptive, legacy, then bezier when enabled.
    let mut candidates: Vec<(&'static str, Point, Vec<Segment>)> = vec![
        {
            let (start, segments) = polygon_segments(simplified);
            ("polygon", start, segments)
        },
        {
            let (start, segments) = adaptive_smooth_segments(simplified, config);
            ("adaptive", start, segments)
        },
        {
            let (start, segments) = legacy_smooth_segments(simplified);
            ("legacy", start, segments)
        },
    ];
    if config.bezier_fitting {
        let (start, segments) = bezier_segments(dense, simplified, config);
        candidates.push(("bezier", start, segments));
    }

    // Render-back selection: fidelity dominates, with a small bonus for
    // genuinely smooth candidates so a merely angular polygon does not win
    // by a negligible IoU margin, and a tiny complexity penalty.
    let bonus = |name: &str| match name {
        "polygon" => 0.0,
        "legacy" => 0.0004,
        "adaptive" => 0.0012,
        _ => 0.0016, // "bezier"
    };
    let mut best_name = "adaptive";
    let mut best_score = -1.0;
    let mut best_iou = 0.0;
    let mut best_index = 1usize; // "adaptive", as in the Python default
    for (index, (name, start, segments)) in candidates.iter().enumerate() {
        let iou = loop_iou(
            dense,
            &sample_segments(*start, segments),
            config.canvas_size,
        );
        let score = iou + bonus(name) - (segments.len() as f64 * 0.000004).min(0.002);
        if score > best_score {
            best_name = name;
            best_score = score;
            best_iou = iou;
            best_index = index;
        }
    }
    let (_, start, segments) = candidates.swap_remove(best_index);
    (start, segments, best_name, best_iou)
}

/// Cubic with fixed endpoints and tangent directions; control
/// distances by least squares against the boundary chain.
fn fit_hermite(chain: &[Point], start: Point, end: Point, t0: Point, t1: Point) -> Segment {
    let mut params = vec![0.0f64];
    for pair in chain.windows(2) {
        params.push(params[params.len() - 1] + dist(pair[0], pair[1]));
    }
    let total = params[params.len() - 1].max(1e-9);
    let (mut s11, mut s12, mut s22) = (0.0, 0.0, 0.0);
    let (mut r1, mut r2) = (0.0, 0.0);
    for (p, &s) in chain.iter().zip(&params) {
        let t = s / total;
        let mt = 1.0 - t;
        let b1 = 3.0 * mt * mt * t;
        let b2 = 3.0 * mt * t * t;
        // control1 = start + a*t0, control2 = end - b*t1
        let rhs = (
            p.0 - mt.powi(3) * start.0 - t.powi(3) * end.0 - b1 * start.0 - b2 * end.0,
            p.1 - mt.powi(3) * start.1 - t.powi(3) * end.1 - b1 * start.1 - b2 * end.1,
        );
        let u = (b1 * t0.0, b1 * t0.1);
        let v = (-b2 * t1.0, -b2 * t1.1);
        s11 += u.0 * u.0 + u.1 * u.1;
        s12 += u.0 * v.0 + u.1 * v.1;
        s22 += v.0 * v.0 + v.1 * v.1;
        r1 += u.0 * rhs.0 + u.1 * rhs.1;
        r2 += v.0 * rhs.0 + v.1 * rhs.1;
    }
    let det = s11 * s22 - s12 * s12;
    let chord = dist(start, end);
    let (a, b) = if det.abs() < 1e-12 {
        (chord / 3.0, chord / 3.0)
    } else {
        (
            ((r1 * s22 - r2 * s12) / det).clamp(0.0, chord),
            ((s11 * r2 - s12 * r1) / det).clamp(0.0, chord),
        )
    };
    Segment::Cubic(
        (start.0 + a * t0.0, start.1 + a * t0.1),
        (end.0 - b * t1.0, end.1 - b * t1.1),
        end,
    )
}

/// Potrace-style loop fitting (test branch).
///
/// Order of operations follows Potrace: optimal polygon first, corner
/// detection on the simplified polygon (not on pixel staircase),
/// vertex adjustment off the staircase, smoothing with shared
/// tangents everywhere except real corners, then opticurve merging
/// where each merged cubic is refit to the boundary chain. No IoU
/// gate: smoothness is the point, fidelity is bounded by the merge
/// tolerance (`mdl_merge_tolerance`) alone.
pub(crate) fn potrace_loop_path(
    loop_pts: &[Point],
    config: &MonoConfig,
) -> (Point, Vec<Segment>, Vec<Point>) {
    let scale = config.canvas_size as f64 / 512.0;
    let n = loop_pts.len();
    if n < 4 {
        let start = loop_pts.first().copied().unwrap_or((0.0, 0.0));
        let segments = loop_pts[1..].iter().map(|&p| Segment::Line(p)).collect();
        return (start, segments, loop_pts.to_vec());
    }
    let steps: Vec<f64> = (0..n)
        .map(|i| dist(loop_pts[i], loop_pts[(i + 1) % n]))
        .collect();
    let mean_step = steps.iter().sum::<f64>() / n as f64;
    let penalty = config.optimal_path_penalty * scale * scale * mean_step;
    let indices = optimal_polygon_indices(loop_pts, penalty, config.optimal_path_max_span as usize);
    let m = indices.len();
    let raw: Vec<Point> = indices.iter().map(|&i| loop_pts[i]).collect();
    // Corner detection on the simplified polygon: turn angle between
    // polygon edges. `corner_angle` is the interior angle below which
    // a vertex stays a corner (115 deg interior = 65 deg turn).
    let turn_threshold = 180.0 - config.corner_angle;
    let corner: Vec<bool> = (0..m)
        .map(|i| {
            let prev = raw[(i + m - 1) % m];
            let v = raw[i];
            let next = raw[(i + 1) % m];
            let turn = angle_difference(
                direction_angle((v.0 - prev.0, v.1 - prev.1)),
                direction_angle((next.0 - v.0, next.1 - v.1)),
            )
            .abs();
            turn >= turn_threshold
        })
        .collect();
    // Vertex adjustment: smooth vertices move to the fair (Savitzky-
    // Golay) estimate of the boundary, corners stay put. The loop is
    // tripled so anchors and tangents near index 0 wrap correctly
    // instead of seeing a truncated neighbourhood.
    let extended: Vec<Point> = loop_pts.iter().copied().cycle().take(3 * n).collect();
    let vertices: Vec<Point> = (0..m)
        .map(|i| {
            if corner[i] {
                raw[i]
            } else {
                fair_anchor(&extended, indices[i] + n, scale, config.fair_curve_window)
            }
        })
        .collect();
    // Shared tangent at a polygon vertex. Potrace derives tangents
    // from the simplified polygon, not from a boundary window: a
    // window crossing a corner bends the tangent of a straight edge
    // toward the corner and rounds it, while the neighbour chord of
    // the adjusted polygon follows the arc on smooth stretches and
    // stays collinear on straight ones. Corners take the chord
    // direction of their span.
    let tangent_at = |position: usize, chord: Point| -> Point {
        if corner[position] {
            chord
        } else {
            let prev = vertices[(position + m - 1) % m];
            let next = vertices[(position + 1) % m];
            unit((next.0 - prev.0, next.1 - prev.1))
        }
    };

    #[derive(Clone)]
    struct Span {
        first: usize,
        last: usize,
        start: Point,
        end: Point,
        segment: Segment,
        corner_start: bool,
        corner_end: bool,
        tangent_start: Point,
        tangent_end: Point,
    }
    let chain_deviation = |chain: &[Point]| -> f64 {
        if chain.len() < 3 {
            return 0.0;
        }
        let a = chain[0];
        let b = chain[chain.len() - 1];
        let chord = (b.0 - a.0, b.1 - a.1);
        let len = chord.0.hypot(chord.1);
        if len == 0.0 {
            return 0.0;
        }
        chain
            .iter()
            .map(|p| ((p.0 - a.0) * chord.1 - (p.1 - a.1) * chord.0).abs() / len)
            .fold(0.0, f64::max)
    };
    // Net heading turn along a chain, in degrees. A shallow arc can
    // stay within a pixel of its chord yet turn steadily in one
    // direction; a straight edge's staircase headings oscillate and
    // cancel. Deviation alone therefore misclassifies long shallow
    // arcs (a shoulder) as straight lines and flattens them.
    let chain_net_turn = |chain: &[Point]| -> f64 {
        if chain.len() < 4 {
            return 0.0;
        }
        // Angle between the two half-chords. Headings measured over a
        // few boundary steps are staircase noise; half-chords average
        // it out while keeping the steady turn of a shallow arc.
        let mid = chain[chain.len() / 2];
        let heading = |a: Point, b: Point| direction_angle((b.0 - a.0, b.1 - a.1));
        angle_difference(heading(chain[0], mid), heading(mid, chain[chain.len() - 1]))
    };
    // A span becomes a straight line only when the boundary neither
    // deviates from its chord beyond staircase noise nor turns
    // steadily. Potrace fits a curve by default and lets collinear
    // control points make it straight; classifying shallow arcs as
    // lines by chord deviation alone facets exactly the arcs that
    // should stay round, because each polygon span of a
    // large-radius arc deviates little from its chord while the arc
    // as a whole turns steadily. A rotated rectangle edge deviates
    // just as much (staircase) but does not turn, so the turn test
    // is what separates the two.
    let is_straight = |chain: &[Point], _chord_len: f64| -> bool {
        chain_deviation(chain) < 0.3 * scale && chain_net_turn(chain) < 5.0
    };
    let mut spans: Vec<Span> = (0..m)
        .map(|i| {
            let j = (i + 1) % m;
            let chain = chain_between(loop_pts, indices[i], indices[j]);
            let chord_len = dist(vertices[i], vertices[j]);
            let segment = if is_straight(&chain, chord_len) {
                Segment::Line(vertices[j])
            } else {
                // Hermite span: tangent directions predicted from the
                // boundary on both sides of each vertex (shared by
                // neighbouring spans, so G1 except at corners), control
                // distances fitted by least squares to the chain. This
                // stays on the boundary where Catmull-Rom sagged.
                let chord = unit((vertices[j].0 - vertices[i].0, vertices[j].1 - vertices[i].1));
                let t_out = tangent_at(i, chord);
                let t_in = tangent_at(j, chord);
                fit_hermite(&chain, vertices[i], vertices[j], t_out, t_in)
            };
            let chord = unit((vertices[j].0 - vertices[i].0, vertices[j].1 - vertices[i].1));
            Span {
                first: indices[i],
                last: indices[j],
                start: vertices[i],
                end: vertices[j],
                segment,
                corner_start: corner[i],
                corner_end: corner[j],
                tangent_start: tangent_at(i, chord),
                tangent_end: tangent_at(j, chord),
            }
        })
        .collect();

    // Opticurve: greedily merge adjacent spans across non-corner
    // vertices, smallest refit error first, within tolerance.
    // Small loops (windows, eyes) get a proportionally smaller merge
    // tolerance: 2.5 px is nothing on a silhouette and everything on
    // an 8 px window.
    let (mut min_x, mut min_y, mut max_x, mut max_y) = (
        f64::INFINITY,
        f64::INFINITY,
        f64::NEG_INFINITY,
        f64::NEG_INFINITY,
    );
    for &(x, y) in loop_pts {
        min_x = min_x.min(x);
        min_y = min_y.min(y);
        max_x = max_x.max(x);
        max_y = max_y.max(y);
    }
    let loop_dim = (max_x - min_x).max(max_y - min_y);
    let tolerance = config.mdl_merge_tolerance * scale * (loop_dim / (60.0 * scale)).min(1.0);
    let merge_error = |a: &Span, b: &Span| -> Option<(f64, Segment)> {
        if a.corner_end || b.corner_start {
            return None;
        }
        let chain = chain_between(loop_pts, a.first, b.last);
        if chain.len() < 3 {
            return None;
        }
        let long_line =
            |s: &Span| matches!(s.segment, Segment::Line(_)) && dist(s.start, s.end) > 25.0 * scale;
        let segment = if is_straight(&chain, dist(a.start, b.end)) {
            Segment::Line(b.end)
        } else if long_line(a) || long_line(b) {
            // A long straight edge (arm, wall) must not bow into a
            // curve through merging.
            return None;
        } else {
            // Refit with the shared predicted tangents at both ends,
            // not free control points: a free least-squares cubic can
            // flatten or wiggle a shallow arc while staying within
            // the merge tolerance, and it breaks G1 with the spans
            // that remain on either side.
            fit_hermite(&chain, a.start, b.end, a.tangent_start, b.tangent_end)
        };
        let sampled = sample_segments(a.start, &[segment]);
        let error = chain
            .iter()
            .map(|p| {
                sampled
                    .iter()
                    .map(|s| dist(*p, *s))
                    .fold(f64::INFINITY, f64::min)
            })
            .fold(0.0, f64::max);
        if error <= tolerance {
            Some((error, segment))
        } else {
            None
        }
    };
    while spans.len() > 4 {
        let mut best: Option<(usize, f64, Segment)> = None;
        for i in 0..spans.len() {
            let j = (i + 1) % spans.len();
            if j == 0 {
                continue; // keep start vertex fixed
            }
            if let Some((error, segment)) = merge_error(&spans[i], &spans[j]) {
                if best.as_ref().is_none_or(|(_, e, _)| error < *e) {
                    best = Some((i, error, segment));
                }
            }
        }
        let Some((i, _, segment)) = best else { break };
        let b = spans.remove(i + 1);
        spans[i].last = b.last;
        spans[i].end = b.end;
        spans[i].segment = segment;
        spans[i].corner_end = b.corner_end;
        spans[i].tangent_end = b.tangent_end;
    }
    let start = spans[0].start;
    let segments: Vec<Segment> = spans.iter().map(|s| s.segment).collect();
    (start, segments, vertices)
}
