# Golden fixtures

- `mono-24/` — 24 mono-pictogram PNGs with expected SVG and metrics.
  The Rust Mono port must reproduce them byte-identically (stage 2 gate).
- `color/` — no bundled color graphics yet. The previous flat set
  was removed before publication (no rights to those graphics);
  color fixtures return as Dawid's own graphics. Until then Color is
  gated by synthetic in-code tests.

Fixture files are added at the parity stage; changing expected output
requires a deliberate, reviewed update plus a CHANGELOG entry.
