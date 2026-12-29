//! Port of Macumba Mono (Python reference) lines 2238-2646 and 2701-2856:
//! MDL node merging, the compact SVG path serializer, chamfer distance and
//! thickness statistics. `collection_grammar_prior` and `_polish_loop` are
//! intentionally not ported here.
//!
//! Number formatting: Python's `round()` and `f"{value:.Nf}"` both round
//! half-to-even on the exact binary value. Rust's fixed-precision float
//! formatting (`format!("{:.1}", v)`) is also correctly rounded
//! half-to-even (verified against CPython semantics: 0.5 -> "0",
//! 1.5 -> "2", 2.5 -> "2", 0.125 -> "0.12" at 2 decimals), so
//! `format_compact` can format directly. `f64::round` is half-away-from-
//! zero and must NOT be used where Python `round()` is meant;
//! `f64::round_ties_even` is the equivalent.

use crate::port_a::{distance_to_segment, format_number, unit};
use crate::port_b::{angle_difference, direction_angle, loop_iou, sample_segments};
use crate::{MonoConfig, Point, Segment};

pub(crate) fn segment_end(segment: Segment) -> Point {
    segment.end()
}

pub(crate) fn segment_tangents(start: Point, segment: Segment) -> (Point, Point) {
    // Start/end tangent direction vectors of one segment.
    match segment {
        Segment::Line(end) => {
            let vector = (end.0 - start.0, end.1 - start.1);
            (vector, vector)
        }
        Segment::Quad(control, end) => (
            (control.0 - start.0, control.1 - start.1),
            (end.0 - control.0, end.1 - control.1),
        ),
        Segment::Cubic(c1, c2, end) => (
            (c1.0 - start.0, c1.1 - start.1),
            (end.0 - c2.0, end.1 - c2.1),
        ),
        Segment::Arc {
            rx,
            ry,
            rotation_deg,
            large_arc,
            sweep,
            end,
        } => {
            let sampled = crate::arc_center(start, rx, ry, rotation_deg, large_arc, sweep, end)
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
                .unwrap_or((end, start));
            (
                (sampled.0 .0 - start.0, sampled.0 .1 - start.1),
                (end.0 - sampled.1 .0, end.1 - sampled.1 .1),
            )
        }
    }
}

pub(crate) fn to_cubic(start: Point, segment: Segment) -> Segment {
    match segment {
        Segment::Cubic(..) => segment,
        // Arcs only appear after Mono merging (Color primitive
        // optimizer), so this is a defensive approximation.
        Segment::Arc { end, .. } => Segment::Cubic(
            (
                start.0 + (end.0 - start.0) / 3.0,
                start.1 + (end.1 - start.1) / 3.0,
            ),
            (
                start.0 + 2.0 * (end.0 - start.0) / 3.0,
                start.1 + 2.0 * (end.1 - start.1) / 3.0,
            ),
            end,
        ),
        Segment::Quad(control, end) => Segment::Cubic(
            (
                start.0 + 2.0 / 3.0 * (control.0 - start.0),
                start.1 + 2.0 / 3.0 * (control.1 - start.1),
            ),
            (
                end.0 + 2.0 / 3.0 * (control.0 - end.0),
                end.1 + 2.0 / 3.0 * (control.1 - end.1),
            ),
            end,
        ),
        Segment::Line(end) => Segment::Cubic(
            (
                start.0 + (end.0 - start.0) / 3.0,
                start.1 + (end.1 - start.1) / 3.0,
            ),
            (
                start.0 + 2.0 * (end.0 - start.0) / 3.0,
                start.1 + 2.0 * (end.1 - start.1) / 3.0,
            ),
            end,
        ),
    }
}

pub(crate) fn merge_pair(start: Point, first: Segment, second: Segment) -> Segment {
    // Merge two adjacent segments, preserving the outer tangents.
    let join = segment_end(first);
    let end = segment_end(second);
    match (first, second) {
        (Segment::Line(_), Segment::Line(_)) => Segment::Line(end),
        (Segment::Quad(..), Segment::Quad(..)) => {
            let control = (
                2.0 * join.0 - 0.5 * (start.0 + end.0),
                2.0 * join.1 - 0.5 * (start.1 + end.1),
            );
            Segment::Quad(control, end)
        }
        _ => {
            let first_cubic = to_cubic(start, first);
            let second_cubic = to_cubic(join, second);
            let first_c1 = match first_cubic {
                Segment::Cubic(c1, _, _) => c1,
                _ => unreachable!(),
            };
            let second_c2 = match second_cubic {
                Segment::Cubic(_, c2, _) => c2,
                _ => unreachable!(),
            };
            Segment::Cubic(first_c1, second_c2, end)
        }
    }
}

/// Least-squares solution for a single design column, matching
/// `np.linalg.lstsq` (SVD pseudo-inverse: a zero column yields 0).
fn lstsq_1col(design: &[f64], rhs: &[f64]) -> f64 {
    let denom: f64 = design.iter().map(|d| d * d).sum();
    if denom == 0.0 {
        return 0.0;
    }
    design.iter().zip(rhs).map(|(d, r)| d * r).sum::<f64>() / denom
}

/// Least-squares solution for two design columns via the eigendecomposition
/// of A^T A, applying numpy's `lstsq(rcond=None)` cutoff: singular values
/// `<= max(M, N) * eps * largest_singular_value` are treated as zero.
fn lstsq_2col(rows: &[[f64; 2]], rhs: &[f64]) -> [f64; 2] {
    let (mut a, mut b, mut c) = (0.0f64, 0.0f64, 0.0f64);
    let (mut g0, mut g1) = (0.0f64, 0.0f64);
    for (row, &r) in rows.iter().zip(rhs) {
        a += row[0] * row[0];
        b += row[0] * row[1];
        c += row[1] * row[1];
        g0 += row[0] * r;
        g1 += row[1] * r;
    }
    let mean = (a + c) / 2.0;
    let radius = ((a - c) / 2.0).hypot(b);
    let lambda1 = mean + radius;
    let lambda2 = mean - radius;
    if lambda1 <= 0.0 {
        return [0.0, 0.0];
    }
    // Eigenvector for lambda1; pick the better-conditioned of the two forms.
    let cand1 = (lambda1 - c, b);
    let cand2 = (b, lambda1 - a);
    let v1_raw = if cand1.0 * cand1.0 + cand1.1 * cand1.1 >= cand2.0 * cand2.0 + cand2.1 * cand2.1 {
        cand1
    } else {
        cand2
    };
    let norm = v1_raw.0.hypot(v1_raw.1);
    let v1 = if norm == 0.0 {
        (1.0, 0.0)
    } else {
        (v1_raw.0 / norm, v1_raw.1 / norm)
    };
    let v2 = (-v1.1, v1.0);
    let rcond = (rows.len().max(2) as f64) * f64::EPSILON;
    let cutoff = rcond * rcond * lambda1;
    let mut solution = [0.0f64, 0.0f64];
    for (lambda, v) in [(lambda1, v1), (lambda2, v2)] {
        if lambda > cutoff {
            let coeff = (v.0 * g0 + v.1 * g1) / lambda;
            solution[0] += coeff * v.0;
            solution[1] += coeff * v.1;
        }
    }
    solution
}

pub(crate) fn refit_merged(start: Point, merged: Segment, target: &[Point]) -> Segment {
    // Refit merged control distances to the original chain.
    //
    // Tangent directions stay fixed (outer tangents, G1 preserved); only the
    // control-point distances are solved by least squares against samples of
    // the two original segments, which sharply reduces merge deviation.
    if matches!(merged, Segment::Line(_)) || target.len() < 4 {
        return merged;
    }
    let end = merged.end();
    let mut lengths = vec![0.0];
    for i in 1..target.len() {
        let d = (target[i].0 - target[i - 1].0).hypot(target[i].1 - target[i - 1].1);
        lengths.push(lengths[i - 1] + d);
    }
    let total = if lengths[lengths.len() - 1] == 0.0 {
        1.0
    } else {
        lengths[lengths.len() - 1]
    };
    let ts: Vec<f64> = lengths.iter().map(|value| value / total).collect();
    if let Segment::Quad(..) = merged {
        let mut design = Vec::with_capacity(ts.len());
        let mut rhs_x = Vec::with_capacity(ts.len());
        let mut rhs_y = Vec::with_capacity(ts.len());
        for (&t, point) in ts.iter().zip(target) {
            let mt = 1.0 - t;
            design.push(2.0 * mt * t);
            rhs_x.push(point.0 - mt * mt * start.0 - t * t * end.0);
            rhs_y.push(point.1 - mt * mt * start.1 - t * t * end.1);
        }
        // Solve x and y separately with the same design column.
        let cx = lstsq_1col(&design, &rhs_x);
        let cy = lstsq_1col(&design, &rhs_y);
        return Segment::Quad((cx, cy), end);
    }
    let (c1, c2) = match merged {
        Segment::Cubic(c1, c2, _) => (c1, c2),
        _ => unreachable!(),
    };
    let u = unit((c1.0 - start.0, c1.1 - start.1));
    let v = unit((end.0 - c2.0, end.1 - c2.1));
    if u == (0.0, 0.0) || v == (0.0, 0.0) {
        return merged;
    }
    let mut rows: Vec<[f64; 2]> = Vec::with_capacity(2 * ts.len());
    let mut rhs: Vec<f64> = Vec::with_capacity(2 * ts.len());
    for (&t, point) in ts.iter().zip(target) {
        let mt = 1.0 - t;
        let base = (
            mt.powi(3) * start.0
                + 3.0 * mt * mt * t * start.0
                + 3.0 * mt * t * t * end.0
                + t.powi(3) * end.0,
            mt.powi(3) * start.1
                + 3.0 * mt * mt * t * start.1
                + 3.0 * mt * t * t * end.1
                + t.powi(3) * end.1,
        );
        rows.push([3.0 * mt * mt * t * u.0, -3.0 * mt * t * t * v.0]);
        rhs.push(point.0 - base.0);
        rows.push([3.0 * mt * mt * t * u.1, -3.0 * mt * t * t * v.1]);
        rhs.push(point.1 - base.1);
    }
    let solution = lstsq_2col(&rows, &rhs);
    let a = 0.5f64.max(solution[0]);
    let b = 0.5f64.max(solution[1]);
    Segment::Cubic(
        (start.0 + a * u.0, start.1 + a * u.1),
        (end.0 - b * v.0, end.1 - b * v.1),
        end,
    )
}

pub(crate) fn polyline_deviation(first: &[Point], second: &[Point]) -> f64 {
    // Symmetric max distance between two sampled polylines.
    fn one_way(source: &[Point], target: &[Point]) -> f64 {
        let mut worst = 0.0f64;
        for &point in source {
            let mut best = f64::INFINITY;
            for i in 0..target.len().saturating_sub(1) {
                best = best.min(distance_to_segment(point, target[i], target[i + 1]));
            }
            worst = worst.max(best);
        }
        worst
    }

    one_way(first, second).max(one_way(second, first))
}

pub(crate) fn tangent_jump_count(start: Point, segments: &[Segment]) -> usize {
    let mut count = 0;
    let mut current = start;
    let mut tangents = Vec::with_capacity(segments.len());
    for &segment in segments {
        tangents.push(segment_tangents(current, segment));
        current = segment_end(segment);
    }
    for index in 0..segments.len() {
        let end_tangent = tangents[index].1;
        let next_tangent = tangents[(index + 1) % segments.len()].0;
        if end_tangent.0.hypot(end_tangent.1) == 0.0 || next_tangent.0.hypot(next_tangent.1) == 0.0
        {
            continue;
        }
        let jump = angle_difference(direction_angle(end_tangent), direction_angle(next_tangent));
        if jump > 25.0 {
            count += 1;
        }
    }
    count
}

fn mdl_candidate(
    items: &[(Point, Segment)],
    index: usize,
    config: &MonoConfig,
    scale: f64,
    tolerance: f64,
) -> Option<(f64, Segment)> {
    let count = items.len();
    if count < 5 {
        return None;
    }
    let (first_start, first) = items[index];
    let (join, second) = items[(index + 1) % count];
    let end = segment_end(second);
    if (end.0 - first_start.0).hypot(end.1 - first_start.1) > 180.0 * scale {
        return None;
    }
    let (_, end_tangent) = segment_tangents(first_start, first);
    let (next_tangent, _) = segment_tangents(join, second);
    if end_tangent.0.hypot(end_tangent.1) > 0.0 && next_tangent.0.hypot(next_tangent.1) > 0.0 {
        let jump = angle_difference(direction_angle(end_tangent), direction_angle(next_tangent));
        if jump > 50.0 {
            return None; // a real corner, never merge across it
        }
    }
    let before = sample_segments(first_start, &[first, second]);
    let merged = refit_merged(first_start, merge_pair(first_start, first, second), &before);
    let after = sample_segments(first_start, &[merged]);
    let deviation = polyline_deviation(&before, &after);
    if deviation > tolerance {
        return None;
    }
    let saved = segments_path_data(first_start, &[first, second]).len() as i64
        - segments_path_data(first_start, &[merged]).len() as i64;
    // MDL balance in byte-equivalents: bytes + command bonus versus
    // weighted perceptual cost of the deviation.
    let gain = saved as f64 + 6.0;
    let cost = config.mdl_merge_weight * 14.0 * (deviation / tolerance).powi(2);
    if gain <= cost {
        return None;
    }
    Some((deviation, merged))
}

pub(crate) fn mdl_merge_loop(
    loop_pts: &[Point],
    start: Point,
    segments: Vec<Segment>,
    config: &MonoConfig,
) -> (Point, Vec<Segment>, usize) {
    // Perceptual MDL node merging for one closed loop.
    //
    // Adjacent segment pairs are merged greedily, smallest shape deviation
    // first.  A merge is accepted only when its deviation stays within
    // `mdl_merge_tolerance` (scaled to the canvas), the join is not a real
    // corner, and the MDL balance is positive: saved path bytes plus a
    // per-command bonus must outweigh the weighted squared deviation.  The
    // merged cubic keeps the outer control points, so end tangents (and
    // therefore G1 continuity with neighbours) are preserved.  A final
    // render-back gate reverts the whole loop if IoU against the dense
    // boundary drops materially or tangent jumps increase, which protects
    // topology and thin negative-space gaps.
    if segments.len() < 5 || config.mdl_merge_tolerance <= 0.0 {
        return (start, segments, 0);
    }
    let scale = config.canvas_size as f64 / 512.0;
    let tolerance = config.mdl_merge_tolerance * scale;
    let original_start = start;
    let original_segments = segments.clone();
    let mut items: Vec<(Point, Segment)> = Vec::with_capacity(segments.len());
    let mut current = start;
    for segment in segments {
        items.push((current, segment));
        current = segment_end(segment);
    }

    let mut cache: Vec<Option<(f64, Segment)>> = (0..items.len())
        .map(|index| mdl_candidate(&items, index, config, scale, tolerance))
        .collect();
    let mut merges = 0usize;
    while items.len() >= 5 {
        let mut best_index: Option<usize> = None;
        let mut best_deviation: Option<f64> = None;
        for (index, entry) in cache.iter().enumerate() {
            if let Some(entry) = entry {
                if best_deviation.is_none() || entry.0 < best_deviation.unwrap() {
                    best_index = Some(index);
                    best_deviation = Some(entry.0);
                }
            }
        }
        let Some(best_index) = best_index else { break };
        let merged = cache[best_index].unwrap().1;
        let count = items.len();
        let next_index = (best_index + 1) % count;
        let changed: [i64; 2];
        if next_index == 0 {
            // Wrap merge: the merged segment becomes the new first segment.
            let merged_item = (items[best_index].0, merged);
            let mut new_items = vec![merged_item];
            new_items.extend_from_slice(&items[1..best_index]);
            items = new_items;
            let mut new_cache = vec![None];
            new_cache.extend_from_slice(&cache[1..best_index]);
            cache = new_cache;
            changed = [0, items.len() as i64 - 1];
        } else {
            items[best_index] = (items[best_index].0, merged);
            items.remove(next_index);
            cache.remove(next_index);
            changed = [best_index as i64 - 1, best_index as i64];
        }
        merges += 1;
        for index in changed {
            let index = index.rem_euclid(items.len() as i64) as usize;
            cache[index] = mdl_candidate(&items, index, config, scale, tolerance);
        }
    }
    if merges == 0 {
        return (original_start, original_segments, 0);
    }
    let new_start = items[0].0;
    let new_segments: Vec<Segment> = items.iter().map(|&(_, segment)| segment).collect();
    // Render-back gates: fidelity, continuity and topology protection.
    let before_iou = loop_iou(
        loop_pts,
        &sample_segments(original_start, &original_segments),
        config.canvas_size,
    );
    let after_iou = loop_iou(
        loop_pts,
        &sample_segments(new_start, &new_segments),
        config.canvas_size,
    );
    if after_iou < before_iou - 0.0015 {
        return (original_start, original_segments, 0);
    }
    if tangent_jump_count(new_start, &new_segments)
        > tangent_jump_count(original_start, &original_segments)
    {
        return (original_start, original_segments, 0);
    }
    (new_start, new_segments, merges)
}

pub(crate) fn quantize(value: f64, step: f64) -> f64 {
    // Python: round(round(value / step) * step, 6).  The inner round is
    // half-to-even (`round_ties_even`, not `round`); the outer round is
    // decimal rounding to 6 places, half-to-even on the exact binary
    // value, reproduced by fixed-precision formatting (correctly rounded,
    // ties-to-even) parsed back to the nearest f64.
    let snapped = (value / step).round_ties_even() * step;
    format!("{snapped:.6}").parse().unwrap_or(snapped)
}

pub(crate) fn quantize_segments(
    start: Point,
    segments: &[Segment],
    step: f64,
) -> (Point, Vec<Segment>) {
    fn point(p: Point, step: f64) -> Point {
        (quantize(p.0, step), quantize(p.1, step))
    }

    let quantized = segments
        .iter()
        .map(|&segment| match segment {
            Segment::Line(end) => Segment::Line(point(end, step)),
            Segment::Quad(control, end) => Segment::Quad(point(control, step), point(end, step)),
            Segment::Cubic(c1, c2, end) => {
                Segment::Cubic(point(c1, step), point(c2, step), point(end, step))
            }
            Segment::Arc {
                rx,
                ry,
                rotation_deg,
                large_arc,
                sweep,
                end,
            } => Segment::Arc {
                rx: quantize(rx, step),
                ry: quantize(ry, step),
                rotation_deg: quantize(rotation_deg, 0.1),
                large_arc,
                sweep,
                end: point(end, step),
            },
        })
        .collect();
    (point(start, step), quantized)
}

pub(crate) fn format_compact(value: f64, decimals: usize) -> String {
    // Rust fixed-precision formatting rounds half-to-even on the exact
    // binary value, exactly like Python's f"{value:.{decimals}f}".
    let mut text = format!("{:.*}", decimals, value);
    if text.contains('.') {
        while text.ends_with('0') {
            text.pop();
        }
        if text.ends_with('.') {
            text.pop();
        }
    }
    if text == "-0" || text.is_empty() {
        text = "0".to_string();
    }
    if let Some(rest) = text.strip_prefix("0.") {
        text = format!(".{rest}");
    } else if let Some(rest) = text.strip_prefix("-0.") {
        text = format!("-.{rest}");
    }
    text
}

pub(crate) fn join_numbers(numbers: &[String]) -> String {
    // A separator may be omitted only before a minus sign or before a
    // leading-dot fraction that directly follows a number already
    // containing a dot ("1.85.9" parses as 1.85, 0.9).  The decision
    // must look at the previous *number*, not at the joined tail:
    // "-39.9.3-60" + ".9" would otherwise merge into "-60.9" and
    // silently drop a path segment (the fisherman's belly, 2026-12-27).
    let mut result = String::new();
    let mut previous = "";
    for number in numbers {
        if !previous.is_empty()
            && !number.starts_with('-')
            && !(previous.contains('.') && number.starts_with('.'))
        {
            result.push(' ');
        }
        result.push_str(number);
        previous = number;
    }
    result
}

pub(crate) fn compact_path_data(start: Point, segments: &[Segment], step: f64) -> String {
    // Shortest-form SVG path data for already quantized segments.
    //
    // Per segment the shortest encoding wins: absolute vs relative, H/V for
    // axis-aligned lines, and S/T smooth shorthand when the reflected
    // control point matches the real one within tolerance (which also
    // encodes G1 continuity).  Separators are omitted where SVG number
    // grammar makes them unambiguous.
    let decimals: usize = if step < 1.0 {
        ((-step.log10()).ceil() as i64).clamp(0, 3) as usize
    } else {
        0
    };

    let fmt = |value: f64| format_compact(value, decimals);
    let absolute = |points: &[Point]| {
        join_numbers(
            &points
                .iter()
                .flat_map(|point| [fmt(point.0), fmt(point.1)])
                .collect::<Vec<_>>(),
        )
    };
    let relative = |points: &[Point], origin: Point| {
        join_numbers(
            &points
                .iter()
                .flat_map(|point| [fmt(point.0 - origin.0), fmt(point.1 - origin.1)])
                .collect::<Vec<_>>(),
        )
    };

    let mut path = format!("M{}", absolute(&[start]));
    let mut current = start;
    let mut previous: Option<Segment> = None;
    let reflect_tolerance = step.max(0.15);
    for &segment in segments {
        let end = segment_end(segment);
        let mut candidates: Vec<String> = Vec::new();
        match segment {
            Segment::Line(_) => {
                candidates.push(format!("L{}", absolute(&[end])));
                candidates.push(format!("l{}", relative(&[end], current)));
                if end.1 == current.1 {
                    candidates.push(format!("H{}", fmt(end.0)));
                    candidates.push(format!("h{}", fmt(end.0 - current.0)));
                }
                if end.0 == current.0 {
                    candidates.push(format!("V{}", fmt(end.1)));
                    candidates.push(format!("v{}", fmt(end.1 - current.1)));
                }
            }
            Segment::Quad(control, _) => {
                candidates.push(format!("Q{}", absolute(&[control, end])));
                candidates.push(format!("q{}", relative(&[control, end], current)));
                if let Some(Segment::Quad(prev_control, _)) = previous {
                    let reflected = (
                        2.0 * current.0 - prev_control.0,
                        2.0 * current.1 - prev_control.1,
                    );
                    if (control.0 - reflected.0).hypot(control.1 - reflected.1) <= reflect_tolerance
                    {
                        candidates.push(format!("T{}", absolute(&[end])));
                        candidates.push(format!("t{}", relative(&[end], current)));
                    }
                }
            }
            Segment::Arc {
                rx,
                ry,
                rotation_deg,
                large_arc,
                sweep,
                ..
            } => {
                let flags = format!("{} {}", u8::from(large_arc), u8::from(sweep));
                candidates.push(format!(
                    "A{} {} {} {} {}",
                    fmt(rx),
                    fmt(ry),
                    fmt(rotation_deg),
                    flags,
                    absolute(&[end])
                ));
                candidates.push(format!(
                    "a{} {} {} {} {}",
                    fmt(rx),
                    fmt(ry),
                    fmt(rotation_deg),
                    flags,
                    relative(&[end], current)
                ));
            }
            Segment::Cubic(c1, c2, _) => {
                candidates.push(format!("C{}", absolute(&[c1, c2, end])));
                candidates.push(format!("c{}", relative(&[c1, c2, end], current)));
                if let Some(Segment::Cubic(_, prev_c2, _)) = previous {
                    let reflected = (2.0 * current.0 - prev_c2.0, 2.0 * current.1 - prev_c2.1);
                    if (c1.0 - reflected.0).hypot(c1.1 - reflected.1) <= reflect_tolerance {
                        candidates.push(format!("S{}", absolute(&[c2, end])));
                        candidates.push(format!("s{}", relative(&[c2, end], current)));
                    }
                }
            }
        }
        // Python min(candidates, key=len) keeps the FIRST shortest;
        // Iterator::min_by_key would keep the last, so fold manually.
        let mut best = &candidates[0];
        for candidate in &candidates[1..] {
            if candidate.len() < best.len() {
                best = candidate;
            }
        }
        path.push_str(best);
        previous = Some(segment);
        current = end;
    }
    path.push('Z');
    path
}

pub(crate) fn segments_path_data(start: Point, segments: &[Segment]) -> String {
    let mut path = format!("M{} {}", format_number(start.0), format_number(start.1));
    for &segment in segments {
        match segment {
            Segment::Line(end) => {
                path.push_str(&format!(
                    "L{} {}",
                    format_number(end.0),
                    format_number(end.1)
                ));
            }
            Segment::Quad(control, end) => {
                path.push_str(&format!(
                    "Q{} {} {} {}",
                    format_number(control.0),
                    format_number(control.1),
                    format_number(end.0),
                    format_number(end.1)
                ));
            }
            Segment::Cubic(c1, c2, end) => {
                path.push_str(&format!(
                    "C{} {} {} {} {} {}",
                    format_number(c1.0),
                    format_number(c1.1),
                    format_number(c2.0),
                    format_number(c2.1),
                    format_number(end.0),
                    format_number(end.1)
                ));
            }
            Segment::Arc {
                rx,
                ry,
                rotation_deg,
                large_arc,
                sweep,
                end,
            } => {
                path.push_str(&format!(
                    "A{} {} {} {} {} {} {}",
                    format_number(rx),
                    format_number(ry),
                    format_number(rotation_deg),
                    u8::from(large_arc),
                    u8::from(sweep),
                    format_number(end.0),
                    format_number(end.1)
                ));
            }
        }
    }
    path.push('Z');
    path
}

#[allow(dead_code, clippy::approx_constant)] // Python literal 1.4142, kept for parity
pub(crate) fn chamfer_distance(mask: &[bool], w: usize, h: usize) -> Vec<f64> {
    // Two-pass chamfer distance to the nearest False pixel.
    let inf = 1e6;
    let mut dist: Vec<f64> = mask[..w * h]
        .iter()
        .map(|&m| if m { inf } else { 0.0 })
        .collect();
    for y in 0..h {
        for x in 0..w {
            let mut best = dist[y * w + x];
            if x > 0 {
                best = best.min(dist[y * w + x - 1] + 1.0);
            }
            if y > 0 {
                best = best.min(dist[(y - 1) * w + x] + 1.0);
                if x > 0 {
                    best = best.min(dist[(y - 1) * w + x - 1] + 1.4142);
                }
                if x + 1 < w {
                    best = best.min(dist[(y - 1) * w + x + 1] + 1.4142);
                }
            }
            dist[y * w + x] = best;
        }
    }
    for y in (0..h).rev() {
        for x in (0..w).rev() {
            let mut best = dist[y * w + x];
            if x + 1 < w {
                best = best.min(dist[y * w + x + 1] + 1.0);
            }
            if y + 1 < h {
                best = best.min(dist[(y + 1) * w + x] + 1.0);
                if x > 0 {
                    best = best.min(dist[(y + 1) * w + x - 1] + 1.4142);
                }
                if x + 1 < w {
                    best = best.min(dist[(y + 1) * w + x + 1] + 1.4142);
                }
            }
            dist[y * w + x] = best;
        }
    }
    dist
}

pub(crate) fn thickness_stats(mask: &[bool], w: usize, h: usize) -> (f64, f64) {
    // Median run-length thickness of foreground and gaps (EDT proxy).
    //
    // Row/column run lengths inside the content bbox approximate local
    // thickness/gap width at a fraction of full EDT cost; used only for
    // reporting, never for acceptance decisions.
    let (mut min_x, mut min_y) = (usize::MAX, usize::MAX);
    let (mut max_x, mut max_y) = (0usize, 0usize);
    let mut any = false;
    for y in 0..h {
        for x in 0..w {
            if mask[y * w + x] {
                any = true;
                min_x = min_x.min(x);
                max_x = max_x.max(x);
                min_y = min_y.min(y);
                max_y = max_y.max(y);
            }
        }
    }
    if !any {
        return (0.0, 0.0);
    }

    // Median of run lengths (>= 2) of `value` along rows and columns of
    // the bbox crop, matching numpy median (mean of the two middle values
    // for an even count).
    let median_run = |value: bool| -> f64 {
        let mut lengths: Vec<f64> = Vec::new();
        for y in min_y..=max_y {
            let mut run = 0usize;
            for x in min_x..=max_x {
                if mask[y * w + x] == value {
                    run += 1;
                } else if run > 0 {
                    lengths.push(run as f64);
                    run = 0;
                }
            }
            if run > 0 {
                lengths.push(run as f64);
            }
        }
        for x in min_x..=max_x {
            let mut run = 0usize;
            for y in min_y..=max_y {
                if mask[y * w + x] == value {
                    run += 1;
                } else if run > 0 {
                    lengths.push(run as f64);
                    run = 0;
                }
            }
            if run > 0 {
                lengths.push(run as f64);
            }
        }
        if lengths.is_empty() {
            return 0.0;
        }
        lengths.retain(|&length| length >= 2.0);
        if lengths.is_empty() {
            return 0.0;
        }
        lengths.sort_by(|a, b| a.partial_cmp(b).unwrap());
        let mid = lengths.len() / 2;
        if lengths.len() % 2 == 1 {
            lengths[mid]
        } else {
            (lengths[mid - 1] + lengths[mid]) / 2.0
        }
    };

    (median_run(true), median_run(false))
}
