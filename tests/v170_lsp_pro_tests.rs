use aether::json_parse::{parse_json, JsonVal};
use aether::lsp::LspServer;
use std::fs;
use std::path::Path;

fn path_to_uri(p: &Path) -> String {
    let s = p.to_string_lossy().replace('\\', "/");
    format!("file://{s}")
}

fn send(srv: &mut LspServer, payload: &str) -> Vec<JsonVal> {
    let val = parse_json(payload).expect("valid json");
    let (out, _) = srv.handle_message(&val);
    out.into_iter()
        .map(|s| parse_json(&s).expect("valid rpc response"))
        .collect()
}

#[test]
fn lsp_supports_references_rename_inlay_hints_and_impl_completion() {
    let dir = std::env::temp_dir().join(format!("smoke_v170_lsp_pro_{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();

    let models_path = dir.join("models.smoke");
    let app_path = dir.join("app.smoke");
    let models_src = r#"model Rect {
  width: Float
  height: Float
}

impl Rect {
  fn square(size: Float) -> Rect {
    Rect(width: size, height: size)
  }

  fn area(self) -> Float {
    self.width * self.height
  }
}
"#;
    let app_src = r#"import "./models.smoke"

fn run_demo() -> Float {
  let r = Rect.square(4.0)
  let total = r.area()
  total
}
"#;
    fs::write(&models_path, models_src).unwrap();
    fs::write(&app_path, app_src).unwrap();

    let models_uri = path_to_uri(&models_path);
    let app_uri = path_to_uri(&app_path);
    let root_uri = path_to_uri(&dir);

    let mut srv = LspServer::new();
    let init = send(
        &mut srv,
        &format!(
            r#"{{"jsonrpc":"2.0","id":1,"method":"initialize","params":{{"rootUri":"{root_uri}"}}}}"#
        ),
    );
    let caps = init[0].get("result").unwrap().get("capabilities").unwrap();
    assert_eq!(
        caps.get("referencesProvider").and_then(|v| v.as_bool()),
        Some(true)
    );
    assert_eq!(
        caps.get("inlayHintProvider").and_then(|v| v.as_bool()),
        Some(true)
    );
    assert!(caps.get("renameProvider").is_some());

    // Open both files
    let _ = send(
        &mut srv,
        &format!(
            r#"{{"jsonrpc":"2.0","method":"textDocument/didOpen","params":{{"textDocument":{{"uri":"{models_uri}","languageId":"aether","version":1,"text":{}}}}}}}"#,
            aether::json::escape_str(models_src)
        ),
    );
    let _ = send(
        &mut srv,
        &format!(
            r#"{{"jsonrpc":"2.0","method":"textDocument/didOpen","params":{{"textDocument":{{"uri":"{app_uri}","languageId":"aether","version":1,"text":{}}}}}}}"#,
            aether::json::escape_str(app_src)
        ),
    );

    // 1. Inlay hints on app.smoke (`let r` -> `: Rect`, `let total` -> `: Float`)
    let hints_resp = send(
        &mut srv,
        &format!(
            r#"{{"jsonrpc":"2.0","id":2,"method":"textDocument/inlayHint","params":{{"textDocument":{{"uri":"{app_uri}"}},"range":{{"start":{{"line":0,"character":0}},"end":{{"line":20,"character":0}}}}}}}}"#
        ),
    );
    let hints = hints_resp[0].get("result").unwrap().as_arr().unwrap();
    let labels: Vec<&str> = hints
        .iter()
        .filter_map(|h| h.get("label").and_then(|v| v.as_str()))
        .collect();
    assert!(
        labels.contains(&": Rect"),
        "expected ': Rect' inlay hint, got {:?}",
        labels
    );
    assert!(
        labels.contains(&": Float"),
        "expected ': Float' inlay hint, got {:?}",
        labels
    );

    // 2. Cross-file Find All References for `Rect` (cursor on `Rect` at app.smoke line 3 col 11)
    let refs_resp = send(
        &mut srv,
        &format!(
            r#"{{"jsonrpc":"2.0","id":3,"method":"textDocument/references","params":{{"textDocument":{{"uri":"{app_uri}"}},"position":{{"line":3,"character":11}},"context":{{"includeDeclaration":true}}}}}}"#
        ),
    );
    let refs = refs_resp[0].get("result").unwrap().as_arr().unwrap();
    assert!(
        refs.len() >= 5,
        "expected >=5 cross-file refs to Rect, got {}",
        refs.len()
    );
    let ref_uris: Vec<&str> = refs
        .iter()
        .filter_map(|r| r.get("uri").and_then(|v| v.as_str()))
        .collect();
    assert!(
        ref_uris.iter().any(|u| u.ends_with("models.smoke"))
            && ref_uris.iter().any(|u| u.ends_with("app.smoke")),
        "expected refs across both models.smoke and app.smoke, got {:?}",
        ref_uris
    );

    // 3. prepareRename + cross-file rename `Rect` -> `Box2D`
    let prep = send(
        &mut srv,
        &format!(
            r#"{{"jsonrpc":"2.0","id":4,"method":"textDocument/prepareRename","params":{{"textDocument":{{"uri":"{app_uri}"}},"position":{{"line":3,"character":11}}}}}}"#
        ),
    );
    assert_eq!(
        prep[0]
            .get("result")
            .and_then(|r| r.get("placeholder"))
            .and_then(|v| v.as_str()),
        Some("Rect")
    );

    let ren = send(
        &mut srv,
        &format!(
            r#"{{"jsonrpc":"2.0","id":5,"method":"textDocument/rename","params":{{"textDocument":{{"uri":"{app_uri}"}},"position":{{"line":3,"character":11}},"newName":"Box2D"}}}}"#
        ),
    );
    let changes = ren[0].get("result").unwrap().get("changes").unwrap();
    let app_edits = changes.get(&app_uri).and_then(|v| v.as_arr()).unwrap();
    let model_edits = changes.get(&models_uri).and_then(|v| v.as_arr()).unwrap();
    assert!(!app_edits.is_empty() && model_edits.len() >= 4);

    // 4. Receiver dot-completion on `r.` (line 4: `  let total = r.area()`, position after `r.`)
    let comp = send(
        &mut srv,
        &format!(
            r#"{{"jsonrpc":"2.0","id":6,"method":"textDocument/completion","params":{{"textDocument":{{"uri":"{app_uri}"}},"position":{{"line":4,"character":16}}}}}}"#
        ),
    );
    let comp_items = comp[0].get("result").unwrap().as_arr().unwrap();
    let comp_labels: Vec<&str> = comp_items
        .iter()
        .filter_map(|it| it.get("label").and_then(|v| v.as_str()))
        .collect();
    assert!(
        comp_labels.contains(&"area") && comp_labels.contains(&"width"),
        "expected receiver dot-completion for 'r.' to include impl method 'area' and field 'width', got {:?}",
        comp_labels
    );

    // 5. Go-to-definition on `r.area()` jumps to `fn area` in models.smoke!
    let def = send(
        &mut srv,
        &format!(
            r#"{{"jsonrpc":"2.0","id":7,"method":"textDocument/definition","params":{{"textDocument":{{"uri":"{app_uri}"}},"position":{{"line":4,"character":18}}}}}}"#
        ),
    );
    let def_uri = def[0]
        .get("result")
        .and_then(|r| r.get("uri"))
        .and_then(|v| v.as_str())
        .unwrap_or("");
    assert!(
        def_uri.ends_with("models.smoke"),
        "expected go-to-definition on r.area() to jump to models.smoke, got {def_uri:?}"
    );

    let _ = fs::remove_dir_all(&dir);
}
