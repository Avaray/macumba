//! WebAssembly bindings for Macumba. Published to npm as `macumba`
//! (WASM + TypeScript types only, no Rust binaries). The browser decodes
//! the image via Canvas and passes RGBA pixels in; nothing is uploaded.

use macumba_core::{convert_color, convert_mono, ColorConfig, Image, MonoConfig};
use wasm_bindgen::prelude::*;

#[wasm_bindgen(typescript_custom_section)]
const TS_TYPES: &'static str = r#"
export interface MonoConfig {
  canvasSize?: number;
  paddingRatio?: number;
  preserveFraming?: boolean;
  threshold?: number | null;
  minComponentArea?: number;
  minHoleArea?: number;
  simplifyEpsilon?: number;
  smooth?: boolean;
  cornerDetection?: boolean;
  cornerAngle?: number;
  limitCurveOffset?: boolean;
  maxCurveOffset?: number;
  segmentLengthSmoothing?: boolean;
  bezierFitting?: boolean;
  renderBackSelection?: boolean;
  optimalPath?: boolean;
  optimalPathPenalty?: number;
  optimalPathMaxSpan?: number;
  optimalCurveDeviation?: number;
  continuity?: boolean;
  continuityTolerance?: number;
  continuityMinRun?: number;
  compactPath?: boolean;
  compactPrecision?: number;
  mdlMerge?: boolean;
  curveFairness?: boolean;
  fairnessIouBudget?: number;
  intentDp?: boolean;
  coverageSdf?: boolean;
  semanticDetailProtection?: boolean;
  collectionGrammar?: boolean;
  smallSizePolish?: boolean;
  fairCurve?: boolean;
  fairCurveTolerance?: number;
  fairCurveWindow?: number;
  mdlMergeTolerance?: number;
  mdlMergeWeight?: number;
  intentDpByteWeight?: number;
  intentDpCurvatureWeight?: number;
  intentDpCoverage?: boolean;
  collectionPrior?: [number, number] | null;
  foreground?: string | null;
  background?: string | null;
  foregroundClass?: string | null;
  backgroundClass?: string | null;
}
export interface ColorConfig {
  canvasSize?: number;
  paddingRatio?: number;
  preserveFraming?: boolean;
  maxColors?: number;
  mergeColorDistance?: number;
  outlineDetection?: boolean;
  outlineThreshold?: number;
  outlineMaxSaturation?: number;
  minRegionArea?: number;
  semanticDetailProtection?: boolean;
  cleanupArea?: number;
  tuckPixels?: number;
  mono?: MonoConfig;
}
export interface Report {
  algorithm: string;
  algorithm_version: string;
  engine: string;
  width: number;
  height: number;
  canvas_size: number;
  threshold: number | null;
  foreground_ratio: number;
  components: number;
  holes: number;
  removed_components: number;
  removed_holes: number;
  loops: number;
  commands: number;
  svg_bytes: number;
  colors: number;
  regions: number;
  segment_count: number;
  point_count: number;
  render_back_iou: number;
  continuity_accepted_loops: number;
  continuity_repairs: number;
  fair_accepted_loops: number;
  protected_components: number;
  protected_holes: number;
  median_thickness_px: number;
  median_gap_px: number;
  palette: string[];
  outline_color: string | null;
  outline_ratio: number;
  layer_count: number;
  color_mae: number;
}
export interface MacumbaOutput {
  svg: string;
  report: Report;
}
"#;

fn parse_config<T>(config: Option<JsValue>) -> Result<T, JsValue>
where
    T: serde::de::DeserializeOwned + Default,
{
    match config {
        None => Ok(T::default()),
        Some(v) if v.is_undefined() || v.is_null() => Ok(T::default()),
        Some(v) => {
            let json = js_sys::JSON::stringify(&v)?
                .as_string()
                .ok_or_else(|| JsValue::from_str("config must be a plain object"))?;
            serde_json::from_str(&json)
                .map_err(|e| JsValue::from_str(&format!("invalid config: {e}")))
        }
    }
}

fn to_js(out: Result<macumba_core::Output, macumba_core::Error>) -> Result<JsValue, JsValue> {
    match out {
        Ok(out) => {
            let obj = js_sys::Object::new();
            js_sys::Reflect::set(&obj, &"svg".into(), &JsValue::from_str(&out.svg))?;
            let report = serde_json::to_string(&out.report)
                .map_err(|e| JsValue::from_str(&e.to_string()))?;
            js_sys::Reflect::set(&obj, &"report".into(), &js_sys::JSON::parse(&report)?)?;
            Ok(obj.into())
        }
        Err(e) => Err(JsValue::from_str(&e.to_string())),
    }
}

/// Convert a mono-pictogram RGBA raster to SVG. `config` is a partial
/// `MonoConfig`; omitted fields keep the Macumba Mono defaults.
#[wasm_bindgen(js_name = convertMono, unchecked_return_type = "MacumbaOutput")]
pub fn convert_mono_js(
    rgba: &[u8],
    width: u32,
    height: u32,
    #[wasm_bindgen(unchecked_param_type = "MonoConfig")] config: Option<JsValue>,
) -> Result<JsValue, JsValue> {
    let cfg: MonoConfig = parse_config(config)?;
    let image = Image {
        width,
        height,
        rgba,
    };
    to_js(convert_mono(&image, &cfg))
}

/// Convert a flat color RGBA raster to SVG. `config` is a partial
/// `ColorConfig` with a nested partial `mono` config.
#[wasm_bindgen(js_name = convertColor, unchecked_return_type = "MacumbaOutput")]
pub fn convert_color_js(
    rgba: &[u8],
    width: u32,
    height: u32,
    #[wasm_bindgen(unchecked_param_type = "ColorConfig")] config: Option<JsValue>,
) -> Result<JsValue, JsValue> {
    let cfg: ColorConfig = parse_config(config)?;
    let image = Image {
        width,
        height,
        rgba,
    };
    to_js(convert_color(&image, &cfg))
}

#[wasm_bindgen(js_name = version)]
pub fn version_js() -> String {
    macumba_core::VERSION.to_string()
}
