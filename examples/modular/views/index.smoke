// Reactive UI views organized into their own module folder.
import "../models"
import "../services"

view NotesBoard() uses [ui, net] {
  state items: List<Note> = []
  state title: String = ""
  state error: String = ""

  derived count = items.len()

  fn reload() uses [net] {
    items = Notes.list()
  }

  fn add() uses [net] {
    match Notes.create(title) {
      Ok(_) => {
        title = ""
        error = ""
        reload()
      }
      Err(msg) => {
        error = msg
      }
    }
  }

  on_mount { reload() }

  render {
    Page(title: "Modular Notes", lang: "en", theme: "focus") {
      Column(gap: 16, width: "md") {
        Heading("Modular Notes ({count})")
        if error != "" {
          Banner(text: error, tone: "error")
        }
        Row(gap: 8, align: "end") {
          Input(value: bind title, label: "New note", placeholder: "Write a note...", grow: true, on_submit: add)
          Button(label: "Add", variant: "primary", on_click: add)
        }
        for note in items {
          Card(key: note.id, padding: 12) {
            Row(justify: "between", align: "center") {
              Text(note.title)
              Badge(text: note.tenant, tone: "info")
            }
          }
        }
      }
    }
  }
}
