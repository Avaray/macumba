"""Console entry point placeholder.

The Python CLI mirrors the Rust binary UX (`macumba mono|color ...`).
Stage 1 ships the entry point; argument parity lands with the CLI stage.
"""

from __future__ import annotations

import sys

from . import __version__


def main(argv: list[str] | None = None) -> int:
    args = sys.argv[1:] if argv is None else argv
    if args and args[0] in ("-V", "--version"):
        print(f"macumba {__version__}")
        return 0
    print("macumba: Python CLI parity is in progress; use the Rust binary for now.")
    print("usage: macumba <mono|color> <input...> [options]")
    return 2 if args else 0


if __name__ == "__main__":
    raise SystemExit(main())
