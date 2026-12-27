# Golden fixtures

- `mono-24/` — 24 mono-pictogram PNGs with expected SVG and metrics.
  The Rust Mono port must reproduce them byte-identically (stage 2 gate).
- `flat-53/` — 53 flat graphics with expected SVG and metrics.
  The Rust Color port reproduces 34/53 byte-identically; the rest
  differ by 0.1 px quantization flips with palette/metrics exact
  or within tolerance (stage 3 gate).

Fixture files are added at the parity stage; changing expected output
requires a deliberate, reviewed update plus a CHANGELOG entry.
