# Macumba

[![CI](https://github.com/Avaray/macumba/actions/workflows/ci.yml/badge.svg)](https://github.com/Avaray/macumba/actions/workflows/ci.yml)
[![crates.io](https://img.shields.io/crates/v/macumba.svg)](https://crates.io/crates/macumba)
[![PyPI](https://img.shields.io/pypi/v/macumba-svg.svg)](https://pypi.org/project/macumba-svg/)
[![npm](https://img.shields.io/npm/v/macumba.svg)](https://www.npmjs.com/package/macumba)
[![License: MIT](https://img.shields.io/badge/license-MIT-blue.svg)](LICENSE)

Black magic for silhouettes. Macumba turns AI-generated pictograms and
flat illustrations into clean, small, icon-ready SVG.

Two engines:

- **Macumba Mono** — black-and-white silhouettes and mono-pictograms.
  One path, `fill="currentColor"`, `fill-rule="evenodd"`, Tailwind-ready.
- **Macumba Color** — flat color graphics with thick outlines,
  quantized palette, layered regions, outline on top.

Macumba is specialized, not a general-purpose vectorizer. It cleans up
AI raster noise, preserves negative space, normalizes padding and
viewBox, and reports quality metrics for every conversion.

## Install

    cargo install macumba
    pip install macumba-svg
    npm install macumba

Pre-built binaries (`macumba-linux-amd64`, `macumba-linux-arm64`,
`macumba-windows-amd64.exe`) are available on GitHub Releases.
Try it in the browser: https://dav.one/macumba/

## Usage

    macumba mono icon.png
    macumba mono ./icons --recursive --jobs 0 --report report.json
    macumba color illustration.png --max-colors 14

Python:

    import macumba
    result = macumba.convert_mono(rgba_bytes, 512, 512)
    result = macumba.convert_mono_bytes(png_bytes)  # decode in Rust
    svg = result["svg"]

JavaScript / WebAssembly:

    import init, { convertMono } from "macumba";
    await init();
    const { svg, report } = convertMono(rgba, width, height);

## Status

0.2.1: Rust core with both engines, parallel CLI, Python package
(`macumba-svg`, CLI parity, type stubs) and WASM package (`macumba`,
browser demo at dav.one/macumba/), published on crates.io, PyPI, npm
and GitHub Releases. Macumba Mono (optimal-path DP, continuity,
fair-curve, semantic detail protection, compact serializer) is at
byte parity with the Python v2.4.0 reference on the golden mono-24
fixture set (24/24). Macumba Color (outline separation, deterministic
k-means palette, region merging with `min_region_area` 100 by default,
semantic detail protection for dark fills and pupils, fills tucked
under the outline) is gated by golden fixtures from the author's own
flat graphics. CLI, Python and WASM bindings share the core.

## Releasing

Bump = release, no manual git tags. Pushing a new version in
`Cargo.toml` to `main` runs the Release workflow, which checks
GitHub Releases, crates.io, PyPI and npm for that exact version and
publishes only where it is still missing (trusted publishing, raw
binaries on the GitHub Release, tag `vX.Y.Z` created by the
workflow). A release commit bumps the version in `Cargo.toml`,
`Cargo.lock`, `pyproject.toml` and `crates/macumba-wasm/package.json`
and dates the matching `CHANGELOG.md` section.

## License

MIT
