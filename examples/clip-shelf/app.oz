view ClipShelf() uses [ui, desktop.menubar, clipboard.read, clipboard.write] {
  state clips: List<String> = []
  state status: String = "Choose when to read the clipboard."
  state waiting: Bool = false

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
        for item in clips {
          Button(item.slice(0, 48), on_click: () => copy(item))
        }
      }
    }
  }
}
