use aether::analyze;
use aether::codegen::{build_program, BuildTarget};

#[test]
fn link_textarea_spinner_and_layout_tokens_build_web_and_mobile() {
    let src = r#"
view UiShowcase() uses [ui, storage.local] {
  state bio: String = ""
  state loading: Bool = true

  fn save_bio() uses [ui, storage.local] {
    storage.set("bio", bio)
    ui.toast("Saved")
  }

  render {
    Page(title: "v0.5 UI", theme: "focus") {
      Column(gap: 14, width: "md", radius: "md") {
        Row(gap: 8, justify: "between", hide_on: "mobile") {
          Link(to: "/about", label: "About", variant: "button")
          Link(to: "https://example.com", label: "External", variant: "muted")
        }
        Card(padding: 16, radius: "lg", tone: "accent") {
          Textarea(
            value: bind bio,
            rows: 4,
            max_length: 240,
            placeholder: "Write bio...",
            label: "Bio",
            on_submit: save_bio
          )
        }
        if loading {
          Spinner(label: "Loading data...", size: "lg")
        }
      }
    }
  }
}

view AboutPage() uses [ui] {
  render {
    Page(title: "About") {
      Link(to: "/", label: "← Home")
    }
  }
}

route "/" -> UiShowcase
route "/about" -> AboutPage
"#;
    let res = analyze("ui_v05.ae", src);
    assert!(!res.has_errors(), "Errors: {:#?}", res.diagnostics);

    let out = std::env::temp_dir().join(format!("aether_v05_ui_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&out);
    build_program(&res.program, BuildTarget::All, &out).expect("build failed");

    let web_js = std::fs::read_to_string(out.join("web/app.js")).unwrap();
    assert!(web_js.contains("ae-link"));
    assert!(web_js.contains("ae-textarea"));
    assert!(web_js.contains("ae-spinner"));
    assert!(web_js.contains("ae-w-"));
    assert!(web_js.contains("localStorage"));
    assert!(!web_js.contains("sessionStorage"));

    let check = std::process::Command::new("node")
        .arg("--check")
        .arg(out.join("web/app.js"))
        .output()
        .unwrap();
    assert!(
        check.status.success(),
        "web/app.js syntax error: {}",
        String::from_utf8_lossy(&check.stderr)
    );

    let mobile_tsx = std::fs::read_to_string(out.join("mobile/App.tsx")).unwrap();
    assert!(mobile_tsx.contains("ActivityIndicator"));
    assert!(mobile_tsx.contains("Linking.openURL"));
    assert!(mobile_tsx.contains("multiline"));

    let _ = std::fs::remove_dir_all(&out);
}

#[test]
fn invalid_ui_tokens_and_unsafe_link_scheme_emit_e0137() {
    let bad = r#"
view BadTokens() uses [ui] {
  render {
    Page(title: "Bad") {
      Column(width: "giant", hide_on: "tablet") {
        Card(radius: "oval", tone: "neon") {
          Link(to: "javascript:alert(1)", label: "XSS")
        }
      }
    }
  }
}
"#;
    let res = analyze("bad_tokens.ae", bad);
    let e0137_count = res.diagnostics.iter().filter(|d| d.code == "E0137").count();
    assert_eq!(
        e0137_count, 5,
        "Expected 5 E0137 token/URL errors, got: {:#?}",
        res.diagnostics
    );
}
