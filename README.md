# Macumba

Black magic for silhouettes. Macumba turns AI-generated pictograms and
flat illustrations into clean, small, icon-ready SVG.

Two engines:

- **Macumba Mono** — black-and-white silhouettes and mono-pictograms.
  One path, `fill="currentColor"`, `fill-rule="evenodd"`, Tailwind-ready.
- **Macumba Color** — flat color graphics with thick outlines,
  quantized palette, layered regions. *(Engine port in progress.)*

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
    result = macumba.convert_mono(rgba_bytes, width=512, height=512)
    svg = result["svg"]

JavaScript / WebAssembly:

    import init, { convertMono } from "macumba";
    await init();
    const { svg, report } = convertMono(rgba, width, height);

## Status

Stage 2 (0.1.0, unreleased): monorepo, Rust core with the full Macumba
Mono engine (optimal-path DP, continuity, fair-curve, semantic detail
protection, compact serializer) at byte parity with the Python v2.4.0
reference on the golden mono-24 fixture set, CLI, Python and WASM
bindings. Macumba Color port is next.

## License

MIT
