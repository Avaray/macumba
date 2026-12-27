//! Macumba CLI skeleton: `macumba mono|color <input...> [options]`.
//! Batch walking, --jobs, --report JSON and --preview are wired; Mono
//! conversion runs through macumba-core, Color reports the core stub error
//! per file until the Color port stage.

use std::path::{Path, PathBuf};
use std::process::ExitCode;

use macumba_core::{convert_color, convert_mono, ColorConfig, Image, MonoConfig};

const HELP: &str = "\
Macumba - black magic for silhouettes
Turn AI-generated pictograms and flat illustrations into clean, icon-ready SVG.

USAGE:
    macumba <mono|color> <input...> [OPTIONS]
    macumba --help
    macumba --version

OPTIONS:
    -o, --output-dir <dir>   Write SVGs to <dir> (default: next to each input)
    -r, --recursive          Recurse into input directories
        --jobs <n>           Parallel workers, 0 = auto (default: 0)
        --report <path>      Write a JSON report with per-file metrics
        --preview <path>     Write an HTML side-by-side preview
        --canvas <n>         SVG canvas size (default: 512)
        --padding <ratio>    Padding ratio (default: 0.0625)
        --cleanup <n>        Min component/hole area, mono (default: 12)
        --epsilon <f>        Simplify epsilon, mono (default: 1.0)
        --threshold <n>      Fixed threshold 0-255, mono (default: Otsu)
        --max-colors <n>     Palette size, color (default: 14)
        --no-smooth          Straight-line paths instead of cubic smoothing
    -h, --help               Print this help
    -V, --version            Print version
";

#[derive(Debug, Clone, Copy, PartialEq)]
enum Engine {
    Mono,
    Color,
}

#[derive(Debug)]
struct Args {
    engine: Engine,
    inputs: Vec<PathBuf>,
    output_dir: Option<PathBuf>,
    recursive: bool,
    jobs: usize,
    report: Option<PathBuf>,
    preview: Option<PathBuf>,
    mono: MonoConfig,
    color: ColorConfig,
}

fn parse_args(argv: &[String]) -> Result<Option<Args>, String> {
    let mut args = Args {
        engine: Engine::Mono,
        inputs: Vec::new(),
        output_dir: None,
        recursive: false,
        jobs: 0,
        report: None,
        preview: None,
        mono: MonoConfig::default(),
        color: ColorConfig::default(),
    };
    let mut seen_engine = false;
    let mut i = 0;
    let next = |i: &mut usize, flag: &str| -> Result<String, String> {
        *i += 1;
        argv.get(*i)
            .cloned()
            .ok_or_else(|| format!("{flag} needs a value"))
    };
    while i < argv.len() {
        let a = &argv[i];
        match a.as_str() {
            "-h" | "--help" => {
                print!("{HELP}");
                return Ok(None);
            }
            "-V" | "--version" => {
                println!("macumba {}", macumba_core::VERSION);
                return Ok(None);
            }
            "mono" | "color" if !seen_engine && args.inputs.is_empty() => {
                args.engine = if a == "mono" {
                    Engine::Mono
                } else {
                    Engine::Color
                };
                seen_engine = true;
            }
            "-r" | "--recursive" => args.recursive = true,
            "--no-smooth" => args.mono.smooth = false,
            "-o" | "--output-dir" => args.output_dir = Some(next(&mut i, a)?.into()),
            "--report" => args.report = Some(next(&mut i, a)?.into()),
            "--preview" => args.preview = Some(next(&mut i, a)?.into()),
            "--jobs" => {
                args.jobs = next(&mut i, a)?
                    .parse()
                    .map_err(|_| "--jobs must be a number")?
            }
            "--canvas" => {
                let v: u32 = next(&mut i, a)?
                    .parse()
                    .map_err(|_| "--canvas must be a number")?;
                args.mono.canvas_size = v;
                args.color.canvas_size = v;
            }
            "--padding" => {
                let v: f32 = next(&mut i, a)?
                    .parse()
                    .map_err(|_| "--padding must be a number")?;
                args.mono.padding_ratio = v;
                args.color.padding_ratio = v;
            }
            "--cleanup" => {
                let v: u32 = next(&mut i, a)?
                    .parse()
                    .map_err(|_| "--cleanup must be a number")?;
                args.mono.min_component_area = v;
                args.mono.min_hole_area = v;
            }
            "--epsilon" => {
                args.mono.simplify_epsilon = next(&mut i, a)?
                    .parse()
                    .map_err(|_| "--epsilon must be a number")?
            }
            "--threshold" => {
                args.mono.threshold = Some(
                    next(&mut i, a)?
                        .parse()
                        .map_err(|_| "--threshold must be 0-255")?,
                )
            }
            "--max-colors" => {
                args.color.max_colors = next(&mut i, a)?
                    .parse()
                    .map_err(|_| "--max-colors must be a number")?
            }
            flag if flag.starts_with('-') => return Err(format!("unknown flag: {flag}")),
            path => args.inputs.push(path.into()),
        }
        i += 1;
    }
    if args.inputs.is_empty() {
        return Err("no inputs; try `macumba mono icon.png` or `macumba --help`".into());
    }
    Ok(Some(args))
}

fn is_image(path: &Path) -> bool {
    matches!(
        path.extension()
            .and_then(|e| e.to_str())
            .map(|e| e.to_ascii_lowercase())
            .as_deref(),
        Some("png" | "jpg" | "jpeg" | "webp")
    )
}

fn collect(inputs: &[PathBuf], recursive: bool) -> Vec<PathBuf> {
    let mut files = Vec::new();
    for input in inputs {
        if input.is_dir() {
            collect_dir(input, recursive, &mut files);
        } else {
            files.push(input.clone());
        }
    }
    files.sort();
    files
}

fn collect_dir(dir: &Path, recursive: bool, out: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            if recursive {
                collect_dir(&path, recursive, out);
            }
        } else if is_image(&path) {
            out.push(path);
        }
    }
}

struct FileResult {
    input: PathBuf,
    output: Option<PathBuf>,
    report: Option<serde_json::Value>,
    svg: Option<String>,
    error: Option<String>,
}

fn convert_file(path: &Path, args: &Args) -> FileResult {
    let fail = |error: String| FileResult {
        input: path.to_path_buf(),
        output: None,
        report: None,
        svg: None,
        error: Some(error),
    };
    let img = match image::open(path) {
        Ok(img) => img.to_rgba8(),
        Err(e) => return fail(format!("cannot decode image: {e}")),
    };
    let (width, height) = img.dimensions();
    let image = Image {
        width,
        height,
        rgba: img.as_raw(),
    };
    let result = match args.engine {
        Engine::Mono => convert_mono(&image, &args.mono),
        Engine::Color => convert_color(&image, &args.color),
    };
    match result {
        Ok(out) => {
            let stem = path.file_stem().unwrap_or_default();
            let dir = args
                .output_dir
                .clone()
                .unwrap_or_else(|| path.parent().map(Path::to_path_buf).unwrap_or_default());
            let output = dir.join(stem).with_extension("svg");
            if let Err(e) =
                std::fs::create_dir_all(&dir).and_then(|_| std::fs::write(&output, &out.svg))
            {
                return fail(format!("cannot write {}: {e}", output.display()));
            }
            FileResult {
                input: path.to_path_buf(),
                output: Some(output),
                report: serde_json::to_value(&out.report).ok(),
                svg: Some(out.svg),
                error: None,
            }
        }
        Err(e) => fail(e.to_string()),
    }
}

fn run(args: Args) -> ExitCode {
    let files = collect(&args.inputs, args.recursive);
    if files.is_empty() {
        eprintln!("macumba: no image files found in inputs");
        return ExitCode::from(1);
    }
    // --jobs is parsed and reported; the stage-1 skeleton converts
    // sequentially. Parallel batching lands with the parity stage.
    let _ = args.jobs;
    let results: Vec<FileResult> = files.iter().map(|f| convert_file(f, &args)).collect();
    let mut failures = 0;
    for r in &results {
        match &r.error {
            Some(e) => {
                failures += 1;
                eprintln!("macumba: {}: {e}", r.input.display());
            }
            None => println!(
                "{} -> {}",
                r.input.display(),
                r.output
                    .as_ref()
                    .map(|p| p.display().to_string())
                    .unwrap_or_default()
            ),
        }
    }
    if let Some(report_path) = &args.report {
        let entries: Vec<serde_json::Value> = results
            .iter()
            .map(|r| {
                serde_json::json!({
                    "input": r.input.display().to_string(),
                    "output": r.output.as_ref().map(|p| p.display().to_string()),
                    "error": r.error,
                    "report": r.report,
                })
            })
            .collect();
        let doc = serde_json::json!({
            "algorithm": macumba_core::ALGORITHM_NAME,
            "algorithm_version": macumba_core::VERSION,
            "engine": match args.engine { Engine::Mono => "mono", Engine::Color => "color" },
            "files": entries,
        });
        if let Err(e) = std::fs::write(
            report_path,
            serde_json::to_string_pretty(&doc).unwrap_or_default(),
        ) {
            eprintln!(
                "macumba: cannot write report {}: {e}",
                report_path.display()
            );
            failures += 1;
        }
    }
    if let Some(preview_path) = &args.preview {
        let mut html = String::from(
            "<!doctype html><meta charset=utf-8><title>Macumba preview</title>\
             <style>body{font-family:system-ui}.row{display:flex;gap:1rem;align-items:center}\
             img,svg{width:160px;height:160px}</style><h1>Macumba preview</h1>",
        );
        for r in &results {
            if let Some(svg) = &r.svg {
                html.push_str(&format!(
                    "<div class=row><img src=\"{}\">{svg}<span>{}</span></div>",
                    r.input.display(),
                    r.input.display()
                ));
            }
        }
        if let Err(e) = std::fs::write(preview_path, html) {
            eprintln!(
                "macumba: cannot write preview {}: {e}",
                preview_path.display()
            );
            failures += 1;
        }
    }
    if failures > 0 {
        ExitCode::from(1)
    } else {
        ExitCode::SUCCESS
    }
}

fn main() -> ExitCode {
    let argv: Vec<String> = std::env::args().skip(1).collect();
    match parse_args(&argv) {
        Ok(Some(args)) => run(args),
        Ok(None) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("macumba: {e}");
            ExitCode::from(2)
        }
    }
}
