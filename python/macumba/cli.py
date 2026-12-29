"""Macumba CLI (Python entry point).

Mirrors the Rust binary argument-for-argument:
``macumba <mono|color> <input...> [options]``. Image decoding and the
engines run in Rust via PyO3, so the wheel needs no Pillow dependency
and honda-nodes can consume ``macumba-svg`` from PyPI exactly like ime.
"""

from __future__ import annotations

import argparse
import html
import json
import os
import sys
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

from . import __version__, convert_color_bytes, convert_mono_bytes

IMAGE_SUFFIXES = {".png", ".jpg", ".jpeg", ".webp"}


def build_parser() -> argparse.ArgumentParser:
    parser = argparse.ArgumentParser(
        prog="macumba",
        description=(
            "Macumba - black magic for silhouettes. Turn AI-generated "
            "pictograms and flat illustrations into clean, icon-ready SVG."
        ),
    )
    parser.add_argument("-V", "--version", action="version", version=f"macumba {__version__}")
    sub = parser.add_subparsers(dest="engine", required=True)
    for name in ("mono", "color"):
        p = sub.add_parser(name, help=f"convert with the Macumba {name.capitalize()} engine")
        p.add_argument("inputs", nargs="+", help="input image files or directories")
        p.add_argument("-o", "--output-dir", type=Path, default=None,
                       help="write SVGs to this directory (default: next to each input)")
        p.add_argument("-r", "--recursive", action="store_true",
                       help="recurse into input directories")
        p.add_argument("--jobs", type=int, default=0,
                       help="parallel workers, 0 = auto (default: 0)")
        p.add_argument("--report", type=Path, default=None,
                       help="write a JSON report with per-file metrics")
        p.add_argument("--preview", type=Path, default=None,
                       help="write an HTML side-by-side preview")
        p.add_argument("--canvas", type=int, default=512, help="SVG canvas size (default: 512)")
        p.add_argument("--padding", type=float, default=0.0625,
                       help="padding ratio (default: 0.0625)")
        p.add_argument("--cleanup", type=int, default=12,
                       help="min component/hole area, mono (default: 12)")
        p.add_argument("--epsilon", type=float, default=1.0,
                       help="simplify epsilon, mono (default: 1.0)")
        p.add_argument("--threshold", type=int, default=None,
                       help="fixed threshold 0-255, mono (default: Otsu)")
        p.add_argument("--max-colors", type=int, default=14,
                       help="palette size, color (default: 14)")
        p.add_argument("--min-region-area", type=int, default=100,
                       help="merge color regions smaller than n px, "
                            "color (default: 100)")
        p.add_argument("--no-smooth", action="store_true",
                       help="straight-line paths instead of cubic smoothing")
        p.add_argument("--preserve-framing", action="store_true",
                       help="keep original composition; no bbox crop/safe zone")
        p.add_argument("--foreground", default=None,
                       help="mono silhouette color, any CSS color "
                            "(default: currentColor)")
        p.add_argument("--background", default=None,
                       help="mono background color, any CSS color "
                            "(default: transparent)")
        p.add_argument("--foreground-class", default=None,
                       help="mono silhouette CSS class, e.g. Tailwind "
                            "text-gray-950")
        p.add_argument("--background-class", default=None,
                       help="mono background CSS class, e.g. Tailwind "
                            "fill-gray-50")
        p.add_argument("--fail-fast", action="store_true",
                       help="stop after the first conversion error")
        p.add_argument("-q", "--quiet", action="store_true",
                       help="do not print per-file progress")
    return parser


def collect(inputs: list[str], recursive: bool) -> list[Path]:
    files: list[Path] = []
    for raw in inputs:
        path = Path(raw)
        if path.is_dir():
            walker = path.rglob("*") if recursive else path.glob("*")
            files.extend(
                p for p in walker if p.is_file() and p.suffix.lower() in IMAGE_SUFFIXES
            )
        else:
            files.append(path)
    return sorted(files)


def convert_file(path: Path, args: argparse.Namespace) -> dict:
    result: dict = {"input": str(path), "output": None, "error": None,
                    "report": None, "svg": None}
    try:
        data = path.read_bytes()
        if args.engine == "mono":
            out = convert_mono_bytes(
                data,
                cleanup=args.cleanup,
                epsilon=args.epsilon,
                canvas=args.canvas,
                padding=args.padding,
                threshold=args.threshold,
                smooth=not args.no_smooth,
                preserve_framing=args.preserve_framing,
                foreground=args.foreground,
                background=args.background,
                foreground_class=args.foreground_class,
                background_class=args.background_class,
            )
        else:
            out = convert_color_bytes(
                data,
                max_colors=args.max_colors,
                min_region_area=args.min_region_area,
                canvas=args.canvas,
                padding=args.padding,
                preserve_framing=args.preserve_framing,
            )
        out_dir = args.output_dir or path.parent
        out_dir.mkdir(parents=True, exist_ok=True)
        output = out_dir / f"{path.stem}.svg"
        output.write_text(out["svg"], encoding="utf-8")
        result.update(output=str(output), report=out["report"], svg=out["svg"])
    except (OSError, ValueError) as exc:
        result["error"] = str(exc)
    return result


def main(argv: list[str] | None = None) -> int:
    parser = build_parser()
    args = parser.parse_args(argv)

    if args.canvas <= 0:
        parser.error("--canvas must be positive")
    if not 0.0 <= args.padding < 0.5:
        parser.error("--padding must be in [0, 0.5)")
    if args.epsilon < 0:
        parser.error("--epsilon must be non-negative")
    if args.max_colors <= 0:
        parser.error("--max-colors must be positive")
    if args.min_region_area < 0:
        parser.error("--min-region-area must be non-negative")
    if args.threshold is not None and not 0 <= args.threshold <= 255:
        parser.error("--threshold must be 0-255")
    if args.jobs < 0:
        parser.error("--jobs must be non-negative")

    files = collect(args.inputs, args.recursive)
    if not files:
        print("macumba: no image files found in inputs", file=sys.stderr)
        return 1

    seen: set[Path] = set()
    for path in files:
        output = (args.output_dir or path.parent) / f"{path.stem}.svg"
        if output in seen:
            print(
                f"macumba: duplicate output path {output} (from {path}); "
                "rename inputs or split batches",
                file=sys.stderr,
            )
            return 2
        seen.add(output)

    workers = args.jobs or min(os.cpu_count() or 1, 8)
    workers = max(1, min(workers, len(files)))
    if workers == 1 or args.fail_fast:
        results = []
        for path in files:
            result = convert_file(path, args)
            results.append(result)
            if result["error"] and args.fail_fast:
                break
    else:
        # The Rust engines release the GIL, so threads truly parallelize.
        with ThreadPoolExecutor(max_workers=workers) as pool:
            results = list(pool.map(lambda p: convert_file(p, args), files))

    failures = 0
    for result in results:
        if result["error"]:
            failures += 1
            print(f"macumba: {result['input']}: {result['error']}", file=sys.stderr)
        elif not args.quiet:
            print(f"{result['input']} -> {result['output']}")

    if args.report:
        doc = {
            "algorithm": "Macumba",
            "algorithm_version": __version__,
            "engine": args.engine,
            "files": [
                {k: r[k] for k in ("input", "output", "error", "report")}
                for r in results
            ],
        }
        try:
            args.report.write_text(json.dumps(doc, indent=2), encoding="utf-8")
        except OSError as exc:
            print(f"macumba: cannot write report {args.report}: {exc}", file=sys.stderr)
            failures += 1

    if args.preview:
        rows = "".join(
            '<div class=row><img src="{}">{}<span>{}</span></div>'.format(
                html.escape(r["input"], quote=True), r["svg"], html.escape(r["input"])
            )
            for r in results
            if r["svg"]
        )
        page = (
            "<!doctype html><meta charset=utf-8><title>Macumba preview</title>"
            "<style>body{font-family:system-ui}.row{display:flex;gap:1rem;"
            "align-items:center}img,svg{width:160px;height:160px}</style>"
            f"<h1>Macumba preview</h1>{rows}"
        )
        try:
            args.preview.write_text(page, encoding="utf-8")
        except OSError as exc:
            print(f"macumba: cannot write preview {args.preview}: {exc}", file=sys.stderr)
            failures += 1

    return 1 if failures else 0


if __name__ == "__main__":
    raise SystemExit(main())
