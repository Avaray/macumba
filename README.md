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

Pre-built binaries are available on GitHub Releases.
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

0.1.0: monorepo, Rust core with both engines, parallel CLI, Python
package (`macumba-svg`, CLI parity, type stubs) and WASM package
(`macumba`, browser demo at dav.one/macumba/).
Macumba Mono (optimal-path DP, continuity, fair-curve, semantic detail
protection, compact serializer) is at byte parity with the Python
v2.4.0 reference on the golden mono-24 fixture set (24/24). Macumba
Color (outline separation, deterministic k-means palette, region
merging, fills tucked under the outline) matches the Python v0.1.0
reference on the golden flat-53 set: 34/53 SVG byte-identical, the
rest within 0.1 px quantization flips, palette and metrics exact or
within tolerance. CLI, Python and WASM bindings share the core.

## License

MIT
