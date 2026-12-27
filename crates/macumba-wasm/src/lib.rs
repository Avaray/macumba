//! WebAssembly bindings for Macumba. Published to npm as `macumba`
//! (WASM + TypeScript types only, no Rust binaries). The browser decodes
//! the image via Canvas and passes RGBA pixels in.

use macumba_core::{convert_color, convert_mono, ColorConfig, Image, MonoConfig};
use wasm_bindgen::prelude::*;

fn to_js(out: Result<macumba_core::Output, macumba_core::Error>) -> Result<JsValue, JsValue> {
    match out {
        Ok(out) => {
            let report =
                serde_json::to_value(&out.report).map_err(|e| JsValue::from_str(&e.to_string()))?;
            let obj = js_sys::Object::new();
            js_sys::Reflect::set(&obj, &"svg".into(), &JsValue::from_str(&out.svg))?;
            let report_js = js_sys::JSON::parse(&report.to_string())?;
            js_sys::Reflect::set(&obj, &"report".into(), &report_js)?;
            Ok(obj.into())
        }
        Err(e) => Err(JsValue::from_str(&e.to_string())),
    }
}

/// Convert a mono-pictogram RGBA raster to SVG.
/// Returns `{ svg: string, report: object }`.
#[wasm_bindgen(js_name = convertMono)]
pub fn convert_mono_js(rgba: &[u8], width: u32, height: u32) -> Result<JsValue, JsValue> {
    let image = Image {
        width,
        height,
        rgba,
    };
    to_js(convert_mono(&image, &MonoConfig::default()))
}

/// Convert a flat color RGBA raster to SVG (engine port pending).
#[wasm_bindgen(js_name = convertColor)]
pub fn convert_color_js(rgba: &[u8], width: u32, height: u32) -> Result<JsValue, JsValue> {
    let image = Image {
        width,
        height,
        rgba,
    };
    to_js(convert_color(&image, &ColorConfig::default()))
}

#[wasm_bindgen(js_name = version)]
pub fn version_js() -> String {
    macumba_core::VERSION.to_string()
}
