# Macumba demo for dav.one (Astro)

The demo is not a standalone site. It is a component embedded in the
Macumba project page on [dav.one](https://dav.one/macumba/), generated
by Astro in the `Avaray/dav.one` project. Conversion runs locally in the
browser via the `macumba` npm WebAssembly package; nothing is uploaded
and there is no backend.

## Files

- `astro/MacumbaDemo.astro` — the demo component (markup + styles +
  client script hookup).
- `src/macumba-demo.ts` — framework-agnostic client logic: drag-and-drop,
  Canvas decoding, engine/settings controls, side-by-side preview,
  SVG download/copy, quality report. Lazy-loads the WASM package.
- `astro/projects/macumba/index.mdx` — the project page entry for the
  dav.one `projects` content collection
  (`src/projects/macumba/index.mdx`, slug `macumba`, so the page lives
  at dav.one/macumba/). Frontmatter matches the collection schema:
  `title`, `description`, `created`, optional `icon`/`updated`.
- `index.html` — minimal standalone harness for local smoke-testing of
  the built `pkg/` only; not deployed.

## Integration into dav.one

1. Install the package (once published):
   `npm install macumba`
   Before publication, point it at a local build instead, e.g.
   `npm install ../macumba/crates/macumba-wasm` after
   `wasm-pack build crates/macumba-wasm --target web --out-dir pkg --out-name macumba`.
2. Copy `astro/MacumbaDemo.astro` to `src/components/MacumbaDemo.astro`
   and `src/macumba-demo.ts` to `src/components/macumba-demo.ts`,
   changing the component's import to `./macumba-demo`.
3. Copy `astro/projects/macumba/index.mdx` to
   `src/projects/macumba/index.mdx`. It imports the component via
   `@/components/MacumbaDemo.astro` (adjust to the project's alias).
4. Build dav.one as usual. Astro/Vite bundles the `.wasm` asset from the
   `macumba` package; no server configuration is needed beyond serving
   `.wasm` as `application/wasm` (the default on most static hosts).

The component is self-contained and dark-themed; restyle via the
`--macumba-*` CSS variables in `MacumbaDemo.astro` to match the blog.
