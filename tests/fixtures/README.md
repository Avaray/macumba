# Golden fixtures

- `mono-24/` — 24 mono-pictogram PNGs with expected SVG and metrics.
  The Rust Mono port must reproduce them byte-identically (stage 2 gate).
- `flat-53/` — 53 flat graphics for the Macumba Color port gate.

Fixture files are added at the parity stage; changing expected output
requires a deliberate, reviewed update plus a CHANGELOG entry.
