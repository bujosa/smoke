fn matches_clip(text: String, query: String, exact_case: Bool) -> Bool {
  let term = query.trim()
  if term == "" { return true }
  if exact_case { return text.contains(term) }
  text.to_lower().contains(term.to_lower())
}

test "clip filters respect case and ignore surrounding spaces" {
  assert matches_clip("Read Onza", " onza ", false)
  assert !matches_clip("Read Onza", "onza", true)
  assert matches_clip("Read Onza", "Onza", true)
  assert matches_clip("Read Onza", "  ", true)
}

view ClipShelf() uses [ui, desktop.menubar, clipboard.read, clipboard.write] {
  state clips: List<String> = []
  state status: String = "Choose when to read the clipboard."
  state waiting: Bool = false
  state query: String = ""
  state exact_case: Bool = false
  derived visible = clips.filter((item) => matches_clip(item, query, exact_case))

  fn remember(text: String) uses [ui] {
    if text.trim() == "" {
      status = "The clipboard is empty."
      return
    }
    clips = [text].concat(clips.filter((item) => item != text)).slice(0, 10)
    status = "{clips.len()} of 10 clips"
  }

  fn capture() uses [ui, clipboard.read] {
    match clipboard.read_text() {
      ok(text) => { remember(text) }
      err(message) => { status = message }
    }
  }

  fn next() uses [ui, clipboard.read] {
    if waiting { return }
    waiting = true
    status = "Copy something within 60 seconds."
    match clipboard.next_text() {
      ok(text) => { remember(text) }
      err(message) => { status = message }
    }
    waiting = false
  }

  fn copy(text: String) uses [ui, clipboard.write] {
    match clipboard.write_text(text) {
      ok(_) => { status = "Copied" }
      err(message) => { status = message }
    }
  }

  render {
    Page(title: "Clip Shelf", theme: "dark") {
      Column(gap: 12) {
        Heading("Clip Shelf")
        Text(status)
        Row {
          Button("Add current", disabled: waiting, on_click: () => capture())
          Button("Add next", disabled: waiting, on_click: () => next())
        }
        Row {
          Input(value: bind query, kind: "search", label: "Search clips", placeholder: "Search clips…")
          Checkbox(checked: bind exact_case, label: "Match case", class: "switch")
        }
        if visible.is_empty() && !clips.is_empty() { Text("No matching clips", class: "muted") }
        for item in visible {
          Button(item.slice(0, 48), on_click: () => copy(item))
        }
      }
    }
  }
}
