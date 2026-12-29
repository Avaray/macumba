# macumba usage

macumba converts mono-pictogram graphics (black-and-white silhouettes and icons) and flat color illustrations into clean, icon-ready SVG. Two engines share one Rust core, so every interface below produces the same output for the same input and options:

- **Macumba Mono** — black-and-white silhouettes and mono-pictograms. One path, `fill="currentColor"`, `fill-rule="evenodd"`, square viewBox, normalized padding.
- **Macumba Color** — flat color graphics with thick outlines, quantized palette, layered regions, outline on top. Work in progress, still unstable.

Try it in the browser first: https://dav.one/macumba/ (runs locally in your browser via WebAssembly; nothing is uploaded).

## Install

Pre-built CLI binaries are attached to each [GitHub Release](https://github.com/Avaray/macumba/releases) as raw executables, no archive to unpack:

- `macumba-linux-amd64`
- `macumba-linux-arm64`
- `macumba-linux-armv7` (32-bit ARM, e.g. Raspberry Pi OS 32-bit; static musl build, no glibc version requirement)
- `macumba-windows-amd64.exe`
- `macumba-windows-arm64.exe` (Windows on ARM)

Download one, make it executable on Linux (`chmod +x macumba-linux-amd64`), and run it. macOS binaries are temporarily unavailable; use one of the package channels below there.

From the registries:

```sh
cargo install macumba        # Rust CLI (crates.io)
pip install macumba-svg      # Python package + macumba command (PyPI)
npm install macumba          # WebAssembly + TypeScript types (npm)
```

Notes on names: the PyPI distribution is `macumba-svg` (the name `macumba` was taken), but the import module and the installed command are both `macumba`. The Rust library crate is `macumba-core`. The npm package contains WASM and types only, no native binaries.

## Command line

```sh
macumba mono icon.png
macumba color illustration.png
```

Each input produces one SVG with the same basename (`icon.png` → `icon.svg`), written next to the input by default. Inputs may be several files and/or directories; directories contribute their PNG/JPEG/WebP files (top level only, unless `--recursive`).

```sh
# batch: a whole directory tree, SVGs into ./svg, with a JSON report
# and an HTML side-by-side preview
macumba mono ./icons --recursive --output-dir ./svg \
    --report report.json --preview preview.html

# flat graphics, smaller palette, keep the original composition
macumba color ./flat --recursive --max-colors 10 --preserve-framing
```

By default the graphic is cropped to its foreground bounding box and re-centered on a square canvas (512×512, 6.25% padding) — icon normalization. `--preserve-framing` instead fits the whole raster into the canvas, so element positions match the source composition.

### Options

| option                       | default           | applies to | meaning                                                      |
| ---------------------------- | ----------------- | ---------- | ------------------------------------------------------------ |
| `-o, --output-dir <dir>`     | next to input     | both       | write SVGs to `<dir>` (created if missing)                   |
| `-r, --recursive`            | off               | both       | recurse into input directories                               |
| `--jobs <n>`                 | `0` (auto, max 8) | both       | parallel workers                                             |
| `--report <path>`            | —                 | both       | JSON report with per-file metrics                            |
| `--preview <path>`           | —                 | both       | HTML side-by-side preview                                    |
| `--canvas <n>`               | `512`             | both       | SVG canvas size (square viewBox)                             |
| `--padding <ratio>`          | `0.0625`          | both       | padding ratio, in `[0, 0.5)`                                 |
| `--preserve-framing`         | off               | both       | keep original composition; no bbox crop/safe zone            |
| `--cleanup <n>`              | `12`              | mono       | min component/hole area removed as noise                     |
| `--epsilon <f>`              | `1.0`             | mono       | path simplification epsilon                                  |
| `--threshold <n>`            | Otsu auto         | mono       | fixed black/white threshold, 0–255                           |
| `--no-smooth`                | off               | mono       | straight-line paths instead of cubic smoothing               |
| `--foreground <css>`         | `currentColor`    | mono       | silhouette color, any CSS color                              |
| `--background <css>`         | `transparent`     | mono       | background color, any CSS color                              |
| `--foreground-class <class>` | —                 | mono       | silhouette CSS class (e.g. Tailwind `text-gray-950`)         |
| `--background-class <class>` | —                 | mono       | background CSS class (e.g. Tailwind `fill-gray-50`)          |
| `--max-colors <n>`           | `14`              | color      | palette size after quantization                              |
| `--min-region-area <n>`      | `100`             | color      | merge color regions smaller than `n` px                      |
| `--no-shared-boundaries`     | off               | color      | legacy layered tracing instead of the shared-boundary mosaic |
| `--fail-fast`                | off               | both       | stop after the first conversion error                        |
| `-q, --quiet`                | off               | both       | do not print per-file progress                               |
| `-h, --help`                 | —                 | —          | print help                                                   |
| `-V, --version`              | —                 | —          | print version                                                |

Mono colors: `--foreground`/`--background` take any CSS color value verbatim — hex (`#111827`), `rgb(...)`, `hsl(...)`, `oklch(...)`, `currentColor`, `transparent`. A non-transparent background becomes a full-canvas rect under the silhouette; the default output stays `currentColor` on transparency, byte for byte. Instead of a color you can pass a CSS class (`--foreground-class text-gray-950`, `--background-class fill-gray-50` for Tailwind); a color and a class for the same layer are mutually exclusive.

Duplicate output paths (two inputs mapping to the same SVG) are rejected up front. Exit codes: `0` success, `1` conversion failures or no input files found, `2` usage errors.

The JSON report records, per file, the input/output paths, any error, and the quality report: dimensions, threshold, foreground ratio, component/hole counts, path commands, SVG size, render-back IoU, and for Color also palette, region count and color MAE.

## Python

```sh
pip install macumba-svg
```

The wheel ships the Rust engine (no Pillow dependency) and the same `macumba` command as the native CLI, with identical flags.

```python
from pathlib import Path

import macumba

# Decode PNG/JPEG/WebP bytes in Rust:
result = macumba.convert_mono_bytes(Path("icon.png").read_bytes())
Path("icon.svg").write_text(result["svg"], encoding="utf-8")
print(result["report"]["render_back_iou"], result["report"]["svg_bytes"])

# Flat color:
result = macumba.convert_color_bytes(
    Path("illustration.png").read_bytes(), max_colors=14, min_region_area=100
)
```

If you already have raw RGBA pixels, pass them directly (the buffer must be exactly `width * height * 4` bytes):

```python
result = macumba.convert_mono(rgba_bytes, width, height)
result = macumba.convert_color(rgba_bytes, width, height)
```

All four functions return `{"svg": str, "report": dict}` and raise `ValueError` on invalid input. Keyword options (with defaults):

- Mono: `cleanup=12`, `epsilon=1.0`, `canvas=512`, `padding=0.0625`, `threshold=None` (Otsu), `smooth=True`, `optimal_path=True`, `continuity=True`, `fair_curve=True`, `semantic_detail_protection=True`, `compact_path=True`, `preserve_framing=False`, `foreground=None`, `background=None`, `foreground_class=None`, `background_class=None` (CSS colors / classes as in the CLI flags above).
- Color: `max_colors=14`, `canvas=512`, `padding=0.0625`, `outline_detection=True`, `min_region_area=100`, `semantic_detail_protection=True`, `tuck_pixels=3`, `preserve_framing=False`.

`macumba.__version__` reports the engine version.

## JavaScript / WebAssembly

```sh
npm install macumba
```

The browser (or Node) decodes the image; macumba takes raw RGBA pixels and returns the SVG plus the quality report. Nothing is uploaded.

```js
import init, { convertMono, convertColor, version } from "macumba";

await init();

const { svg, report } = convertMono(rgba, width, height);
// optional partial config, camelCase; omitted fields keep defaults:
const framed = convertMono(rgba, width, height, { preserveFraming: true });
const painted = convertMono(rgba, width, height, {
  foreground: "oklch(0.21 0.03 265)",
  background: "#f9fafb",
  // or classes instead of colors:
  // foregroundClass: "text-gray-950", backgroundClass: "fill-gray-50",
});
const flat = convertColor(rgba, width, height, {
  maxColors: 14,
  minRegionArea: 100,
});
console.log(version(), report.render_back_iou, report.svg_bytes);
```

`rgba` is a `Uint8Array`/`Uint8ClampedArray` of `width * height * 4` bytes, e.g. `ImageData.data` from a canvas. TypeScript types (`MonoConfig`, `ColorConfig`, `Report`, `MacumbaOutput`) are included; unknown config fields are rejected. To get pixels from a file in the browser:

```js
const bitmap = await createImageBitmap(file);
const canvas = new OffscreenCanvas(bitmap.width, bitmap.height);
const ctx = canvas.getContext("2d");
ctx.drawImage(bitmap, 0, 0);
const { data, width, height } = ctx.getImageData(0, 0, bitmap.width, bitmap.height);
const { svg } = convertMono(data, width, height);
```

## Rust library

```toml
[dependencies]
macumba-core = "0.2"
```

```rust
use macumba_core::{convert_mono, Image, MonoConfig};

let image = Image { width, height, rgba: &rgba_bytes };
let output = convert_mono(&image, &MonoConfig::default())?;
println!("{}", output.svg);
println!("IoU {}", output.report.render_back_iou);
```

`convert_color` with `ColorConfig` works the same way. The core does no IO and no image decoding: callers pass RGBA pixels in and get the SVG string plus the quality report out.

## Which engine?

- Black-and-white silhouettes in one color, with details cut out as negative space → the macumba Mono engine (`mono`).
- Flat color graphics with solid fills, a thick dark outline and simple shapes → the macumba Color engine (`color`).
- Complex graphics — photos, gradients, fine detail, many colors → other tools, such as [VTracer](https://github.com/visioncortex/vtracer) or [Potrace](https://potrace.sourceforge.net/).
