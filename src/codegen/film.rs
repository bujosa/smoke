//! Local animation export. Reuse the same drawing closure as the two UI targets.
use super::js_expr::*;
use super::{find_root_view, uses_ui, web};
use crate::ast::{Item, Program, UiNode};
use std::io::Write;
use std::path::Path;
use std::process::{Command, Stdio};

pub(super) fn runtime(program: &Program) -> String {
    let mut runtime = include_str!("film.js").to_owned();
    if uses_ui(program, &["Particles"]) {
        runtime.push('\n');
        runtime.push_str(include_str!("film_particles.js"));
    }
    let (mut field, mut preset) = (false, false);
    for item in &program.items {
        if let Item::View(v) = item {
            super::visit_ui_tags(&v.render, false, &mut |tag, props| {
                if tag == "Shader" {
                    if props.iter().any(|p| p.name.as_deref() == Some("field")) {
                        field = true;
                    } else {
                        preset = true;
                    }
                }
            });
        }
    }
    if field {
        runtime.push('\n');
        runtime.push_str(include_str!("film_field.js"));
    }
    if preset {
        runtime.push('\n');
        runtime.push_str(include_str!("film_shader.js"));
    }
    runtime
}

fn surfaces<'a>(nodes: &'a [UiNode], out: &mut Vec<&'a UiNode>) {
    for node in nodes {
        if let UiNode::Element { tag, children, .. } = node {
            match tag.as_str() {
                "Canvas" | "Landscape" => out.push(node),
                "Page" | "Column" | "Row" | "Card" | "Grid" | "Split" => surfaces(children, out),
                _ => {}
            }
        }
    }
}

fn video_script(program: &Program) -> Result<String, String> {
    let root =
        find_root_view(program).ok_or("Video requires a view with a Canvas or Landscape.")?;
    let mut scenes = vec![];
    surfaces(&root.render, &mut scenes);
    let [UiNode::Element {
        tag,
        props,
        children,
        ..
    }] = scenes.as_slice()
    else {
        return Err(
            "Place one Canvas or Landscape in the root view, outside conditionals and loops."
                .into(),
        );
    };
    if !root.params.is_empty()
        || root.on_mount.is_some()
        || !root.on_live.is_empty()
        || !root.on_channel.is_empty()
        || root.uses.iter().any(|e| e.name != "ui")
        || program.items.iter().any(|item| match item {
            Item::Service(_) => true,
            Item::Fn(f) => f.extern_from.is_some() || !f.uses.is_empty(),
            _ => false,
        })
    {
        return Err("Video requires a local root view with initial state, pure functions and no services, externs or lifecycle hooks.".into());
    }
    let mut ctx = EmitCtx::from_program(program);
    let mut script = emit_core_runtime_for(program, false);
    script.push_str(&emit_enums_js(program));
    script.push_str(&emit_models_js(program, &ctx));
    script.push_str(&emit_client_fns_js(program, &ctx));
    if tag == "Landscape" {
        script.push_str(include_str!("landscape.js"));
    } else {
        script.push_str(&runtime(program));
    }
    ctx.state_prefix = "state".into();
    ctx.state_setter_mode = StateMode::SyncState;
    ctx.state_vars
        .extend(root.states.iter().map(|v| v.name.clone()));
    ctx.derived_vars
        .extend(root.deriveds.iter().map(|v| v.name.clone()));
    script.push_str("\nfunction __ae_initialScene() {\n  const state={};\n");
    for s in &root.states {
        script.push_str(&format!("state.{}={};\n", s.name, emit_expr(&s.init, &ctx)));
    }
    for d in &root.deriveds {
        script.push_str(&format!(
            "const derived_{}=()=>({});\n",
            d.name,
            emit_expr(&d.expr, &ctx)
        ));
    }
    let spec = web::canvas_spec(props, children, &ctx);
    script.push_str(&format!(
        "return {spec};\n}}\nconst __ae_isLandscape={};\n",
        tag == "Landscape"
    ));
    script.push_str(include_str!("film_encoder.mjs"));
    Ok(script)
}

/// Only the explicit `video` command executes user code. Build and check stay offline.
pub fn export(program: &Program, output: &Path) -> Result<String, String> {
    export_with_audio(program, output, None)
}

/// Same export with an optional local audio track. The drawing keeps its duration.
pub fn export_with_audio(
    program: &Program,
    output: &Path,
    audio: Option<&Path>,
) -> Result<String, String> {
    if !output
        .extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("mp4"))
    {
        return Err("Choose an output file ending in .mp4.".into());
    }
    if output.symlink_metadata().is_ok() {
        return Err(format!(
            "{} already exists. Choose another --out file.",
            output.display()
        ));
    }
    if let Some(audio) = audio {
        match audio.metadata() {
            Ok(found) if found.is_file() => {}
            Ok(_) => {
                return Err(format!(
                    "{} is not a file. Choose a local audio file for --audio.",
                    audio.display()
                ))
            }
            Err(_) => {
                return Err(format!(
                    "Audio file {} was not found. Check the --audio path.",
                    audio.display()
                ))
            }
        }
    }
    let source = video_script(program)?;
    let mut child = Command::new("node")
        .args(["--input-type=module", "-"])
        .arg(output)
        .args(audio)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("Video requires Node.js: {e}"))?;
    let sent = child.stdin.take().unwrap().write_all(source.as_bytes());
    let result = child.wait_with_output().map_err(|e| e.to_string())?;
    if !result.status.success() {
        return Err(String::from_utf8_lossy(&result.stderr)
            .lines()
            .take(8)
            .collect::<Vec<_>>()
            .join("\n"));
    }
    sent.map_err(|e| e.to_string())?;
    String::from_utf8_lossy(&result.stdout)
        .lines()
        .rev()
        .find_map(|line| line.strip_prefix("__ORKALIO_VIDEO__").map(str::to_owned))
        .ok_or_else(|| "Missing video export report".into())
}
