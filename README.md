# 🔮 macumba

Black magic for silhouettes. macumba is a vectorizer specialized for mono-pictogram graphics — black-and-white character silhouettes and icons — and flat color illustrations, especially AI-generated ones. It turns them into clean, small, icon-ready SVG: it cleans up AI raster noise, preserves negative space, normalizes padding and viewBox, and reports quality metrics for every conversion.

| Mono source                                                                     | Mono output                                                                               | Color source                                                                  | Color output                                                                         |
| ------------------------------------------------------------------------------- | ----------------------------------------------------------------------------------------- | ----------------------------------------------------------------------------- | ------------------------------------------------------------------------------------ |
| ![Mono source: fisherman pictogram](docs/images/mono/mono-fisherman-source.png) | ![Mono output: fisherman SVG rendered as PNG](docs/images/mono/mono-fisherman-output.png) | ![Color source: ramen illustration](docs/images/color/color-ramen-source.png) | ![Color output: ramen SVG rendered as PNG](docs/images/color/color-ramen-output.png) |

Two engines:

- **Macumba Mono** (v3.0.0) — black-and-white silhouettes and mono-pictograms, smooth Potrace-direction curves. One path, `fill="currentColor"`, `fill-rule="evenodd"`.
- **Macumba Color** — flat color graphics with thick outlines, quantized palette, layered regions, outline on top. Work in progress, still unstable.

Available as a [CLI](https://github.com/Avaray/macumba/releases), a [Rust library](https://crates.io/crates/macumba-core), a [Python package](https://pypi.org/project/macumba-svg), a [WASM/npm package](https://www.npmjs.com/package/macumba) for the browser, and an [online demo](https://dav.one/macumba/).

## Install

    cargo install macumba
    pip install macumba-svg
    npm install macumba

Pre-built binaries (`macumba-linux-amd64`, `macumba-linux-arm64`, `macumba-linux-armv7`, `macumba-windows-amd64.exe`, `macumba-windows-arm64.exe`) are available on GitHub Releases.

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

## Documentation

- [Usage](docs/usage.md) — installation and the CLI, Python, JavaScript/WebAssembly and Rust interfaces.

## License

MIT
