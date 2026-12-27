//! Synthetic Macumba Color gate: shapes generated in code, no bundled
//! artwork. Replaces the removed flat fixture set until Dawid supplies
//! his own color graphics.

use macumba_core::{convert_color, ColorConfig, Image};

fn synthetic_flat(size: u32) -> Vec<u8> {
    let mut rgba = vec![0u8; (size * size * 4) as usize];
    let c = size as f64 / 2.0;
    for y in 0..size {
        for x in 0..size {
            let (dx, dy) = (x as f64 - c, y as f64 - c);
            let dist = (dx * dx + dy * dy).sqrt();
            let px: [u8; 4] = if dist > c * 0.92 {
                [0, 0, 0, 0] // transparent background
            } else if dist > c * 0.82 {
                [20, 20, 20, 255] // thick dark outline ring
            } else if x < size / 2 {
                [232, 119, 94, 255] // pastel fill, left
            } else if y < size / 2 {
                [94, 160, 232, 255] // pastel fill, top right
            } else {
                [120, 210, 140, 255] // pastel fill, bottom right
            };
            let i = ((y * size + x) * 4) as usize;
            rgba[i..i + 4].copy_from_slice(&px);
        }
    }
    rgba
}

#[test]
fn color_synthetic_gate() {
    let size = 256;
    let rgba = synthetic_flat(size);
    let image = Image {
        rgba: &rgba,
        width: size,
        height: size,
    };
    let out = convert_color(&image, &ColorConfig::default()).unwrap();
    assert_eq!(out.report.engine, "color");
    assert!(out.svg.starts_with("<svg"));
    assert!(out.svg.contains("viewBox=\"0 0 512 512\""));
    assert!(
        out.report.colors >= 3,
        "expected at least 3 fill colors, got {}",
        out.report.colors
    );
    assert!(out.report.regions >= 3);
    assert!(out.report.outline_color.is_some(), "outline layer missing");
    assert!(out.report.layer_count >= 4);
    assert!(
        out.report.render_back_iou > 0.95,
        "silhouette IoU too low: {}",
        out.report.render_back_iou
    );
    assert!(
        out.report.color_mae < 20.0,
        "color MAE too high: {}",
        out.report.color_mae
    );
    // Deterministic: same input, byte-identical SVG.
    let again = convert_color(&image, &ColorConfig::default()).unwrap();
    assert_eq!(out.svg, again.svg);
}

#[test]
fn color_fills_are_clipped_to_silhouette() {
    // Thin outline (3px at 256): the old 3px tuck reached the
    // silhouette edge and smoothing pushed color outside the contour.
    let size = 256u32;
    let mut rgba = vec![0u8; (size * size * 4) as usize];
    let c = size as f64 / 2.0;
    for y in 0..size {
        for x in 0..size {
            let (dx, dy) = (x as f64 - c, y as f64 - c);
            let dist = (dx * dx + dy * dy).sqrt();
            let px: [u8; 4] = if dist > c * 0.9 {
                [0, 0, 0, 0]
            } else if dist > c * 0.9 - 3.0 {
                [10, 10, 10, 255]
            } else {
                [220, 40, 40, 255]
            };
            let i = ((y * size + x) * 4) as usize;
            rgba[i..i + 4].copy_from_slice(&px);
        }
    }
    let image = Image {
        rgba: &rgba,
        width: size,
        height: size,
    };
    let out = convert_color(&image, &ColorConfig::default()).unwrap();
    assert!(
        out.svg.contains("<clipPath id=\"macumba-clip-"),
        "{}",
        out.svg
    );
    assert!(out.svg.contains("clip-path=\"url(#macumba-clip-"));
    // Outline layer is rendered after (outside) the clipped group.
    let group_end = out.svg.find("</g>").expect("clipped group");
    assert!(
        out.svg[group_end..].contains("fill=\"#0a0a0a\""),
        "{}",
        out.svg
    );
}
