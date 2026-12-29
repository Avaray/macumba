//! Macumba Color: raster-to-SVG vectorization for flat color graphics.
//!
//! Faithful Rust port of the Python Macumba Color v0.1.0 prototype. The
//! pipeline separates the thick dark outline into its own layer, quantizes
//! the remaining fill colors to a small palette with a deterministic
//! weighted k-means over a color histogram, merges small noisy regions
//! into their neighbours, then traces every color region and finally the
//! outline with the Macumba Mono core (optimal path, line continuity,
//! fair-curve and the compact path serializer). Fills are tucked a few
//! pixels under the outline so smoothing cannot open white gaps between a
//! fill and its contour.

use crate::port_a::{boundary_loops, clean_mask, label_components};
use crate::port_b::{rasterize_polygon, sample_segments};
use crate::port_c::{compact_path_data, quantize_segments, segments_path_data};
use crate::{round_to, ColorConfig, Engine, Error, Image, MonoConfig, Output, Point, Report};

type Rgb = [f64; 3];

fn foreground(image: &Image<'_>, w: usize, h: usize) -> Vec<bool> {
    let alpha: Vec<u8> = image
        .rgba
        .as_chunks::<4>()
        .0
        .iter()
        .map(|px| px[3])
        .collect();
    let opaque = alpha.iter().filter(|&&a| a > 128).count();
    if (opaque as f64) / (alpha.len() as f64) < 0.98 {
        return alpha.iter().map(|&a| a > 128).collect();
    }
    // Fully opaque input: border-connected pixels close to the corner
    // color are background, which keeps interior white fills intact.
    let rgb = |x: usize, y: usize| -> Rgb {
        let i = (y * w + x) * 4;
        [
            image.rgba[i] as f64,
            image.rgba[i + 1] as f64,
            image.rgba[i + 2] as f64,
        ]
    };
    let corners = [rgb(0, 0), rgb(w - 1, 0), rgb(0, h - 1), rgb(w - 1, h - 1)];
    let mut background_color = [0.0; 3];
    for (channel, slot) in background_color.iter_mut().enumerate() {
        let mut values: Vec<f64> = corners.iter().map(|c| c[channel]).collect();
        values.sort_by(|a, b| a.partial_cmp(b).expect("finite"));
        *slot = (values[1] + values[2]) / 2.0; // np.median of four
    }
    let candidate: Vec<bool> = (0..w * h)
        .map(|i| {
            let px = rgb(i % w, i / w);
            let distance = (0..3)
                .map(|c| (px[c] - background_color[c]).powi(2))
                .sum::<f64>()
                .sqrt();
            distance < 28.0
        })
        .collect();
    let (labels, _areas, touches) = label_components(&candidate, w, h, true);
    let mut background = vec![false; touches.len() + 1];
    for (index, &border) in touches.iter().enumerate() {
        background[index + 1] = border;
    }
    let foreground: Vec<bool> = labels
        .iter()
        .map(|&label| !background[label as usize])
        .collect();
    let ratio = foreground.iter().filter(|&&f| f).count() as f64 / (w * h) as f64;
    if !(0.01..=0.99).contains(&ratio) {
        return vec![true; w * h];
    }
    foreground
}

fn dist2(a: &Rgb, b: &Rgb) -> f64 {
    (0..3).map(|c| (a[c] - b[c]).powi(2)).sum()
}

fn argmin(values: &[f64]) -> usize {
    let mut best = 0usize;
    for (index, &value) in values.iter().enumerate().skip(1) {
        if value < values[best] {
            best = index;
        }
    }
    best
}

fn argmax(values: &[f64]) -> usize {
    let mut best = 0usize;
    for (index, &value) in values.iter().enumerate().skip(1) {
        if value > values[best] {
            best = index;
        }
    }
    best
}

/// Deterministic weighted k-means palette over a coarse histogram.
fn quantize_palette(pixels: &[[u8; 3]], max_colors: usize, merge_distance: f64) -> Vec<Rgb> {
    if pixels.is_empty() {
        return Vec::new();
    }
    let mut keys: Vec<u32> = pixels
        .iter()
        .map(|px| {
            let bins = [
                (px[0] >> 3) as u32,
                (px[1] >> 3) as u32,
                (px[2] >> 3) as u32,
            ];
            (bins[0] << 10) | (bins[1] << 5) | bins[2]
        })
        .collect();
    keys.sort_unstable();
    let mut unique: Vec<u32> = Vec::new();
    let mut weights: Vec<f64> = Vec::new();
    for key in keys {
        if unique.last() == Some(&key) {
            *weights.last_mut().expect("weight exists") += 1.0;
        } else {
            unique.push(key);
            weights.push(1.0);
        }
    }
    let centers: Vec<Rgb> = unique
        .iter()
        .map(|&key| {
            [
                (((key >> 10) & 31) * 8 + 4) as f64,
                (((key >> 5) & 31) * 8 + 4) as f64,
                ((key & 31) * 8 + 4) as f64,
            ]
        })
        .collect();
    let count = max_colors.min(centers.len());
    // k-means++ style seeding, deterministic: heaviest bin first, then the
    // bin maximizing weight * squared distance to the chosen centers.
    let mut chosen = vec![argmax(&weights)];
    let mut min_distance: Vec<f64> = centers
        .iter()
        .map(|center| dist2(center, &centers[chosen[0]]))
        .collect();
    while chosen.len() < count {
        let mut score: Vec<f64> = weights
            .iter()
            .zip(&min_distance)
            .map(|(weight, distance)| weight * distance)
            .collect();
        for &index in &chosen {
            score[index] = -1.0;
        }
        let next = argmax(&score);
        if score[next] <= 0.0 {
            break;
        }
        chosen.push(next);
        for (distance, center) in min_distance.iter_mut().zip(&centers) {
            *distance = distance.min(dist2(center, &centers[next]));
        }
    }
    let mut palette: Vec<Rgb> = chosen.iter().map(|&index| centers[index]).collect();
    let assign_centers = |palette: &[Rgb]| -> Vec<usize> {
        centers
            .iter()
            .map(|center| {
                let distances: Vec<f64> = palette.iter().map(|p| dist2(center, p)).collect();
                argmin(&distances)
            })
            .collect()
    };
    for _ in 0..40 {
        let assignment = assign_centers(&palette);
        let mut updated = palette.clone();
        for (index, slot) in updated.iter_mut().enumerate() {
            let mut sums = [0.0; 3];
            let mut total = 0.0;
            for (center, (&weight, &member)) in centers.iter().zip(weights.iter().zip(&assignment))
            {
                if member == index {
                    total += weight;
                    for c in 0..3 {
                        sums[c] += center[c] * weight;
                    }
                }
            }
            if total > 0.0 {
                *slot = [sums[0] / total, sums[1] / total, sums[2] / total];
            }
        }
        // np.allclose(updated, palette, atol=0.05), default rtol=1e-8.
        let close = updated
            .iter()
            .zip(&palette)
            .all(|(a, b)| (0..3).all(|c| (a[c] - b[c]).abs() <= 0.05 + 1e-8 * b[c].abs()));
        palette = updated;
        if close {
            break;
        }
    }
    // Merge palette entries that ended up perceptually identical, keeping
    // the heavier one (shading steps of one flat color collapse here).
    let assignment = assign_centers(&palette);
    let mut masses = vec![0.0; palette.len()];
    for (&weight, &member) in weights.iter().zip(&assignment) {
        masses[member] += weight;
    }
    let mut order: Vec<usize> = (0..palette.len()).collect();
    order.sort_by(|&a, &b| {
        masses[b]
            .partial_cmp(&masses[a])
            .expect("finite")
            .then(a.cmp(&b))
    });
    let mut kept: Vec<usize> = Vec::new();
    for index in order {
        if masses[index] <= 0.0 {
            continue;
        }
        if kept
            .iter()
            .all(|&other| dist2(&palette[index], &palette[other]).sqrt() >= merge_distance)
        {
            kept.push(index);
        }
    }
    kept.sort_unstable();
    kept.iter().map(|&index| palette[index]).collect()
}

fn assign_colors(pixels: &[[u8; 3]], palette: &[Rgb]) -> Vec<i32> {
    pixels
        .iter()
        .map(|px| {
            let pixel = [px[0] as f64, px[1] as f64, px[2] as f64];
            let distances: Vec<f64> = palette.iter().map(|p| dist2(&pixel, p)).collect();
            argmin(&distances) as i32
        })
        .collect()
}

/// Reassign tiny fill regions to their dominant neighbouring color.
/// `label_map` holds -1 background, -2 outline and >= 0 palette index.
/// Returns the remaining fill region count.
fn merge_small_regions(
    label_map: &mut [i32],
    w: usize,
    h: usize,
    palette: &[Rgb],
    min_area: usize,
    protect_details: bool,
) -> (usize, usize) {
    let color_count = palette.len();
    let mut protected = 0usize;
    for _pass in 0..3 {
        let mut changed = false;
        for color in 0..color_count {
            let mask: Vec<bool> = label_map.iter().map(|&v| v == color as i32).collect();
            if !mask.iter().any(|&m| m) {
                continue;
            }
            let (components, areas, _) = label_components(&mask, w, h, true);
            if !areas.iter().any(|&area| area < min_area * 4) {
                continue;
            }
            // Coordinates grouped by component, row-major within each.
            let mut grouped: Vec<Vec<usize>> = vec![Vec::new(); areas.len()];
            for (index, &label) in components.iter().enumerate() {
                if label > 0 {
                    grouped[(label - 1) as usize].push(index);
                }
            }
            for (component, &area) in areas.iter().enumerate() {
                if area >= min_area * 4 {
                    continue;
                }
                let indices = &grouped[component];
                let mut counts = vec![0usize; color_count];
                let mut any = false;
                let mut outline_neighbours = 0usize;
                let mut border_neighbours = 0usize;
                for &index in indices {
                    let (y, x) = (index / w, index % w);
                    for (dy, dx) in [(1isize, 0isize), (-1, 0), (0, 1), (0, -1)] {
                        let ny = y as isize + dy;
                        let nx = x as isize + dx;
                        if ny < 0 || ny >= h as isize || nx < 0 || nx >= w as isize {
                            continue;
                        }
                        let value = label_map[ny as usize * w + nx as usize];
                        if value != color as i32 {
                            border_neighbours += 1;
                            if value == -2 {
                                outline_neighbours += 1;
                            }
                        }
                        if value >= 0 && value != color as i32 {
                            counts[value as usize] += 1;
                            any = true;
                        }
                    }
                }
                {
                    // np.bincount(values).argmax(): first maximum wins.
                    let mut target = 0usize;
                    for (index, &count) in counts.iter().enumerate().skip(1) {
                        if count > counts[target] {
                            target = index;
                        }
                    }
                    // Semantic detail protection: a small island mostly
                    // surrounded by outline, or by one strongly
                    // contrasting fill color, is an eye/dot detail, not
                    // quantization noise. Keep it.
                    // Compactness separates an eye/dot from a thin
                    // shading fragment hugging the outline.
                    let (mut min_x, mut min_y, mut max_x, mut max_y) =
                        (usize::MAX, usize::MAX, 0usize, 0usize);
                    for &index in indices {
                        min_x = min_x.min(index % w);
                        max_x = max_x.max(index % w);
                        min_y = min_y.min(index / w);
                        max_y = max_y.max(index / w);
                    }
                    let bbox_w = max_x - min_x + 1;
                    let bbox_h = max_y - min_y + 1;
                    let compact =
                        bbox_w.min(bbox_h) >= 3 && area as f64 / (bbox_w * bbox_h) as f64 >= 0.45;
                    // Fringe strips along the contour can exceed
                    // min_area (a long antialiased edge quantizes to
                    // one dark strip, panda hand 128-230 px) and then
                    // peek out from under the outline as shards.
                    // A thin, non-compact, dark component whose border
                    // is mostly outline/background is fringe at any
                    // size up to the cap; absorb it into the outline.
                    let fringe_brightness_pre =
                        palette[color].iter().cloned().fold(0.0f64, f64::max);
                    let outline_share_pre = if border_neighbours > 0 {
                        outline_neighbours as f64 / border_neighbours as f64
                    } else {
                        0.0
                    };
                    let fringe_strip = area >= min_area
                        && !compact
                        && fringe_brightness_pre <= 110.0
                        && outline_share_pre >= 0.35;
                    if area >= min_area && !fringe_strip {
                        continue;
                    }
                    if protect_details && area >= 8 && compact && border_neighbours > 0 {
                        let outline_share = outline_neighbours as f64 / border_neighbours as f64;
                        let dominant_share = counts[target] as f64 / border_neighbours as f64;
                        let contrast = dist2(&palette[color], &palette[target]).sqrt();
                        if outline_share >= 0.75
                            || (any && area >= 25 && dominant_share >= 0.6 && contrast >= 60.0)
                        {
                            protected += 1;
                            continue;
                        }
                    }
                    // Antialiased fringe pixels along the outer contour
                    // touch only outline and background, never a fill:
                    // they used to survive as hundreds of tiny dark/grey
                    // components traced as extra blobs outside the
                    // outline (panda arms). Absorb them into the
                    // outline they fringe; isolated specks with no
                    // outline neighbour are background noise.
                    let fringe_brightness = palette[color].iter().cloned().fold(0.0f64, f64::max);
                    let new_label = if fringe_strip {
                        -2
                    } else if any {
                        target as i32
                    } else if outline_neighbours > 0 && fringe_brightness <= 110.0 {
                        -2
                    } else {
                        -1
                    };
                    for &index in indices {
                        label_map[index] = new_label;
                    }
                    changed = true;
                }
            }
        }
        if !changed {
            break;
        }
    }
    let mut regions = 0usize;
    for color in 0..color_count {
        let mask: Vec<bool> = label_map.iter().map(|&v| v == color as i32).collect();
        if mask.iter().any(|&m| m) {
            let (_, areas, _) = label_components(&mask, w, h, false);
            regions += areas.len();
        }
    }
    (regions, protected)
}

/// Split a bimodal outline layer: flat graphics often pair a near-black
/// contour with dark-grey fills (panda ears/arms/eye patches at
/// brightness ~53 vs contour ~0). Both fall under the outline
/// threshold and merge into one layer, erasing pupils and flattening
/// dark fills. When the outline brightness histogram has a wide empty
/// gap with substantial mass on both sides, pixels above the gap are
/// fill, not contour. Continuous shading has no gap and is untouched.
fn split_bimodal_outline(outline: &mut [bool], brightness: &[i32]) -> usize {
    let values: Vec<i32> = outline
        .iter()
        .zip(brightness)
        .filter(|(&is_outline, _)| is_outline)
        .map(|(_, &value)| value)
        .collect();
    if values.len() < 200 {
        return 0;
    }
    let mut histogram = [0usize; 256];
    for &value in &values {
        histogram[value.clamp(0, 255) as usize] += 1;
    }
    let total = values.len() as f64;
    let sparse = (total * 0.001).max(2.0) as usize;
    let (mut best_gap, mut best_split) = (0usize, None);
    let mut run_start = None;
    for (level, &count) in histogram.iter().enumerate().take(76).skip(10) {
        if count <= sparse {
            run_start.get_or_insert(level);
        } else if let Some(start) = run_start.take() {
            let gap = level - start;
            let below: usize = histogram[..start].iter().sum();
            let above: usize = histogram[level..].iter().sum();
            if gap >= 8
                && below as f64 >= total * 0.15
                && above as f64 >= total * 0.15
                && gap > best_gap
            {
                best_gap = gap;
                best_split = Some((start + level) as i32 / 2);
            }
        }
    }
    let Some(split) = best_split else {
        return 0;
    };
    let mut moved = 0usize;
    for (is_outline, &value) in outline.iter_mut().zip(brightness) {
        if *is_outline && value > split {
            *is_outline = false;
            moved += 1;
        }
    }
    usize::from(moved > 0)
}

/// Rescue dark fill islands from the outline layer. An outline component
/// that never touches the background is not contour: it is a dark fill
/// island (a grey eye patch, a dark spot). When it also contains a much
/// darker core (the black pupil inside the patch), the brighter part is
/// fill and only the core stays outline; without this split both merge
/// into one black layer and the eye disappears. Returns rescued count.
fn rescue_dark_islands(
    outline: &mut [bool],
    foreground: &[bool],
    brightness: &[i32],
    w: usize,
    h: usize,
) -> usize {
    let (labels, areas, _) = label_components(outline, w, h, true);
    let mut rescued = 0usize;
    for (component, &area) in areas.iter().enumerate() {
        if area < 40 {
            continue;
        }
        let label = (component + 1) as i32;
        let indices: Vec<usize> = labels
            .iter()
            .enumerate()
            .filter(|(_, &value)| value == label)
            .map(|(index, _)| index)
            .collect();
        let touches_background = indices.iter().any(|&index| {
            let (y, x) = (index / w, index % w);
            [(1isize, 0isize), (-1, 0), (0, 1), (0, -1)]
                .iter()
                .any(|&(dy, dx)| {
                    let ny = y as isize + dy;
                    let nx = x as isize + dx;
                    ny < 0
                        || ny >= h as isize
                        || nx < 0
                        || nx >= w as isize
                        || !foreground[ny as usize * w + nx as usize]
                })
        });
        if touches_background {
            continue;
        }
        let mut values: Vec<f64> = indices.iter().map(|&i| brightness[i] as f64).collect();
        let darkest = values.iter().cloned().fold(f64::MAX, f64::min);
        let median_brightness = median(&mut values);
        if median_brightness - darkest < 25.0 || darkest > 40.0 {
            continue;
        }
        let split = (median_brightness + darkest) / 2.0;
        for &index in &indices {
            if brightness[index] as f64 > split {
                outline[index] = false;
            }
        }
        rescued += 1;
    }
    rescued
}

fn dilate_into(mask: &[bool], allowed: &[bool], w: usize, h: usize, pixels: u32) -> Vec<bool> {
    let mut grown = mask.to_vec();
    for _ in 0..pixels {
        let mut neighbours = grown.clone();
        for y in 0..h {
            for x in 0..w {
                if grown[y * w + x] {
                    if y > 0 {
                        neighbours[(y - 1) * w + x] = true;
                    }
                    if y + 1 < h {
                        neighbours[(y + 1) * w + x] = true;
                    }
                    if x > 0 {
                        neighbours[y * w + x - 1] = true;
                    }
                    if x + 1 < w {
                        neighbours[y * w + x + 1] = true;
                    }
                }
            }
        }
        grown = neighbours
            .iter()
            .zip(allowed)
            .map(|(&n, &a)| n && a)
            .collect();
    }
    grown
}

/// Erode a mask by `pixels` 4-neighbour steps.
fn erode(mask: &[bool], w: usize, h: usize, pixels: u32) -> Vec<bool> {
    let mut shrunk = mask.to_vec();
    for _ in 0..pixels {
        let prev = shrunk.clone();
        for y in 0..h {
            for x in 0..w {
                if prev[y * w + x]
                    && (y == 0
                        || !prev[(y - 1) * w + x]
                        || y + 1 >= h
                        || !prev[(y + 1) * w + x]
                        || x == 0
                        || !prev[y * w + x - 1]
                        || x + 1 >= w
                        || !prev[y * w + x + 1])
                {
                    shrunk[y * w + x] = false;
                }
            }
        }
    }
    shrunk
}

/// Subpixel boundary smoothing: boundary loops follow the pixel grid,
/// so a diagonal or curved edge is a staircase and curve fitting with
/// any tolerance either keeps the steps (jagged) or cuts across them
/// (angular). Averaging each loop point with a Gaussian window along
/// the loop recovers the subpixel edge the antialiased source implies.
/// Sharp turns measured over a wider window are corners and keep most
/// of their position; thin loops (stalks, stripes) are smoothed less
/// so they do not shrink away.
/// Intelligent path representation for Color regions.
///
/// The Mono optimal-path tracer emits line/quadratic/cubic segments.
/// Many flat-graphic boundaries are not free curves at all: an egg, a
/// round head, an eye patch, a balloon are ellipses or elliptical
/// arcs, and approximating them with cubics at a loose deviation is
/// what makes them look angular, while a tight deviation makes them
/// follow the pixel staircase and look frayed. This optimizer treats
/// representation choice as a shortest-path problem over the traced
/// segments (the same idea as the Mono optimal path, one level up):
/// every span of consecutive segments is a candidate for replacement
/// by a single elliptical arc (SVG `A`), a straight line, or the
/// original segments, and dynamic programming picks the combination
/// minimizing encoded size plus a geometric error penalty. Ellipses
/// are fitted geometrically (Gauss-Newton on approximate point-to-
/// ellipse distance, seeded from second moments), in the spirit of
/// Fitzgibbon-Pilu-Fisher ellipse-specific least squares; a whole
/// loop that lies on one ellipse becomes two arcs. Candidates must
/// pass hard gates (RMS/max error, angular sweep, monotonic angle,
/// tangent continuity), so non-oval boundaries keep their curves.
#[derive(Clone, Copy)]
struct Ellipse {
    center: Point,
    a: f64,
    b: f64,
    theta: f64,
    rms: f64,
    max_err: f64,
}

fn ellipse_residual(e: &Ellipse, p: Point) -> f64 {
    let (sin_t, cos_t) = e.theta.sin_cos();
    let dx = p.0 - e.center.0;
    let dy = p.1 - e.center.1;
    let x = cos_t * dx + sin_t * dy;
    let y = -sin_t * dx + cos_t * dy;
    let q = (x / e.a).powi(2) + (y / e.b).powi(2);
    (q.sqrt() - 1.0) * ((e.a * e.a + e.b * e.b) / 2.0).sqrt()
}

fn fit_ellipse(points: &[Point]) -> Option<Ellipse> {
    if points.len() < 8 {
        return None;
    }
    let n = points.len() as f64;
    let centroid = (
        points.iter().map(|p| p.0).sum::<f64>() / n,
        points.iter().map(|p| p.1).sum::<f64>() / n,
    );
    let (mut sxx, mut syy, mut sxy) = (0.0, 0.0, 0.0);
    for p in points {
        let dx = p.0 - centroid.0;
        let dy = p.1 - centroid.1;
        sxx += dx * dx / n;
        syy += dy * dy / n;
        sxy += dx * dy / n;
    }
    let theta0 = 0.5 * (2.0 * sxy).atan2(sxx - syy);
    let (sin_t, cos_t) = theta0.sin_cos();
    let var_a = cos_t * cos_t * sxx + 2.0 * sin_t * cos_t * sxy + sin_t * sin_t * syy;
    let var_b = sin_t * sin_t * sxx - 2.0 * sin_t * cos_t * sxy + cos_t * cos_t * syy;
    // Points on an ellipse boundary: variance along an axis is a^2/2
    // for uniform angle coverage; for an arc this underestimates, and
    // Gauss-Newton below corrects it.
    let mut params = [
        centroid.0,
        centroid.1,
        (2.0 * var_a.max(1.0)).sqrt().ln(),
        (2.0 * var_b.max(1.0)).sqrt().ln(),
        theta0,
    ];
    let make = |params: &[f64; 5]| Ellipse {
        center: (params[0], params[1]),
        a: params[2].exp(),
        b: params[3].exp(),
        theta: params[4],
        rms: 0.0,
        max_err: 0.0,
    };
    let cost = |params: &[f64; 5]| -> f64 {
        let e = make(params);
        points
            .iter()
            .map(|&p| ellipse_residual(&e, p).powi(2))
            .sum()
    };
    let mut current_cost = cost(&params);
    for _ in 0..40 {
        // Numeric Jacobian and Levenberg-damped normal equations.
        let e = make(&params);
        let residuals: Vec<f64> = points.iter().map(|&p| ellipse_residual(&e, p)).collect();
        let mut jacobian = vec![[0.0f64; 5]; points.len()];
        for k in 0..5 {
            let step = if k < 2 { 0.05 } else { 0.001 };
            let mut shifted = params;
            shifted[k] += step;
            let shifted_e = make(&shifted);
            for (row, &p) in jacobian.iter_mut().zip(points) {
                row[k] = (ellipse_residual(&shifted_e, p) - ellipse_residual(&e, p)) / step;
            }
        }
        let mut normal = [[0.0f64; 5]; 5];
        let mut rhs = [0.0f64; 5];
        for (row, &r) in jacobian.iter().zip(&residuals) {
            for i in 0..5 {
                rhs[i] -= row[i] * r;
                for j in 0..5 {
                    normal[i][j] += row[i] * row[j];
                }
            }
        }
        for (i, row) in normal.iter_mut().enumerate() {
            row[i] += 1e-6 * row[i].abs() + 1e-9;
        }
        // Gaussian elimination with partial pivoting.
        let mut aug = [[0.0f64; 6]; 5];
        for i in 0..5 {
            aug[i][..5].copy_from_slice(&normal[i]);
            aug[i][5] = rhs[i];
        }
        let mut singular = false;
        for col in 0..5 {
            let pivot = (col..5)
                .max_by(|&a, &b| {
                    aug[a][col]
                        .abs()
                        .partial_cmp(&aug[b][col].abs())
                        .expect("finite")
                })
                .expect("row exists");
            if aug[pivot][col].abs() < 1e-12 {
                singular = true;
                break;
            }
            aug.swap(col, pivot);
            for row in 0..5 {
                if row != col {
                    let factor = aug[row][col] / aug[col][col];
                    for k in col..6 {
                        aug[row][k] -= factor * aug[col][k];
                    }
                }
            }
        }
        if singular {
            break;
        }
        let mut next = params;
        for i in 0..5 {
            next[i] += (aug[i][5] / aug[i][i]).clamp(-20.0, 20.0);
        }
        let next_cost = cost(&next);
        if next_cost < current_cost {
            let improvement = current_cost - next_cost;
            params = next;
            current_cost = next_cost;
            if improvement < 1e-9 {
                break;
            }
        } else {
            break;
        }
    }
    let mut e = make(&params);
    if !(3.0..=700.0).contains(&e.a) || !(3.0..=700.0).contains(&e.b) {
        return None;
    }
    if e.a.max(e.b) / e.a.min(e.b) > 4.5 {
        return None;
    }
    let errors: Vec<f64> = points
        .iter()
        .map(|&p| ellipse_residual(&e, p).abs())
        .collect();
    e.rms = (errors.iter().map(|v| v * v).sum::<f64>() / n).sqrt();
    e.max_err = errors.iter().cloned().fold(0.0, f64::max);
    Some(e)
}

fn ellipse_angle(e: &Ellipse, p: Point) -> f64 {
    let (sin_t, cos_t) = e.theta.sin_cos();
    let dx = p.0 - e.center.0;
    let dy = p.1 - e.center.1;
    let x = cos_t * dx + sin_t * dy;
    let y = -sin_t * dx + cos_t * dy;
    (y / e.b).atan2(x / e.a)
}

fn ellipse_point(e: &Ellipse, angle: f64) -> Point {
    crate::arc_point(e.center, e.a, e.b, e.theta.to_degrees(), angle)
}

/// Arc candidate for one span of sampled points, or `None` when the
/// span does not lie on a single ellipse cleanly enough.
fn arc_candidate(
    points: &[Point],
    clockwise: bool,
    vertex_start: Point,
    vertex_end: Point,
) -> Option<(crate::Segment, f64)> {
    let start = vertex_start;
    let end = vertex_end;
    let chord = (end.0 - start.0).hypot(end.1 - start.1);
    if chord < 16.0 {
        return None;
    }
    let e = fit_ellipse(points)?;
    if e.rms > 0.55 || e.max_err > 1.3 {
        return None;
    }
    // The SVG arc endpoints are the segment vertices; if they lie far
    // from the fitted ellipse the renderer rescales the radii and the
    // arc bulges away from the boundary.
    if ellipse_residual(&e, start).abs() > 0.8 || ellipse_residual(&e, end).abs() > 0.8 {
        return None;
    }
    // Angular travel along the span must be monotonic in the loop
    // direction and cover a meaningful sweep: this rejects spans that
    // merely touch an ellipse at two places.
    let sign = if clockwise { 1.0 } else { -1.0 };
    let mut travel = 0.0;
    let mut previous = ellipse_angle(&e, points[0]);
    for &p in &points[1..] {
        let angle = ellipse_angle(&e, p);
        let mut delta = (angle - previous) * sign;
        while delta < -std::f64::consts::PI {
            delta += 2.0 * std::f64::consts::PI;
        }
        while delta > std::f64::consts::PI {
            delta -= 2.0 * std::f64::consts::PI;
        }
        if delta < -0.12 {
            return None;
        }
        travel += delta.max(0.0);
        previous = angle;
    }
    if !(0.35..=3.9).contains(&travel) {
        return None;
    }
    // Tangent continuity with the original span ends.
    let tangent = |angle: f64| {
        let p0 = ellipse_point(&e, angle);
        let p1 = ellipse_point(&e, angle + sign * 0.02);
        (p1.0 - p0.0, p1.1 - p0.1)
    };
    let angle_between = |u: Point, v: Point| {
        let dot = u.0 * v.0 + u.1 * v.1;
        let len = (u.0 * u.0 + u.1 * u.1).sqrt() * (v.0 * v.0 + v.1 * v.1).sqrt();
        if len == 0.0 {
            return 0.0;
        }
        (dot / len).clamp(-1.0, 1.0).acos().to_degrees()
    };
    let start_tangent = tangent(ellipse_angle(&e, start));
    let end_tangent = tangent(ellipse_angle(&e, end));
    let orig_start = (points[1].0 - points[0].0, points[1].1 - points[0].1);
    let orig_end = (
        points[points.len() - 1].0 - points[points.len() - 2].0,
        points[points.len() - 1].1 - points[points.len() - 2].1,
    );
    let jump = angle_between(start_tangent, orig_start).max(angle_between(end_tangent, orig_end));
    if jump > 70.0 {
        return None;
    }
    let segment = crate::Segment::Arc {
        rx: e.a,
        ry: e.b,
        rotation_deg: e.theta.to_degrees(),
        large_arc: travel > std::f64::consts::PI,
        sweep: clockwise,
        end,
    };
    // Visual cost, as in line_candidate: error and tangent jumps
    // outweigh encoded size.
    let cost = 26.0 + 280.0 * e.rms + 40.0 * e.max_err + (jump - 20.0).max(0.0) * 1.6;
    Some((segment, cost))
}

fn line_candidate(points: &[Point]) -> Option<(crate::Segment, f64)> {
    let start = *points.first()?;
    let end = *points.last()?;
    let length = (end.0 - start.0).hypot(end.1 - start.1);
    if length < 16.0 {
        return None;
    }
    // Total-least-squares line through all span points: the chord
    // endpoints may sit off the true straight edge by a pixel of
    // staircase, which a chord-error test punishes even for a
    // perfectly straight boundary.
    let n = points.len() as f64;
    let centroid = (
        points.iter().map(|p| p.0).sum::<f64>() / n,
        points.iter().map(|p| p.1).sum::<f64>() / n,
    );
    let (mut sxx, mut syy, mut sxy) = (0.0, 0.0, 0.0);
    for p in points {
        let dx = p.0 - centroid.0;
        let dy = p.1 - centroid.1;
        sxx += dx * dx;
        syy += dy * dy;
        sxy += dx * dy;
    }
    let theta = 0.5 * (2.0 * sxy).atan2(sxx - syy);
    let line_dir = (theta.cos(), theta.sin());
    let mut max_err = 0.0f64;
    let mut sum_sq = 0.0;
    for &p in points {
        let err = ((p.0 - centroid.0) * line_dir.1 - (p.1 - centroid.1) * line_dir.0).abs();
        max_err = max_err.max(err);
        sum_sq += err * err;
    }
    let rms = (sum_sq / points.len() as f64).sqrt();
    // Long near-axis runs (penguin foot bottom, lighthouse band
    // edges) are straight in the source but their traced boundary
    // wobbles by a pixel or two from antialiased fringe absorption;
    // a stricter gate leaves that wobble as a visible arc/step.
    let axis_aligned = line_dir.0.abs() > 0.998 || line_dir.1.abs() > 0.998;
    let (rms_gate, max_gate) = if axis_aligned && length >= 40.0 {
        (0.2, 0.5)
    } else {
        (0.18, 0.5)
    };
    if rms > rms_gate || max_err > max_gate {
        return None;
    }
    // Visual cost: geometric error is what the eye sees, so it
    // outweighs encoded size in the DP choice (quality outranks
    // file size; measured 2026-12-29 on the 59 color fixtures).
    let cost = if axis_aligned && length >= 40.0 {
        10.0 + 30.0 * rms + 5.0 * max_err
    } else {
        10.0 + 150.0 * rms + 25.0 * max_err
    };
    Some((crate::Segment::Line(end), cost))
}

fn sample_one_segment(start: Point, segment: crate::Segment) -> Vec<Point> {
    let mut points = vec![start];
    match segment {
        crate::Segment::Line(end) => points.push(end),
        crate::Segment::Quad(control, end) => {
            for step in 1..=10 {
                let t = step as f64 / 10.0;
                let mt = 1.0 - t;
                points.push((
                    mt * mt * start.0 + 2.0 * mt * t * control.0 + t * t * end.0,
                    mt * mt * start.1 + 2.0 * mt * t * control.1 + t * t * end.1,
                ));
            }
        }
        crate::Segment::Cubic(c1, c2, end) => {
            for step in 1..=10 {
                let t = step as f64 / 10.0;
                let mt = 1.0 - t;
                points.push((
                    mt.powi(3) * start.0
                        + 3.0 * mt * mt * t * c1.0
                        + 3.0 * mt * t * t * c2.0
                        + t.powi(3) * end.0,
                    mt.powi(3) * start.1
                        + 3.0 * mt * mt * t * c1.1
                        + 3.0 * mt * t * t * c2.1
                        + t.powi(3) * end.1,
                ));
            }
        }
        crate::Segment::Arc { end, .. } => points.push(end),
    }
    points
}

/// Loop area over convex-hull area: near 1 for oval blobs, lower for
/// pointed or concave shapes that must not become ellipses.
fn convexity(points: &[Point]) -> f64 {
    let mut pts: Vec<Point> = points.to_vec();
    pts.sort_by(|a, b| {
        a.0.partial_cmp(&b.0)
            .expect("finite")
            .then(a.1.partial_cmp(&b.1).expect("finite"))
    });
    pts.dedup();
    if pts.len() < 3 {
        return 0.0;
    }
    let cross =
        |o: Point, a: Point, b: Point| (a.0 - o.0) * (b.1 - o.1) - (a.1 - o.1) * (b.0 - o.0);
    let mut hull: Vec<Point> = Vec::new();
    for &p in pts.iter().chain(pts.iter().rev()) {
        while hull.len() >= 2 && cross(hull[hull.len() - 2], hull[hull.len() - 1], p) <= 0.0 {
            hull.pop();
        }
        hull.push(p);
    }
    hull.pop();
    let hull_area = (0..hull.len())
        .map(|i| {
            let next = hull[(i + 1) % hull.len()];
            hull[i].0 * next.1 - next.0 * hull[i].1
        })
        .sum::<f64>()
        .abs()
        / 2.0;
    let loop_area = (0..points.len())
        .map(|i| {
            let next = points[(i + 1) % points.len()];
            points[i].0 * next.1 - next.0 * points[i].1
        })
        .sum::<f64>()
        .abs()
        / 2.0;
    if hull_area <= 0.0 {
        0.0
    } else {
        loop_area / hull_area
    }
}

/// Choose the cheapest faithful representation of one traced loop:
/// original segments, elliptical arcs, straight lines, or a whole
/// ellipse, by dynamic programming over segment spans.
fn primitive_optimize(start: Point, segments: &[crate::Segment]) -> (Point, Vec<crate::Segment>) {
    if segments.len() < 3 {
        return (start, segments.to_vec());
    }
    // Sampled points per segment and loop orientation.
    let mut sampled: Vec<Vec<Point>> = Vec::with_capacity(segments.len());
    let mut current = start;
    for &segment in segments {
        sampled.push(sample_one_segment(current, segment));
        current = segment.end();
    }
    let all_points: Vec<Point> = sampled.iter().flat_map(|s| s.iter().cloned()).collect();
    let signed_area: f64 = (0..all_points.len())
        .map(|i| {
            let next = all_points[(i + 1) % all_points.len()];
            all_points[i].0 * next.1 - next.0 * all_points[i].1
        })
        .sum();
    let clockwise = signed_area > 0.0;

    // Whole-loop ellipse: egg, yolk, eye patch, round head island.
    if let Some(e) = fit_ellipse(&all_points) {
        let loop_area = signed_area.abs() / 2.0;
        let ellipse_area = std::f64::consts::PI * e.a * e.b;
        if e.rms <= 0.9
            && e.max_err <= 1.8
            && e.a.min(e.b) >= 6.0
            && (0.88..=1.12).contains(&(loop_area / ellipse_area))
            && convexity(&all_points) >= 0.92
        {
            let sign = if clockwise { 1.0 } else { -1.0 };
            let start_angle = ellipse_angle(&e, start);
            let new_start = ellipse_point(&e, start_angle);
            let mid = ellipse_point(&e, start_angle + sign * std::f64::consts::PI);
            let arc = |end: Point| crate::Segment::Arc {
                rx: e.a,
                ry: e.b,
                rotation_deg: e.theta.to_degrees(),
                large_arc: false,
                sweep: clockwise,
                end,
            };
            return (new_start, vec![arc(mid), arc(new_start)]);
        }
    }

    let n = segments.len();
    let segment_cost = |segment: crate::Segment| match segment {
        crate::Segment::Line(_) => 10.0,
        crate::Segment::Quad(..) => 20.0,
        crate::Segment::Cubic(..) => 30.0,
        crate::Segment::Arc { .. } => 26.0,
    };
    let mut all_vertices = vec![start];
    for segment in segments {
        all_vertices.push(segment.end());
    }
    let vertices_of = |i: usize| all_vertices[i];
    // dp[i] = cheapest cost for segments[i..]; choice[i] = (next, replacement).
    let mut dp = vec![f64::INFINITY; n + 1];
    let mut choice: Vec<Option<(usize, Option<crate::Segment>)>> = vec![None; n];
    dp[n] = 0.0;
    for i in (0..n).rev() {
        // Keep the original segment.
        let mut best = segment_cost(segments[i]) + dp[i + 1];
        let mut best_choice = (i + 1, None);
        // Primitive spans.
        let max_span = (n - i).min(24);
        let mut span_points: Vec<Point> = Vec::new();
        for span in 1..=max_span {
            let seg_points = &sampled[i + span - 1];
            if span == 1 {
                span_points.extend_from_slice(seg_points);
            } else {
                span_points.extend_from_slice(&seg_points[1..]);
            }
            if span_points.len() < 6 {
                continue;
            }
            // Corner protection: a replacement span must not swallow
            // a sharp interior vertex, or the arc/line fit rounds
            // the corner away.
            if span >= 2 {
                let mut sharp = false;
                for v in i + 1..i + span {
                    let a = vertices_of(v - 1);
                    let b = vertices_of(v);
                    let c = vertices_of(v + 1);
                    let v1 = (b.0 - a.0, b.1 - a.1);
                    let v2 = (c.0 - b.0, c.1 - b.1);
                    let len =
                        (v1.0 * v1.0 + v1.1 * v1.1).sqrt() * (v2.0 * v2.0 + v2.1 * v2.1).sqrt();
                    if len > 0.0 && (v1.0 * v2.0 + v1.1 * v2.1) / len < 0.5 {
                        sharp = true;
                        break;
                    }
                }
                if sharp {
                    continue;
                }
            }
            for candidate in [
                if span >= 2 {
                    arc_candidate(
                        &span_points,
                        clockwise,
                        vertices_of(i),
                        vertices_of(i + span),
                    )
                } else {
                    None
                },
                if span >= 2 {
                    line_candidate(&span_points)
                } else {
                    None
                },
            ]
            .into_iter()
            .flatten()
            {
                let total = candidate.1 + dp[i + span];
                if total < best {
                    best = total;
                    best_choice = (i + span, Some(candidate.0));
                }
            }
        }
        dp[i] = best;
        choice[i] = Some(best_choice);
    }
    let mut result = Vec::new();
    let mut i = 0;
    while i < n {
        let (next, replacement) = choice[i].expect("dp filled");
        match replacement {
            Some(segment) => result.push(segment),
            None => result.push(segments[i]),
        }
        i = next;
    }
    (start, result)
}

/// Morphological closing (3x3 dilate, then erode): fills one-pixel
/// notches in a mask boundary — the frayed fringe quantization noise
/// leaves along the outline — without moving the boundary overall or
/// breaking thin strokes the way opening would.
fn close_mask(mask: &[bool], w: usize, h: usize) -> Vec<bool> {
    let mut dilated = vec![false; w * h];
    for y in 0..h {
        for x in 0..w {
            if mask[y * w + x] {
                for dy in -1isize..=1 {
                    for dx in -1isize..=1 {
                        let ny = y as isize + dy;
                        let nx = x as isize + dx;
                        if ny >= 0 && ny < h as isize && nx >= 0 && nx < w as isize {
                            dilated[ny as usize * w + nx as usize] = true;
                        }
                    }
                }
            }
        }
    }
    let mut closed = vec![false; w * h];
    for y in 0..h {
        for x in 0..w {
            let mut all = true;
            for dy in -1isize..=1 {
                for dx in -1isize..=1 {
                    let ny = y as isize + dy;
                    let nx = x as isize + dx;
                    if ny < 0
                        || ny >= h as isize
                        || nx < 0
                        || nx >= w as isize
                        || !dilated[ny as usize * w + nx as usize]
                    {
                        all = false;
                    }
                }
            }
            closed[y * w + x] = all;
        }
    }
    closed
}

/// 3x3 majority filter: a pixel joins the mask when at least five of
/// its nine neighbours are in it. Removes one-pixel protrusions and
/// notches along antialiased boundaries (the frayed outline fringe)
/// while strokes three or more pixels wide survive.
fn majority_mask(mask: &[bool], w: usize, h: usize) -> Vec<bool> {
    let mut out = vec![false; w * h];
    for y in 0..h {
        for x in 0..w {
            let mut count = 0usize;
            for dy in -1isize..=1 {
                for dx in -1isize..=1 {
                    let ny = y as isize + dy;
                    let nx = x as isize + dx;
                    if ny >= 0
                        && ny < h as isize
                        && nx >= 0
                        && nx < w as isize
                        && mask[ny as usize * w + nx as usize]
                    {
                        count += 1;
                    }
                }
            }
            out[y * w + x] = count >= 5;
        }
    }
    out
}

/// How one mask is traced: cleanup, loop smoothing strength, and
/// whether majority+closing morphology runs first (fills yes; the
/// outline gets the majority filter alone — closing bridges narrow
/// gaps and thins the contour, majority only removes the one-pixel
/// protrusions absorbed fringe leaves on the outline mask).
struct TraceOptions<'a> {
    mono_config: &'a MonoConfig,
    cleanup_area: u32,
    morphology: bool,
    majority: bool,
    snap_axis: bool,
}

/// Snap long near-axis boundary runs flat. A flat foot bottom or a
/// lighthouse band edge is straight in the source, but antialiased
/// fringe absorption makes the traced boundary wobble by a pixel or
/// two, which reads as a strange arc at zoom (penguin feet). A run
/// of at least 44 units whose cross-axis range stays within 0.5
/// units while travelling monotonically is straightened to its
/// median cross-axis coordinate; genuinely curved boundaries exceed
/// the range quickly and are untouched.
fn snap_axis_runs(pts: &mut [Point]) {
    let n = pts.len();
    if n < 40 {
        return;
    }
    for axis in 0..2 {
        let coord = |p: Point| if axis == 0 { p.1 } else { p.0 };
        let travel = |p: Point| if axis == 0 { p.0 } else { p.1 };
        let mut snapped = vec![false; n];
        let mut i = 0usize;
        while i < n {
            if snapped[i] {
                i += 1;
                continue;
            }
            // Grow a run from i while the cross-axis range and
            // monotonic travel hold.
            let mut lo = coord(pts[i]);
            let mut hi = lo;
            let mut dir = 0.0f64;
            let mut j = i;
            while j + 1 < i + n {
                let next = pts[(j + 1) % n];
                let step = travel(next) - travel(pts[j % n]);
                if step.abs() > 0.01 {
                    if dir == 0.0 {
                        dir = step.signum();
                    } else if step.signum() != dir {
                        break;
                    }
                }
                let c = coord(next);
                if hi.max(c) - lo.min(c) > 0.5 {
                    break;
                }
                lo = lo.min(c);
                hi = hi.max(c);
                j += 1;
            }
            let span = (travel(pts[j % n]) - travel(pts[i])).abs();
            if j > i && span >= 44.0 {
                let mut values: Vec<f64> = (i..=j).map(|k| coord(pts[k % n])).collect();
                let mid = median(&mut values);
                for k in i..=j {
                    let p = &mut pts[k % n];
                    if axis == 0 {
                        p.1 = mid;
                    } else {
                        p.0 = mid;
                    }
                    snapped[k % n] = true;
                }
                i = j + 1;
            } else {
                i += 1;
            }
        }
    }
}

/// Trace one binary mask with the Macumba Mono core. Returns (path data,
/// segment count, sampled polygons for render-back).
fn trace_mask(
    mask: &[bool],
    w: usize,
    h: usize,
    transform: &dyn Fn(f64, f64) -> Point,
    options: &TraceOptions<'_>,
) -> (String, usize, Vec<Vec<Point>>) {
    // Crop to the mask bounding box (plus margin for the morphology)
    // so per-component tracing does not scan the whole canvas for
    // every small region.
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
    if max_x == 0 {
        return (String::new(), 0, Vec::new());
    }
    let margin = 3usize;
    let x0 = min_x.saturating_sub(margin);
    let y0 = min_y.saturating_sub(margin);
    let x1 = (max_x + margin).min(w);
    let y1 = (max_y + margin).min(h);
    if x0 > 0 || y0 > 0 || x1 < w || y1 < h {
        let cropped: Vec<bool> = (y0..y1)
            .flat_map(|y| (x0..x1).map(move |x| mask[y * w + x]))
            .collect();
        let offset_transform = |x: f64, y: f64| transform(x + x0 as f64, y + y0 as f64);
        return trace_mask_inner(&cropped, x1 - x0, y1 - y0, &offset_transform, options);
    }
    trace_mask_inner(mask, w, h, transform, options)
}

fn trace_mask_inner(
    mask: &[bool],
    w: usize,
    h: usize,
    transform: &dyn Fn(f64, f64) -> Point,
    options: &TraceOptions<'_>,
) -> (String, usize, Vec<Vec<Point>>) {
    let mono_config = options.mono_config;
    let cleanup_area = options.cleanup_area;
    let cleaned;
    let closed;
    let mask = if cleanup_area > 0 {
        cleaned = clean_mask(mask, w, h, cleanup_area, (cleanup_area / 2).max(4), true).0;
        if options.morphology {
            closed = close_mask(&majority_mask(&cleaned, w, h), w, h);
            &closed
        } else if options.majority {
            closed = majority_mask(&cleaned, w, h);
            &closed
        } else {
            &cleaned
        }
    } else {
        mask
    };
    if !mask.iter().any(|&m| m) {
        return (String::new(), 0, Vec::new());
    }
    let mut parts = String::new();
    let mut polygons = Vec::new();
    let mut segments_total = 0usize;
    for loop_pts in boundary_loops(mask, w, h) {
        if loop_pts.len() < 4 {
            continue;
        }
        let mut scaled: Vec<Point> = loop_pts.iter().map(|&(x, y)| transform(x, y)).collect();
        if options.snap_axis {
            snap_axis_runs(&mut scaled);
        }
        let area = (0..scaled.len())
            .map(|i| {
                let next = scaled[(i + 1) % scaled.len()];
                scaled[i].0 * next.1 - next.0 * scaled[i].1
            })
            .sum::<f64>()
            .abs()
            / 2.0;
        if area < 2.0 {
            continue;
        }
        // VTracer stacked model: each layer's closed outline is
        // fitted as one loop (simplify, corners, subdivision,
        // splice splines), never pinned at mosaic junctions.
        let (start, segments) = fit_chain_vtracer(&scaled, true);
        let (start, segments) = primitive_optimize(start, &segments);
        if mono_config.compact_path {
            let (q_start, q_segments) =
                quantize_segments(start, &segments, mono_config.compact_precision);
            parts.push_str(&compact_path_data(
                q_start,
                &q_segments,
                mono_config.compact_precision,
            ));
            polygons.push(sample_segments(q_start, &q_segments));
        } else {
            parts.push_str(&segments_path_data(start, &segments));
            polygons.push(sample_segments(start, &segments));
        }
        segments_total += segments.len();
    }
    (parts, segments_total, polygons)
}

fn hex(color: &Rgb) -> String {
    // Python round(): ties to even.
    let values: Vec<i64> = color
        .iter()
        .map(|&channel| (channel.round_ties_even() as i64).clamp(0, 255))
        .collect();
    format!("#{:02x}{:02x}{:02x}", values[0], values[1], values[2])
}

fn median(values: &mut [f64]) -> f64 {
    values.sort_by(|a, b| a.partial_cmp(b).expect("finite"));
    let mid = values.len() / 2;
    if values.len() % 2 == 1 {
        values[mid]
    } else {
        (values[mid - 1] + values[mid]) / 2.0
    }
}

/// Pillow-compatible-enough Lanczos3 resize of an RGBA crop, used only
/// for the render-back reference metrics (IoU / color MAE).
fn lanczos_resize(
    src: &[[f64; 4]],
    src_w: usize,
    src_h: usize,
    dst_w: usize,
    dst_h: usize,
) -> Vec<[f64; 4]> {
    fn coefficients(src_len: usize, dst_len: usize) -> Vec<(usize, Vec<f64>)> {
        let scale = src_len as f64 / dst_len as f64;
        let filter_scale = scale.max(1.0);
        let support = 3.0 * filter_scale;
        (0..dst_len)
            .map(|x| {
                let center = (x as f64 + 0.5) * scale;
                let start = ((center - support).floor() as isize).max(0) as usize;
                let end = ((center + support).ceil() as isize).min(src_len as isize) as usize;
                let mut weights: Vec<f64> = (start..end)
                    .map(|i| {
                        let t = (i as f64 + 0.5 - center) / filter_scale;
                        if t.abs() >= 3.0 {
                            0.0
                        } else if t == 0.0 {
                            1.0
                        } else {
                            let pi_t = std::f64::consts::PI * t;
                            (pi_t.sin() / pi_t) * ((pi_t / 3.0).sin() / (pi_t / 3.0))
                        }
                    })
                    .collect();
                let total: f64 = weights.iter().sum();
                if total != 0.0 {
                    for weight in &mut weights {
                        *weight /= total;
                    }
                }
                (start, weights)
            })
            .collect()
    }
    let x_coeffs = coefficients(src_w, dst_w);
    let mut rows = vec![[0.0; 4]; dst_w * src_h];
    for y in 0..src_h {
        for (x, (start, weights)) in x_coeffs.iter().enumerate() {
            let mut acc = [0.0; 4];
            for (offset, &weight) in weights.iter().enumerate() {
                let px = src[y * src_w + start + offset];
                for c in 0..4 {
                    acc[c] += px[c] * weight;
                }
            }
            rows[y * dst_w + x] = acc;
        }
    }
    let y_coeffs = coefficients(src_h, dst_h);
    let mut out = vec![[0.0; 4]; dst_w * dst_h];
    for (y, (start, weights)) in y_coeffs.iter().enumerate() {
        for x in 0..dst_w {
            let mut acc = [0.0; 4];
            for (offset, &weight) in weights.iter().enumerate() {
                let px = rows[(start + offset) * dst_w + x];
                for c in 0..4 {
                    acc[c] += px[c] * weight;
                }
            }
            out[y * dst_w + x] = acc;
        }
    }
    out
}

/// Convert a flat color raster (transparent or white background) to SVG.
/// Faithful Rust port of the Python Macumba Color v0.1.0 prototype.
pub fn convert_color(image: &Image<'_>, config: &ColorConfig) -> Result<Output, Error> {
    crate::validate(image)?;
    if config.canvas_size == 0 {
        return Err(Error::InvalidConfig("canvas_size must be positive"));
    }
    if !(0.0..0.5).contains(&config.padding_ratio) {
        return Err(Error::InvalidConfig("padding_ratio must be in [0, 0.5)"));
    }
    if config.max_colors < 1 {
        return Err(Error::InvalidConfig("max_colors must be at least 1"));
    }
    let (w, h) = (image.width as usize, image.height as usize);
    let rgb_at = |index: usize| -> [u8; 3] {
        let i = index * 4;
        [image.rgba[i], image.rgba[i + 1], image.rgba[i + 2]]
    };
    let foreground = foreground(image, w, h);
    if !foreground.iter().any(|&f| f) {
        return Err(Error::EmptyForeground);
    }
    let foreground_count = foreground.iter().filter(|&&f| f).count();

    let mut outline: Vec<bool> = (0..w * h)
        .map(|index| {
            if !config.outline_detection || !foreground[index] {
                return false;
            }
            let px = rgb_at(index);
            let brightest = *px.iter().max().expect("three channels") as i32;
            let saturation = brightest - *px.iter().min().expect("three channels") as i32;
            // Relative saturation too: a dark saturated fill (the
            // ramen scallion's dark green at brightness ~55,
            // saturation ~45) is not contour, while antialiased
            // blends of the near-black outline with a fill are
            // fringe, not outline either. An absolute saturation
            // cap alone classified both as outline and the mosaic
            // traced them as black speckles inside the green.
            brightest <= config.outline_threshold
                && saturation <= config.outline_max_saturation
                && (saturation as f64) <= 18.0 + 0.35 * brightest as f64
        })
        .collect();
    // A mostly-dark graphic has no separate contour layer to extract.
    if outline.iter().filter(|&&o| o).count() as f64 > 0.65 * foreground_count as f64 {
        outline = vec![false; w * h];
    }
    let mut protected_details = 0usize;
    if config.semantic_detail_protection && config.outline_detection {
        let brightness: Vec<i32> = (0..w * h)
            .map(|index| *rgb_at(index).iter().max().expect("three channels") as i32)
            .collect();
        protected_details += split_bimodal_outline(&mut outline, &brightness);
        protected_details += rescue_dark_islands(&mut outline, &foreground, &brightness, w, h);
    }
    let fill: Vec<bool> = foreground
        .iter()
        .zip(&outline)
        .map(|(&f, &o)| f && !o)
        .collect();

    let fill_pixels: Vec<[u8; 3]> = (0..w * h)
        .filter(|&index| fill[index])
        .map(rgb_at)
        .collect();
    let mut palette = quantize_palette(
        &fill_pixels,
        config.max_colors as usize,
        config.merge_color_distance,
    );
    let mut label_map = vec![-1i32; w * h];
    for (index, &is_outline) in outline.iter().enumerate() {
        if is_outline {
            label_map[index] = -2;
        }
    }
    if !palette.is_empty() && !fill_pixels.is_empty() {
        let mut assignment = assign_colors(&fill_pixels, &palette);
        // Refine palette entries to the mean of the actual pixels they
        // own (histogram bin centers are offset by up to 4 per channel),
        // then reassign once against the refined palette.
        for _ in 0..2 {
            for (index, slot) in palette.iter_mut().enumerate() {
                let mut sums = [0.0; 3];
                let mut total = 0.0;
                for (pixel, &member) in fill_pixels.iter().zip(&assignment) {
                    if member == index as i32 {
                        total += 1.0;
                        for c in 0..3 {
                            sums[c] += pixel[c] as f64;
                        }
                    }
                }
                if total > 0.0 {
                    *slot = [sums[0] / total, sums[1] / total, sums[2] / total];
                }
            }
            assignment = assign_colors(&fill_pixels, &palette);
        }
        let mut cursor = assignment.iter();
        for (index, &is_fill) in fill.iter().enumerate() {
            if is_fill {
                label_map[index] = *cursor.next().expect("one label per fill pixel");
            }
        }
    }
    {
        // Majority filter: quantization noise speckles single pixels of
        // a neighbouring color along region boundaries; a pixel whose
        // 3x3 neighbourhood is at least 6/9 one other fill color joins
        // it, which smooths boundaries before tracing. Outline and
        // background pixels are never touched.
        let src = label_map.clone();
        for y in 1..h - 1 {
            for x in 1..w - 1 {
                let index = y * w + x;
                if src[index] < 0 {
                    continue;
                }
                let mut counts: Vec<(i32, usize)> = Vec::new();
                for dy in -1isize..=1 {
                    for dx in -1isize..=1 {
                        let v = src[(y as isize + dy) as usize * w + (x as isize + dx) as usize];
                        if v >= 0 {
                            if let Some(entry) = counts.iter_mut().find(|e| e.0 == v) {
                                entry.1 += 1;
                            } else {
                                counts.push((v, 1));
                            }
                        }
                    }
                }
                counts.sort_by_key(|e| std::cmp::Reverse(e.1));
                if counts[0].1 >= 6 && counts[0].0 != src[index] {
                    label_map[index] = counts[0].0;
                }
            }
        }
    }
    let (region_count, protected_regions) = merge_small_regions(
        &mut label_map,
        w,
        h,
        &palette,
        config.min_region_area as usize,
        config.semantic_detail_protection,
    );
    protected_details += protected_regions;
    let outline_base: Vec<bool> = label_map.iter().map(|&v| v == -2).collect();
    // The classified outline is only the darkest core; antialiased edge
    // pixels land in neighbouring fills and peek out as a frayed fringe
    // (panda arms). Grow the outline one pixel into foreground fills so
    // it covers that fringe and keeps its visual width.
    let dark_fill: Vec<bool> = (0..w * h)
        .map(|index| {
            foreground[index]
                && (outline_base[index]
                    || *rgb_at(index).iter().max().expect("three channels") <= 110)
        })
        .collect();
    let outline = dilate_into(&outline_base, &dark_fill, w, h, 1);
    let outline_count = outline.iter().filter(|&&o| o).count();

    let (mut min_x, mut min_y, mut max_x, mut max_y) = (w, h, 0usize, 0usize);
    for y in 0..h {
        for x in 0..w {
            if foreground[y * w + x] {
                min_x = min_x.min(x);
                min_y = min_y.min(y);
                max_x = max_x.max(x + 1);
                max_y = max_y.max(y + 1);
            }
        }
    }
    let source_width = (max_x - min_x) as f64;
    let source_height = (max_y - min_y) as f64;
    let (origin_x, origin_y, scale, offset_x, offset_y) = crate::framing(
        config.preserve_framing,
        config.canvas_size,
        config.padding_ratio,
        w,
        h,
        (min_x, min_y, max_x, max_y),
    );
    let transform = |x: f64, y: f64| -> Point {
        (
            (x - origin_x) * scale + offset_x,
            (y - origin_y) * scale + offset_y,
        )
    };
    let mut mono_config = config.mono.clone();
    mono_config.canvas_size = config.canvas_size;

    let (layers, segment_count, used_colors, outline_color, path_elements) = if config
        .shared_boundaries
    {
        // Shared-boundary mosaic: the dilated outline becomes part
        // of the partition, every boundary chain is fitted once
        // and reused by both neighbours. No tuck, no clip, no
        // independent per-region wobble.
        let mut mosaic_label = label_map.clone();
        for (index, &is_outline) in outline.iter().enumerate() {
            if is_outline {
                mosaic_label[index] = -2;
            }
        }
        // Mode filter over the whole partition (VTracer-style cluster
        // cleanup): antialiased fringe classification leaves 1-2 px
        // teeth on silhouette boundaries that no curve fit can hide.
        {
            let src = mosaic_label.clone();
            for y in 1..h - 1 {
                for x in 1..w - 1 {
                    let index = y * w + x;
                    let mut counts: Vec<(i32, usize)> = Vec::new();
                    for dy in -1isize..=1 {
                        for dx in -1isize..=1 {
                            let v =
                                src[(y as isize + dy) as usize * w + (x as isize + dx) as usize];
                            if let Some(entry) = counts.iter_mut().find(|e| e.0 == v) {
                                entry.1 += 1;
                            } else {
                                counts.push((v, 1));
                            }
                        }
                    }
                    counts.sort_by_key(|e| std::cmp::Reverse(e.1));
                    if counts[0].1 >= 6 {
                        mosaic_label[index] = counts[0].0;
                    }
                }
            }
        }
        {
            // Drop tiny outline islands (classification speckles
            // inside a fill) into their dominant neighbour, the
            // mosaic equivalent of the layered pipeline's
            // cleanup_area component removal.
            let mask: Vec<bool> = mosaic_label.iter().map(|&v| v == -2).collect();
            let (labels, areas, _) = label_components(&mask, w, h, true);
            for (component, &area) in areas.iter().enumerate() {
                if area >= config.cleanup_area as usize {
                    continue;
                }
                let label = (component + 1) as i32;
                let indices: Vec<usize> = labels
                    .iter()
                    .enumerate()
                    .filter(|(_, &value)| value == label)
                    .map(|(index, _)| index)
                    .collect();
                let mut counts: Vec<(i32, usize)> = Vec::new();
                for &index in &indices {
                    let (y, x) = (index / w, index % w);
                    for (dy, dx) in [(1isize, 0isize), (-1, 0), (0, 1), (0, -1)] {
                        let ny = y as isize + dy;
                        let nx = x as isize + dx;
                        if ny < 0 || ny >= h as isize || nx < 0 || nx >= w as isize {
                            continue;
                        }
                        let value = mosaic_label[ny as usize * w + nx as usize];
                        if value != -2 {
                            if let Some(entry) = counts.iter_mut().find(|e| e.0 == value) {
                                entry.1 += 1;
                            } else {
                                counts.push((value, 1));
                            }
                        }
                    }
                }
                if let Some(&(target, _)) = counts.iter().max_by_key(|e| e.1) {
                    for &index in &indices {
                        mosaic_label[index] = target;
                    }
                }
            }
        }
        let outline_color = if outline_count > 0 {
            let mut channels: [Vec<f64>; 3] = [Vec::new(), Vec::new(), Vec::new()];
            for (index, &is_outline) in outline.iter().enumerate() {
                if is_outline {
                    let px = rgb_at(index);
                    for c in 0..3 {
                        channels[c].push(px[c] as f64);
                    }
                }
            }
            Some(hex(&[
                median(&mut channels[0]),
                median(&mut channels[1]),
                median(&mut channels[2]),
            ]))
        } else {
            None
        };
        let (layers, segment_count) = mosaic_layers(
            &mosaic_label,
            w,
            h,
            &palette,
            outline_color.as_deref(),
            &transform,
            &mono_config,
        );
        let mut used_colors: Vec<String> = Vec::new();
        for &label in &mosaic_label {
            if label >= 0 {
                let color = hex(&palette[label as usize]);
                if !used_colors.contains(&color) {
                    used_colors.push(color);
                }
            }
        }
        // A hairline stroke in the fill color seals the
        // antialiasing seam between exactly tiling neighbours.
        let path_elements: String = layers
                .iter()
                .map(|(color, path, _)| {
                    format!(
                        "<path fill=\"{color}\" stroke=\"{color}\" stroke-width=\"0.6\" stroke-linejoin=\"round\" d=\"{path}\"/>"
                    )
                })
                .collect();
        (
            layers,
            segment_count,
            used_colors,
            outline_color,
            path_elements,
        )
    } else {
        // (fill hex, path data, polygons); large fills first, small detail
        // fills on top, outline last.
        let mut layers: Vec<(String, String, Vec<Vec<Point>>)> = Vec::new();
        let mut segment_count = 0usize;
        let mut used_colors: Vec<String> = Vec::new();
        let tuck_guard = erode(&foreground, w, h, 2);
        // Layers are per connected component, drawn largest first, so a
        // small detail component (an eye patch) lands on top of the large
        // region it sits in (the face) instead of being cut by that
        // region's smoothed boundary wobble. Sorting by total color area
        // put the dark-grey arms+ears+patches under the white face and
        // flattened the eye-patch ovals.
        let mut components: Vec<(usize, usize, Vec<bool>)> = Vec::new();
        for index in 0..palette.len() {
            let mask: Vec<bool> = label_map.iter().map(|&v| v == index as i32).collect();
            if !mask.iter().any(|&m| m) {
                continue;
            }
            let (labels, areas, _) = label_components(&mask, w, h, true);
            for (component, &area) in areas.iter().enumerate() {
                let label = (component + 1) as i32;
                let component_mask: Vec<bool> = labels.iter().map(|&v| v == label).collect();
                components.push((area, index, component_mask));
            }
        }
        components.sort_by_key(|&(area, _, _)| std::cmp::Reverse(area));
        for (_area, index, mask) in components {
            // Tuck under the outline only: dilation may enter outline
            // pixels (so no white gap opens between fill and contour),
            // never other fills. Dilating into neighbouring fills made
            // thin stripes grow by tuck_pixels on both sides and merged
            // stripe pairs separated by a thin gap (ramen noodles and the
            // bowl pattern). Keep a 2px guard band inside the silhouette
            // so a thin outline is not crossed (the clip below is the
            // hard guarantee).
            let allowed: Vec<bool> = tuck_guard
                .iter()
                .zip(&mask)
                .zip(&outline)
                .map(|((&guard, &own), &is_outline)| own || (guard && is_outline))
                .collect();
            let tucked = dilate_into(&mask, &allowed, w, h, config.tuck_pixels);
            let (path, segments, polygons) = trace_mask(
                &tucked,
                w,
                h,
                &transform,
                &TraceOptions {
                    mono_config: &mono_config,
                    cleanup_area: config.cleanup_area,
                    morphology: true,
                    majority: false,
                    snap_axis: false,
                },
            );
            if path.is_empty() {
                continue;
            }
            let color = hex(&palette[index]);
            if !used_colors.contains(&color) {
                used_colors.push(color.clone());
            }
            layers.push((color, path, polygons));
            segment_count += segments;
        }

        let mut outline_color = None;
        let mut has_outline_layer = false;
        if outline_count > 0 {
            let mut channels: [Vec<f64>; 3] = [Vec::new(), Vec::new(), Vec::new()];
            for (index, &is_outline) in outline.iter().enumerate() {
                if is_outline {
                    let px = rgb_at(index);
                    for c in 0..3 {
                        channels[c].push(px[c] as f64);
                    }
                }
            }
            let median_color = [
                median(&mut channels[0]),
                median(&mut channels[1]),
                median(&mut channels[2]),
            ];
            outline_color = Some(hex(&median_color));
            // The outline carries the drawing. Tracing it tighter than
            // fills made its outer edge follow the mask staircase and
            // absorbed-fringe wobble (frayed panda arms); a looser
            // deviation plus strong loop smoothing keeps the contour a
            // smooth curve.
            let outline_mono = {
                let mut c = mono_config.clone();
                c.optimal_curve_deviation = 0.8;
                c
            };
            let (path, segments, polygons) = trace_mask(
                &outline,
                w,
                h,
                &transform,
                &TraceOptions {
                    mono_config: &outline_mono,
                    cleanup_area: config.cleanup_area,
                    morphology: false,
                    majority: true,
                    snap_axis: true,
                },
            );
            if !path.is_empty() {
                layers.push((outline_color.clone().expect("set above"), path, polygons));
                has_outline_layer = true;
                segment_count += segments;
            }
        }

        // Hard guarantee against color peeking outside the contour: clip
        // every fill layer to the traced foreground silhouette. Fill and
        // outline are traced independently, so their smoothed boundaries
        // wobble against each other by ~1px; without the clip that wobble
        // shows as colored fringes outside the black outline, especially
        // where the outline is thin. The outline layer itself stays
        // unclipped on top.
        // The clip silhouette only has to stop fills peeking outside the
        // outline, which is drawn unclipped on top, so it is traced
        // coarsely: it was ~9% of the file at full fidelity.
        let clip_mono = {
            let mut c = mono_config.clone();
            c.optimal_curve_deviation = 2.8;
            c.compact_precision = 0.5;
            c
        };
        let (silhouette_path, _, _) = trace_mask(
            &foreground,
            w,
            h,
            &transform,
            &TraceOptions {
                mono_config: &clip_mono,
                cleanup_area: 0,
                morphology: false,
                majority: false,
                snap_axis: false,
            },
        );
        let fill_count = layers.len() - usize::from(has_outline_layer);
        let layer_element = |(color, path, _): &(String, String, Vec<Vec<Point>>)| {
            format!("<path fill=\"{color}\" d=\"{path}\"/>")
        };
        let fill_elements: String = layers[..fill_count].iter().map(layer_element).collect();
        let outline_element: String = layers[fill_count..].iter().map(layer_element).collect();
        let path_elements = if silhouette_path.is_empty() || fill_elements.is_empty() {
            format!("{fill_elements}{outline_element}")
        } else {
            // Deterministic id from the silhouette path, so several inline
            // Macumba SVGs on one page do not collide.
            let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
            for byte in silhouette_path.bytes() {
                hash ^= u64::from(byte);
                hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
            }
            format!(
                "<defs><clipPath id=\"macumba-clip-{hash:016x}\"><path clip-rule=\"evenodd\" d=\"{silhouette_path}\"/></clipPath></defs><g clip-path=\"url(#macumba-clip-{hash:016x})\">{fill_elements}</g>{outline_element}"
            )
        };
        (
            layers,
            segment_count,
            used_colors,
            outline_color,
            path_elements,
        )
    };

    let svg = format!(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 {c} {c}\" fill-rule=\"evenodd\">{path_elements}</svg>\n",
        c = config.canvas_size
    );

    // Render-back: rasterize the traced layers and compare with the
    // normalized source (silhouette IoU and mean color error).
    let canvas_usize = config.canvas_size as usize;
    let mut rendered = vec![[0.0f64; 4]; canvas_usize * canvas_usize];
    for (color, _path, polygons) in &layers {
        let rgb_value = [
            i64::from_str_radix(&color[1..3], 16).expect("hex") as f64,
            i64::from_str_radix(&color[3..5], 16).expect("hex") as f64,
            i64::from_str_radix(&color[5..7], 16).expect("hex") as f64,
        ];
        // Even-odd parity per layer: hole loops must cut out, not fill.
        let mut parity = vec![false; canvas_usize * canvas_usize];
        for polygon in polygons {
            if polygon.len() < 3 {
                continue;
            }
            let loop_mask = rasterize_polygon(polygon, canvas_usize, canvas_usize);
            for (slot, &filled) in parity.iter_mut().zip(&loop_mask) {
                *slot ^= filled;
            }
        }
        for (index, &filled) in parity.iter().enumerate() {
            if filled {
                rendered[index] = [rgb_value[0], rgb_value[1], rgb_value[2], 255.0];
            }
        }
    }
    let crop_w = max_x - min_x;
    let crop_h = max_y - min_y;
    // Reference alpha comes from the foreground mask, not the source
    // alpha: for opaque inputs (white background) the source alpha is
    // 255 over the whole crop rectangle, which made render_back_iou
    // compare the silhouette against that rectangle. Background pixels
    // (border-connected, see `foreground`) get alpha 0; foreground
    // pixels keep their source alpha, so transparent inputs are
    // unchanged.
    let foreground = &foreground;
    let crop: Vec<[f64; 4]> = (0..crop_h)
        .flat_map(|y| {
            (0..crop_w).map(move |x| {
                let index = (min_y + y) * w + min_x + x;
                let i = index * 4;
                [
                    image.rgba[i] as f64,
                    image.rgba[i + 1] as f64,
                    image.rgba[i + 2] as f64,
                    if foreground[index] {
                        image.rgba[i + 3] as f64
                    } else {
                        0.0
                    },
                ]
            })
        })
        .collect();
    // Python round(): ties to even.
    let resized_w = ((source_width * scale).round_ties_even() as usize).max(1);
    let resized_h = ((source_height * scale).round_ties_even() as usize).max(1);
    let resized = lanczos_resize(&crop, crop_w, crop_h, resized_w, resized_h);
    let mut reference = vec![[0.0f64; 4]; canvas_usize * canvas_usize];
    let place_x = (offset_x + (min_x as f64 - origin_x) * scale).round_ties_even() as isize;
    let place_y = (offset_y + (min_y as f64 - origin_y) * scale).round_ties_even() as isize;
    for y in 0..resized_h {
        for x in 0..resized_w {
            let tx = place_x + x as isize;
            let ty = place_y + y as isize;
            if tx >= 0 && ty >= 0 && (tx as usize) < canvas_usize && (ty as usize) < canvas_usize {
                // alpha_composite onto a transparent canvas keeps the
                // source RGBA (Pillow rounds channels to u8).
                let px = resized[y * resized_w + x];
                reference[ty as usize * canvas_usize + tx as usize] =
                    px.map(|v| v.round_ties_even().clamp(0.0, 255.0));
            }
        }
    }
    let (mut union, mut intersection, mut mae_sum) = (0usize, 0usize, 0.0f64);
    for (rendered_px, reference_px) in rendered.iter().zip(&reference) {
        let rendered_fg = rendered_px[3] > 128.0;
        let reference_fg = reference_px[3] > 128.0;
        if rendered_fg || reference_fg {
            union += 1;
        }
        if rendered_fg && reference_fg {
            intersection += 1;
            mae_sum += (0..3)
                .map(|c| (rendered_px[c] - reference_px[c]).abs())
                .sum::<f64>();
        }
    }
    let silhouette_iou = if union > 0 {
        intersection as f64 / union as f64
    } else {
        1.0
    };
    let color_mae = if intersection > 0 {
        mae_sum / (intersection as f64 * 3.0)
    } else {
        255.0
    };

    let report = Report {
        algorithm: "Macumba Color",
        algorithm_version: crate::VERSION,
        engine: Engine::Color.as_str(),
        width: image.width,
        height: image.height,
        canvas_size: config.canvas_size,
        threshold: None,
        foreground_ratio: round_to(foreground_count as f64 / (w * h) as f64, 6),
        components: region_count,
        holes: 0,
        removed_components: 0,
        removed_holes: 0,
        loops: layers.iter().map(|(_, _, polygons)| polygons.len()).sum(),
        commands: segment_count + layers.len(),
        svg_bytes: svg.len(),
        colors: used_colors.len(),
        regions: region_count,
        segment_count,
        point_count: segment_count,
        render_back_iou: round_to(silhouette_iou, 6),
        continuity_accepted_loops: 0,
        continuity_repairs: 0,
        fair_accepted_loops: 0,
        protected_components: protected_details,
        protected_holes: 0,
        median_thickness_px: 0.0,
        median_gap_px: 0.0,
        palette: used_colors,
        outline_color,
        outline_ratio: round_to(outline_count as f64 / foreground_count as f64, 6),
        layer_count: layers.len(),
        color_mae: round_to(color_mae, 3),
    };
    Ok(Output { svg, report })
}

// ---------------------------------------------------------------------
// Shared-boundary (mosaic) tracing.
//
// The layered pipeline above traces every region mask independently:
// majority filter, morphological closing, tuck dilation, loop
// smoothing and curve fitting all run per mask, so the boundary
// between two neighbouring regions is invented twice and the two
// copies wobble against each other by a pixel or more. That wobble is
// what Dawid kept circling: panda arm outlines with shards peeking
// out from under the contour, lighthouse band edges shifted against
// the source, penguin feet with an arc instead of a flat bottom. No
// per-mask tuning can fix it, because the information "these two
// edges are the same line" is thrown away before tracing.
//
// The mosaic tracer keeps that information. The classified label map
// is a partition of the canvas; every maximal boundary chain between
// two components (junction to junction, or a closed loop) is smoothed
// and fitted exactly once, and both neighbouring regions reuse the
// same fitted segments, one of them reversed. Regions tile the
// foreground with no overlaps, no tuck, no clip and no layer peeking
// out from under another. This is the architecture VTracer's mosaic
// mode uses; the fitting itself (Gaussian subpixel smoothing with
// corner protection, Schneider cubic fitting, line/ellipse
// primitives, the Mono optimal path for closed loops) is Macumba's.

type ColorLayer = (String, String, Vec<Vec<Point>>);
type RawChain = (Vec<(i32, i32)>, usize, usize, bool);

struct MosaicChain {
    /// Fitted start point (canvas coordinates).
    start: Point,
    segments: Vec<crate::Segment>,
    /// Component on the left of the fitted direction.
    comp_left: usize,
    /// Component on the right of the fitted direction.
    comp_right: usize,
    start_vertex: (i32, i32),
    end_vertex: (i32, i32),
    closed: bool,
}

fn reverse_segments(start: Point, segments: &[crate::Segment]) -> (Point, Vec<crate::Segment>) {
    let mut points = vec![start];
    for segment in segments {
        points.push(segment.end());
    }
    let mut reversed = Vec::with_capacity(segments.len());
    for (index, segment) in segments.iter().enumerate().rev() {
        let target = points[index];
        reversed.push(match *segment {
            crate::Segment::Line(_) => crate::Segment::Line(target),
            crate::Segment::Quad(control, _) => crate::Segment::Quad(control, target),
            crate::Segment::Cubic(c1, c2, _) => crate::Segment::Cubic(c2, c1, target),
            crate::Segment::Arc {
                rx,
                ry,
                rotation_deg,
                large_arc,
                sweep,
                ..
            } => crate::Segment::Arc {
                rx,
                ry,
                rotation_deg,
                large_arc,
                sweep: !sweep,
                end: target,
            },
        });
    }
    (*points.last().expect("at least the start"), reversed)
}

/// VTracer-model chain fitting (visioncortex `SubdivideSmooth`, the
/// spline backend that makes VTracer's contours look clean):
///
/// 1. Simplify the raw lattice chain into a polygon first
///    (staircase/penalty-limited chords, tolerance 1.0). The teeth
///    left by antialiased fringe classification die here, before any
///    curve fitting sees them.
/// 2. Detect corners on the *simplified* polygon (adjacent-segment
///    angle >= 60 degrees), never on the raw staircase.
/// 3. 4-point subdivision smoothing (outset ratio 8, segments split
///    until <= 4 px, corners preserved with the 3-point scheme).
///    Original polygon vertices stay put; inserted midpoints carry
///    the smoothing.
/// 4. Splice points at inflections, corners, and every 45 degrees of
///    accumulated turning; each splice span becomes one loose
///    least-squares cubic (Schneider), a straight line when the span
///    is straight, or an elliptical arc via `primitive_optimize` on
///    closed loops.
///
/// The previous fitter Gaussian-smoothed the raw chain and fitted it
/// to 0.6 px with corner protection measured on the staircase: the
/// protection blocked smoothing exactly where the boundary was
/// frayed, so panda arms kept their shards no matter the tuning.
/// VTracer's order of operations is the fix: simplify first, then
/// corners, then a loose spline.
fn simplify_chain(raw: &[Point], closed: bool, tolerance: f64) -> Vec<Point> {
    let mut pts: Vec<Point> = Vec::with_capacity(raw.len() + 1);
    for &p in raw {
        if pts.last().map(|&q| q != p).unwrap_or(true) {
            pts.push(p);
        }
    }
    if closed && pts.len() > 1 && pts.first() != pts.last() {
        pts.push(pts[0]);
    }
    let n = pts.len();
    if n < 3 {
        return pts;
    }
    // Penalty of replacing the run a..c by its chord, measured at b:
    // triangle area squared over chord length (visioncortex
    // `evaluate_penalty`). A run survives while every penalty stays
    // below the tolerance.
    let penalty = |a: Point, b: Point, c: Point| -> f64 {
        let l1 = (a.0 - b.0).hypot(a.1 - b.1);
        let l2 = (b.0 - c.0).hypot(b.1 - c.1);
        let l3 = (c.0 - a.0).hypot(c.1 - a.1);
        if l3 <= 0.0 {
            return f64::INFINITY;
        }
        let s = (l1 + l2 + l3) / 2.0;
        let area_sq = (s * (s - l1) * (s - l2) * (s - l3)).max(0.0);
        area_sq / l3
    };
    // Tolerance is a parameter: long boundaries carry 2-4 px
    // classification teeth the chord penalty must cut across
    // (panda arms, tolerance 2.5), while small detail loops keep
    // VTracer's faithful 1.0 so a lighthouse window stays a window.
    let mut result = vec![pts[0]];
    let mut last = 0usize;
    for i in 1..n {
        if i == last + 1 {
            continue;
        }
        let worst = (last + 1..i)
            .map(|k| penalty(pts[last], pts[k], pts[i]))
            .fold(0.0f64, f64::max);
        if worst >= tolerance {
            last = i - 1;
            result.push(pts[last]);
        }
    }
    if result.last() != Some(&pts[n - 1]) {
        result.push(pts[n - 1]);
    }
    result
}

fn chain_corners(pts: &[Point], closed: bool) -> Vec<bool> {
    let n = pts.len();
    let mut corners = vec![false; n];
    if n < 3 {
        return corners;
    }
    // 60 degrees, VTracer's corner_threshold default.
    const THRESHOLD: f64 = std::f64::consts::PI / 3.0;
    for i in 0..n {
        if !closed && (i == 0 || i == n - 1) {
            corners[i] = true;
            continue;
        }
        let prev = if i == 0 { n - 1 } else { i - 1 };
        let next = (i + 1) % n;
        let v1 = (pts[i].0 - pts[prev].0, pts[i].1 - pts[prev].1);
        let v2 = (pts[next].0 - pts[i].0, pts[next].1 - pts[i].1);
        let (l1, l2) = (v1.0.hypot(v1.1), v2.0.hypot(v2.1));
        if l1 <= 0.0 || l2 <= 0.0 {
            continue;
        }
        let cos = ((v1.0 * v2.0 + v1.1 * v2.1) / (l1 * l2)).clamp(-1.0, 1.0);
        if cos.acos() >= THRESHOLD && l1.min(l2) >= 5.0 {
            corners[i] = true;
        }
    }
    corners
}

/// Chaikin corner cutting on the simplified polygon, corners and
/// open endpoints preserved. VTracer removes the pixel staircase
/// before smoothing (`remove_staircase` keeps only the convex
/// staircase corners); our chains have no single clockwise flag, so
/// corner cutting does the equivalent job: classification teeth
/// (1-2 px) are cut away while real corners survive. Without this
/// step the splice detector reads every tooth as an inflection and
/// the spline faithfully reproduces the fraying.
fn chaikin_chain(pts: &[Point], corners: &[bool], closed: bool) -> (Vec<Point>, Vec<bool>) {
    let mut path = pts.to_vec();
    let mut flags = corners.to_vec();
    for _ in 0..2 {
        let n = path.len();
        if n < 3 {
            break;
        }
        let mut new_path: Vec<Point> = Vec::with_capacity(n * 2);
        let mut new_flags: Vec<bool> = Vec::with_capacity(n * 2);
        let segments = if closed { n } else { n - 1 };
        for i in 0..segments {
            let a = path[i];
            let b = path[(i + 1) % n];
            if i == 0 || flags[i] {
                new_path.push(a);
                new_flags.push(flags[i]);
            }
            new_path.push((a.0 * 0.75 + b.0 * 0.25, a.1 * 0.75 + b.1 * 0.25));
            new_flags.push(false);
            new_path.push((a.0 * 0.25 + b.0 * 0.75, a.1 * 0.25 + b.1 * 0.75));
            new_flags.push(false);
        }
        if !closed {
            new_path.push(path[n - 1]);
            new_flags.push(flags[n - 1]);
        }
        path = new_path;
        flags = new_flags;
    }
    (path, flags)
}

/// 4-point subdivision smoothing with corner preservation
/// (visioncortex `subdivide_keep_corners`, outset ratio 8).
fn subdivide_chain(pts: &[Point], corners: &[bool], closed: bool) -> (Vec<Point>, Vec<bool>) {
    const OUTSET_RATIO: f64 = 8.0;
    const SEGMENT_LENGTH: f64 = 4.0;
    let mut path = pts.to_vec();
    let mut corner_flags = corners.to_vec();
    for _ in 0..10 {
        let n = path.len();
        if n < 2 {
            break;
        }
        let mut new_path: Vec<Point> = Vec::with_capacity(n * 2);
        let mut new_corners: Vec<bool> = Vec::with_capacity(n * 2);
        let mut can_terminate = true;
        for i in 0..n {
            new_path.push(path[i]);
            new_corners.push(corner_flags[i]);
            if !closed && i == n - 1 {
                continue;
            }
            let j = (i + 1) % n;
            let length_curr = (path[j].0 - path[i].0).hypot(path[j].1 - path[i].1);
            if length_curr <= SEGMENT_LENGTH {
                continue;
            }
            let mut prev = if closed {
                if i == 0 {
                    n - 1
                } else {
                    i - 1
                }
            } else if i == 0 {
                i
            } else {
                i - 1
            };
            let mut next = if closed {
                (j + 1) % n
            } else if j == n - 1 {
                j
            } else {
                j + 1
            };
            let length_prev = (path[i].0 - path[prev].0).hypot(path[i].1 - path[prev].1);
            let length_next = (path[next].0 - path[j].0).hypot(path[next].1 - path[j].1);
            if length_prev / length_curr >= 2.0 || length_next / length_curr >= 2.0 {
                continue;
            }
            if corner_flags[i] {
                prev = i;
            }
            if corner_flags[j] {
                next = j;
            }
            if prev == i && next == j {
                continue;
            }
            let mid_out = ((path[i].0 + path[j].0) / 2.0, (path[i].1 + path[j].1) / 2.0);
            let mid_in = (
                (path[prev].0 + path[next].0) / 2.0,
                (path[prev].1 + path[next].1) / 2.0,
            );
            let vector = (mid_out.0 - mid_in.0, mid_out.1 - mid_in.1);
            let magnitude = vector.0.hypot(vector.1);
            let new_point = if magnitude < f64::EPSILON {
                mid_out
            } else {
                let step = magnitude / OUTSET_RATIO;
                (
                    mid_out.0 + vector.0 / magnitude * step,
                    mid_out.1 + vector.1 / magnitude * step,
                )
            };
            if (new_point.0 - path[i].0).hypot(new_point.1 - path[i].1) > SEGMENT_LENGTH
                || (path[j].0 - new_point.0).hypot(path[j].1 - new_point.1) > SEGMENT_LENGTH
            {
                can_terminate = false;
            }
            new_path.push(new_point);
            new_corners.push(false);
        }
        path = new_path;
        corner_flags = new_corners;
        if can_terminate {
            break;
        }
    }
    (path, corner_flags)
}

/// Taubin lambda/mu smoothing of the subdivided chain points,
/// corners and open endpoints pinned. Splice points must not sit
/// on classification teeth: interpolating them (Catmull-Rom) or
/// fitting them tightly reproduces the teeth as wobble at every
/// splice join, which is exactly the frayed panda-arm outline.
/// Taubin smoothing removes the teeth without the shrinkage of
/// plain Laplacian/Gaussian smoothing, so thin features and small
/// details keep their size.
fn taubin_smooth(pts: &[Point], corners: &[bool], closed: bool, iterations: usize) -> Vec<Point> {
    let n = pts.len();
    if n < 5 {
        return pts.to_vec();
    }
    let pinned = |i: usize| corners[i] || (!closed && (i == 0 || i == n - 1));
    let mut path = pts.to_vec();
    for _ in 0..iterations {
        for factor in [0.5f64, -0.53] {
            let src = path.clone();
            for i in 0..n {
                if pinned(i) {
                    continue;
                }
                let prev = if i == 0 {
                    if closed {
                        src[n - 1]
                    } else {
                        src[i]
                    }
                } else {
                    src[i - 1]
                };
                let next = if i == n - 1 {
                    if closed {
                        src[0]
                    } else {
                        src[i]
                    }
                } else {
                    src[i + 1]
                };
                let mid = ((prev.0 + next.0) / 2.0, (prev.1 + next.1) / 2.0);
                path[i] = (
                    src[i].0 + factor * (mid.0 - src[i].0),
                    src[i].1 + factor * (mid.1 - src[i].1),
                );
            }
        }
    }
    path
}

/// Splice points: inflections, corners, and every 45 degrees of
/// accumulated turning (VTracer's splice_threshold default).
fn splice_points(pts: &[Point], corners: &[bool], closed: bool) -> Vec<bool> {
    let n = pts.len();
    let mut splice = vec![false; n];
    if n < 3 {
        return splice;
    }
    const THRESHOLD: f64 = std::f64::consts::PI / 4.0;
    let mut increasing: Option<bool> = None;
    let mut accumulated = 0.0f64;
    for i in 0..n {
        if !closed && (i == 0 || i == n - 1) {
            splice[i] = true;
            accumulated = 0.0;
            continue;
        }
        if corners[i] {
            splice[i] = true;
        }
        let prev = if i == 0 { n - 1 } else { i - 1 };
        let next = (i + 1) % n;
        let v1 = (pts[i].0 - pts[prev].0, pts[i].1 - pts[prev].1);
        let v2 = (pts[next].0 - pts[i].0, pts[next].1 - pts[i].1);
        if v1.0.hypot(v1.1) <= 0.0 || v2.0.hypot(v2.1) <= 0.0 {
            continue;
        }
        let cross = v1.0 * v2.1 - v1.1 * v2.0;
        let dot = v1.0 * v2.0 + v1.1 * v2.1;
        let diff = cross.atan2(dot);
        let current = diff >= 0.0;
        match increasing {
            None => increasing = Some(current),
            Some(previous) if previous != current && diff.abs() > 0.12 => {
                splice[i] = true;
                increasing = Some(current);
            }
            _ => {}
        }
        accumulated += diff;
        if accumulated.abs() >= THRESHOLD {
            splice[i] = true;
        }
        if splice[i] {
            accumulated = 0.0;
        }
    }
    splice
}

/// Fit one boundary chain (open, junction to junction, or a closed
/// loop without the repeated first point) with the VTracer model:
/// simplify, corners, subdivision, splice spans, loose cubics.
fn fit_chain_vtracer(raw: &[Point], closed: bool) -> (Point, Vec<crate::Segment>) {
    let simplified = simplify_chain(raw, closed, if raw.len() < 120 { 1.0 } else { 2.5 });
    // Closed loops carry a repeated first point after simplification;
    // work on the ring itself.
    let ring: Vec<Point> = if closed && simplified.len() > 1 {
        simplified[..simplified.len() - 1].to_vec()
    } else {
        simplified
    };
    if ring.len() < 2 {
        return (raw[0], Vec::new());
    }
    if ring.len() == 2 {
        return (ring[0], vec![crate::Segment::Line(ring[1])]);
    }
    let corners = chain_corners(&ring, closed);
    let (cut, cut_flags) = chaikin_chain(&ring, &corners, closed);
    let (subdivided, corner_flags) = subdivide_chain(&cut, &cut_flags, closed);
    let pts = taubin_smooth(
        &subdivided,
        &corner_flags,
        closed,
        if subdivided.len() < 80 { 8 } else { 40 },
    );
    let mut splice = splice_points(&pts, &corner_flags, closed);
    splice[0] = true;
    if !closed {
        let last = splice.len() - 1;
        splice[last] = true;
    }
    let cuts: Vec<usize> = splice
        .iter()
        .enumerate()
        .filter(|(_, &cut)| cut)
        .map(|(i, _)| i)
        .collect();
    let n = pts.len();
    let mut segments = Vec::new();
    // Loose spline tolerance: VTracer fits splice spans with a
    // max_error of 10 in flo-curves units, far looser than a faithful
    // trace. 1.4 px worst-point error is the equivalent that keeps
    // the curve on the drawing while letting it iron out the
    // classification teeth the polygon simplification left behind.
    const TOLERANCE: f64 = 2.0;
    let span_count = if closed { cuts.len() } else { cuts.len() - 1 };
    for span in 0..span_count {
        let from = cuts[span];
        let to = if closed {
            cuts[(span + 1) % cuts.len()]
        } else {
            cuts[span + 1]
        };
        let mut span_pts: Vec<Point> = Vec::new();
        let mut index = from;
        loop {
            span_pts.push(pts[index]);
            if index == to && span_pts.len() > 1 {
                break;
            }
            index = (index + 1) % n;
            if span_pts.len() > n + 1 {
                break;
            }
        }
        if span_pts.len() < 2 {
            continue;
        }
        if span_pts.len() == 2 {
            segments.push(crate::Segment::Line(span_pts[1]));
            continue;
        }
        if let Some((segment, _cost)) = line_candidate(&span_pts) {
            segments.push(segment);
            continue;
        }
        // Catmull-Rom through the splice points: tangents come from
        // neighbouring splice points, so consecutive cubics join
        // C1-smooth. Fixed data tangents per span (Schneider) left
        // a visible facet at every splice join on long curves
        // (panda arms). Corners get one-sided tangents so the
        // corner stays sharp. If the Catmull-Rom curve strays too
        // far from the span points, fall back to the recursive
        // Schneider fit for that span.
        let splice_point = |offset: isize| -> Point {
            let count = cuts.len() as isize;
            let index = if closed {
                cuts[(span as isize + offset).rem_euclid(count) as usize]
            } else {
                cuts[(span as isize + offset).clamp(0, count - 1) as usize]
            };
            pts[index]
        };
        let p0 = span_pts[0];
        let p1 = *span_pts.last().expect("span end");
        let corner0 = corner_flags[from];
        let corner1 = corner_flags[to];
        let control0 = if corner0 {
            (p0.0 + (p1.0 - p0.0) / 3.0, p0.1 + (p1.1 - p0.1) / 3.0)
        } else {
            let prev = splice_point(-1);
            (p0.0 + (p1.0 - prev.0) / 6.0, p0.1 + (p1.1 - prev.1) / 6.0)
        };
        let control1 = if corner1 {
            (p1.0 - (p1.0 - p0.0) / 3.0, p1.1 - (p1.1 - p0.1) / 3.0)
        } else {
            let next = splice_point(2);
            (p1.0 - (next.0 - p0.0) / 6.0, p1.1 - (next.1 - p0.1) / 6.0)
        };
        let segment = crate::Segment::Cubic(control0, control1, p1);
        let sampled = sample_one_segment(p0, segment);
        let deviation = span_pts
            .iter()
            .map(|&point| {
                sampled
                    .iter()
                    .map(|&q| (point.0 - q.0).hypot(point.1 - q.1))
                    .fold(f64::MAX, f64::min)
            })
            .fold(0.0f64, f64::max);
        if deviation <= TOLERANCE {
            segments.push(segment);
        } else {
            fit_span_recursive(&span_pts, TOLERANCE, 0, &mut segments);
        }
    }
    (pts[0], segments)
}

fn cubic_at(p0: Point, p1: Point, p2: Point, p3: Point, t: f64) -> Point {
    let mt = 1.0 - t;
    (
        mt.powi(3) * p0.0 + 3.0 * mt * mt * t * p1.0 + 3.0 * mt * t * t * p2.0 + t.powi(3) * p3.0,
        mt.powi(3) * p0.1 + 3.0 * mt * mt * t * p1.1 + 3.0 * mt * t * t * p2.1 + t.powi(3) * p3.1,
    )
}

/// Schneider cubic fit of one span with fixed endpoint tangents;
/// returns the segment and the worst point error.
fn fit_cubic_span(pts: &[Point], tangent0: Point, tangent1: Point) -> (crate::Segment, f64, usize) {
    let first = pts[0];
    let last = *pts.last().expect("non-empty span");
    // Chord-length parameterization.
    let mut params = vec![0.0; pts.len()];
    for i in 1..pts.len() {
        params[i] = params[i - 1] + (pts[i].0 - pts[i - 1].0).hypot(pts[i].1 - pts[i - 1].1);
    }
    let total = params[pts.len() - 1].max(1e-9);
    for param in &mut params {
        *param /= total;
    }
    // Least squares for the two control-point distances along the
    // endpoint tangents (Schneider, Graphics Gems 1990).
    let (mut c00, mut c01, mut c11, mut x0, mut x1) = (0.0, 0.0, 0.0, 0.0, 0.0);
    for (p, &t) in pts.iter().zip(&params) {
        let mt = 1.0 - t;
        let b0 = mt.powi(3);
        let b1 = 3.0 * mt * mt * t;
        let b2 = 3.0 * mt * t * t;
        let b3 = t.powi(3);
        let a0 = (tangent0.0 * b1, tangent0.1 * b1);
        let a1 = (tangent1.0 * b2, tangent1.1 * b2);
        c00 += a0.0 * a0.0 + a0.1 * a0.1;
        c01 += a0.0 * a1.0 + a0.1 * a1.1;
        c11 += a1.0 * a1.0 + a1.1 * a1.1;
        let rest = (
            p.0 - (first.0 * (b0 + b1) + last.0 * (b2 + b3)),
            p.1 - (first.1 * (b0 + b1) + last.1 * (b2 + b3)),
        );
        x0 += a0.0 * rest.0 + a0.1 * rest.1;
        x1 += a1.0 * rest.0 + a1.1 * rest.1;
    }
    let det = c00 * c11 - c01 * c01;
    let chord = (last.0 - first.0).hypot(last.1 - first.1);
    let (mut alpha0, mut alpha1) = if det.abs() > 1e-12 {
        ((x0 * c11 - x1 * c01) / det, (c00 * x1 - c01 * x0) / det)
    } else {
        (0.0, 0.0)
    };
    if alpha0 < 1e-6 || alpha1 < 1e-6 {
        alpha0 = chord / 3.0;
        alpha1 = chord / 3.0;
    }
    let control0 = (first.0 + tangent0.0 * alpha0, first.1 + tangent0.1 * alpha0);
    let control1 = (last.0 + tangent1.0 * alpha1, last.1 + tangent1.1 * alpha1);
    let mut worst = 0.0f64;
    let mut worst_index = pts.len() / 2;
    for (i, (p, &t)) in pts.iter().zip(&params).enumerate() {
        let fitted = cubic_at(first, control0, control1, last, t);
        let err = (p.0 - fitted.0).hypot(p.1 - fitted.1);
        if err > worst {
            worst = err;
            worst_index = i;
        }
    }
    (
        crate::Segment::Cubic(control0, control1, last),
        worst,
        worst_index,
    )
}

fn unit(v: Point) -> Point {
    let len = (v.0 * v.0 + v.1 * v.1).sqrt();
    if len <= 0.0 {
        (1.0, 0.0)
    } else {
        (v.0 / len, v.1 / len)
    }
}

fn fit_span_recursive(pts: &[Point], tolerance: f64, depth: usize, out: &mut Vec<crate::Segment>) {
    if pts.len() < 3 {
        out.push(crate::Segment::Line(*pts.last().expect("span end")));
        return;
    }
    // Straight span: one line, however long. This is what makes a
    // penguin foot bottom flat and a lighthouse band edge horizontal
    // instead of a wobbling arc.
    if let Some((segment, _cost)) = line_candidate(pts) {
        out.push(segment);
        return;
    }
    // Tangents from an arc window of ~10 px: a few subdivided
    // points span only 4-8 px and their direction still carries
    // classification teeth, which kinks the fitted cubic.
    let tangent_at = |from_start: bool| -> Point {
        let (origin, mut travelled) = if from_start {
            (pts[0], 0.0)
        } else {
            (*pts.last().expect("span end"), 0.0)
        };
        let mut target = if from_start {
            pts[1]
        } else {
            pts[pts.len() - 2]
        };
        if from_start {
            for pair in pts.windows(2) {
                travelled += (pair[1].0 - pair[0].0).hypot(pair[1].1 - pair[0].1);
                target = pair[1];
                if travelled >= 10.0 {
                    break;
                }
            }
            unit((target.0 - origin.0, target.1 - origin.1))
        } else {
            for pair in pts.windows(2).rev() {
                travelled += (pair[1].0 - pair[0].0).hypot(pair[1].1 - pair[0].1);
                target = pair[0];
                if travelled >= 10.0 {
                    break;
                }
            }
            unit((target.0 - origin.0, target.1 - origin.1))
        }
    };
    let tangent0 = tangent_at(true);
    let tangent1 = tangent_at(false);
    let (segment, worst, worst_index) = fit_cubic_span(pts, tangent0, tangent1);
    if worst <= tolerance || depth >= 10 || worst_index == 0 || worst_index >= pts.len() - 1 {
        out.push(segment);
        return;
    }
    fit_span_recursive(&pts[..=worst_index], tolerance, depth + 1, out);
    fit_span_recursive(&pts[worst_index..], tolerance, depth + 1, out);
}

/// Fit one open boundary chain: snap long near-axis runs flat, then
/// the VTracer-model spline fit.
fn fit_open_chain(raw: &[Point]) -> (Point, Vec<crate::Segment>) {
    let start = raw[0];
    let end = *raw.last().expect("chain end");
    let length: f64 = raw
        .windows(2)
        .map(|pair| (pair[1].0 - pair[0].0).hypot(pair[1].1 - pair[0].1))
        .sum();
    // Axis snap: a long chain travelling mostly horizontally with a
    // small vertical range is a flat edge whose raster boundary
    // wobbles from antialiased fringe classification. Snapping the
    // whole chain (endpoints included; the shared geometry keeps
    // both neighbours consistent) to the median line restores the
    // flat bottom / horizontal band edge of the source.
    let (mut min_x, mut min_y, mut max_x, mut max_y) = (f64::MAX, f64::MAX, f64::MIN, f64::MIN);
    for p in raw {
        min_x = min_x.min(p.0);
        max_x = max_x.max(p.0);
        min_y = min_y.min(p.1);
        max_y = max_y.max(p.1);
    }
    if length >= 36.0 && max_x - min_x >= 36.0 && max_y - min_y <= 2.4 {
        let mut ys: Vec<f64> = raw.iter().map(|p| p.1).collect();
        let mid = median(&mut ys);
        return ((start.0, mid), vec![crate::Segment::Line((end.0, mid))]);
    }
    if length >= 36.0 && max_y - min_y >= 36.0 && max_x - min_x <= 2.4 {
        let mut xs: Vec<f64> = raw.iter().map(|p| p.0).collect();
        let mid = median(&mut xs);
        return ((mid, start.1), vec![crate::Segment::Line((mid, end.1))]);
    }
    fit_chain_vtracer(raw, false)
}

/// Trace the label partition as a mosaic of shared boundaries.
/// `label_map` holds -1 background, -2 outline, >= 0 palette index.
/// Returns layers (color, path data, polygons) with fills first
/// (largest first) and the outline last, plus the segment count.
#[allow(clippy::too_many_arguments)]
fn mosaic_layers(
    label_map: &[i32],
    w: usize,
    h: usize,
    palette: &[Rgb],
    outline_color: Option<&str>,
    transform: &dyn Fn(f64, f64) -> Point,
    mono_config: &MonoConfig,
) -> (Vec<ColorLayer>, usize) {
    use std::collections::HashMap;
    // Connected components per label (4-connectivity).
    let mut comp_of = vec![usize::MAX; w * h];
    let mut comp_label: Vec<i32> = Vec::new();
    let mut comp_area: Vec<usize> = Vec::new();
    for start in 0..w * h {
        if comp_of[start] != usize::MAX {
            continue;
        }
        let id = comp_label.len();
        let label = label_map[start];
        let mut stack = vec![start];
        comp_of[start] = id;
        let mut area = 0usize;
        while let Some(index) = stack.pop() {
            area += 1;
            let (y, x) = (index / w, index % w);
            for (dy, dx) in [(1isize, 0isize), (-1, 0), (0, 1), (0, -1)] {
                let ny = y as isize + dy;
                let nx = x as isize + dx;
                if ny < 0 || ny >= h as isize || nx < 0 || nx >= w as isize {
                    continue;
                }
                let neighbour = ny as usize * w + nx as usize;
                if comp_of[neighbour] == usize::MAX && label_map[neighbour] == label {
                    comp_of[neighbour] = id;
                    stack.push(neighbour);
                }
            }
        }
        comp_label.push(label);
        comp_area.push(area);
    }
    let outside = comp_label.len();
    let comp_at = |x: isize, y: isize| -> usize {
        if x < 0 || y < 0 || x >= w as isize || y >= h as isize {
            outside
        } else {
            comp_of[y as usize * w + x as usize]
        }
    };
    // Boundary edges on the pixel grid. Canonical direction east for
    // horizontal edges (left = north pixel), south for vertical
    // edges (left = east pixel).
    struct Edge {
        v0: (i32, i32),
        v1: (i32, i32),
        left: usize,
        right: usize,
    }
    let mut edges: Vec<Edge> = Vec::new();
    for y in 0..=h {
        for x in 0..w {
            let north = comp_at(x as isize, y as isize - 1);
            let south = comp_at(x as isize, y as isize);
            if north != south {
                edges.push(Edge {
                    v0: (x as i32, y as i32),
                    v1: (x as i32 + 1, y as i32),
                    left: north,
                    right: south,
                });
            }
        }
    }
    for x in 0..=w {
        for y in 0..h {
            let west = comp_at(x as isize - 1, y as isize);
            let east = comp_at(x as isize, y as isize);
            if west != east {
                edges.push(Edge {
                    v0: (x as i32, y as i32),
                    v1: (x as i32, y as i32 + 1),
                    left: east,
                    right: west,
                });
            }
        }
    }
    let mut incident: HashMap<(i32, i32), Vec<usize>> = HashMap::new();
    for (index, edge) in edges.iter().enumerate() {
        incident.entry(edge.v0).or_default().push(index);
        incident.entry(edge.v1).or_default().push(index);
    }
    let pair_of = |edge: &Edge| (edge.left.min(edge.right), edge.left.max(edge.right));
    let is_junction = |vertex: (i32, i32)| -> bool {
        let list = &incident[&vertex];
        list.len() != 2 || pair_of(&edges[list[0]]) != pair_of(&edges[list[1]])
    };
    // Extract maximal chains between junctions, then closed loops.
    let mut visited = vec![false; edges.len()];
    let mut raw_chains: Vec<RawChain> = Vec::new();
    let walk = |first_edge: usize,
                from: (i32, i32),
                visited: &mut [bool],
                edges: &[Edge],
                incident: &HashMap<(i32, i32), Vec<usize>>|
     -> (Vec<(i32, i32)>, usize, usize, bool) {
        let pair = pair_of(&edges[first_edge]);
        let mut points = vec![from];
        let mut current_edge = first_edge;
        let mut current_vertex = from;
        // Component on the left while walking; fixed by the first
        // edge direction, constant along the chain.
        let first = &edges[first_edge];
        let comp_left = if first.v0 == from {
            first.left
        } else {
            first.right
        };
        let comp_right = if first.v0 == from {
            first.right
        } else {
            first.left
        };
        loop {
            visited[current_edge] = true;
            let edge = &edges[current_edge];
            let next_vertex = if edge.v0 == current_vertex {
                edge.v1
            } else {
                edge.v0
            };
            points.push(next_vertex);
            current_vertex = next_vertex;
            if current_vertex == points[0] {
                return (points, comp_left, comp_right, true);
            }
            if is_junction(current_vertex) {
                return (points, comp_left, comp_right, false);
            }
            let next = incident[&current_vertex]
                .iter()
                .cloned()
                .find(|&candidate| candidate != current_edge && pair_of(&edges[candidate]) == pair)
                .expect("degree-2 vertex continues the chain");
            current_edge = next;
        }
    };
    for index in 0..edges.len() {
        if visited[index] {
            continue;
        }
        let edge = &edges[index];
        if is_junction(edge.v0) {
            raw_chains.push(walk(index, edge.v0, &mut visited, &edges, &incident));
        } else if is_junction(edge.v1) {
            raw_chains.push(walk(index, edge.v1, &mut visited, &edges, &incident));
        }
    }
    for index in 0..edges.len() {
        if !visited[index] {
            let from = edges[index].v0;
            raw_chains.push(walk(index, from, &mut visited, &edges, &incident));
        }
    }
    // Fit every chain once.
    let mut chains: Vec<MosaicChain> = Vec::new();
    for (vertices, comp_left, comp_right, closed) in raw_chains {
        let start_vertex = vertices[0];
        let end_vertex = *vertices.last().expect("chain vertices");
        let scaled: Vec<Point> = vertices
            .iter()
            .map(|&(x, y)| transform(x as f64, y as f64))
            .collect();
        let (start, segments) = if closed {
            let loop_pts = &scaled[..scaled.len() - 1];
            if loop_pts.len() < 4 {
                continue;
            }
            let (start, segments) = fit_chain_vtracer(loop_pts, true);
            primitive_optimize(start, &segments)
        } else {
            fit_open_chain(&scaled)
        };
        if segments.is_empty() {
            continue;
        }
        chains.push(MosaicChain {
            start,
            segments,
            comp_left,
            comp_right,
            start_vertex,
            end_vertex,
            closed,
        });
    }
    // Assemble each component's boundary loops from its chains.
    let mut layers: Vec<ColorLayer> = Vec::new();
    let mut segment_count = 0usize;
    let mut order: Vec<usize> = (0..comp_label.len())
        .filter(|&comp| comp_label[comp] != -1)
        .collect();
    // Fills largest first, outline components last.
    order.sort_by_key(|&comp| (comp_label[comp] == -2, std::cmp::Reverse(comp_area[comp])));
    for comp in order {
        let color = if comp_label[comp] == -2 {
            match outline_color {
                Some(color) => color.to_string(),
                None => continue,
            }
        } else {
            hex(&palette[comp_label[comp] as usize])
        };
        // Oriented chain instances for this component.
        struct Oriented {
            start: Point,
            segments: Vec<crate::Segment>,
            start_vertex: (i32, i32),
            end_vertex: (i32, i32),
            closed: bool,
        }
        let mut oriented: Vec<Oriented> = Vec::new();
        for chain in &chains {
            if chain.comp_left == comp {
                oriented.push(Oriented {
                    start: chain.start,
                    segments: chain.segments.clone(),
                    start_vertex: chain.start_vertex,
                    end_vertex: chain.end_vertex,
                    closed: chain.closed,
                });
            } else if chain.comp_right == comp {
                let (start, segments) = reverse_segments(chain.start, &chain.segments);
                oriented.push(Oriented {
                    start,
                    segments,
                    start_vertex: chain.end_vertex,
                    end_vertex: chain.start_vertex,
                    closed: chain.closed,
                });
            }
        }
        let mut path = String::new();
        let mut polygons: Vec<Vec<Point>> = Vec::new();
        let mut used = vec![false; oriented.len()];
        for first in 0..oriented.len() {
            if used[first] {
                continue;
            }
            // Walk one loop.
            let mut loop_segments: Vec<crate::Segment> = Vec::new();
            let loop_start = oriented[first].start;
            let loop_start_vertex = oriented[first].start_vertex;
            let mut current = first;
            loop {
                used[current] = true;
                loop_segments.extend_from_slice(&oriented[current].segments);
                segment_count += oriented[current].segments.len();
                if oriented[current].closed || oriented[current].end_vertex == loop_start_vertex {
                    break;
                }
                let end_vertex = oriented[current].end_vertex;
                // Successor: an unused chain starting here. At a
                // junction several may qualify; keep the component
                // on the same side by taking the sharpest left turn
                // relative to the incoming direction.
                let incoming = {
                    let sampled =
                        sample_segments(oriented[current].start, &oriented[current].segments);
                    let last = *sampled.last().expect("sampled chain");
                    let prev = sampled[sampled.len().saturating_sub(2)];
                    unit((last.0 - prev.0, last.1 - prev.1))
                };
                let mut best: Option<(usize, f64)> = None;
                for (candidate, chain) in oriented.iter().enumerate() {
                    if used[candidate] || chain.start_vertex != end_vertex {
                        continue;
                    }
                    let sampled = sample_segments(chain.start, &chain.segments);
                    let next = sampled[1.min(sampled.len() - 1)];
                    let outgoing = unit((next.0 - chain.start.0, next.1 - chain.start.1));
                    // Cross product: positive = left turn (screen
                    // coordinates, y down). Prefer the most
                    // clockwise continuation around the component.
                    let cross = incoming.0 * outgoing.1 - incoming.1 * outgoing.0;
                    let dot = incoming.0 * outgoing.0 + incoming.1 * outgoing.1;
                    let score = cross.atan2(dot);
                    if best.map(|(_, value)| score < value).unwrap_or(true) {
                        best = Some((candidate, score));
                    }
                }
                match best {
                    Some((next, _)) => current = next,
                    None => break,
                }
            }
            if loop_segments.is_empty() {
                continue;
            }
            if mono_config.compact_path {
                let (q_start, q_segments) =
                    quantize_segments(loop_start, &loop_segments, mono_config.compact_precision);
                path.push_str(&compact_path_data(
                    q_start,
                    &q_segments,
                    mono_config.compact_precision,
                ));
                polygons.push(sample_segments(q_start, &q_segments));
            } else {
                path.push_str(&segments_path_data(loop_start, &loop_segments));
                polygons.push(sample_segments(loop_start, &loop_segments));
            }
        }
        if !path.is_empty() {
            layers.push((color, path, polygons));
        }
    }
    // Merge component layers of the same color into one path element:
    // tiling regions do not care about draw order within a color, and
    // per-component stroke attributes were a visible share of size.
    let mut merged: Vec<ColorLayer> = Vec::new();
    for (color, path, polygons) in layers {
        if let Some(existing) = merged.iter_mut().find(|(c, _, _)| *c == color) {
            existing.1.push_str(&path);
            existing.2.extend(polygons);
        } else {
            merged.push((color, path, polygons));
        }
    }
    (merged, segment_count)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Segment;

    fn ellipse_points(center: Point, a: f64, b: f64, theta: f64, count: usize) -> Vec<Point> {
        let e = Ellipse {
            center,
            a,
            b,
            theta,
            rms: 0.0,
            max_err: 0.0,
        };
        (0..count)
            .map(|i| ellipse_point(&e, i as f64 / count as f64 * 2.0 * std::f64::consts::PI))
            .collect()
    }

    #[test]
    fn ellipse_fit_recovers_parameters() {
        let points = ellipse_points((200.0, 180.0), 90.0, 55.0, 0.6, 72);
        let e = fit_ellipse(&points).expect("fit succeeds");
        assert!((e.center.0 - 200.0).abs() < 1.0);
        assert!((e.center.1 - 180.0).abs() < 1.0);
        assert!((e.a - 90.0).abs() < 2.0);
        assert!((e.b - 55.0).abs() < 2.0);
        assert!(e.rms < 0.1);
    }

    #[test]
    fn oval_loop_becomes_two_arcs() {
        let points = ellipse_points((256.0, 256.0), 100.0, 70.0, -0.4, 36);
        let segments: Vec<Segment> = points[1..]
            .iter()
            .chain(points.first())
            .map(|&p| Segment::Line(p))
            .collect();
        let (_start, optimized) = primitive_optimize(points[0], &segments);
        assert_eq!(optimized.len(), 2);
        assert!(optimized.iter().all(|s| matches!(s, Segment::Arc { .. })));
    }

    #[test]
    fn square_loop_stays_lines() {
        let corners = [
            (100.0, 100.0),
            (300.0, 100.0),
            (300.0, 300.0),
            (100.0, 300.0),
        ];
        let segments: Vec<Segment> = corners[1..]
            .iter()
            .chain(corners.first())
            .map(|&p| Segment::Line(p))
            .collect();
        let (_start, optimized) = primitive_optimize(corners[0], &segments);
        assert!(optimized.iter().all(|s| matches!(s, Segment::Line(_))));
    }

    #[test]
    fn mosaic_neighbours_share_one_boundary() {
        // Two fills sharing a straight vertical boundary: the mosaic
        // fits that boundary once, so both regions' polygons contain
        // the exact same boundary points (one reversed).
        let (w, h) = (40usize, 30usize);
        let label_map: Vec<i32> = (0..w * h)
            .map(|index| if index % w < 20 { 0 } else { 1 })
            .collect();
        let palette = vec![[220.0, 40.0, 40.0], [40.0, 80.0, 220.0]];
        let transform = |x: f64, y: f64| (x, y);
        let (layers, _segments) = mosaic_layers(
            &label_map,
            w,
            h,
            &palette,
            None,
            &transform,
            &MonoConfig::default(),
        );
        assert_eq!(layers.len(), 2);
        for (_color, _path, polygons) in &layers {
            assert_eq!(polygons.len(), 1);
            let boundary: Vec<Point> = polygons[0]
                .iter()
                .cloned()
                .filter(|p| (p.0 - 20.0).abs() < 0.01)
                .collect();
            assert!(boundary.len() >= 2, "shared boundary points present");
            let ys: Vec<f64> = boundary.iter().map(|p| p.1).collect();
            assert!(ys.iter().cloned().fold(f64::MAX, f64::min) <= 0.01);
            assert!(ys.iter().cloned().fold(f64::MIN, f64::max) >= 29.99);
        }
    }
}
