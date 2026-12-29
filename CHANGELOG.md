# Changelog

All notable changes to Macumba are documented here. The format follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and the project uses [Semantic Versioning](https://semver.org/).

## [Unreleased]

### Added

- README example table with mono (fisherman) and color (ramen) source/output PNGs in `docs/images/`.
- Mono foreground/background colors: `foreground`/`background` accept any CSS color verbatim (hex, `rgb()`, `hsl()`, `oklch()`, `currentColor`, `transparent`; background becomes a full-canvas rect), and `foreground_class`/`background_class` put a CSS class on the silhouette/background instead (e.g. Tailwind `text-gray-950`/`fill-gray-50`); color and class are mutually exclusive per layer. Core config, CLI `--foreground`/`--background`/`--foreground-class`/`--background-class`, Python and WASM (`foregroundClass`/`backgroundClass`). Defaults unchanged (`currentColor` on transparency, byte-identical output).

### Removed

- Unused `web/` demo scaffolding; the demo lives at dav.one/macumba/ and consumes the npm `macumba` package.

### Changed

- Macumba Color chain fitting rewritten on the VTracer model after Dawid reported VTracer several levels above Macumba (panda arms still bad where VTracer's are ideal, black speckles appeared on the ramen scallion): deep analysis of visioncortex/vtracer and visioncortex showed the smoothness comes from the order of operations — hierarchical clustering cleans masks before tracing, the walker outline is polygon-simplified first (staircase removal plus penalty-limited chords), corners are detected on the simplified polygon (60 degrees), 4-point subdivision smoothing (outset ratio 8, segments to 4 px) preserves corners, splice points sit at inflections and every 45 degrees of accumulated turning, and each splice span gets one loose least-squares cubic. Macumba now fits every boundary chain and closed loop that way (penalty simplification, corner detection with a minimum adjacent-segment length so classification teeth are not corners, Chaikin corner cutting as the staircase-removal equivalent, 4-point subdivision, Taubin smoothing so splice points do not sit on teeth, Catmull-Rom splice spans with C1 joins and a Schneider fallback, line/axis-snap and ellipse primitives kept as Macumba's advantage); the legacy layered pipeline's closed loops use the same fitter, so `--no-shared-boundaries` is a true VTracer-stacked mode. VTracer 2 was checked too: it is a closed GPU engine (Graphic/Line Art/Pencil models, mesh gradients, XSVG) whose techniques cannot be ported directly, while the open 1.1 line adds watershed clustering with boundary snapping to the color-midpoint iso-line, cutout mosaic, a simplify pass and vote-based color fitting — watershed/cutout/simplify were compared live on panda/penguin/lighthouse/ramen (simplify halves VTracer file size at the same visual quality; watershed arms are equally smooth at 2x the size). The ramen speckles were dark-green pixels classified as outline by the absolute saturation cap and traced as tiny outline islands by the mosaic; outline classification now also requires low relative saturation and tiny outline islands merge into their dominant neighbour. On the 59 flat fixtures (default framing) versus the previous Unreleased state: median 16,330 -> 15,993 bytes, color MAE 8.09 -> 9.14, IoU 0.9900 -> 0.9854 — the metrics move against the change because the loose VTracer-style spline deliberately deviates from the classified boundary to iron out its teeth; judged visually at 4x zoom, panda arms, penguin feet and lighthouse bands are smooth and the scallion speckles are gone. Golden color fixtures updated.
- Macumba Color boundary fitting reworked after a live comparison against VTracer (panda, ramen, penguin, lighthouse at 4x zoom) and Dawid's report that ramen got worse, panda arms looked the same and penguin feet were still poor: VTracer wins on contour smoothness because it cleans color clusters before tracing and detects corners on the simplified polygon, while Macumba's corner protection measured heading change over a +-4/5 point window of the raw pixel staircase, read the staircase itself as corners, and blocked smoothing exactly where the boundary was frayed. Corner measure now uses a +-9 window with gentler protection in both open chains and closed loops, the whole label partition gets a 3x3 mode filter before mosaic tracing (VTracer-style cluster cleanup, removes 1-2 px teeth on silhouette boundaries), cubic spans fit to 0.6 tolerance (was 1.3, which faceted curves) with tangents estimated over a window instead of adjacent points. Dawid's hypothesis that intelligent primitive choice breaks penguin feet was tested by disabling primitives: feet were identical, so primitives stay (they are what makes the ramen egg round, where VTracer is visibly worse); Potrace-style faithful-polygon tracing was also tested and rejected, because the classified label boundary itself is jagged and faithfulness reproduces the teeth. On the 59 flat fixtures versus the previous Unreleased state: median 14,807 -> 16,330 bytes, color MAE 8.33 -> 8.09, IoU 0.9898 -> 0.9900 (visual quality outranks size). Golden color fixtures updated.
- Macumba Color shared-boundary (mosaic) tracing is now the default engine architecture, replacing independent per-region tracing after Dawid asked for a re-think of how lines are generated relative to the source (panda arms still carried unwanted elements, penguin feet were still wrong, lighthouse textures and horizontal lines joined badly; ramen was the only graphic at a high level): the classified label map is treated as a partition, every maximal boundary chain between two components is smoothed and fitted exactly once (Gaussian subpixel smoothing with corner protection, Schneider cubic fitting, straight-line and axis-snap candidates, Mono optimal path plus ellipse primitives for closed loops) and both neighbours reuse the same segments, one reversed, so regions tile exactly with no tuck, no silhouette clip and no layer peeking out from under the outline. A hairline same-color stroke seals antialiasing seams between tiling neighbours. The legacy layered pipeline remains available as a fallback (`shared_boundaries: false` in core, `--no-shared-boundaries` in the CLI). On the 59 flat fixtures versus the previous Unreleased state: median 14,690 -> 14,807 bytes, color MAE 8.43 -> 8.33, IoU 0.9895 -> 0.9898, median commands 1,124 -> 933, and conversion of the set drops from ~38 s to ~7 s. Golden color fixtures updated.
- Macumba Color panda arms, second round, after Dawid circled the protrusions on a 4x zoom and asked whether a layer under the outline was peeking out — it was: layer-by-layer rendering showed the shards were dark fringe fill components (`#202721`, 128 and 230 px) above the small-region threshold, so fringe absorption now also catches thin non-compact dark strips up to 4x `min_region_area` whose border is mostly outline. The outline itself was also faceted and flattened: it is now majority-filtered (no closing), traced looser (deviation 0.8) with stronger loop smoothing instead of tighter, the axis-aligned line gate is stricter (RMS 0.2) so a shallow hand curve is not replaced by a straight segment, and axis snapping requires a flatter run (range 0.5) — penguin feet stay flat, the panda hand bottom is a curve again. On the 59 flat fixtures versus the previous Unreleased state: median 14,819 -> 14,690 bytes, color MAE 8.49 -> 8.43, IoU 0.9892 -> 0.9895; panda 10,943 -> 10,232 bytes. Golden color fixtures updated.
- Macumba Color fringe components and flat edges, after Dawid reported the panda arms still frayed with extra elements on the outline, shifted lighthouse textures, and penguin feet with a strange arc instead of a flat bottom (ramen already at a high level, kept as a regression gate): antialiased fringe pixels along the outer contour touch only outline and background, never a fill, so small-region merging never absorbed them and they were traced as hundreds of tiny dark/grey components outside the outline — they now merge into the outline (dark fringe) or background (light fringe); fills tuck 2 px under the outline, Color traces tighter (fill deviation 0.4, outline 0.2), line candidates use a stricter gate so shallow curves are not faceted into lines, and long near-axis outline runs are snapped flat (penguin foot bottom). On the 59 flat fixtures versus the previous Unreleased state: median 15,788 -> 14,819 bytes, color MAE 8.21 -> 8.49, IoU 0.9892 -> 0.9892; panda 15,488 -> 10,943 bytes. Golden color fixtures updated.
- Macumba Color outline fidelity, after Dawid marked the worst errors with circles (windmill tower outline eaten into a dome, snowman eye merged with the carrot nose, frayed panda arms, bowl/lighthouse/penguin/teapot/smartwatch edges, gardener water drops, turtle grass): the outline and silhouette masks are no longer majority-filtered and morphologically closed before tracing (that bridged narrow gaps and thinned the contour; fills keep the morphology), fills tuck only 1 px under the outline instead of 3, the outline grows 1 px into dark fills to cover the antialiased fringe, is traced tighter (deviation 0.35) with stronger loop smoothing, and semantic detail protection now keeps smaller contrasting islands (area >= 25, dominant neighbour >= 0.6, contrast >= 60) so drop highlights survive. On the 59 flat fixtures versus the previous Unreleased state: median 15,259 -> 15,788 bytes, color MAE 8.19 -> 8.21, IoU 0.9889 -> 0.9892 (visual quality outranks size). Golden color fixtures updated.
- Macumba Color straight edges and corners: line candidates are fitted by total least squares over the whole span (staircase endpoints no longer reject a straight boundary), replacement spans may not swallow a sharp interior vertex (corners are not rounded away by arc/line fits), and the representation DP now uses a visual cost where geometric error and tangent jumps outweigh encoded size. Seven edge-quality options were measured separately on the 59 flat fixtures (shared region boundaries, antialiasing marching-squares contour, corner/line detection, stronger fair-curve, symmetry averaging, visual-cost DP, bilateral source denoise); only corner/line detection and visual cost passed the visual+metric gate. Versus the previous Unreleased state: median color MAE 8.28 -> 8.19, IoU 0.9883 -> 0.9889, median size 14,986 -> 15,259 bytes (quality outranks size). Golden color fixtures updated.
- Macumba Color path representation is now chosen intelligently per boundary loop: dynamic programming over traced segment spans picks original curves, straight lines, elliptical arcs (SVG `A`) or a whole ellipse (two arcs) by encoded size plus geometric error, with ellipses fitted geometrically (Gauss-Newton, moment-seeded) and gated on RMS/max error, angular sweep, convexity and tangent continuity — eggs, round heads, eye patches and balloons come out as smooth ovals instead of angular cubic approximations. Region masks get a 3x3 majority filter and morphological closing before tracing (frayed outline fringe removed), fill layers are drawn per connected component largest-first so small details are not cut by large regions, and Color traces at Mono fidelity (deviation 0.7, precision 0.1); visual quality outranks speed and size. On the 59 flat fixtures versus 0.2.2: median 17,353 -> 14,986 bytes, color MAE 8.84 -> 8.28, IoU 0.9899 -> 0.9883. Golden color fixtures updated.
- README availability sentence now links to GitHub Releases, crates.io, PyPI, npm and the online demo instead of naming packages in inline code.
- `docs/usage.md` "Which engine?" section simplified to three points describing each graphic type: black-and-white silhouettes for Mono, flat color graphics for Color, and complex graphics with links to VTracer and Potrace.

## [0.2.2] - 2026-12-29

### Added

- Release binaries for 32-bit ARM Linux (`macumba-linux-armv7`, static musl build for Raspberry Pi OS 32-bit and older SBCs) and Windows on ARM (`macumba-windows-arm64.exe`).

### Removed

- `docs/comparison.md` and the comparison example images in `docs/images/` (mono/color macumba, Potrace and VTracer results and PNG previews); README and `docs/usage.md` no longer link to it.

### Changed

- Documentation reorganized: outdated `docs/architecture.md` and `docs/roadmap.md` removed, new `docs/usage.md` (installation, CLI, Python, JavaScript/WebAssembly and Rust interfaces); README comparison section replaced by a link to the new docs and the Tailwind mention dropped.

## [0.2.1] - 2026-12-28

### Removed

- Duotone Mono mode (core `duotone` / `duotone_opacity`, CLI `--duotone` / `--duotone-opacity`, Python `duotone=` / `duotone_opacity=`, WASM `duotone` / `duotoneOpacity`): emitting the traced silhouette as an outline-plus-tint pair does not produce real duotone icons, which need separately drawn primary and secondary shapes, so the mode is removed rather than kept as a misleading approximation. Mono output without duotone is byte-identical to before (mono-24 parity unchanged).

### Fixed

- Macumba Color fill tuck no longer dilates fills into neighbouring fills, only under the outline: thin stripes keep their width and stripe pairs separated by a thin gap no longer merge (ramen noodles and bowl pattern); median color MAE on the author's flat fixtures improves 10.22 -> 8.84. Golden color fixtures updated.

## [0.2.0] - 2026-12-28

### Added

- CLI `--min-region-area <n>` (Rust and Python CLIs, color engine): exposes the existing core/Python/WASM `min_region_area` region-merge threshold. Tuning on the author's flat fixtures after semantic detail protection: 100 saves ~2.7% total size with no visible detail loss, 200 saves ~5.0% but eats texture detail (windmill lattice, gingham lid, jam seeds), and raising `optimal_path_penalty` (1.6/2.2/3.0) cuts commands but not bytes.

### Changed

- Macumba Color `min_region_area` default raised 40 -> 100 (core, Rust/Python CLI, Python API; WASM inherits the core default): regions below 100 px merge into their surroundings, removing generation noise at ~2.7% smaller total SVG size on the author's flat fixtures with no visible detail or texture loss (protected island details survive at any value; 200 was rejected for eating texture). Golden color fixtures updated.
- Macumba Color semantic detail protection (default on, toggleable): a bimodal outline layer (near-black contour + dark-grey fills) is split so dark fills become fill layers and black pupils/details inside them survive instead of merging into the outline; small compact high-contrast island regions are no longer merged away as noise. Panda eyes, smartwatch screen and sunglasses are back; median color MAE on the author's 60 flat fixtures improves 11.43 -> 11.05 at +1% median size. Golden color fixtures updated.
- Duotone Mono mode (opt-in, default off; core `duotone` / `duotone_opacity`, CLI `--duotone` / `--duotone-opacity`, Python `duotone=True` / `duotone_opacity=`, WASM `duotone` / `duotoneOpacity`): the traced geometry is emitted as two `currentColor` layers — a fill at configurable opacity (0.15-0.30, default 0.2) under a solid contour stroke (`canvas_size / 32` wide) — tagged `class`/`data-layer` (`fill`, `contour`) for CSS styling, so one drawing works in filled, outline and duotone variants. With duotone off, Mono output is byte-identical to before (mono-24 parity unchanged).

### Fixed

- Macumba Color `render_back_iou` for opaque inputs (white background): the reference silhouette was the source alpha, which covers the whole crop rectangle, so the metric reported ~0.64 median on the flat fixtures instead of the true silhouette IoU. The reference now uses the foreground mask from background detection (border-connected background removal); transparent inputs are unchanged and SVG output is byte-identical. Median fixture IoU is now 0.990, and `color_mae` (averaged over the rendered/reference intersection) drops 11.03 -> 10.33 median. Golden color fixtures now record `render_back_iou`.
- Python CLI/stubs parity: `--preserve-framing` and the `preserve_framing` type-stub entries were missing.
- PyPI release: PyO3 `generate-import-lib` feature so Windows wheels build without a local interpreter; npm tarball now includes the WASM files (wasm-pack `pkg/.gitignore` removed after build).

## [0.1.1] - 2026-12-27

### Added

- `preserve_framing` option (CLI `--preserve-framing`, Python `preserve_framing=True`, WASM `preserveFraming`): keep the original image composition instead of the default icon normalization (bbox crop + padding safe zone + re-centering), which deliberately reframes element positions relative to the frame.

### Fixed

- Macumba Color: fill layers are now clipped to the traced foreground silhouette (`clipPath`) and the fill tuck keeps a 2px guard band inside the silhouette, so color can no longer peek outside the black outline where the outline is thin or tracing smoothing makes fill and outline boundaries wobble against each other.
- WASM release build: wasm-opt now gets explicit feature flags (bulk-memory, nontrapping-float-to-int, sign-ext, mutable-globals), since `strip = true` removes the `target_features` section wasm-opt would otherwise detect them from.

### Removed

- Bundled flat color fixture graphics (no rights to them); Color is gated by synthetic in-code tests until the author's own color fixtures land. Mono-24 fixtures are the author's own.

## [0.1.0] - 2026-12-27

### Added

- WASM stage: full `convertMono`/`convertColor` API with partial camelCase configs and TypeScript types (`MonoConfig`, `ColorConfig`, `Report`, `MacumbaOutput`) in the npm `macumba` package (WASM + types only, no binaries), plus an Astro demo component and dav.one `projects` page entry under `web/` (dav.one/macumba/).
- CLI stage: real parallel `--jobs` (order-preserving, `--fail-fast`, `--quiet`, duplicate-output rejection, argument validation, exit codes 0/1/2) with integration tests.
- Python stage: `macumba-svg` wheel via maturin/PyO3 with `convert_mono`/`convert_color` plus encoded-bytes variants (Rust decoding, no Pillow dependency, GIL released), full CLI parity with the Rust binary, type stubs and Python tests.
- Macumba Color Rust port (outline separation, deterministic weighted k-means palette, small-region merging, fills tucked under the outline, Mono-core tracing) against the Python v0.1.0 reference, gated by synthetic in-code tests.
- Fair-anchor least squares now uses Householder QR instead of normal equations (closer to NumPy's SVD; improves Mono/Color parity).
- Macumba Mono full Rust port (optimal-path DP, continuity, fair-curve, semantic detail protection, compact serializer), byte-identical to the Python v2.4.0 reference on the golden mono-24 fixture set (24/24 SVG).
- Golden mono-24 fixtures with expected SVG/metrics and a parity test.
- Monorepo scaffold: `macumba-core`, `macumba` CLI, Python bindings (PyPI distribution `macumba-svg`), WebAssembly bindings (npm `macumba`).
- Macumba Mono core basics in Rust: alpha compositing, Otsu threshold, component/hole cleanup, pixel-boundary tracing, Douglas-Peucker simplification, cubic smoothing, canvas/padding normalization, `currentColor` + `evenodd` SVG, quality report.
- CLI skeleton with `mono`/`color` subcommands, batch walking, `--recursive`, `--jobs`, `--report` JSON and `--preview` HTML.
- CI and release workflows (release is manual/tag-triggered only).
