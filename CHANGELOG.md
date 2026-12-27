# Changelog

All notable changes to Macumba are documented here.
The format follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/),
and the project uses [Semantic Versioning](https://semver.org/).

## [Unreleased]

### Added

- Monorepo scaffold: `macumba-core`, `macumba` CLI, Python bindings
  (PyPI distribution `macumba-svg`), WebAssembly bindings (npm `macumba`).
- Macumba Mono core basics in Rust: alpha compositing, Otsu threshold,
  component/hole cleanup, pixel-boundary tracing, Douglas-Peucker
  simplification, cubic smoothing, canvas/padding normalization,
  `currentColor` + `evenodd` SVG, quality report.
- CLI skeleton with `mono`/`color` subcommands, batch walking,
  `--recursive`, `--jobs`, `--report` JSON and `--preview` HTML.
- CI and release workflows (release is manual/tag-triggered only).
