# AGENTS.md

Rules for working on Macumba, modeled on the ime project practices.

## Project

- Macumba is black magic for silhouettes: specialized vectorization of
  character silhouettes, mono-pictograms and flat graphics into clean,
  icon-ready SVG. Not a general-purpose vectorizer.
- One Rust core (`crates/macumba-core`, no IO) backs the CLI, the Python
  module and the WASM package. Never fork engine logic into a binding.
- Engines: Macumba Mono (black-and-white) and Macumba Color (flat).
- Mono output is one path by default, `fill="currentColor"`,
  `fill-rule="evenodd"`, square viewBox, normalized padding. The
  opt-in duotone mode is the one exception: the same geometry as a
  low-opacity fill layer plus a solid contour layer, still
  `currentColor`; default output stays byte-identical.

## Conventions

- Code, comments, commits and documentation in English.
- Conventional Commits: `feat(core): ...`, `fix(cli): ...`,
  `docs: ...`, `chore(ci): ...`. Body explains why and how verified.
- Keep a Changelog: every user-visible change lands in `CHANGELOG.md`
  under Unreleased in the same commit.
- One SemVer version for the whole repo and all packages.
- Test-first where practical; golden mono-24 fixtures in
  `tests/fixtures/` gate Mono changes, synthetic in-code tests gate
  Color until Dawid's own color fixtures land (the previous flat set
  was removed: no rights to those graphics). Fixture output changes
  must be deliberate, reviewed and changelogged.
- `cargo fmt`, `cargo clippy -- -D warnings`, `cargo test` must pass.

## Distribution names

- crates.io: `macumba` (CLI), `macumba-core` (library).
- PyPI: `macumba-svg` (import module and command stay `macumba`).
- npm: `macumba`, WASM + TypeScript types only, no Rust binaries.
- Demo: https://dav.one/macumba/
- License: MIT.

## Publication

- Nothing is published, reserved or made public without Dawid's explicit
  signal. Release workflow is tag/manual triggered only.
