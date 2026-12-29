//! Python bindings for Macumba. Distribution name on PyPI is
//! `macumba-svg`; the import module and CLI command stay `macumba`.
//! All engine logic lives in macumba-core; this crate only converts
//! types, decodes raster bytes for the CLI, and releases the GIL.

use macumba_core::{convert_color, convert_mono, ColorConfig, Image, MonoConfig};
use pyo3::exceptions::PyValueError;
use pyo3::prelude::*;
use pyo3::types::PyDict;

fn output_to_dict<'py>(py: Python<'py>, out: macumba_core::Output) -> PyResult<Bound<'py, PyDict>> {
    let dict = PyDict::new(py);
    dict.set_item("svg", out.svg)?;
    let report =
        serde_json::to_value(&out.report).map_err(|e| PyValueError::new_err(e.to_string()))?;
    dict.set_item("report", pythonize(py, &report)?)?;
    Ok(dict)
}

fn pythonize<'py>(py: Python<'py>, value: &serde_json::Value) -> PyResult<Bound<'py, PyAny>> {
    Ok(match value {
        serde_json::Value::Null => py.None().into_bound(py),
        serde_json::Value::Bool(b) => b.into_pyobject(py)?.to_owned().into_any(),
        serde_json::Value::Number(n) => {
            if let Some(i) = n.as_i64() {
                i.into_pyobject(py)?.into_any()
            } else {
                n.as_f64().unwrap_or_default().into_pyobject(py)?.into_any()
            }
        }
        serde_json::Value::String(s) => s.into_pyobject(py)?.into_any(),
        serde_json::Value::Array(items) => {
            let list = pyo3::types::PyList::empty(py);
            for item in items {
                list.append(pythonize(py, item)?)?;
            }
            list.into_any()
        }
        serde_json::Value::Object(map) => {
            let dict = PyDict::new(py);
            for (k, v) in map {
                dict.set_item(k, pythonize(py, v)?)?;
            }
            dict.into_any()
        }
    })
}

/// Mono options shared by the RGBA and encoded-bytes entry points.
#[derive(Clone)]
struct MonoOptions {
    cleanup: u32,
    epsilon: f64,
    canvas: u32,
    padding: f64,
    threshold: Option<u8>,
    smooth: bool,
    optimal_path: bool,
    continuity: bool,
    fair_curve: bool,
    semantic_detail_protection: bool,
    compact_path: bool,
    preserve_framing: bool,
    foreground: Option<String>,
    background: Option<String>,
    foreground_class: Option<String>,
    background_class: Option<String>,
}

impl MonoOptions {
    fn config(&self) -> MonoConfig {
        MonoConfig {
            canvas_size: self.canvas,
            padding_ratio: self.padding,
            threshold: self.threshold,
            min_component_area: self.cleanup,
            min_hole_area: self.cleanup,
            simplify_epsilon: self.epsilon,
            smooth: self.smooth,
            optimal_path: self.optimal_path,
            continuity: self.continuity,
            fair_curve: self.fair_curve,
            semantic_detail_protection: self.semantic_detail_protection,
            compact_path: self.compact_path,
            preserve_framing: self.preserve_framing,
            foreground: self.foreground.clone(),
            background: self.background.clone(),
            foreground_class: self.foreground_class.clone(),
            background_class: self.background_class.clone(),
            ..MonoConfig::default()
        }
    }
}

#[derive(Clone, Copy)]
struct ColorOptions {
    max_colors: u32,
    canvas: u32,
    padding: f64,
    outline_detection: bool,
    min_region_area: u32,
    semantic_detail_protection: bool,
    tuck_pixels: u32,
    preserve_framing: bool,
}

impl ColorOptions {
    fn config(&self) -> ColorConfig {
        ColorConfig {
            canvas_size: self.canvas,
            padding_ratio: self.padding,
            max_colors: self.max_colors,
            outline_detection: self.outline_detection,
            min_region_area: self.min_region_area,
            semantic_detail_protection: self.semantic_detail_protection,
            tuck_pixels: self.tuck_pixels,
            preserve_framing: self.preserve_framing,
            ..ColorConfig::default()
        }
    }
}

fn run_mono(
    py: Python<'_>,
    rgba: Vec<u8>,
    width: u32,
    height: u32,
    options: MonoOptions,
) -> PyResult<Bound<'_, PyDict>> {
    let config = options.config();
    let out = py
        .allow_threads(|| {
            convert_mono(
                &Image {
                    width,
                    height,
                    rgba: &rgba,
                },
                &config,
            )
        })
        .map_err(|e| PyValueError::new_err(e.to_string()))?;
    output_to_dict(py, out)
}

fn run_color(
    py: Python<'_>,
    rgba: Vec<u8>,
    width: u32,
    height: u32,
    options: ColorOptions,
) -> PyResult<Bound<'_, PyDict>> {
    let config = options.config();
    let out = py
        .allow_threads(|| {
            convert_color(
                &Image {
                    width,
                    height,
                    rgba: &rgba,
                },
                &config,
            )
        })
        .map_err(|e| PyValueError::new_err(e.to_string()))?;
    output_to_dict(py, out)
}

fn decode(data: &[u8]) -> PyResult<(Vec<u8>, u32, u32)> {
    let img = image::load_from_memory(data)
        .map_err(|e| PyValueError::new_err(format!("cannot decode image: {e}")))?
        .to_rgba8();
    let (width, height) = img.dimensions();
    Ok((img.into_raw(), width, height))
}

/// Convert a mono-pictogram RGBA raster to SVG.
/// Returns {"svg": str, "report": dict}.
#[pyfunction]
#[pyo3(signature = (rgba, width, height, *, cleanup=12, epsilon=1.0, canvas=512, padding=0.0625, threshold=None, smooth=true, optimal_path=true, continuity=true, fair_curve=true, semantic_detail_protection=true, compact_path=true, preserve_framing=false, foreground=None, background=None, foreground_class=None, background_class=None))]
#[allow(clippy::too_many_arguments)]
fn convert_mono_py<'py>(
    py: Python<'py>,
    rgba: Vec<u8>,
    width: u32,
    height: u32,
    cleanup: u32,
    epsilon: f64,
    canvas: u32,
    padding: f64,
    threshold: Option<u8>,
    smooth: bool,
    optimal_path: bool,
    continuity: bool,
    fair_curve: bool,
    semantic_detail_protection: bool,
    compact_path: bool,
    preserve_framing: bool,
    foreground: Option<String>,
    background: Option<String>,
    foreground_class: Option<String>,
    background_class: Option<String>,
) -> PyResult<Bound<'py, PyDict>> {
    run_mono(
        py,
        rgba,
        width,
        height,
        MonoOptions {
            cleanup,
            epsilon,
            canvas,
            padding,
            threshold,
            smooth,
            optimal_path,
            continuity,
            fair_curve,
            semantic_detail_protection,
            compact_path,
            preserve_framing,
            foreground,
            background,
            foreground_class,
            background_class,
        },
    )
}

/// Convert a flat color RGBA raster to SVG.
#[pyfunction]
#[pyo3(signature = (rgba, width, height, *, max_colors=14, canvas=512, padding=0.0625, outline_detection=true, min_region_area=100, semantic_detail_protection=true, tuck_pixels=3, preserve_framing=false))]
#[allow(clippy::too_many_arguments)]
fn convert_color_py<'py>(
    py: Python<'py>,
    rgba: Vec<u8>,
    width: u32,
    height: u32,
    max_colors: u32,
    canvas: u32,
    padding: f64,
    outline_detection: bool,
    min_region_area: u32,
    semantic_detail_protection: bool,
    tuck_pixels: u32,
    preserve_framing: bool,
) -> PyResult<Bound<'py, PyDict>> {
    run_color(
        py,
        rgba,
        width,
        height,
        ColorOptions {
            max_colors,
            canvas,
            padding,
            outline_detection,
            min_region_area,
            semantic_detail_protection,
            tuck_pixels,
            preserve_framing,
        },
    )
}

/// Decode PNG/JPEG/WebP bytes in Rust and convert with Mono.
/// Used by the Python CLI so the wheel needs no Pillow dependency.
#[pyfunction]
#[pyo3(signature = (data, *, cleanup=12, epsilon=1.0, canvas=512, padding=0.0625, threshold=None, smooth=true, optimal_path=true, continuity=true, fair_curve=true, semantic_detail_protection=true, compact_path=true, preserve_framing=false, foreground=None, background=None, foreground_class=None, background_class=None))]
#[allow(clippy::too_many_arguments)]
fn convert_mono_bytes_py<'py>(
    py: Python<'py>,
    data: &[u8],
    cleanup: u32,
    epsilon: f64,
    canvas: u32,
    padding: f64,
    threshold: Option<u8>,
    smooth: bool,
    optimal_path: bool,
    continuity: bool,
    fair_curve: bool,
    semantic_detail_protection: bool,
    compact_path: bool,
    preserve_framing: bool,
    foreground: Option<String>,
    background: Option<String>,
    foreground_class: Option<String>,
    background_class: Option<String>,
) -> PyResult<Bound<'py, PyDict>> {
    let (rgba, width, height) = decode(data)?;
    run_mono(
        py,
        rgba,
        width,
        height,
        MonoOptions {
            cleanup,
            epsilon,
            canvas,
            padding,
            threshold,
            smooth,
            optimal_path,
            continuity,
            fair_curve,
            semantic_detail_protection,
            compact_path,
            preserve_framing,
            foreground,
            background,
            foreground_class,
            background_class,
        },
    )
}

/// Decode PNG/JPEG/WebP bytes in Rust and convert with Color.
#[pyfunction]
#[pyo3(signature = (data, *, max_colors=14, canvas=512, padding=0.0625, outline_detection=true, min_region_area=100, semantic_detail_protection=true, tuck_pixels=3, preserve_framing=false))]
#[allow(clippy::too_many_arguments)]
fn convert_color_bytes_py<'py>(
    py: Python<'py>,
    data: &[u8],
    max_colors: u32,
    canvas: u32,
    padding: f64,
    outline_detection: bool,
    min_region_area: u32,
    semantic_detail_protection: bool,
    tuck_pixels: u32,
    preserve_framing: bool,
) -> PyResult<Bound<'py, PyDict>> {
    let (rgba, width, height) = decode(data)?;
    run_color(
        py,
        rgba,
        width,
        height,
        ColorOptions {
            max_colors,
            canvas,
            padding,
            outline_detection,
            min_region_area,
            semantic_detail_protection,
            tuck_pixels,
            preserve_framing,
        },
    )
}

#[pymodule]
fn _macumba(m: &Bound<'_, PyModule>) -> PyResult<()> {
    m.add("__version__", macumba_core::VERSION)?;
    m.add_function(wrap_pyfunction!(convert_mono_py, m)?)?;
    m.add_function(wrap_pyfunction!(convert_color_py, m)?)?;
    m.add_function(wrap_pyfunction!(convert_mono_bytes_py, m)?)?;
    m.add_function(wrap_pyfunction!(convert_color_bytes_py, m)?)?;
    // Public names without the _py suffix.
    for (public, private) in [
        ("convert_mono", "convert_mono_py"),
        ("convert_color", "convert_color_py"),
        ("convert_mono_bytes", "convert_mono_bytes_py"),
        ("convert_color_bytes", "convert_color_bytes_py"),
    ] {
        m.add(public, m.getattr(private)?)?;
    }
    Ok(())
}
