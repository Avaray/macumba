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
fn opaque_white_background_render_back_iou() {
    // Regression: render_back_iou used the source alpha as the
    // reference silhouette, so for opaque inputs it compared against
    // the whole crop rectangle (~0.64 median on real fixtures)
    // instead of the foreground mask.
    let size = 256;
    let mut rgba = synthetic_flat(size);
    for px in rgba.as_chunks_mut::<4>().0 {
        if px[3] == 0 {
            *px = [255, 255, 255, 255]; // opaque white background
        }
    }
    let image = Image {
        rgba: &rgba,
        width: size,
        height: size,
    };
    let out = convert_color(&image, &ColorConfig::default()).unwrap();
    assert!(
        out.report.render_back_iou > 0.95,
        "opaque silhouette IoU too low: {}",
        out.report.render_back_iou
    );
    // Same graphic on a transparent background: no regression, and the
    // two metrics agree closely.
    let transparent = synthetic_flat(size);
    let transparent_out = convert_color(
        &Image {
            rgba: &transparent,
            width: size,
            height: size,
        },
        &ColorConfig::default(),
    )
    .unwrap();
    assert!(transparent_out.report.render_back_iou > 0.95);
    assert!(
        (out.report.render_back_iou - transparent_out.report.render_back_iou).abs() < 0.02,
        "opaque {} vs transparent {} IoU diverge",
        out.report.render_back_iou,
        transparent_out.report.render_back_iou
    );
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

/// Panda regression: a dark-grey eye patch (brightness ~53) with a
/// black pupil inside a white face, black contour ring outside. Both
/// patch and pupil fall under the outline threshold; without semantic
/// detail protection they merge into one outline layer and the pupil
/// disappears.
#[test]
fn color_semantic_detail_protection_keeps_pupil() {
    let size = 256u32;
    let mut rgba = vec![0u8; (size * size * 4) as usize];
    let c = size as f64 / 2.0;
    for y in 0..size {
        for x in 0..size {
            let (dx, dy) = (x as f64 - c, y as f64 - c);
            let dist = (dx * dx + dy * dy).sqrt();
            let patch = ((x as f64 - c * 0.62) / 34.0).powi(2)
                + ((y as f64 - c * 0.9) / 46.0).powi(2)
                < 1.0;
            let pupil = ((x as f64 - c * 0.66) / 11.0).powi(2)
                + ((y as f64 - c * 0.92) / 15.0).powi(2)
                < 1.0;
            let px: [u8; 4] = if dist > c * 0.95 {
                [255, 255, 255, 255]
            } else if dist > c * 0.88 {
                [5, 5, 6, 255] // black contour
            } else if pupil {
                [0, 0, 1, 255] // black pupil
            } else if patch {
                [49, 50, 53, 255] // dark-grey eye patch
            } else {
                [246, 248, 248, 255] // white face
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
    let protected = convert_color(&image, &ColorConfig::default()).unwrap();
    assert!(
        protected.report.protected_components >= 1,
        "expected a rescued dark island / bimodal split"
    );
    assert!(
        protected
            .report
            .palette
            .iter()
            .any(|color| color == "#313235" || color == "#303135" || color == "#323336"),
        "grey patch must become a fill layer, palette: {:?}",
        protected.report.palette
    );
    let unprotected = convert_color(
        &image,
        &ColorConfig {
            semantic_detail_protection: false,
            ..ColorConfig::default()
        },
    )
    .unwrap();
    assert_eq!(unprotected.report.protected_components, 0);
    assert!(
        !unprotected
            .report
            .palette
            .iter()
            .any(|color| color == "#313235" || color == "#303135" || color == "#323336"),
        "without protection the patch stays in the outline layer"
    );
    assert!(protected.report.color_mae < unprotected.report.color_mae);
}

/// Ramen regression: thin brown stripes on cream and a pink stripe
/// pair separated by a thin white gap, inside a black contour. The
/// fill tuck used to dilate every fill into neighbouring fills, so
/// stripes grew by tuck_pixels on both sides and the pink pair
/// merged into one band. Tuck may only enter outline pixels.
#[test]
fn color_tuck_does_not_fatten_thin_stripes() {
    let size = 256u32;
    let mut rgba = vec![0u8; (size * size * 4) as usize];
    for y in 0..size {
        for x in 0..size {
            let px: [u8; 4] = if x < 16 || x >= size - 16 || y < 16 || y >= size - 16 {
                [255, 255, 255, 255] // background
            } else if x < 24 || x >= size - 24 || y < 24 || y >= size - 24 {
                [10, 10, 10, 255] // black contour
            } else if y < 150 {
                // cream with 6px brown stripes every 24px
                if (x % 24) < 6 {
                    [150, 100, 60, 255]
                } else {
                    [245, 230, 190, 255]
                }
            } else if (170..178).contains(&y) || (184..192).contains(&y) {
                [240, 110, 130, 255] // pink stripe pair, 6px white gap
            } else {
                [250, 250, 248, 255]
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
        out.report.color_mae < 6.0,
        "stripes distorted, color MAE too high: {}",
        out.report.color_mae
    );
}
