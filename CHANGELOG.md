# Changelog

All notable changes to Macumba are documented here.
The format follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/),
and the project uses [Semantic Versioning](https://semver.org/).

## [Unreleased]

### Added

- Macumba Mono full Rust port (optimal-path DP, continuity, fair-curve,
  semantic detail protection, compact serializer), byte-identical to the
  Python v2.4.0 reference on the golden mono-24 fixture set (24/24 SVG).
- Golden mono-24 fixtures with expected SVG/metrics and a parity test.

- Monorepo scaffold: `macumba-core`, `macumba` CLI, Python bindings
  (PyPI distribution `macumba-svg`), WebAssembly bindings (npm `macumba`).
- Macumba Mono core basics in Rust: alpha compositing, Otsu threshold,
  component/hole cleanup, pixel-boundary tracing, Douglas-Peucker
  simplification, cubic smoothing, canvas/padding normalization,
  `currentColor` + `evenodd` SVG, quality report.
- CLI skeleton with `mono`/`color` subcommands, batch walking,
  `--recursive`, `--jobs`, `--report` JSON and `--preview` HTML.
- CI and release workflows (release is manual/tag-triggered only).
