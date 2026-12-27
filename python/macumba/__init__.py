"""Macumba: black magic for silhouettes.

Distribution name on PyPI is ``macumba-svg``; the import module and the
CLI command stay ``macumba``. The engine is the Rust core via PyO3.
"""

from ._macumba import (
    __version__,
    convert_color,
    convert_color_bytes,
    convert_mono,
    convert_mono_bytes,
)

__all__ = [
    "__version__",
    "convert_color",
    "convert_color_bytes",
    "convert_mono",
    "convert_mono_bytes",
]
