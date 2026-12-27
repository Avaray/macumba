# Architecture

One Rust core, three thin bindings:

- `crates/macumba-core` — pure Rust, no IO. Input: RGBA pixels + config.
  Output: SVG string + quality report. Engines: Mono and Color.
- `crates/macumba-cli` — portable `macumba` binary. Decodes images,
  walks batches, writes SVG/report/preview.
- `crates/macumba-python` — PyO3 module `macumba`, distributed on PyPI
  as `macumba-svg` via maturin.
- `crates/macumba-wasm` — wasm-bindgen, distributed on npm as `macumba`
  (WASM + types only, no binaries). The browser decodes via Canvas.
- `web/` — static demo for dav.one/macumba/, fully client-side.
- `tests/fixtures/` — golden sets shared by every interface:
  `mono-24` golden set; color fixtures pending Dawid's own graphics.

Image decoding always belongs to the caller layer, so the core and the
WASM bundle stay small and identical everywhere.
