# Macumba roadmap

Stage gates are parity checks, not calendar dates. Nothing is published
or made public without Dawid's explicit signal.

1. **Stage 1 (this scaffold)** — monorepo, Rust core Mono basics, CLI
   skeleton, Python/WASM binding surfaces, CI, docs. Version 0.1.0,
   fresh history.
2. **Rust Mono parity** — port optimal-path DP, continuity and
   fair-curve from the Python reference (Mono v2.4.0). Gate:
   byte-identical SVG on the golden mono-24 set, timing report.
3. **CLI + Python parity** — parallel batch, preview, Python CLI UX
   parity with the Rust binary, golden fixtures through every interface.
4. **Macumba Color port** — quantization, outline layer, region tracing.
   Gate: flat-53 parity (34/53 byte-identical, palette/metrics exact
   or within tolerance), then generated flat graphics.
5. **WASM + web** — npm `macumba` package, demo at dav.one/macumba/.
6. **Consumers** — stylo and honda-nodes depend on `macumba-svg` from
   PyPI; embedded engine copies are removed.
7. **Publication** — public repo, first release, registry names.
