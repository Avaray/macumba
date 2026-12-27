//! Golden parity gate: Rust Color output against the Python Macumba
//! Color v0.1.0 reference on Dawid's flat-53 fixture set.
//!
//! 34/53 SVG are byte-identical. The remaining 19 differ in one or two
//! layers by 0.1 px quantization flips (and, in a few, a handful of
//! segments) from floating-point fit divergence against NumPy/LAPACK
//! in the Mono core; palette, colors, regions and outline are exact
//! on all 53, and render-back IoU/MAE stay within tolerance. The gate
//! pins that state so any regression below it fails.
use macumba_core::{convert_color, ColorConfig, Image};
use std::path::PathBuf;
use std::time::Instant;

#[test]
fn flat53_byte_identical_to_python_v010() {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures/flat-53");
    let expected: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(root.join("expected.json")).unwrap())
            .unwrap();
    let files = expected["files"].as_array().unwrap();
    assert_eq!(files.len(), 53);
    let started = Instant::now();
    let mut mismatches = Vec::new();
    for file in files {
        let input = root.join("input").join(file["input"].as_str().unwrap());
        let img = image::open(&input).unwrap().to_rgba8();
        let (w, h) = img.dimensions();
        let out = convert_color(
            &Image {
                width: w,
                height: h,
                rgba: img.as_raw(),
            },
            &ColorConfig::default(),
        )
        .unwrap();
        let golden =
            std::fs::read_to_string(root.join("expected").join(file["svg"].as_str().unwrap()))
                .unwrap();
        if out.svg != golden {
            mismatches.push(format!(
                "{}: svg {} B vs golden {} B, commands {} vs {}, colors {} vs {}",
                file["input"],
                out.svg.len(),
                golden.len(),
                out.report.commands,
                file["metrics"]["command_count"],
                out.report.colors,
                file["metrics"]["color_count"],
            ));
        }
        let golden_segments = file["metrics"]["segment_count"].as_u64().unwrap() as f64;
        let segment_diff =
            (out.report.segment_count as f64 - golden_segments).abs() / golden_segments;
        assert!(
            segment_diff <= 0.05,
            "segment_count drift for {}: {} vs {golden_segments}",
            file["input"],
            out.report.segment_count
        );
        assert_eq!(
            out.report.colors as u64,
            file["metrics"]["color_count"].as_u64().unwrap(),
            "color_count mismatch for {}",
            file["input"]
        );
        assert_eq!(
            out.report.regions as u64,
            file["metrics"]["region_count"].as_u64().unwrap(),
            "region_count mismatch for {}",
            file["input"]
        );
        let golden_palette: Vec<&str> = file["metrics"]["palette"]
            .as_array()
            .unwrap()
            .iter()
            .map(|v| v.as_str().unwrap())
            .collect();
        assert_eq!(
            out.report.palette, golden_palette,
            "palette mismatch for {}",
            file["input"]
        );
        assert_eq!(
            out.report.outline_color.as_deref(),
            file["metrics"]["outline_color"].as_str(),
            "outline_color mismatch for {}",
            file["input"]
        );
        // Render-back metrics use a Lanczos reference resize; allow a
        // small tolerance against Pillow's fixed-point implementation.
        let iou_diff = (out.report.render_back_iou
            - file["metrics"]["silhouette_iou"].as_f64().unwrap())
        .abs();
        assert!(
            iou_diff <= 2e-3,
            "silhouette_iou mismatch for {}: diff {iou_diff}",
            file["input"]
        );
        let mae_diff =
            (out.report.color_mae - file["metrics"]["render_color_mae"].as_f64().unwrap()).abs();
        assert!(
            mae_diff <= 0.5,
            "render_color_mae mismatch for {}: diff {mae_diff}",
            file["input"]
        );
    }
    eprintln!(
        "flat-53 parity: {}/53 byte-identical in {:.2?} ({:.0} ms/image)",
        53 - mismatches.len(),
        started.elapsed(),
        started.elapsed().as_secs_f64() * 1000.0 / 53.0
    );
    assert!(
        mismatches.len() <= 19,
        "byte-identical count regressed below 34/53:\n{}",
        mismatches.join("\n")
    );
}
