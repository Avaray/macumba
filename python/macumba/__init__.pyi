from typing import Any, TypedDict

__version__: str

class MacumbaOutput(TypedDict):
    svg: str
    report: dict[str, Any]

def convert_mono(
    rgba: bytes,
    width: int,
    height: int,
    *,
    cleanup: int = ...,
    epsilon: float = ...,
    canvas: int = ...,
    padding: float = ...,
    threshold: int | None = ...,
    smooth: bool = ...,
    optimal_path: bool = ...,
    continuity: bool = ...,
    fair_curve: bool = ...,
    semantic_detail_protection: bool = ...,
    compact_path: bool = ...,
    preserve_framing: bool = ...,
    foreground: str | None = ...,
    background: str | None = ...,
    foreground_class: str | None = ...,
    background_class: str | None = ...,
) -> MacumbaOutput: ...
def convert_color(
    rgba: bytes,
    width: int,
    height: int,
    *,
    max_colors: int = ...,
    canvas: int = ...,
    padding: float = ...,
    outline_detection: bool = ...,
    min_region_area: int = ...,
    semantic_detail_protection: bool = ...,
    tuck_pixels: int = ...,
    preserve_framing: bool = ...,
) -> MacumbaOutput: ...
def convert_mono_bytes(
    data: bytes,
    *,
    cleanup: int = ...,
    epsilon: float = ...,
    canvas: int = ...,
    padding: float = ...,
    threshold: int | None = ...,
    smooth: bool = ...,
    optimal_path: bool = ...,
    continuity: bool = ...,
    fair_curve: bool = ...,
    semantic_detail_protection: bool = ...,
    compact_path: bool = ...,
    preserve_framing: bool = ...,
    foreground: str | None = ...,
    background: str | None = ...,
    foreground_class: str | None = ...,
    background_class: str | None = ...,
) -> MacumbaOutput: ...
def convert_color_bytes(
    data: bytes,
    *,
    max_colors: int = ...,
    canvas: int = ...,
    padding: float = ...,
    outline_detection: bool = ...,
    min_region_area: int = ...,
    semantic_detail_protection: bool = ...,
    tuck_pixels: int = ...,
    preserve_framing: bool = ...,
) -> MacumbaOutput: ...
