use aether::analyze;
use aether::codegen::{build_program, BuildTarget};

#[test]
fn route_patterns_reject_unreachable_or_ambiguous_screens() {
    for (declaration, code) in [
        (
            r#"route "/items/:id" -> Item route "/items/:slug/" -> Other"#,
            "E0051",
        ),
        (r#"route "/items/:id/:id" -> Item"#, "E0132"),
        (r#"route "/items/:" -> Empty"#, "E0132"),
        (r#"route "/items//new" -> Empty"#, "E0132"),
        (r#"route "items" -> Empty"#, "E0132"),
        (r#"route "/items?new=true" -> Empty"#, "E0132"),
        (
            r#"service API { @get "/items/:" fn list() -> String { "ok" } }"#,
            "E0138",
        ),
        (
            r#"service API { @get "/items#form" fn list() -> String { "ok" } }"#,
            "E0138",
        ),
    ] {
        let source = format!(
            r#"
view Item(id: String) {{ render {{ Text(id) }} }}
view Other(slug: String) {{ render {{ Text(slug) }} }}
view Empty() {{ render {{ Text("items") }} }}
{declaration}"#
        );
        let output = analyze("app.oki", source);
        assert!(
            output.diagnostics.iter().any(|d| d.code == code),
            "{declaration}: {:?}",
            output.diagnostics
        );
    }
}

#[test]
fn css_class_requires_a_single_string_and_an_element() {
    for (node, code) in [
        (r#"Heading("Text", class: true)"#, "E0111"),
        (r#"Text("Text", class: "a", class: "b")"#, "E0131"),
        (r#"Slot(class: "slot")"#, "E0131"),
        (r#"Heading("Text", style: "color: red")"#, "E0131"),
    ] {
        let src = format!("view Demo() uses [ui] {{ render {{ {node} }} }}");
        let output = analyze("app.oki", src);
        assert!(
            output.diagnostics.iter().any(|d| d.code == code),
            "{node}: {:?}",
            output.diagnostics
        );
    }
}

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

#[test]
fn mobile_inline_lambda_handlers_mutate_state_not_snap() {
    let src = r#"
view ChildBtn(on_tap: Action) uses [ui] {
  state taps: Int = 0

  render {
    Button(label: "Child {taps}", on_click: () => {
      taps = taps + 1
      on_tap()
    })
  }
}

view CounterApp() uses [ui] {
  state count: Int = 0
  state active: Bool = false
  state open: Bool = false

  render {
    Page(title: "Counter") {
      Text("Count: {count}")
      Button(label: "+1", on_click: () => { count = count + 1 })
      Checkbox(checked: active, label: "Active", on_change: (v) => { active = v })
      ChildBtn(on_tap: () => { count = count + 10 })
      Modal(open: open, title: "Info", on_close: () => { open = false }) {
        Text("Details")
      }
    }
  }
}

route "/" -> CounterApp
"#;
    let res = analyze("mobile_state_write.ae", src);
    assert!(!res.has_errors(), "Errors: {:#?}", res.diagnostics);

    let out = std::env::temp_dir().join(format!("aether_v05_mob_state_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&out);
    build_program(&res.program, BuildTarget::Mobile, &out).expect("mobile build failed");
    let tsx = std::fs::read_to_string(out.join("mobile/App.tsx")).unwrap();

    assert!(
        !tsx.contains("snap.count ="),
        "Inline handler must mutate state.count, not snap.count:\n{}",
        tsx
    );
    assert!(
        !tsx.contains("snap.active ="),
        "Checkbox handler must mutate state.active, not snap.active:\n{}",
        tsx
    );
    assert!(
        !tsx.contains("snap.open ="),
        "Modal on_close handler must mutate state.open, not snap.open:\n{}",
        tsx
    );
    assert!(
        !tsx.contains("snap.taps ="),
        "Child view handler must mutate state.taps, not snap.taps:\n{}",
        tsx
    );
    assert!(tsx.contains("state.count = (state.count + 1); __ae_sync();"));
    assert!(tsx.contains("state.active = v; __ae_sync();"));
    assert!(tsx.contains("state.open = false; __ae_sync();"));
    assert!(tsx.contains("state.taps = (state.taps + 1); __ae_sync();"));

    let _ = std::fs::remove_dir_all(&out);
}

#[test]
fn web_link_runtime_sanitizes_bypass_schemes() {
    let src = r#"
view LinkCheck() uses [ui] {
  state url: String = "/ok"
  render {
    Page(title: "Links") {
      Link(to: url, label: "Go")
    }
  }
}
route "/" -> LinkCheck
"#;
    let res = analyze("link_san.ae", src);
    assert!(!res.has_errors(), "Errors: {:#?}", res.diagnostics);

    let out = std::env::temp_dir().join(format!("aether_v05_link_san_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&out);
    build_program(&res.program, BuildTarget::Web, &out).expect("web build failed");
    let web_js = std::fs::read_to_string(out.join("web/app.js")).unwrap();

    // Verify allowlist sanitization logic is present and execute it directly in Node
    assert!(web_js.contains(r##"const __safeTo = (!__rawTo.includes("..") && /^(\/(?!\/)|\.\/|#|https?:\/\/|mailto:|tel:)/i.test(__rawTo)) ? __rawTo : "#";"##));

    let script = r##"
const sanitize = (u) => {
  const __rawTo = String(u || "/").replace(/[\u0000-\u001F\u007F]+/g, "").trim();
  return (!__rawTo.includes("..") && /^(\/(?!\/)|\.\/|#|https?:\/\/|mailto:|tel:)/i.test(__rawTo)) ? __rawTo : "#";
};
const cases = [
  ["/products/1", "/products/1"],
  ["./llms.txt", "./llms.txt"],
  ["./../secret", "#"],
  ["#section", "#section"],
  ["https://example.com", "https://example.com"],
  ["mailto:hi@aether.dev", "mailto:hi@aether.dev"],
  ["tel:+15551234", "tel:+15551234"],
  ["//evil.com/phish", "#"],
  ["\tjavascript:alert(1)", "#"],
  ["java\nscript:alert(1)", "#"],
  ["vbscript:msgbox(1)", "#"],
  ["data:text/html,<script>alert(1)</script>", "#"],
];
for (const [inp, exp] of cases) {
  const got = sanitize(inp);
  if (got !== exp) {
    console.error("Mismatch for", JSON.stringify(inp), "got", got, "expected", exp);
    process.exit(1);
  }
}
"##;
    let run = std::process::Command::new("node")
        .arg("-e")
        .arg(script)
        .output()
        .unwrap();
    assert!(
        run.status.success(),
        "Link sanitization check failed: {}",
        String::from_utf8_lossy(&run.stderr)
    );

    let _ = std::fs::remove_dir_all(&out);
}

#[test]
fn file_upload_in_conditional_ui_adds_only_the_document_picker() {
    use aether::codegen::mobile::{emit_mobile, emit_mobile_package_json};
    use aether::codegen::web::emit_web;
    let app = analyze(
        "files.oki",
        r#"
view Inbox() uses [ui, net] {
  state shown: Bool = true
  render {
    Page(title: "Inbox") {
      if shown { Card() { FileUpload(accept: ".txt", label: "Choose") } }
    }
  }
}
route "/" -> Inbox
"#,
    );
    assert!(!app.has_errors(), "{:?}", app.diagnostics);
    let mobile = emit_mobile(&app.program);
    let pkg = emit_mobile_package_json(&app.program);
    assert!(pkg.contains("expo-document-picker"));
    assert!(!pkg.contains("expo-image-picker"));
    assert!(mobile.contains("require(\"expo-document-picker\")"));
    assert!(mobile.contains("/_aether/upload"));
    assert!(emit_web(&app.program).js.contains("/_aether/upload"));
    let empty = analyze(
        "simple.oki",
        r#"view Simple() uses [ui] { render { Text("Ok") } }"#,
    );
    assert!(!emit_mobile_package_json(&empty.program).contains("expo-document-picker"));
    assert!(!emit_mobile(&empty.program).contains("/_aether/upload"));
    assert!(!emit_web(&empty.program).js.contains("/_aether/upload"));
}

#[test]
fn animation_and_vector_diagnostics_reject_invalid_literals() {
    for (node, expected) in [
        (r#"Motion(effect: "wobble") { Text("A") }"#, "E0137"),
        (r#"Motion(duration: 0) { Text("A") }"#, "E0137"),
        (r#"Motion(delay: -1) { Text("A") }"#, "E0137"),
        (r#"Motion(paused: "yes") { Text("A") }"#, "E0111"),
        (r#"Landscape(sky: "oops")"#, "E0137"),
        (r#"Landscape(terrain: "forest")"#, "E0137"),
        (r#"Landscape(intensity: 101)"#, "E0137"),
        (r#"Landscape(wind: -1)"#, "E0137"),
        (r#"Landscape(seed: 65536)"#, "E0137"),
        (r#"Landscape(speed: 301)"#, "E0137"),
        (r#"Landscape(time: 20001)"#, "E0137"),
        (r#"Landscape(village: "no")"#, "E0111"),
        (r#"Landscape(paused: 1)"#, "E0111"),
        (r#"Landscape(wind: 30, wind: 20)"#, "E0131"),
        (r#"Landscape("night")"#, "E0131"),
        (r#"Landscape() { Shape(path: "M0 0") }"#, "E0131"),
        (r#"Scene(width: "md") {}"#, "E0111"),
        (r#"Scene(height: 0) {}"#, "E0137"),
        (r#"Shape(fill: "none")"#, "E0131"),
        (r#"Shape(path: "M0 0", opacity: 105)"#, "E0137"),
        (r#"Shape(path: "M0 0", fill: "oops")"#, "E0137"),
    ] {
        let source = format!("view Demo() uses [ui] {{ render {{ {node} }} }}");
        let result = analyze("demo.oki", source);
        assert!(
            result.diagnostics.iter().any(|d| d.code == expected),
            "{node} should report {expected}: {:?}",
            result.diagnostics
        );
    }
}

#[test]
fn motion_effects_compile_without_a_vector_dependency() {
    use aether::codegen::mobile::emit_mobile_package_json;
    for effect in [
        "rise", "slide", "fade", "pop", "float", "sway", "spin", "twinkle", "drift", "breathe",
        "spring",
    ] {
        let src = format!(
            r#"view Demo() uses [ui] {{
  render {{ Motion(effect: "{effect}", amount: -5, duration: 500) {{ Heading("Hi") }} }}
}}"#
        );
        let app = analyze("simple.oki", src);
        assert!(!app.has_errors(), "{effect}: {:?}", app.diagnostics);
        assert!(!emit_mobile_package_json(&app.program).contains("react-native-svg"));
    }
    let demo = analyze("marea.oki", include_str!("../examples/marea.smoke"));
    assert!(!demo.has_errors(), "{:?}", demo.diagnostics);
    assert!(emit_mobile_package_json(&demo.program).contains("react-native-svg"));
}

#[test]
fn checkbox_bind_wires_state_on_web_and_mobile() {
    use aether::codegen::mobile::emit_mobile;
    use aether::codegen::web::emit_web;

    let src = r#"
view Prefs() uses [ui] {
  state kids: Bool = false
  state alerts: Bool = true
  state last_alert: Bool = true

  render {
    Page(title: "Prefs") {
      Checkbox(checked: bind kids, label: "Kids Safe Mode")
      Checkbox(checked: bind alerts, label: "Alerts", on_change: (v) => { last_alert = v })
    }
  }
}

route "/" -> Prefs
"#;
    let res = analyze("checkbox_bind.oki", src);
    assert!(!res.has_errors(), "Errors: {:#?}", res.diagnostics);

    let web_js = emit_web(&res.program).js;
    assert!(
        web_js.contains("checked: Boolean(state.kids)"),
        "Web Checkbox bind must read state.kids:\n{}",
        web_js
    );
    assert!(
        web_js.contains("state.kids = Boolean(e.target.checked); __ae_schedule();"),
        "Web Checkbox bind must write state.kids and schedule render:\n{}",
        web_js
    );
    assert!(
        web_js.contains("state.alerts = __next; __ae_schedule();"),
        "Web Checkbox bind with on_change must update state.alerts and invoke callback:\n{}",
        web_js
    );

    let mobile_tsx = emit_mobile(&res.program);
    assert!(
        mobile_tsx.contains("value={Boolean(snap.kids)}"),
        "Mobile Checkbox bind must read snap.kids:\n{}",
        mobile_tsx
    );
    assert!(
        mobile_tsx.contains("state.kids = v; __ae_sync();"),
        "Mobile Checkbox bind must write state.kids and sync:\n{}",
        mobile_tsx
    );
    assert!(
        mobile_tsx.contains("state.alerts = v; __ae_sync();"),
        "Mobile Checkbox bind with on_change must write state.alerts and invoke callback:\n{}",
        mobile_tsx
    );
}
