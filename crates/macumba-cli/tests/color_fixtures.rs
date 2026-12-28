//! Golden gate: Macumba Color output on the author's own flat fixture
//! set (tests/fixtures/color). Metrics must match expected.json exactly;
//! deliberate engine changes update the golden file in the same commit.
use macumba_core::{convert_color, ColorConfig, Image};
use std::path::PathBuf;

#[test]
fn color_fixtures_match_golden_metrics() {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures/color");
    let expected: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(root.join("expected.json")).unwrap())
            .unwrap();
    let files = expected["files"].as_array().unwrap();
    assert_eq!(files.len(), 59);
    for file in files {
        let input = root.join(file["input"].as_str().unwrap());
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
        let name = file["input"].as_str().unwrap();
        assert_eq!(
            out.report.svg_bytes as u64,
            file["svg_bytes"].as_u64().unwrap(),
            "svg_bytes {name}"
        );
        assert_eq!(
            out.report.commands as u64,
            file["commands"].as_u64().unwrap(),
            "commands {name}"
        );
        assert_eq!(
            out.report.colors as u64,
            file["colors"].as_u64().unwrap(),
            "colors {name}"
        );
        assert_eq!(
            out.report.regions as u64,
            file["regions"].as_u64().unwrap(),
            "regions {name}"
        );
        assert!(
            (out.report.render_back_iou - file["render_back_iou"].as_f64().unwrap()).abs() <= 1e-6,
            "render_back_iou {name}"
        );
        assert!(
            (out.report.color_mae - file["color_mae"].as_f64().unwrap()).abs() <= 1e-6,
            "color_mae {name}"
        );
    }
}
