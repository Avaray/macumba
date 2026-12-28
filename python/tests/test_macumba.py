"""Python API and CLI tests (run against the built wheel / maturin develop)."""

import json
from pathlib import Path

import macumba
from macumba.cli import main

FIXTURES = Path(__file__).resolve().parents[2] / "tests" / "fixtures"


def solid_rgba(width, height, rgba):
    return bytes(rgba) * (width * height)


def test_version():
    assert macumba.__version__


def test_convert_mono_synthetic():
    # Black square on white, 64x64.
    px = bytearray()
    for y in range(64):
        for x in range(64):
            px += bytes((0, 0, 0, 255)) if 16 <= x < 48 and 16 <= y < 48 else bytes((255, 255, 255, 255))
    out = macumba.convert_mono(bytes(px), 64, 64)
    assert 'fill="currentColor"' in out["svg"]
    assert out["report"]["engine"] == "mono"


def test_convert_mono_duotone():
    px = bytearray()
    for y in range(64):
        for x in range(64):
            px += bytes((0, 0, 0, 255)) if 16 <= x < 48 and 16 <= y < 48 else bytes((255, 255, 255, 255))
    plain = macumba.convert_mono(bytes(px), 64, 64)
    assert plain["svg"].count("<path ") == 1
    out = macumba.convert_mono(bytes(px), 64, 64, duotone=True, duotone_opacity=0.25)
    assert out["svg"].count("<path ") == 2
    assert 'data-layer="fill"' in out["svg"]
    assert 'fill-opacity="0.25"' in out["svg"]
    assert 'data-layer="contour"' in out["svg"]
    assert out["report"]["layer_count"] == 2
    try:
        macumba.convert_mono(bytes(px), 64, 64, duotone=True, duotone_opacity=0.5)
    except ValueError:
        pass
    else:
        raise AssertionError("expected ValueError for duotone_opacity=0.5")


def test_convert_color_synthetic():
    px = bytearray()
    for y in range(64):
        for x in range(64):
            if x < 4 or y < 4 or x >= 60 or y >= 60:
                px += bytes((0, 0, 0, 255))
            elif x < 32:
                px += bytes((220, 60, 60, 255))
            else:
                px += bytes((60, 60, 220, 255))
    out = macumba.convert_color(bytes(px), 64, 64)
    assert "<svg" in out["svg"]
    assert out["report"]["engine"] == "color"
    assert out["report"]["colors"] >= 2


def test_bad_buffer_raises():
    try:
        macumba.convert_mono(b"\x00\x00", 64, 64)
    except ValueError:
        return
    raise AssertionError("expected ValueError")


def test_cli_mono_batch(tmp_path):
    src = FIXTURES / "mono-24" / "input" / "batch6_20261226-205430-8861_00004.png"
    report = tmp_path / "report.json"
    code = main(["mono", str(src), "-o", str(tmp_path), "--jobs", "2",
                 "--report", str(report), "--quiet"])
    assert code == 0
    assert (tmp_path / f"{src.stem}.svg").exists()
    doc = json.loads(report.read_text())
    assert doc["engine"] == "mono"
    assert doc["files"][0]["error"] is None


def test_cli_color_and_errors(tmp_path):
    # Dawid's own mono fixture doubles as a color CLI smoke input until
    # his own color fixtures land.
    src = FIXTURES / "mono-24" / "input" / "batch6_20261226-205430-8861_00004.png"
    assert main(["color", str(src), "-o", str(tmp_path),
                 "--min-region-area", "200", "-q"]) == 0
    assert (tmp_path / f"{src.stem}.svg").exists()
    assert main(["mono", str(tmp_path / "missing.png"), "-q"]) == 1
