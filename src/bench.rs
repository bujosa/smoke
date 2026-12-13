//! Zero-dependency compiler pipeline & bundle footprint benchmark (`aether bench`).
//!
//! Measures end-to-end analysis (lex + parse + resolve + check + typeck), multi-target
//! codegen (Server, Web, Mobile, Edge), minification savings, AI-context compression,
//! and compiler throughput in KLOC/s.

use std::path::Path;
use std::time::Instant;

use crate::analyze_file;
use crate::ast::Item;
use crate::codegen::{backend, edge, minify, mobile, web};
use crate::context::build_context_markdown;
use crate::json::Json;

pub struct BenchReport {
    pub file: String,
    pub iterations: usize,
    pub source_files: usize,
    pub source_lines: usize,
    pub source_bytes: usize,
    pub models: usize,
    pub services: usize,
    pub views: usize,
    pub routes: usize,
    pub analyze_avg_us: u64,
    pub analyze_min_us: u64,
    pub server_emit_us: u64,
    pub web_emit_us: u64,
    pub mobile_emit_us: u64,
    pub edge_emit_us: u64,
    pub total_pipeline_us: u64,
    pub throughput_kloc_s: f64,
    pub server_bytes: usize,
    pub web_html_bytes: usize,
    pub web_js_bytes: usize,
    pub web_js_min_bytes: usize,
    pub web_css_bytes: usize,
    pub web_css_min_bytes: usize,
    pub mobile_bytes: usize,
    pub edge_bytes: usize,
    pub context_bytes: usize,
}

pub fn run_benchmark(path: impl AsRef<Path>, iterations: usize) -> Result<BenchReport, String> {
    let iters = iterations.clamp(1, 200);
    let path_str = path.as_ref().display().to_string();

    // Warmup & validation
    let warmup = analyze_file(path.as_ref())?;
    if warmup.has_errors() {
        return Err(format!(
            "Cannot benchmark '{}': file has compile errors",
            path_str
        ));
    }

    let source_files = warmup.files.entries.len();
    let source_lines: usize = warmup
        .files
        .entries
        .iter()
        .map(|e| e.file.source.lines().count())
        .sum();
    let source_bytes: usize = warmup
        .files
        .entries
        .iter()
        .map(|e| e.file.source.len())
        .sum();

    let mut models = 0usize;
    let mut services = 0usize;
    let mut views = 0usize;
    let mut routes = 0usize;
    for item in &warmup.program.items {
        match item {
            Item::Model(_) => models += 1,
            Item::Service(_) => services += 1,
            Item::View(_) => views += 1,
            Item::Route(_) => routes += 1,
            _ => {}
        }
    }

    let mut analyze_sum_us = 0u128;
    let mut analyze_min_us = u128::MAX;
    for _ in 0..iters {
        let t0 = Instant::now();
        let _ = analyze_file(path.as_ref())?;
        let dt = t0.elapsed().as_micros();
        analyze_sum_us += dt;
        if dt < analyze_min_us {
            analyze_min_us = dt;
        }
    }
    let analyze_avg_us = (analyze_sum_us / iters as u128) as u64;
    let analyze_min_us = analyze_min_us as u64;

    let mut server_sum_us = 0u128;
    let mut web_sum_us = 0u128;
    let mut mobile_sum_us = 0u128;
    let mut edge_sum_us = 0u128;

    let mut server_bytes = 0usize;
    let mut web_html_bytes = 0usize;
    let mut web_js_bytes = 0usize;
    let mut web_css_bytes = 0usize;
    let mut mobile_bytes = 0usize;
    let mut edge_bytes = 0usize;
    let mut web_js_sample = String::new();

    for i in 0..iters {
        let t_s = Instant::now();
        let s = backend::emit_server(&warmup.program);
        server_sum_us += t_s.elapsed().as_micros();

        let t_w = Instant::now();
        let w = web::emit_web(&warmup.program);
        web_sum_us += t_w.elapsed().as_micros();

        let t_m = Instant::now();
        let m = mobile::emit_mobile(&warmup.program);
        mobile_sum_us += t_m.elapsed().as_micros();

        let t_e = Instant::now();
        let e = edge::emit_edge_worker(&warmup.program);
        edge_sum_us += t_e.elapsed().as_micros();

        if i == 0 {
            server_bytes = s.len();
            web_html_bytes = w.html.len();
            web_js_bytes = w.js.len();
            web_css_bytes = w.css.len();
            mobile_bytes = m.len();
            edge_bytes = e.len();
            web_js_sample = w.js;
        }
    }

    let server_emit_us = (server_sum_us / iters as u128) as u64;
    let web_emit_us = (web_sum_us / iters as u128) as u64;
    let mobile_emit_us = (mobile_sum_us / iters as u128) as u64;
    let edge_emit_us = (edge_sum_us / iters as u128) as u64;
    let total_pipeline_us =
        analyze_avg_us + server_emit_us + web_emit_us + mobile_emit_us + edge_emit_us;

    let throughput_kloc_s = if analyze_avg_us > 0 {
        (source_lines as f64 / 1000.0) / (analyze_avg_us as f64 / 1_000_000.0)
    } else {
        0.0
    };

    let web_js_min_bytes = minify::minify_js(&web_js_sample).len();
    let web_css_min_bytes = web::emit_styles(&warmup.program, true).len();
    let context_bytes =
        build_context_markdown(&warmup.program, &warmup.files, &warmup.diagnostics).len();

    Ok(BenchReport {
        file: path_str,
        iterations: iters,
        source_files,
        source_lines,
        source_bytes,
        models,
        services,
        views,
        routes,
        analyze_avg_us,
        analyze_min_us,
        server_emit_us,
        web_emit_us,
        mobile_emit_us,
        edge_emit_us,
        total_pipeline_us,
        throughput_kloc_s,
        server_bytes,
        web_html_bytes,
        web_js_bytes,
        web_js_min_bytes,
        web_css_bytes,
        web_css_min_bytes,
        mobile_bytes,
        edge_bytes,
        context_bytes,
    })
}

pub fn format_bench_human(r: &BenchReport) -> String {
    let ms = |us: u64| format!("{:.2} ms", us as f64 / 1000.0);
    let kb = |b: usize| format!("{:.1} KB", b as f64 / 1024.0);
    let js_ratio = if r.web_js_bytes > 0 {
        100.0 * (1.0 - (r.web_js_min_bytes as f64 / r.web_js_bytes as f64))
    } else {
        0.0
    };
    let ctx_ratio = if r.source_bytes > 0 {
        100.0 * (r.context_bytes as f64 / r.source_bytes as f64)
    } else {
        0.0
    };
    let brand = crate::brand::Brand::from_source(Path::new(&r.file)).unwrap_or_default();
    let title = brand.title();
    let bin = brand.binary();
    format!(
        "{title} Compiler Benchmark ({} iterations)\n\
         Source:   {} ({} file(s), {} lines, {})\n\
         Symbols:  {} models · {} services · {} views · {} routes\n\
         \n\
         Timings (avg):\n\
           Analyze (lex+parse+check+typeck): {:>9}  (min {}, {:.1} KLOC/s)\n\
           Emit Server (Node/Bun + WS):      {:>9}  ({})\n\
           Emit Web (VDOM + SSR + CSS):      {:>9}  (js {} -> min {} [-{:.0}%], css {} -> {}, html {})\n\
           Emit Mobile (React Native/Expo):  {:>9}  ({})\n\
           Emit Edge Worker (0 node:*):      {:>9}  ({})\n\
           Full 4-Target Pipeline:           {:>9}\n\
         \n\
         AI-Agent Context Footprint:\n\
           {bin} context: {} ({:.1}% of raw source)\n",
        r.iterations,
        r.file,
        r.source_files,
        r.source_lines,
        kb(r.source_bytes),
        r.models,
        r.services,
        r.views,
        r.routes,
        ms(r.analyze_avg_us),
        ms(r.analyze_min_us),
        r.throughput_kloc_s,
        ms(r.server_emit_us),
        kb(r.server_bytes),
        ms(r.web_emit_us),
        kb(r.web_js_bytes),
        kb(r.web_js_min_bytes),
        js_ratio,
        kb(r.web_css_bytes),
        kb(r.web_css_min_bytes),
        kb(r.web_html_bytes),
        ms(r.mobile_emit_us),
        kb(r.mobile_bytes),
        ms(r.edge_emit_us),
        kb(r.edge_bytes),
        ms(r.total_pipeline_us),
        kb(r.context_bytes),
        ctx_ratio,
    )
}

pub fn format_bench_json(r: &BenchReport) -> String {
    Json::obj(vec![
        ("file", Json::s(&r.file)),
        ("iterations", Json::n(r.iterations)),
        (
            "source",
            Json::obj(vec![
                ("files", Json::n(r.source_files)),
                ("lines", Json::n(r.source_lines)),
                ("bytes", Json::n(r.source_bytes)),
                ("models", Json::n(r.models)),
                ("services", Json::n(r.services)),
                ("views", Json::n(r.views)),
                ("routes", Json::n(r.routes)),
            ]),
        ),
        (
            "timings_us",
            Json::obj(vec![
                ("analyze_avg", Json::Num(r.analyze_avg_us as i64)),
                ("analyze_min", Json::Num(r.analyze_min_us as i64)),
                ("emit_server", Json::Num(r.server_emit_us as i64)),
                ("emit_web", Json::Num(r.web_emit_us as i64)),
                ("emit_mobile", Json::Num(r.mobile_emit_us as i64)),
                ("emit_edge", Json::Num(r.edge_emit_us as i64)),
                ("total_pipeline", Json::Num(r.total_pipeline_us as i64)),
            ]),
        ),
        (
            "throughput_kloc_per_sec",
            Json::Num(r.throughput_kloc_s.round() as i64),
        ),
        (
            "bundles_bytes",
            Json::obj(vec![
                ("server", Json::n(r.server_bytes)),
                ("web_html", Json::n(r.web_html_bytes)),
                ("web_js", Json::n(r.web_js_bytes)),
                ("web_js_min", Json::n(r.web_js_min_bytes)),
                ("web_css", Json::n(r.web_css_bytes)),
                ("web_css_min", Json::n(r.web_css_min_bytes)),
                ("mobile", Json::n(r.mobile_bytes)),
                ("edge", Json::n(r.edge_bytes)),
                ("ai_context", Json::n(r.context_bytes)),
            ]),
        ),
    ])
    .to_pretty()
}
