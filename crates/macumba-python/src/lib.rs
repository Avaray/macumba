//! Python bindings for Macumba. Distribution name on PyPI is
//! `macumba-svg`; the import module and CLI command stay `macumba`.
//! Stage 1: API surface wired to macumba-core Mono; Color returns the
//! core stub error until its port stage.

use macumba_core::{convert_color, convert_mono, ColorConfig, Image, MonoConfig};
use pyo3::exceptions::PyValueError;
use pyo3::prelude::*;
use pyo3::types::PyDict;

fn output_to_dict<'py>(py: Python<'py>, out: macumba_core::Output) -> PyResult<Bound<'py, PyDict>> {
    let dict = PyDict::new(py);
    dict.set_item("svg", out.svg)?;
    let report =
        serde_json::to_value(&out.report).map_err(|e| PyValueError::new_err(e.to_string()))?;
    let report_obj = pythonize(py, &report)?;
    dict.set_item("report", report_obj)?;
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

/// Convert a mono-pictogram RGBA raster to SVG.
/// Returns {"svg": str, "report": dict}.
#[pyfunction]
#[pyo3(signature = (rgba, width, height, *, cleanup=12, epsilon=1.0, canvas=512, padding=0.0625, threshold=None, smooth=true))]
#[allow(clippy::too_many_arguments)]
fn convert_mono_py<'py>(
    py: Python<'py>,
    rgba: &[u8],
    width: u32,
    height: u32,
    cleanup: u32,
    epsilon: f64,
    canvas: u32,
    padding: f64,
    threshold: Option<u8>,
    smooth: bool,
) -> PyResult<Bound<'py, PyDict>> {
    let config = MonoConfig {
        canvas_size: canvas,
        padding_ratio: padding,
        threshold,
        min_component_area: cleanup,
        min_hole_area: cleanup,
        simplify_epsilon: epsilon,
        smooth,
        ..MonoConfig::default()
    };
    let image = Image {
        width,
        height,
        rgba,
    };
    let out = convert_mono(&image, &config).map_err(|e| PyValueError::new_err(e.to_string()))?;
    output_to_dict(py, out)
}

/// Convert a flat color RGBA raster to SVG (engine port pending).
#[pyfunction]
#[pyo3(signature = (rgba, width, height, *, max_colors=14, canvas=512, padding=0.0625))]
fn convert_color_py<'py>(
    py: Python<'py>,
    rgba: &[u8],
    width: u32,
    height: u32,
    max_colors: u32,
    canvas: u32,
    padding: f64,
) -> PyResult<Bound<'py, PyDict>> {
    let config = ColorConfig {
        canvas_size: canvas,
        padding_ratio: padding,
        max_colors,
        ..ColorConfig::default()
    };
    let image = Image {
        width,
        height,
        rgba,
    };
    let out = convert_color(&image, &config).map_err(|e| PyValueError::new_err(e.to_string()))?;
    output_to_dict(py, out)
}

#[pymodule]
fn macumba(m: &Bound<'_, PyModule>) -> PyResult<()> {
    m.add("__version__", macumba_core::VERSION)?;
    m.add_function(wrap_pyfunction!(convert_mono_py, m)?)?;
    m.add_function(wrap_pyfunction!(convert_color_py, m)?)?;
    // Public names without the _py suffix.
    m.add("convert_mono", m.getattr("convert_mono_py")?)?;
    m.add("convert_color", m.getattr("convert_color_py")?)?;
    Ok(())
}
