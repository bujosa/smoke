// Example showcasing Aether's AI-Agent Diagnostics & Auto-Fix Protocol.
// Run: aether check examples/broken_boundary.oz --json

model Note {
  id: String
  body: String
}

service Notes {
  // Missing 'uses [db.write]' -> compiler emits E0201 with exact auto-fix patch!
  fn save(body: String) -> Result<Note, String> {
    let note = Note(id: uid(), body: body)
    db.insert("Note", note)
    ok(note)
  }
}

view BrokenView() uses [ui] {
  state text: String = ""

  fn illegal_db_access() uses [ui] {
    // E0301: Server-only capability 'db.write' inside client view!
    db.insert("Note", Note(id: "1", body: text))
  }

  fn missing_net_effect() uses [ui] {
    // E0201: Calling RPC service requires 'net' effect (auto-fix suggested)
    Notes.save(text)
  }

  render {
    Page() {
      Input(value: bind txt, placeholder: "Typo in bind -> E0108 auto-fix!")
    }
  }
}

// E0104: Typo in view name -> auto-fix suggests 'BrokenView'
route "/" -> BroknView
