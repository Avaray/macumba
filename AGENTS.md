# AGENTS.md

Rules for working on Macumba, modeled on the ime project practices.

## Project

- Macumba is black magic for silhouettes: specialized vectorization of character silhouettes, mono-pictograms and flat graphics into clean, icon-ready SVG. Not a general-purpose vectorizer.
- One Rust core (`crates/macumba-core`, no IO) backs the CLI, the Python module and the WASM package. Never fork engine logic into a binding.
- Engines: Macumba Mono (black-and-white) and Macumba Color (flat).
- Mono output is one path, `fill="currentColor"`, `fill-rule="evenodd"`, square viewBox, normalized padding.

## Conventions

- Visual quality outranks conversion speed and file size (Dawid, 2026-12-29): slower, more expensive computation is acceptable when it visibly improves the result. Judge engine changes visually on real graphics first; metrics alone do not see frayed edges.

- Code, comments, commits and documentation in English.
- Conventional Commits: `feat(core): ...`, `fix(cli): ...`, `docs: ...`, `chore(ci): ...`. Body explains why and how verified.
- Keep a Changelog: every user-visible change lands in `CHANGELOG.md` under Unreleased in the same commit.
- One SemVer version for the whole repo and all packages.
- Test-first where practical; golden mono-24 fixtures in `tests/fixtures/` gate Mono changes, synthetic in-code tests gate Color until Dawid's own color fixtures land (the previous flat set was removed: no rights to those graphics). Fixture output changes must be deliberate, reviewed and changelogged.
- `cargo fmt`, `cargo clippy -- -D warnings`, `cargo test` must pass.

## Distribution names

- crates.io: `macumba` (CLI), `macumba-core` (library).
- PyPI: `macumba-svg` (import module and command stay `macumba`).
- npm: `macumba`, WASM + TypeScript types only, no Rust binaries.
- Demo: https://dav.one/macumba/
- License: MIT.

## Publication

- Nothing is published, reserved or made public without Dawid's explicit signal. A version bump is that signal: never bump the version casually.
- Bump = release, no manual git tags. Pushing a new version in `Cargo.toml` to main triggers `.github/workflows/release.yml`, which checks every channel (GitHub Release, crates.io `macumba-core` and `macumba`, PyPI `macumba-svg`, npm `macumba`) for that exact version and publishes only where it is missing. Ordinary pushes, workflow edits and reruns after a partial failure therefore never publish twice. The workflow creates the GitHub Release and its `vX.Y.Z` tag.
- A release commit bumps the version everywhere at once (workspace `Cargo.toml` including the `macumba-core` dependency, `Cargo.lock`, `pyproject.toml`, `crates/macumba-wasm/package.json`) and moves the CHANGELOG Unreleased entries into a dated `[X.Y.Z]` section; the workflow refuses to release on a version mismatch or a missing changelog section.
- `workflow_dispatch` on the Release workflow is the manual recovery button: same idempotent check, publishes only what is still missing.
- Trusted publishing for the registries (crates.io, PyPI, npm); no registry tokens in secrets. The GitHub Release and its tag are created as Dawid, not the github-actions bot, using the `RELEASE_PAT` repository secret: a fine-grained PAT scoped to only this repository with Contents: Read and write. Without the secret the GitHub Release job fails with a clear error. macOS binaries and wheels are temporarily disabled in the workflow (runner capacity), entries commented out for easy restore.
