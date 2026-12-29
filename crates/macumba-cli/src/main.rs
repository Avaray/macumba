//! Macumba CLI: `macumba mono|color <input...> [options]`.
//! Batch walking, --jobs, --report JSON and --preview are wired; Mono
//! conversion runs through macumba-core (Mono and Color engines).

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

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
        --min-region-area <n>
                             Merge color regions smaller than n px,
                             color (default: 100)
        --no-smooth          Straight-line paths instead of cubic smoothing
        --no-shared-boundaries
                             Legacy layered color tracing instead of the
                             shared-boundary mosaic (default: mosaic)
        --preserve-framing   Keep original composition; no bbox crop/safe zone
        --foreground <css>   Mono silhouette color, any CSS color (default: currentColor)
        --background <css>   Mono background color, any CSS color (default: transparent)
        --foreground-class <class>
                             Mono silhouette CSS class, e.g. Tailwind text-gray-950
        --background-class <class>
                             Mono background CSS class, e.g. Tailwind fill-gray-50
        --fail-fast          Stop after the first conversion error
    -q, --quiet              Do not print per-file progress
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
    fail_fast: bool,
    quiet: bool,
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
        fail_fast: false,
        quiet: false,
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
            "--preserve-framing" => {
                args.mono.preserve_framing = true;
                args.color.preserve_framing = true;
            }
            "--fail-fast" => args.fail_fast = true,
            "-q" | "--quiet" => args.quiet = true,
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
                let v: f64 = next(&mut i, a)?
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
            "--no-shared-boundaries" => args.color.shared_boundaries = false,
            "--foreground" => args.mono.foreground = Some(next(&mut i, a)?),
            "--background" => args.mono.background = Some(next(&mut i, a)?),
            "--foreground-class" => args.mono.foreground_class = Some(next(&mut i, a)?),
            "--background-class" => args.mono.background_class = Some(next(&mut i, a)?),
            "--min-region-area" => {
                args.color.min_region_area = next(&mut i, a)?
                    .parse()
                    .map_err(|_| "--min-region-area must be a number")?
            }
            flag if flag.starts_with('-') => return Err(format!("unknown flag: {flag}")),
            path => args.inputs.push(path.into()),
        }
        i += 1;
    }
    if args.mono.canvas_size == 0 {
        return Err("--canvas must be positive".into());
    }
    if !(0.0..0.5).contains(&args.mono.padding_ratio) {
        return Err("--padding must be in [0, 0.5)".into());
    }
    if args.mono.simplify_epsilon < 0.0 {
        return Err("--epsilon must be non-negative".into());
    }
    if args.color.max_colors == 0 {
        return Err("--max-colors must be positive".into());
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
    // Duplicate output paths would race under --jobs and silently
    // overwrite each other sequentially; reject them up front.
    {
        let mut seen = HashSet::new();
        for f in &files {
            let stem = f.file_stem().unwrap_or_default();
            let dir = args
                .output_dir
                .clone()
                .unwrap_or_else(|| f.parent().map(Path::to_path_buf).unwrap_or_default());
            let output = dir.join(stem).with_extension("svg");
            if !seen.insert(output.clone()) {
                eprintln!(
                    "macumba: duplicate output path {} (from {}); rename inputs or split batches",
                    output.display(),
                    f.display()
                );
                return ExitCode::from(2);
            }
        }
    }
    let workers = if args.jobs == 0 {
        std::thread::available_parallelism()
            .map(|n| n.get())
            .unwrap_or(1)
            .min(8)
    } else {
        args.jobs
    }
    .min(files.len().max(1));
    let results: Vec<FileResult> = if workers <= 1 {
        let mut out = Vec::with_capacity(files.len());
        for f in &files {
            let r = convert_file(f, &args);
            let failed = r.error.is_some();
            out.push(r);
            if failed && args.fail_fast {
                break;
            }
        }
        out
    } else {
        let next = AtomicUsize::new(0);
        let stop = AtomicBool::new(false);
        let slots: Vec<std::sync::Mutex<Option<FileResult>>> =
            files.iter().map(|_| std::sync::Mutex::new(None)).collect();
        std::thread::scope(|scope| {
            for _ in 0..workers {
                scope.spawn(|| loop {
                    if args.fail_fast && stop.load(Ordering::Relaxed) {
                        break;
                    }
                    let idx = next.fetch_add(1, Ordering::Relaxed);
                    if idx >= files.len() {
                        break;
                    }
                    let r = convert_file(&files[idx], &args);
                    if r.error.is_some() {
                        stop.store(true, Ordering::Relaxed);
                    }
                    *slots[idx].lock().unwrap() = Some(r);
                });
            }
        });
        slots
            .into_iter()
            .filter_map(|s| s.into_inner().unwrap())
            .collect()
    };
    let mut failures = 0;
    for r in &results {
        match &r.error {
            Some(e) => {
                failures += 1;
                eprintln!("macumba: {}: {e}", r.input.display());
            }
            None => {
                if !args.quiet {
                    println!(
                        "{} -> {}",
                        r.input.display(),
                        r.output
                            .as_ref()
                            .map(|p| p.display().to_string())
                            .unwrap_or_default()
                    );
                }
            }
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
