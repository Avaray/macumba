# macumba

Black magic for silhouettes. macumba is a vectorizer specialized for
mono-pictogram graphics — black-and-white character silhouettes and
icons — and flat color illustrations, especially AI-generated ones.
It turns them into clean, small, icon-ready SVG: it cleans up AI
raster noise, preserves negative space, normalizes padding and
viewBox, and reports quality metrics for every conversion.

Two engines:

- **Macumba Mono** — black-and-white silhouettes and mono-pictograms.
  One path, `fill="currentColor"`, `fill-rule="evenodd"`, Tailwind-ready.
- **Macumba Color** — flat color graphics with thick outlines,
  quantized palette, layered regions, outline on top. Work in
  progress, still unstable.

Available as a CLI, a Rust library (`macumba-core`), a Python package
(`macumba-svg`), a WASM/npm package for the browser, and an online
demo: https://dav.one/macumba/

## Install

    cargo install macumba
    pip install macumba-svg
    npm install macumba

Pre-built binaries (`macumba-linux-amd64`, `macumba-linux-arm64`,
`macumba-windows-amd64.exe`) are available on GitHub Releases.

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

## How it compares

macumba is an alternative to Potrace and VTracer for its niche, not a
competitor as a general-purpose vectorizer: it does not try to trace
arbitrary photos, logos or line art. It is specialized for
mono-pictograms and flat graphics, where it adds what general tracers
do not — AI-noise cleanup, negative-space and semantic-detail
protection, icon normalization (`currentColor`, padding, square
viewBox) and per-conversion quality metrics.

Median results on the author's 24-image mono-pictogram set
(512×512, same normalization for both):

| tool | IoU | SVG size | path commands |
|---|---|---|---|
| macumba Mono | 0.9893 | 4.5 KB | 235 |
| Potrace | 0.9914 | 6.0 KB | 190 |

Potrace remains the slightly more faithful pure tracer; macumba
produces smaller files and handles the icon-specific cleanup and
normalization around the trace. VTracer, measured earlier on a
22-image set, reached IoU 0.9668 at 15.0 KB median — fast and
general, but heavier and less faithful on this kind of graphic.

## License

MIT
