//! CLI integration tests: exit codes, batch, --jobs, report, preview.

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

fn bin() -> &'static str {
    env!("CARGO_BIN_EXE_macumba")
}

fn fixture(engine: &str, name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/fixtures")
        .join(engine)
        .join("input")
        .join(name)
}

fn tmpdir(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("macumba-cli-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn run(args: &[&str]) -> Output {
    Command::new(bin()).args(args).output().unwrap()
}

#[test]
fn help_and_version() {
    let out = run(&["--help"]);
    assert!(out.status.success());
    assert!(String::from_utf8_lossy(&out.stdout).contains("USAGE"));
    let out = run(&["--version"]);
    assert!(out.status.success());
    assert!(String::from_utf8_lossy(&out.stdout).starts_with("macumba "));
}

#[test]
fn usage_errors_exit_2() {
    assert_eq!(run(&["mono"]).status.code(), Some(2));
    assert_eq!(run(&["mono", "x.png", "--nope"]).status.code(), Some(2));
    assert_eq!(
        run(&["mono", "x.png", "--canvas", "0"]).status.code(),
        Some(2)
    );
    assert_eq!(
        run(&["mono", "x.png", "--padding", "0.9"]).status.code(),
        Some(2)
    );
}

#[test]
fn missing_input_exit_1() {
    let out = run(&["mono", "/nonexistent/definitely-missing.png"]);
    assert_eq!(out.status.code(), Some(1));
}

#[test]
fn mono_batch_jobs_report_preview() {
    let dir = tmpdir("batch");
    let out_dir = dir.join("out");
    let a = fixture("mono-24", "batch6_20261226-205430-8861_00004.png");
    let b = fixture(
        "mono-24",
        "stylo-mono-sft-diverse_20261226-211518-c018_00013.png",
    );
    let report = dir.join("report.json");
    let preview = dir.join("preview.html");
    let out = run(&[
        "mono",
        a.to_str().unwrap(),
        b.to_str().unwrap(),
        "-o",
        out_dir.to_str().unwrap(),
        "--jobs",
        "2",
        "--report",
        report.to_str().unwrap(),
        "--preview",
        preview.to_str().unwrap(),
    ]);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let svgs: Vec<_> = std::fs::read_dir(&out_dir).unwrap().flatten().collect();
    assert_eq!(svgs.len(), 2);
    let doc: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(&report).unwrap()).unwrap();
    assert_eq!(doc["engine"], "mono");
    assert_eq!(doc["files"].as_array().unwrap().len(), 2);
    assert!(std::fs::read_to_string(&preview).unwrap().contains("<svg"));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn recursive_and_color() {
    let dir = tmpdir("recursive");
    let nested = dir.join("in/nested");
    std::fs::create_dir_all(&nested).unwrap();
    // Synthetic flat graphic generated in code (no bundled artwork).
    let mut img = image::RgbaImage::new(128, 128);
    for (x, y, px) in img.enumerate_pixels_mut() {
        *px = if x < 8 || y < 8 || x >= 120 || y >= 120 {
            image::Rgba([20, 20, 20, 255])
        } else if x < 64 {
            image::Rgba([232, 119, 94, 255])
        } else {
            image::Rgba([94, 160, 232, 255])
        };
    }
    img.save(nested.join("flat.png")).unwrap();
    let out_dir = dir.join("out");
    let out = run(&[
        "color",
        dir.join("in").to_str().unwrap(),
        "-r",
        "-o",
        out_dir.to_str().unwrap(),
        "--min-region-area",
        "200",
        "--quiet",
    ]);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(out_dir.join("flat.svg").exists());
    assert_eq!(
        run(&["color", "x.png", "--min-region-area", "abc"])
            .status
            .code(),
        Some(2)
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn duplicate_output_rejected() {
    let dir = tmpdir("dup");
    let a = dir.join("a/icon.png");
    let b = dir.join("b/icon.png");
    std::fs::create_dir_all(a.parent().unwrap()).unwrap();
    std::fs::create_dir_all(b.parent().unwrap()).unwrap();
    let src = fixture("mono-24", "batch6_20261226-205430-8861_00004.png");
    std::fs::copy(&src, &a).unwrap();
    std::fs::copy(&src, &b).unwrap();
    let out = run(&[
        "mono",
        a.to_str().unwrap(),
        b.to_str().unwrap(),
        "-o",
        dir.join("out").to_str().unwrap(),
    ]);
    assert_eq!(out.status.code(), Some(2));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn mono_foreground_background_flags() {
    let dir = tmpdir("paint");
    let input = fixture("mono-24", "batch6_20261226-205430-8861_00004.png");
    let out = run(&[
        "mono",
        input.to_str().unwrap(),
        "--output-dir",
        dir.to_str().unwrap(),
        "--foreground",
        "oklch(0.21 0.03 265)",
        "--background",
        "#f9fafb",
        "-q",
    ]);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let svg = std::fs::read_to_string(
        dir.join("batch6_20261226-205430-8861_00004.png")
            .with_extension("svg"),
    )
    .unwrap();
    assert!(svg.contains("fill=\"oklch(0.21 0.03 265)\""));
    assert!(svg.contains("<rect width=\"512\" height=\"512\" fill=\"#f9fafb\"/>"));
    // Color + class for one layer is an error, not a silent pick.
    let out = run(&[
        "mono",
        input.to_str().unwrap(),
        "--output-dir",
        dir.to_str().unwrap(),
        "--foreground",
        "#000",
        "--foreground-class",
        "text-black",
        "-q",
    ]);
    assert!(!out.status.success());
}
