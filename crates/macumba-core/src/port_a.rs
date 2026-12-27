//! Faithful port of the first half of the Python Macumba Mono reference
//! (`stylo_vectorize/mono.py`, lines 126-983, i.e. everything before the
//! Intent DP stage): thresholding, component labelling/cleanup, marching
//! squares, exact boundary tracing, Douglas-Peucker simplification, the
//! legacy/adaptive/Bezier smoothers and the optimal-path polygon DP with
//! selective cubic edge fitting.
//!
//! Porting notes:
//! - All arithmetic is `f64`, with operation order kept as in the Python /
//!   NumPy original wherever practical (sequential sums, first-maximum
//!   `argmax` tie-breaking).
//! - Python scalar `x ** 2` / `x ** 3` go through C `pow`, so they are
//!   ported as `powf(2.0)` / `powf(3.0)`; NumPy array `** 2` is a plain
//!   multiplication (verified) and is ported as `x * x`, while NumPy
//!   `** 3` is `powf(3.0)`.
//! - `math.dist` / `math.hypot` are ported as `f64::hypot`.
//! - Two places where Python iterates a `set` (nondeterministic order)
//!   are made deterministic; see `marching_squares` and
//!   `boundary_loops`.

use crate::{MonoConfig, Point, Segment};
use std::collections::{HashMap, HashSet};

/// Euclidean distance, the port of `math.dist(a, b)`.
fn dist(a: Point, b: Point) -> f64 {
    (a.0 - b.0).hypot(a.1 - b.1)
}

/// Otsu threshold. Returns `argmax(between_class_variance) + 1`, which
/// may be 256; foreground is `gray < threshold`. Returns 128 when no
/// split has a positive denominator (e.g. a uniform image).
pub(crate) fn otsu_threshold(gray: &[u8]) -> u32 {
    let mut histogram = [0.0f64; 256];
    for &value in gray {
        histogram[value as usize] += 1.0;
    }
    let total = gray.len() as f64;
    // probabilities, omega = cumsum(probabilities),
    // means = cumsum(probabilities * arange(256)), all sequential.
    let mut omega = [0.0f64; 256];
    let mut means = [0.0f64; 256];
    let (mut omega_acc, mut means_acc) = (0.0f64, 0.0f64);
    for i in 0..256 {
        let probability = histogram[i] / total;
        omega_acc += probability;
        means_acc += probability * i as f64;
        omega[i] = omega_acc;
        means[i] = means_acc;
    }
    let global_mean = means[255];
    let mut denominator = [0.0f64; 256];
    let mut any_valid = false;
    for i in 0..256 {
        denominator[i] = omega[i] * (1.0 - omega[i]);
        if denominator[i] > 0.0 {
            any_valid = true;
        }
    }
    if !any_valid {
        return 128;
    }
    let mut between_class_variance = [0.0f64; 256];
    for i in 0..256 {
        if denominator[i] > 0.0 {
            // NumPy array `** 2` is a plain multiplication.
            let diff = global_mean * omega[i] - means[i];
            between_class_variance[i] = diff * diff / denominator[i];
        }
    }
    // np.argmax: first maximum wins.
    let mut best = 0usize;
    for i in 1..256 {
        if between_class_variance[i] > between_class_variance[best] {
            best = i;
        }
    }
    best as u32 + 1
}

/// Label 4-connected components and return areas/border-touch flags.
///
/// Run-length labelling with union-find over row runs; this avoids a
/// per-pixel flood fill, which dominated conversion time on 512x512
/// rasters. Labels start at 1 (0 = background) and components are
/// numbered in the order their first run is seen. When
/// `build_labels` is false the returned label image is empty (Python
/// returns `None` there).
pub(crate) fn label_components(
    mask: &[bool],
    w: usize,
    h: usize,
    build_labels: bool,
) -> (Vec<i32>, Vec<usize>, Vec<bool>) {
    let mut labels = if build_labels {
        vec![0i32; w * h]
    } else {
        Vec::new()
    };
    let mut parent: Vec<usize> = Vec::new();
    // (y, x0, x1, provisional id)
    let mut runs: Vec<(usize, usize, usize, usize)> = Vec::new();

    fn find(parent: &mut [usize], mut item: usize) -> usize {
        while parent[item] != item {
            parent[item] = parent[parent[item]];
            item = parent[item];
        }
        item
    }

    // Runs are generated row by row, exactly as the padded-transition
    // scan in Python enumerates them: (y, x0, x1) with x1 exclusive.
    let mut previous: Vec<(usize, usize, usize)> = Vec::new(); // x0, x1, provisional id
    let mut current: Vec<(usize, usize, usize)> = Vec::new();
    let mut current_y: isize = -2;
    let mut prev_index = 0usize;
    for y in 0..h {
        let mut x = 0usize;
        while x < w {
            if !mask[y * w + x] {
                x += 1;
                continue;
            }
            let x0 = x;
            while x < w && mask[y * w + x] {
                x += 1;
            }
            let x1 = x;
            if y as isize != current_y {
                previous = if y as isize == current_y + 1 {
                    std::mem::take(&mut current)
                } else {
                    current.clear();
                    Vec::new()
                };
                current_y = y as isize;
                prev_index = 0;
            }
            let provisional = parent.len();
            parent.push(provisional);
            while prev_index < previous.len() && previous[prev_index].1 <= x0 {
                prev_index += 1;
            }
            let mut scan = prev_index;
            while scan < previous.len() && previous[scan].0 < x1 {
                let other = previous[scan].2;
                let mut root = other;
                while parent[root] != root {
                    parent[root] = parent[parent[root]];
                    root = parent[root];
                }
                if root != provisional {
                    // provisional is its own root at creation; later unions
                    // in this row may have attached it under a smaller root.
                    let mut own = provisional;
                    while parent[own] != own {
                        parent[own] = parent[parent[own]];
                        own = parent[own];
                    }
                    if own != root {
                        parent[own.max(root)] = own.min(root);
                    }
                }
                scan += 1;
            }
            runs.push((y, x0, x1, provisional));
            current.push((x0, x1, provisional));
        }
    }

    let mut compact: HashMap<usize, i32> = HashMap::new();
    let mut areas: Vec<usize> = Vec::new();
    let mut touches_border: Vec<bool> = Vec::new();
    for &(y, x0, x1, provisional) in &runs {
        let root = find(&mut parent, provisional);
        let label = match compact.get(&root) {
            Some(&label) => label,
            None => {
                let label = areas.len() as i32 + 1;
                compact.insert(root, label);
                areas.push(0);
                touches_border.push(false);
                label
            }
        };
        if build_labels {
            labels[y * w + x0..y * w + x1].fill(label);
        }
        areas[label as usize - 1] += x1 - x0;
        if y == 0 || y == h - 1 || x0 == 0 || x1 == w {
            touches_border[label as usize - 1] = true;
        }
    }
    (labels, areas, touches_border)
}

/// Areas/border flags only; skips building the label image.
pub(crate) fn component_stats(mask: &[bool], w: usize, h: usize) -> (Vec<usize>, Vec<bool>) {
    let (_, areas, touches) = label_components(mask, w, h, false);
    (areas, touches)
}

/// Heuristic semantic detail: elongated line or compact eye/window.
pub(crate) fn structured_region(region: &[bool], w: usize, h: usize, area: usize) -> bool {
    if area < 4 {
        return false;
    }
    let (mut min_x, mut min_y) = (usize::MAX, usize::MAX);
    let (mut max_x, mut max_y) = (0usize, 0usize);
    let mut any = false;
    for y in 0..h {
        for x in 0..w {
            if region[y * w + x] {
                any = true;
                min_x = min_x.min(x);
                max_x = max_x.max(x);
                min_y = min_y.min(y);
                max_y = max_y.max(y);
            }
        }
    }
    if !any {
        // Python raises on the empty nonzero max; only reachable with
        // an inconsistent `area`, so report "not structured".
        return false;
    }
    let height = max_y - min_y + 1;
    let width = max_x - min_x + 1;
    let elongation = height.max(width) as f64 / height.min(width).max(1) as f64;
    let fill = area as f64 / (height * width) as f64;
    (height.max(width) >= 5 && elongation >= 2.0) || (height.min(width) >= 2 && fill >= 0.45)
}

/// Metrics returned by [`clean_mask`], mirroring the Python dict.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) struct CleanMetrics {
    pub(crate) component_count: usize,
    pub(crate) hole_count: usize,
    pub(crate) removed_component_count: usize,
    pub(crate) filled_hole_count: usize,
    pub(crate) protected_component_count: usize,
    pub(crate) protected_hole_count: usize,
}

/// Remove foreground components smaller than `min_component_area` and
/// fill holes (background components not touching the border) smaller
/// than `min_hole_area`. With `protect_details`, small but structured
/// regions (see [`structured_region`]) are kept instead.
pub(crate) fn clean_mask(
    mask: &[bool],
    w: usize,
    h: usize,
    min_component_area: u32,
    min_hole_area: u32,
    protect_details: bool,
) -> (Vec<bool>, CleanMetrics) {
    let (labels, areas, _) = label_components(mask, w, h, true);
    let mut removed = 0usize;
    let mut protected_components = 0usize;
    let mut keep = vec![true; areas.len() + 1];
    for (index, &area) in areas.iter().enumerate() {
        let label = index + 1;
        if area < min_component_area as usize {
            if protect_details {
                let region: Vec<bool> = labels.iter().map(|&value| value == label as i32).collect();
                if structured_region(&region, w, h, area) {
                    protected_components += 1;
                    continue;
                }
            }
            keep[label] = false;
            removed += 1;
        }
    }
    let mut cleaned: Vec<bool> = mask
        .iter()
        .zip(&labels)
        .map(|(&pixel, &label)| pixel && keep[label as usize])
        .collect();

    let inverted: Vec<bool> = cleaned.iter().map(|&pixel| !pixel).collect();
    let (background_labels, background_areas, touches_border) =
        label_components(&inverted, w, h, true);
    let mut filled = 0usize;
    let mut holes = 0usize;
    let mut protected_holes = 0usize;
    let mut fill = vec![false; background_areas.len() + 1];
    for (index, (&area, &border)) in background_areas.iter().zip(&touches_border).enumerate() {
        let label = index + 1;
        if border {
            continue;
        }
        if area < min_hole_area as usize {
            if protect_details {
                let region: Vec<bool> = background_labels
                    .iter()
                    .map(|&value| value == label as i32)
                    .collect();
                if structured_region(&region, w, h, area) {
                    protected_holes += 1;
                    holes += 1;
                    continue;
                }
            }
            fill[label] = true;
            filled += 1;
        } else {
            holes += 1;
        }
    }
    if filled > 0 {
        cleaned = cleaned
            .iter()
            .zip(&background_labels)
            .map(|(&pixel, &label)| pixel || fill[label as usize])
            .collect();
    }
    let (_, component_areas, _) = label_components(&cleaned, w, h, false);
    (
        cleaned,
        CleanMetrics {
            component_count: component_areas.len(),
            hole_count: holes,
            removed_component_count: removed,
            filled_hole_count: filled,
            protected_component_count: protected_components,
            protected_hole_count: protected_holes,
        },
    )
}

/// Trace closed iso-contours around a binary mask (marching squares).
///
/// Python collects the cell segments into a `set` of `frozenset`s and
/// starts each loop from `next(iter(unused))`, so loop order, loop
/// start point and direction are nondeterministic there. Here the
/// semantics are preserved but deterministically: loops start from
/// the first unused segment in generation (row-major cell) order,
/// oriented as generated. The candidate choice at each vertex keeps
/// Python's adjacency insertion order.
pub(crate) fn marching_squares(mask: &[bool], w: usize, h: usize) -> Vec<Vec<Point>> {
    // Padded mask lookup: padded[y][x] is mask[y-1][x-1], false outside.
    let padded = |x: isize, y: isize| -> bool {
        let (mx, my) = (x - 1, y - 1);
        mx >= 0
            && my >= 0
            && (mx as usize) < w
            && (my as usize) < h
            && mask[my as usize * w + mx as usize]
    };
    let mut segments: Vec<(Point, Point)> = Vec::new();

    // Edge midpoints for a cell whose corners are:
    //   a b
    //   c d
    // Coordinates use pixel-corner space, so a filled pixel spans one unit.
    for y in 0..=h {
        for x in 0..=w {
            let (xi, yi) = (x as isize, y as isize);
            let a = padded(xi, yi);
            let b = padded(xi + 1, yi);
            let c = padded(xi, yi + 1);
            let d = padded(xi + 1, yi + 1);
            let case = ((a as u8) << 3) | ((b as u8) << 2) | ((d as u8) << 1) | (c as u8);
            if case == 0 || case == 15 {
                continue;
            }
            let top = (x as f64 + 0.5, y as f64);
            let right = (x as f64 + 1.0, y as f64 + 0.5);
            let bottom = (x as f64 + 0.5, y as f64 + 1.0);
            let left = (x as f64, y as f64 + 0.5);
            match case {
                1 => segments.push((left, bottom)),
                2 => segments.push((bottom, right)),
                3 => segments.push((left, right)),
                4 => segments.push((top, right)),
                5 => {
                    segments.push((left, top));
                    segments.push((bottom, right));
                }
                6 => segments.push((top, bottom)),
                7 => segments.push((left, top)),
                8 => segments.push((left, top)),
                9 => segments.push((top, bottom)),
                10 => {
                    segments.push((top, right));
                    segments.push((left, bottom));
                }
                11 => segments.push((top, right)),
                12 => segments.push((left, right)),
                13 => segments.push((bottom, right)),
                14 => segments.push((left, bottom)),
                _ => unreachable!(),
            }
        }
    }

    // Coordinates are multiples of 0.5, so doubling gives exact keys.
    fn key(point: Point) -> (i64, i64) {
        ((point.0 * 2.0) as i64, (point.1 * 2.0) as i64)
    }
    fn segment_key(start: Point, end: Point) -> ((i64, i64), (i64, i64)) {
        let (a, b) = (key(start), key(end));
        if a <= b {
            (a, b)
        } else {
            (b, a)
        }
    }

    let mut adjacency: HashMap<(i64, i64), Vec<Point>> = HashMap::new();
    for &(start, end) in &segments {
        adjacency.entry(key(start)).or_default().push(end);
        adjacency.entry(key(end)).or_default().push(start);
    }

    let mut unused: HashSet<((i64, i64), (i64, i64))> = segments
        .iter()
        .map(|&(start, end)| segment_key(start, end))
        .collect();
    let mut loops: Vec<Vec<Point>> = Vec::new();
    // First unused segment in generation order; the pointer only moves
    // forward because a consumed segment stays consumed.
    let mut next_start = 0usize;
    while !unused.is_empty() {
        while next_start < segments.len()
            && !unused.contains(&segment_key(segments[next_start].0, segments[next_start].1))
        {
            next_start += 1;
        }
        if next_start >= segments.len() {
            break;
        }
        let (start, mut current) = segments[next_start];
        unused.remove(&segment_key(start, current));
        let mut loop_points = vec![start, current];
        let mut previous = start;
        while current != start {
            let next_point = adjacency.get(&key(current)).and_then(|candidates| {
                candidates.iter().copied().find(|&point| {
                    point != previous && unused.contains(&segment_key(current, point))
                })
            });
            let Some(next_point) = next_point else {
                break;
            };
            unused.remove(&segment_key(current, next_point));
            previous = current;
            current = next_point;
            if current != start {
                loop_points.push(current);
            }
        }
        if loop_points.len() >= 3 {
            // Remove padding and convert edge-midpoint coordinates to
            // pixel-corner coordinates.
            loops.push(
                loop_points
                    .iter()
                    .map(|&(x, y)| (x - 0.5, y - 0.5))
                    .collect(),
            );
        }
    }
    loops
}

/// Trace exact pixel-edge boundary loops of a binary mask.
///
/// Every exposed pixel side becomes a directed edge with the foreground
/// on its right (screen coordinates, y down), so outer loops run
/// clockwise and hole loops counter-clockwise. At vertices where
/// foreground pixels touch only diagonally, the successor edge is
/// chosen by preferring a right turn, then straight, then left, which
/// keeps such components in separate loops. Coordinates are pixel
/// corners: a filled pixel (x, y) spans [x, x+1] x [y, y+1].
///
/// Edges are generated exactly as in Python: boundary pixels in
/// row-major order, and for each pixel its top, right, bottom and
/// left exposed sides in that order. Python then starts each loop
/// from `next(iter(unused))` over a `set`, which is nondeterministic;
/// here each loop deterministically starts from the lexicographically
/// smallest unused edge `(start, end)`. This choice fixes loop order
/// and each loop's start point and must be verified against the
/// golden fixtures (the rule may need to change for parity).
/// CPython tuple hash for integer-valued float coordinates, so the
/// boundary-loop start order matches the Python reference exactly
/// (it iterates a `set` of edges). Verified against CPython 3.12.
fn py_tuple_hash(lanes: &[i64]) -> u64 {
    const P1: u64 = 11400714785074694791;
    const P2: u64 = 14029467366897019727;
    const P5: u64 = 2870177450012600261;
    let mut acc = P5;
    for &lane in lanes {
        acc = acc.wrapping_add((lane as u64).wrapping_mul(P2));
        acc = acc.rotate_left(31);
        acc = acc.wrapping_mul(P1);
    }
    acc = acc.wrapping_add((lanes.len() as u64) ^ (P5 ^ 3527539));
    if acc == u64::MAX {
        1546275796
    } else {
        acc
    }
}

fn py_edge_hash(edge: ((i64, i64), (i64, i64))) -> u64 {
    let start = py_tuple_hash(&[edge.0 .0, edge.0 .1]) as i64;
    let end = py_tuple_hash(&[edge.1 .0, edge.1 .1]) as i64;
    py_tuple_hash(&[start, end])
}

/// Minimal simulation of a CPython `set` of edges: same table growth,
/// probing and iteration order, so loop starts match the reference.
#[allow(clippy::type_complexity)]
struct PyEdgeSet {
    table: Vec<Option<((i64, i64), (i64, i64))>>,
    dummy: Vec<bool>,
    fill: usize,
    used: usize,
}

impl PyEdgeSet {
    fn new() -> Self {
        Self {
            table: vec![None; 8],
            dummy: vec![false; 8],
            fill: 0,
            used: 0,
        }
    }
    fn slot(&self, edge: ((i64, i64), (i64, i64))) -> usize {
        // CPython set_lookkey: 9 linear probes, then perturbed jump.
        let mask = self.table.len() - 1;
        let hash = py_edge_hash(edge);
        let mut i = (hash as usize) & mask;
        let mut perturb = hash;
        loop {
            let probes = if i + 9 <= mask { 9 } else { 0 };
            for j in 0..=probes {
                let at = i + j;
                match self.table[at] {
                    None if !self.dummy[at] => return at,
                    Some(e) if e == edge => return at,
                    _ => {}
                }
            }
            perturb >>= 5;
            i = (i
                .wrapping_mul(5)
                .wrapping_add(1)
                .wrapping_add(perturb as usize))
                & mask;
        }
    }
    fn insert(&mut self, edge: ((i64, i64), (i64, i64))) {
        // CPython set_add_entry: probe first (9 linear probes, then
        // perturbed jumps), remembering the first dummy slot; resize
        // after inserting into a fresh slot when fill*5 >= mask*3.
        let mask = self.table.len() - 1;
        let hash = py_edge_hash(edge);
        let mut i = (hash as usize) & mask;
        let mut perturb = hash;
        let mut freeslot: Option<usize> = None;
        loop {
            let probes = if i + 9 <= mask { 9 } else { 0 };
            for j in 0..=probes {
                let at = i + j;
                match self.table[at] {
                    None if !self.dummy[at] => {
                        if let Some(free) = freeslot {
                            self.dummy[free] = false;
                            self.table[free] = Some(edge);
                            self.used += 1;
                        } else {
                            self.table[at] = Some(edge);
                            self.fill += 1;
                            self.used += 1;
                            if self.fill * 5 >= mask * 3 {
                                self.grow();
                            }
                        }
                        return;
                    }
                    None => {
                        if freeslot.is_none() {
                            freeslot = Some(at);
                        }
                    }
                    Some(e) if e == edge => return,
                    _ => {}
                }
            }
            perturb >>= 5;
            i = (i
                .wrapping_mul(5)
                .wrapping_add(1)
                .wrapping_add(perturb as usize))
                & mask;
        }
    }
    fn grow(&mut self) {
        let minused = if self.used > 50000 {
            self.used * 2
        } else {
            self.used * 4
        };
        let mut size = 8usize;
        while size <= minused {
            size <<= 1;
        }
        let old: Vec<_> = self.table.iter().flatten().copied().collect();
        self.table = vec![None; size];
        self.dummy = vec![false; size];
        self.fill = 0;
        self.used = 0;
        for edge in old {
            let i = self.slot(edge);
            self.table[i] = Some(edge);
            self.fill += 1;
            self.used += 1;
        }
    }
    fn contains(&self, edge: &((i64, i64), (i64, i64))) -> bool {
        self.table[self.slot(*edge)] == Some(*edge)
    }
    fn remove(&mut self, edge: &((i64, i64), (i64, i64))) {
        let i = self.slot(*edge);
        if self.table[i] == Some(*edge) {
            self.table[i] = None;
            self.dummy[i] = true;
            self.used -= 1;
        }
    }
    fn first(&self) -> Option<((i64, i64), (i64, i64))> {
        self.table.iter().flatten().next().copied()
    }
}

pub(crate) fn boundary_loops(mask: &[bool], w: usize, h: usize) -> Vec<Vec<Point>> {
    type GridPoint = (i64, i64);
    type Edge = (GridPoint, GridPoint);

    let fg = |x: isize, y: isize| -> bool {
        x >= 0
            && y >= 0
            && (x as usize) < w
            && (y as usize) < h
            && mask[y as usize * w + x as usize]
    };

    let mut edges_from: HashMap<GridPoint, Vec<Edge>> = HashMap::new();
    let mut unused = PyEdgeSet::new();
    macro_rules! add {
        ($start:expr, $end:expr) => {{
            let edge: Edge = ($start, $end);
            edges_from.entry(edge.0).or_default().push(edge);
            unused.insert(edge);
        }};
    }

    for y in 0..h {
        for x in 0..w {
            let (xi, yi) = (x as isize, y as isize);
            if !fg(xi, yi) {
                continue;
            }
            // Interior pixels (all four neighbours foreground) emit no
            // edges; Python filters them out before this loop.
            let interior = fg(xi, yi - 1) && fg(xi, yi + 1) && fg(xi - 1, yi) && fg(xi + 1, yi);
            if interior {
                continue;
            }
            let (gx, gy) = (x as i64, y as i64);
            if !fg(xi, yi - 1) {
                add!((gx, gy), (gx + 1, gy));
            }
            if !fg(xi + 1, yi) {
                add!((gx + 1, gy), (gx + 1, gy + 1));
            }
            if !fg(xi, yi + 1) {
                add!((gx + 1, gy + 1), (gx, gy + 1));
            }
            if !fg(xi - 1, yi) {
                add!((gx, gy + 1), (gx, gy));
            }
        }
    }

    fn direction(edge: Edge) -> i64 {
        match (edge.1 .0 - edge.0 .0, edge.1 .1 - edge.0 .1) {
            (1, 0) => 0,
            (0, 1) => 1,
            (-1, 0) => 2,
            (0, -1) => 3,
            _ => unreachable!(),
        }
    }
    // turn_rank = {1: 0, 0: 1, 3: 2, 2: 3}  # right, straight, left, back
    const TURN_RANK: [i64; 4] = [1, 0, 3, 2];

    let mut loops: Vec<Vec<Point>> = Vec::new();
    while let Some(edge) = unused.first() {
        unused.remove(&edge);
        let start = edge.0;
        let mut loop_points: Vec<GridPoint> = vec![start];
        let mut current = edge;
        while current.1 != start {
            loop_points.push(current.1);
            let heading = direction(current);
            // min(candidates, key=rank): first candidate wins ties, in
            // edge-generation order.
            let mut best: Option<Edge> = None;
            let mut best_rank = i64::MAX;
            if let Some(candidates) = edges_from.get(&current.1) {
                for &candidate in candidates {
                    if !unused.contains(&candidate) {
                        continue;
                    }
                    let rank = TURN_RANK[((direction(candidate) - heading).rem_euclid(4)) as usize];
                    if rank < best_rank {
                        best_rank = rank;
                        best = Some(candidate);
                    }
                }
            }
            let Some(next) = best else {
                break;
            };
            current = next;
            unused.remove(&current);
        }
        if loop_points.len() >= 4 {
            loops.push(
                loop_points
                    .iter()
                    .map(|&(x, y)| (x as f64, y as f64))
                    .collect(),
            );
        }
    }
    loops
}

/// Distance from `point` to the segment `start`-`end`.
#[allow(clippy::manual_clamp)] // Python max/min NaN semantics, unlike clamp
pub(crate) fn distance_to_segment(point: Point, start: Point, end: Point) -> f64 {
    if start == end {
        return dist(point, start);
    }
    let (vx, vy) = (end.0 - start.0, end.1 - start.1);
    let (wx, wy) = (point.0 - start.0, point.1 - start.1);
    // max(0.0, min(1.0, ...))
    let t = ((wx * vx + wy * vy) / (vx * vx + vy * vy))
        .min(1.0)
        .max(0.0);
    let projection = (start.0 + t * vx, start.1 + t * vy);
    dist(point, projection)
}

/// Douglas-Peucker simplification of an open chain.
pub(crate) fn simplify_open(points: &[Point], epsilon: f64) -> Vec<Point> {
    if points.len() <= 2 || epsilon <= 0.0 {
        return points.to_vec();
    }
    let (start, end) = (points[0], points[points.len() - 1]);
    let distances: Vec<f64> = points
        .iter()
        .map(|&point| distance_to_segment(point, start, end))
        .collect();
    // np.argmax: first maximum wins.
    let mut index = 0usize;
    for i in 1..distances.len() {
        if distances[i] > distances[index] {
            index = i;
        }
    }
    if distances[index] <= epsilon {
        return vec![start, end];
    }
    let mut left = simplify_open(&points[..=index], epsilon);
    left.truncate(left.len().saturating_sub(1));
    left.extend(simplify_open(&points[index..], epsilon));
    left
}

/// Douglas-Peucker simplification of a closed loop: split the ring at
/// two distant points, then simplify both chains.
pub(crate) fn simplify_closed(points: &[Point], epsilon: f64) -> Vec<Point> {
    if points.len() <= 4 || epsilon <= 0.0 {
        return points.to_vec();
    }
    let first = 0usize;
    // max(range(len(points)), key=...): first maximum wins.
    let mut second = 0usize;
    let mut second_distance = dist(points[first], points[0]);
    for i in 1..points.len() {
        let distance = dist(points[first], points[i]);
        if distance > second_distance {
            second_distance = distance;
            second = i;
        }
    }
    let chain_a = &points[first..=second];
    let mut chain_b: Vec<Point> = points[second..].to_vec();
    chain_b.extend_from_slice(&points[..=first]);
    let mut simplified = simplify_open(chain_a, epsilon);
    simplified.truncate(simplified.len().saturating_sub(1));
    let mut simplified_b = simplify_open(&chain_b, epsilon);
    simplified_b.truncate(simplified_b.len().saturating_sub(1));
    simplified.extend(simplified_b);
    if simplified.len() >= 3 {
        simplified
    } else {
        points.to_vec()
    }
}

/// Format a coordinate the Python way: `round(value, 2)`, integers
/// without a decimal point, otherwise two decimals with trailing
/// zeros stripped. Python's rounding is round-half-even on the exact
/// binary value, which Rust's `{:.2}` formatting also performs, so
/// formatting then stripping is equivalent (including `-0` -> `0`).
pub(crate) fn format_number(value: f64) -> String {
    if !value.is_finite() {
        // Python: f"{round(inf, 2):.2f}" == "inf", likewise "-inf"/"nan".
        return if value.is_nan() {
            "nan".to_string()
        } else if value > 0.0 {
            "inf".to_string()
        } else {
            "-inf".to_string()
        };
    }
    let formatted = format!("{value:.2}");
    let trimmed = formatted.trim_end_matches('0').trim_end_matches('.');
    if trimmed == "-0" {
        "0".to_string()
    } else {
        trimmed.to_string()
    }
}

/// Interior angle at `point`, in degrees; 180 for a degenerate side.
#[allow(clippy::manual_clamp)] // Python max/min NaN semantics, unlike clamp
pub(crate) fn angle_degrees(previous: Point, point: Point, following: Point) -> f64 {
    let v1 = (previous.0 - point.0, previous.1 - point.1);
    let v2 = (following.0 - point.0, following.1 - point.1);
    let n1 = v1.0.hypot(v1.1);
    let n2 = v2.0.hypot(v2.1);
    if n1 == 0.0 || n2 == 0.0 {
        return 180.0;
    }
    // max(-1.0, min(1.0, ...))
    let cosine = ((v1.0 * v2.0 + v1.1 * v2.1) / (n1 * n2)).min(1.0).max(-1.0);
    cosine.acos().to_degrees()
}

/// Whether `points[index]` is a corner under the config (Python's
/// `points[index - 1]` wraps to the last point for `index == 0`).
pub(crate) fn is_corner(points: &[Point], index: usize, config: &MonoConfig) -> bool {
    if !config.corner_detection {
        return false;
    }
    let count = points.len();
    let angle = angle_degrees(
        points[(index + count - 1) % count],
        points[index],
        points[(index + 1) % count],
    );
    angle <= config.corner_angle
}

/// The polygon itself as line segments, closing back to the start.
pub(crate) fn polygon_segments(points: &[Point]) -> (Point, Vec<Segment>) {
    let segments = points[1..]
        .iter()
        .chain(&points[..1])
        .map(|&point| Segment::Line(point))
        .collect();
    (points[0], segments)
}

/// Legacy smoothing: quadratic curves through the edge midpoints,
/// with the polygon vertices as control points.
pub(crate) fn legacy_smooth_segments(points: &[Point]) -> (Point, Vec<Segment>) {
    let count = points.len();
    let midpoints: Vec<Point> = (0..count)
        .map(|i| {
            (
                (points[i].0 + points[(i + 1) % count].0) / 2.0,
                (points[i].1 + points[(i + 1) % count].1) / 2.0,
            )
        })
        .collect();
    let mut segments: Vec<Segment> = Vec::new();
    for (offset, &point) in points[1..].iter().chain(&points[..1]).enumerate() {
        let index = offset + 1;
        segments.push(Segment::Quad(point, midpoints[index % midpoints.len()]));
    }
    (midpoints[0], segments)
}

/// Round only a bounded neighbourhood of each non-corner vertex.
///
/// The cut distance grows for shallow, arc-like turns and shrinks for
/// sharper turns. When segment-length smoothing is enabled, long
/// straight edges receive proportionally less rounding than short arc
/// segments. `max_curve_offset` bounds how far the quadratic curve may
/// pull away from the simplified polygon, preventing large masses
/// from collapsing.
#[allow(clippy::manual_clamp)] // Python max/min NaN semantics, unlike clamp
pub(crate) fn adaptive_smooth_segments(
    points: &[Point],
    config: &MonoConfig,
) -> (Point, Vec<Segment>) {
    let count = points.len();
    let mut cuts: Vec<(Point, Point, bool)> = Vec::new();
    for (index, &point) in points.iter().enumerate() {
        let previous = points[(index + count - 1) % count];
        let following = points[(index + 1) % count];
        let len_prev = dist(previous, point);
        let len_next = dist(point, following);
        let angle = angle_degrees(previous, point, following);
        let corner = is_corner(points, index, config);
        if corner {
            cuts.push((point, point, true));
            continue;
        }

        // 180 degrees = straight/arc-like, corner_angle = sharpest rounded.
        let span = (180.0 - config.corner_angle).max(1.0);
        // max(0.0, min(1.0, ...))
        let shallowness = ((angle - config.corner_angle) / span).min(1.0).max(0.0);
        let mut proportion = 0.12 + 0.30 * shallowness;
        if config.segment_length_smoothing {
            let shortest = len_prev.min(len_next);
            // Short segments are usually samples of an arc; long segments
            // are deliberate straight walls and should stay mostly straight.
            // max(0.25, min(1.0, 18.0 / max(shortest, 1.0)))
            let length_factor = (18.0 / shortest.max(1.0)).min(1.0).max(0.25);
            proportion *= length_factor;
        }
        let mut cut = len_prev.min(len_next) * proportion;
        if config.limit_curve_offset {
            // For a quadratic curve, maximum deviation from the vertex is
            // roughly cut * sin(turn/2) / 2. Solve conservatively for cut.
            let turn = (180.0 - angle).max(1.0).to_radians();
            let denominator = ((turn / 2.0).sin() / 2.0).max(0.08);
            cut = cut.min(config.max_curve_offset / denominator);
        }
        // max(0.0, min(cut, len_prev * 0.49, len_next * 0.49))
        cut = cut.min(len_prev * 0.49).min(len_next * 0.49).max(0.0);

        fn toward(point: Point, target: Point, distance: f64) -> Point {
            let length = dist(point, target);
            if length == 0.0 {
                return point;
            }
            let ratio = distance / length;
            (
                point.0 + (target.0 - point.0) * ratio,
                point.1 + (target.1 - point.1) * ratio,
            )
        }

        cuts.push((
            toward(point, previous, cut),
            toward(point, following, cut),
            false,
        ));
    }

    let start = cuts[0].1;
    let mut segments: Vec<Segment> = Vec::new();
    for index in 1..=count {
        let vertex_index = index % count;
        let (before, after, corner) = cuts[vertex_index];
        let point = points[vertex_index];
        if corner {
            segments.push(Segment::Line(point));
        } else {
            segments.push(Segment::Line(before));
            segments.push(Segment::Quad(point, after));
        }
    }
    (start, segments)
}

/// Unit vector in the direction of `vector`; `(1, 0)` for zero.
pub(crate) fn unit(vector: Point) -> Point {
    let length = vector.0.hypot(vector.1);
    if length == 0.0 {
        return (1.0, 0.0);
    }
    (vector.0 / length, vector.1 / length)
}

/// Bernstein coefficients for t = 0..1 in `steps` intervals.
///
/// Computed with the same float operations as [`cubic_point`] so
/// sampled points are bit-identical to the scalar version. (Python
/// precomputes `_CUBIC_BASIS_24/32/40`; here the basis is rebuilt per
/// call, which is cheap at these sizes.)
pub(crate) fn cubic_basis(steps: usize) -> Vec<[f64; 4]> {
    assert!(steps > 0, "cubic_basis: steps must be positive");
    let mut basis = Vec::with_capacity(steps + 1);
    for index in 0..=steps {
        let t = index as f64 / steps as f64;
        let mt = 1.0 - t;
        basis.push([
            mt.powf(3.0),
            3.0 * mt.powf(2.0) * t,
            3.0 * mt * t.powf(2.0),
            t.powf(3.0),
        ]);
    }
    basis
}

/// Sample a cubic Bezier at `steps` intervals (`steps + 1` points).
/// This is the counterpart of Python's `_cubic_samples(p0, p1, p2,
/// p3, basis)`, taking the step count instead of a precomputed basis.
pub(crate) fn cubic_samples(
    p0: Point,
    p1: Point,
    p2: Point,
    p3: Point,
    steps: usize,
) -> Vec<Point> {
    cubic_basis(steps)
        .iter()
        .map(|basis| {
            (
                basis[0] * p0.0 + basis[1] * p1.0 + basis[2] * p2.0 + basis[3] * p3.0,
                basis[0] * p0.1 + basis[1] * p1.1 + basis[2] * p2.1 + basis[3] * p3.1,
            )
        })
        .collect()
}

/// Point on a cubic Bezier at parameter `t`.
pub(crate) fn cubic_point(p0: Point, p1: Point, p2: Point, p3: Point, t: f64) -> Point {
    let mt = 1.0 - t;
    (
        mt.powf(3.0) * p0.0
            + 3.0 * mt.powf(2.0) * t * p1.0
            + 3.0 * mt * t.powf(2.0) * p2.0
            + t.powf(3.0) * p3.0,
        mt.powf(3.0) * p0.1
            + 3.0 * mt.powf(2.0) * t * p1.1
            + 3.0 * mt * t.powf(2.0) * p2.1
            + t.powf(3.0) * p3.1,
    )
}

/// Fit cubic Bezier segment(s) to a chain with fixed endpoint
/// tangents, splitting at the worst point while the error exceeds
/// `tolerance` (Python's `depth` defaults to 0).
pub(crate) fn fit_cubic_chain(
    chain: &[Point],
    start_tangent: Point,
    end_tangent: Point,
    tolerance: f64,
    depth: usize,
) -> Vec<Segment> {
    if chain.len() <= 2 {
        return vec![Segment::Line(chain[chain.len() - 1])];
    }
    let (p0, p3) = (chain[0], chain[chain.len() - 1]);
    let chord = dist(p0, p3);
    if chord == 0.0 {
        return vec![Segment::Line(p3)];
    }

    // Chord-length parameterisation and Schneider-style least squares
    // for the two control-point distances along the endpoint tangents.
    let mut lengths = vec![0.0f64];
    for pair in chain.windows(2) {
        lengths.push(lengths[lengths.len() - 1] + dist(pair[0], pair[1]));
    }
    // lengths[-1] or 1.0
    let total = if lengths[lengths.len() - 1] == 0.0 {
        1.0
    } else {
        lengths[lengths.len() - 1]
    };
    let ts: Vec<f64> = lengths.iter().map(|value| value / total).collect();
    let t1 = unit(start_tangent);
    let t2 = unit(end_tangent);
    let (mut c00, mut c01, mut c11, mut x0, mut x1) = (0.0, 0.0, 0.0, 0.0, 0.0);
    for (point, &t) in chain.iter().zip(&ts) {
        let mt = 1.0 - t;
        let (b0, b1, b2, b3) = (
            mt.powf(3.0),
            3.0 * mt.powf(2.0) * t,
            3.0 * mt * t.powf(2.0),
            t.powf(3.0),
        );
        let a1 = (t1.0 * b1, t1.1 * b1);
        let a2 = (t2.0 * b2, t2.1 * b2);
        let tmp = (
            point.0 - (b0 + b1) * p0.0 - (b2 + b3) * p3.0,
            point.1 - (b0 + b1) * p0.1 - (b2 + b3) * p3.1,
        );
        c00 += a1.0 * a1.0 + a1.1 * a1.1;
        c01 += a1.0 * a2.0 + a1.1 * a2.1;
        c11 += a2.0 * a2.0 + a2.1 * a2.1;
        x0 += a1.0 * tmp.0 + a1.1 * tmp.1;
        x1 += a2.0 * tmp.0 + a2.1 * tmp.1;
    }
    let determinant = c00 * c11 - c01 * c01;
    let (mut alpha1, mut alpha2) = if determinant.abs() < 1e-9 {
        (chord / 3.0, chord / 3.0)
    } else {
        (
            (x0 * c11 - x1 * c01) / determinant,
            (c00 * x1 - c01 * x0) / determinant,
        )
    };
    // Keep control points sane; wild handles are what distort large masses.
    let limit = chord * 0.75;
    // max(0.0, min(limit, alpha))
    alpha1 = alpha1.min(limit).max(0.0);
    alpha2 = alpha2.min(limit).max(0.0);
    let p1 = (p0.0 + t1.0 * alpha1, p0.1 + t1.1 * alpha1);
    let p2 = (p3.0 + t2.0 * alpha2, p3.1 + t2.1 * alpha2);

    let errors: Vec<f64> = chain
        .iter()
        .zip(&ts)
        .map(|(&point, &t)| dist(point, cubic_point(p0, p1, p2, p3, t)))
        .collect();
    let mut split = 0usize;
    for i in 1..errors.len() {
        if errors[i] > errors[split] {
            split = i;
        }
    }
    let max_error = errors[split];
    if max_error > tolerance && split > 0 && split < chain.len() - 1 && depth < 8 {
        let split_tangent = unit((
            chain[split + 1].0 - chain[split - 1].0,
            chain[split + 1].1 - chain[split - 1].1,
        ));
        let mut segments = fit_cubic_chain(
            &chain[..=split],
            start_tangent,
            (-split_tangent.0, -split_tangent.1),
            tolerance,
            depth + 1,
        );
        segments.extend(fit_cubic_chain(
            &chain[split..],
            split_tangent,
            end_tangent,
            tolerance,
            depth + 1,
        ));
        return segments;
    }
    vec![Segment::Cubic(p1, p2, p3)]
}

/// Fit cubic Beziers to the dense loop between simplified vertices,
/// falling back to adaptive smoothing when the correspondence between
/// dense and simplified points cannot be recovered.
pub(crate) fn bezier_segments(
    dense: &[Point],
    simplified: &[Point],
    config: &MonoConfig,
) -> (Point, Vec<Segment>) {
    if dense.len() < 4 || simplified.len() < 3 {
        return adaptive_smooth_segments(simplified, config);
    }

    // Simplified vertices come from the dense loop; recover their
    // indices monotonically so each dense chain can be fitted
    // independently.
    let mut indices: Vec<usize> = Vec::new();
    let mut search_from = 0usize;
    let mut doubled: Vec<Point> = dense.to_vec();
    doubled.extend_from_slice(dense);
    for &point in simplified {
        // min(range(...), key=dist): first minimum wins.
        let mut best_index = search_from;
        let mut best_distance = dist(doubled[search_from], point);
        for i in search_from + 1..search_from + dense.len() {
            let distance = dist(doubled[i], point);
            if distance < best_distance {
                best_distance = distance;
                best_index = i;
            }
        }
        indices.push(best_index);
        search_from = best_index + 1;
    }
    if indices[indices.len() - 1] - indices[0] >= dense.len() {
        return adaptive_smooth_segments(simplified, config);
    }

    let mut tolerance = config.simplify_epsilon.max(0.6);
    if config.limit_curve_offset {
        tolerance = tolerance.min(config.max_curve_offset.max(0.6));
    }
    let mut segments: Vec<Segment> = Vec::new();
    let count = simplified.len();
    for index in 0..count {
        let start_index = indices[index];
        let end_index = if index + 1 < count {
            indices[index + 1]
        } else {
            indices[0] + dense.len()
        };
        let chain = &doubled[start_index..=end_index];
        if chain.len() <= 2 {
            segments.push(Segment::Line(simplified[(index + 1) % count]));
            continue;
        }
        let point = simplified[index];
        let following = simplified[(index + 1) % count];
        let start_tangent = if is_corner(simplified, index, config) {
            let probe = chain[3.min(chain.len() - 1)];
            (probe.0 - chain[0].0, probe.1 - chain[0].1)
        } else {
            let previous = simplified[(index + count - 1) % count];
            (following.0 - previous.0, following.1 - previous.1)
        };
        let next_index = (index + 1) % count;
        let end_tangent = if is_corner(simplified, next_index, config) {
            let probe = chain[chain.len().saturating_sub(4)];
            let tangent = (
                chain[chain.len() - 1].0 - probe.0,
                chain[chain.len() - 1].1 - probe.1,
            );
            (-tangent.0, -tangent.1)
        } else {
            let after = simplified[(index + 2) % count];
            (point.0 - after.0, point.1 - after.1)
        };
        segments.extend(fit_cubic_chain(
            chain,
            start_tangent,
            end_tangent,
            tolerance,
            0,
        ));
    }
    (simplified[0], segments)
}

/// Choose polygon vertices by dynamic programming over the boundary.
///
/// The cost of a candidate edge is the sum of squared perpendicular
/// deviations of the boundary points it replaces, plus `penalty` per
/// vertex, so the result is the cheapest polygon for that trade-off
/// rather than a greedy simplification. Prefix sums make every
/// interval cost O(1). The ring is broken at its leftmost point
/// (lexsort: smallest x, then smallest y, first index on ties); edges
/// may span at most `max_span` boundary steps.
pub(crate) fn optimal_polygon_indices(
    loop_points: &[Point],
    penalty: f64,
    max_span: usize,
) -> Vec<usize> {
    let count = loop_points.len();
    if count <= 4 {
        return (0..count).collect();
    }
    // int(np.lexsort((points[:, 1], points[:, 0]))[0])
    let mut start = 0usize;
    for i in 1..count {
        if loop_points[i].0 < loop_points[start].0
            || (loop_points[i].0 == loop_points[start].0 && loop_points[i].1 < loop_points[start].1)
        {
            start = i;
        }
    }
    let mut ring: Vec<Point> = Vec::with_capacity(count + 1);
    ring.extend_from_slice(&loop_points[start..]);
    ring.extend_from_slice(&loop_points[..start]);
    ring.push(loop_points[start]);

    // prefix(values) = [0.0, cumsum(values)], sequential. NumPy array
    // `** 2` is a plain multiplication.
    let mut sum_x = vec![0.0f64];
    let mut sum_y = vec![0.0f64];
    let mut sum_xx = vec![0.0f64];
    let mut sum_yy = vec![0.0f64];
    let mut sum_xy = vec![0.0f64];
    let (mut acc_x, mut acc_y, mut acc_xx, mut acc_yy, mut acc_xy) = (0.0, 0.0, 0.0, 0.0, 0.0);
    for &(x, y) in &ring {
        acc_x += x;
        sum_x.push(acc_x);
        acc_y += y;
        sum_y.push(acc_y);
        acc_xx += x * x;
        sum_xx.push(acc_xx);
        acc_yy += y * y;
        sum_yy.push(acc_yy);
        acc_xy += x * y;
        sum_xy.push(acc_xy);
    }

    // Edge SSE for every (start, end) pair within max_span. Python
    // vectorises by offset; the elementwise formulas (and therefore
    // the costs) are unchanged. sse_by_end[end][start], stored flat.
    let span_limit = max_span.min(count);
    let stride = count + 1;
    let mut sse_by_end = vec![f64::INFINITY; stride * stride];
    for offset in 1..=span_limit {
        let n = count + 1 - offset;
        let sizes = (offset + 1) as f64;
        for i in 0..n {
            let sx = sum_x[offset + 1 + i] - sum_x[i];
            let sy = sum_y[offset + 1 + i] - sum_y[i];
            let sxx = sum_xx[offset + 1 + i] - sum_xx[i];
            let syy = sum_yy[offset + 1 + i] - sum_yy[i];
            let sxy = sum_xy[offset + 1 + i] - sum_xy[i];
            let (ax, ay) = ring[i];
            let vx = ring[offset + i].0 - ax;
            let vy = ring[offset + i].1 - ay;
            let cross_offset = ax * vy - ay * vx;
            // NumPy array `** 2` is a plain multiplication.
            let cross_sse = vy * vy * sxx + vx * vx * syy
                - 2.0 * vx * vy * sxy
                - 2.0 * cross_offset * (vy * sx - vx * sy)
                + sizes * (cross_offset * cross_offset);
            let length_sq = vx * vx + vy * vy;
            sse_by_end[(offset + i) * stride + i] = if length_sq > 1e-9 {
                cross_sse / length_sq.max(1e-9)
            } else {
                f64::INFINITY
            };
        }
    }

    let mut best = vec![f64::INFINITY; count + 1];
    best[0] = 0.0;
    let mut previous = vec![-1isize; count + 1];
    for end in 2..=count {
        let first = end.saturating_sub(max_span);
        // totals = best[first:end] + sse_by_end[end, first:end] + penalty;
        // np.argmin takes the first minimum. (Python raises on an empty
        // range, i.e. max_span == 0; the assert mirrors that.)
        assert!(
            first < end,
            "optimal_polygon_indices: max_span must be positive"
        );
        let mut choice = first;
        let mut choice_total = best[first] + sse_by_end[end * stride + first] + penalty;
        for candidate in first + 1..end {
            let total = best[candidate] + sse_by_end[end * stride + candidate] + penalty;
            if total < choice_total {
                choice_total = total;
                choice = candidate;
            }
        }
        best[end] = choice_total;
        previous[end] = choice as isize;
    }

    if previous[count] < 0 {
        return (0..count).collect();
    }
    let mut indices: Vec<usize> = Vec::new();
    let mut end = count as isize;
    while end > 0 {
        indices.push(end as usize);
        end = previous[end as usize];
    }
    indices.push(0);
    // ring_indices = indices[::-1][:-1]
    indices.reverse();
    indices.truncate(indices.len().saturating_sub(1));
    let mut result: Vec<usize> = indices
        .iter()
        .map(|&index| (start + index) % count)
        .collect();
    result.sort_unstable();
    result
}

/// Fit one cubic Bezier to a boundary chain with free control points.
///
/// Control points come from linear least squares with the endpoints
/// fixed, then points are reparameterised by their nearest sampled
/// curve point and the fit is repeated, which measures geometric
/// distance instead of the parameterisation error that makes
/// staircase boundaries split excessively.
pub(crate) fn fit_edge_cubic(chain: &[Point]) -> Segment {
    let start = chain[0];
    let end = chain[chain.len() - 1];
    // params = [0.0, cumsum(hypot(diff))], then normalised.
    let mut params = vec![0.0f64];
    for pair in chain.windows(2) {
        let step = (pair[1].0 - pair[0].0).hypot(pair[1].1 - pair[0].1);
        params.push(params[params.len() - 1] + step);
    }
    // params[-1] or 1.0
    let total = if params[params.len() - 1] == 0.0 {
        1.0
    } else {
        params[params.len() - 1]
    };
    for param in &mut params {
        *param /= total;
    }
    let mut control1 = (
        start.0 + (end.0 - start.0) / 3.0,
        start.1 + (end.1 - start.1) / 3.0,
    );
    let mut control2 = (
        start.0 + 2.0 * (end.0 - start.0) / 3.0,
        start.1 + 2.0 * (end.1 - start.1) / 3.0,
    );
    for _ in 0..3 {
        // basis1 = 3 * rest**2 * params, basis2 = 3 * rest * params**2
        // (NumPy array `** 2` is a plain multiplication);
        // rhs = points - rest**3 * start - params**3 * end
        // (NumPy `** 3` goes through pow).
        let mut basis1 = Vec::with_capacity(chain.len());
        let mut basis2 = Vec::with_capacity(chain.len());
        let mut rhs: Vec<Point> = Vec::with_capacity(chain.len());
        for (point, &param) in chain.iter().zip(&params) {
            let rest = 1.0 - param;
            basis1.push(3.0 * (rest * rest) * param);
            basis2.push(3.0 * rest * (param * param));
            let rest_cubed = rest.powf(3.0);
            let param_cubed = param.powf(3.0);
            rhs.push((
                point.0 - rest_cubed * start.0 - param_cubed * end.0,
                point.1 - rest_cubed * start.1 - param_cubed * end.1,
            ));
        }
        // Dot products, summed sequentially (NumPy `@` may use BLAS
        // pairwise/FMA summation; sequential is the documented choice).
        let (mut m00, mut m01, mut m11) = (0.0, 0.0, 0.0);
        let (mut b00, mut b01, mut b10, mut b11) = (0.0, 0.0, 0.0, 0.0);
        for i in 0..chain.len() {
            m00 += basis1[i] * basis1[i];
            m01 += basis1[i] * basis2[i];
            m11 += basis2[i] * basis2[i];
            b00 += basis1[i] * rhs[i].0;
            b01 += basis1[i] * rhs[i].1;
            b10 += basis2[i] * rhs[i].0;
            b11 += basis2[i] * rhs[i].1;
        }
        // np.linalg.solve([[m00, m01], [m01, m11]], [[b00, b01], [b10, b11]])
        // via LAPACK-style LU with partial pivoting. On an exactly
        // singular matrix Python raises LinAlgError and breaks, keeping
        // the previous control points.
        let (mut a00, mut a01, mut a10, mut a11) = (m00, m01, m01, m11);
        let (mut r00, mut r01, mut r10, mut r11) = (b00, b01, b10, b11);
        if a10.abs() > a00.abs() {
            std::mem::swap(&mut a00, &mut a10);
            std::mem::swap(&mut a01, &mut a11);
            std::mem::swap(&mut r00, &mut r10);
            std::mem::swap(&mut r01, &mut r11);
        }
        if a00 == 0.0 {
            break;
        }
        let multiplier = a10 / a00;
        a11 -= multiplier * a01;
        r10 -= multiplier * r00;
        r11 -= multiplier * r01;
        if a11 == 0.0 {
            break;
        }
        let solved2 = (r10 / a11, r11 / a11);
        let solved1 = ((r00 - a01 * solved2.0) / a00, (r01 - a01 * solved2.1) / a00);
        control1 = solved1;
        control2 = solved2;

        let samples = cubic_samples(start, control1, control2, end, 32);
        // params = linspace(0, 1, 33)[argmin(distances_sq, axis=1)];
        // linspace values here are exactly index / 32.
        for (index, point) in chain.iter().enumerate() {
            let mut best_index = 0usize;
            let mut best_distance_sq = f64::INFINITY;
            for (sample_index, sample) in samples.iter().enumerate() {
                let dx = point.0 - sample.0;
                let dy = point.1 - sample.1;
                // NumPy array `** 2` is a plain multiplication, summed
                // over the x then y component.
                let distance_sq = dx * dx + dy * dy;
                if distance_sq < best_distance_sq {
                    best_distance_sq = distance_sq;
                    best_index = sample_index;
                }
            }
            params[index] = best_index as f64 / 32.0;
        }
        params[0] = 0.0;
        let last = params.len() - 1;
        params[last] = 1.0;
    }
    Segment::Cubic(control1, control2, end)
}

/// Boundary chain from `first` to `last` along the loop, wrapping
/// around the end when `last <= first` (so `first == last` yields the
/// whole ring plus the repeated start point).
pub(crate) fn chain_between(loop_points: &[Point], first: usize, last: usize) -> Vec<Point> {
    if last > first {
        loop_points[first..=last].to_vec()
    } else {
        let mut chain = loop_points[first..].to_vec();
        chain.extend_from_slice(&loop_points[..=last]);
        chain
    }
}

/// Edge segment for a boundary chain, memoised per loop.
///
/// The segment depends only on the chain endpoints and config flags
/// that stay fixed while one loop is processed, yet prune/refit/fair
/// passes recomputed it for every removal iteration and candidate.
pub(crate) fn cached_edge_segment(
    loop_points: &[Point],
    first: usize,
    last: usize,
    config: &MonoConfig,
    cache: &mut Option<HashMap<(usize, usize), Segment>>,
) -> Segment {
    match cache {
        None => optimal_edge_segment(&chain_between(loop_points, first, last), config),
        Some(cache) => {
            let key = (first, last);
            if let Some(&segment) = cache.get(&key) {
                return segment;
            }
            let segment = optimal_edge_segment(&chain_between(loop_points, first, last), config);
            cache.insert(key, segment);
            segment
        }
    }
}

/// Line or selective cubic for one optimal-polygon edge chain.
pub(crate) fn optimal_edge_segment(chain: &[Point], config: &MonoConfig) -> Segment {
    let scale = config.canvas_size as f64 / 512.0;
    let end = chain[chain.len() - 1];
    if !config.smooth || chain.len() <= 2 {
        return Segment::Line(end);
    }
    let chord = (end.0 - chain[0].0, end.1 - chain[0].1);
    let length = chord.0.hypot(chord.1);
    if length == 0.0 {
        return Segment::Line(end);
    }
    // deviations.max(initial=0.0): NaN propagates, as in NumPy.
    let max_deviation = |points: &[Point]| -> f64 {
        let mut maximum = 0.0f64;
        for point in points {
            let deviation = ((point.0 - chain[0].0) * chord.1 - (point.1 - chain[0].1) * chord.0)
                .abs()
                / length;
            if deviation.is_nan() || deviation > maximum {
                maximum = deviation;
            }
        }
        maximum
    };
    let chain_deviation = max_deviation(chain);
    if chain_deviation > config.optimal_curve_deviation * scale && length > 10.0 * scale {
        let cubic = fit_edge_cubic(chain);
        if config.curve_fairness {
            // Overshoot guard: free-control least squares turns a single
            // staircase step into an S-wave whose deviation from the
            // chord exceeds the boundary chain's own deviation. Such a
            // cubic is less fair than the straight line it replaces.
            let sampled = crate::port_b::sample_segments(chain[0], &[cubic]);
            if max_deviation(&sampled) > chain_deviation + 0.15 * scale {
                return Segment::Line(end);
            }
        }
        return cubic;
    }
    Segment::Line(end)
}
