# Macumba

Black magic for silhouettes. Macumba turns AI-generated pictograms and flat illustrations into clean, small, icon-ready SVG.

Two engines:

- **Macumba Mono** — black-and-white silhouettes and mono-pictograms. One path, `fill="currentColor"`, `fill-rule="evenodd"`, Tailwind-ready.
- **Macumba Color** — flat color graphics with thick outlines, quantized palette, layered regions, outline on top.

Macumba is specialized, not a general-purpose vectorizer. It cleans up AI raster noise, preserves negative space, normalizes padding and viewBox, and reports quality metrics for every conversion.

## Install

    cargo install macumba
    pip install macumba-svg
    npm install macumba

Pre-built binaries are available on GitHub Releases. Try it in the browser: https://dav.one/macumba/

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

Macumba Mono v3.0.0 (Potrace-direction fitting: optimal polygon, corners on the simplified polygon, Hermite smoothing, opticurve) and Macumba Color (shared-boundary mosaic, VTracer-model spline fitting), gated by the golden mono-24 and flat fixture sets. CLI, Python and WASM bindings share the Rust core.

## License

MIT
