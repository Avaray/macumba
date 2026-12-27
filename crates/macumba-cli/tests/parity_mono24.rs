//! Golden parity gate: Rust Mono output must be byte-identical to the
//! Python Macumba Mono v2.4.0 reference on Dawid's mono-24 fixture set.
use macumba_core::{convert_mono, Image, MonoConfig};
use std::path::PathBuf;

#[test]
fn mono24_byte_identical_to_python_v240() {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures/mono-24");
    let expected: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(root.join("expected.json")).unwrap())
            .unwrap();
    let files = expected["files"].as_array().unwrap();
    assert_eq!(files.len(), 24);
    for file in files {
        let input = root.join("input").join(file["input"].as_str().unwrap());
        let img = image::open(&input).unwrap().to_rgba8();
        let (w, h) = img.dimensions();
        let out = convert_mono(
            &Image {
                width: w,
                height: h,
                rgba: img.as_raw(),
            },
            &MonoConfig::default(),
        )
        .unwrap();
        let golden =
            std::fs::read_to_string(root.join("expected").join(file["svg"].as_str().unwrap()))
                .unwrap();
        assert_eq!(out.svg, golden, "SVG mismatch for {}", file["input"]);
        assert_eq!(
            out.report.segment_count as u64,
            file["metrics"]["segment_count"].as_u64().unwrap(),
            "segment_count mismatch for {}",
            file["input"]
        );
        // IoU uses a Pillow-compatible rasterizer; corner-pixel rules
        // differ slightly between Pillow versions, so allow 5e-4.
        let iou_diff = (out.report.render_back_iou
            - file["metrics"]["render_back_iou"].as_f64().unwrap())
        .abs();
        assert!(
            iou_diff <= 5e-4,
            "render_back_iou mismatch for {}: diff {iou_diff}",
            file["input"]
        );
    }
}
