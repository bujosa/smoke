// Aether Full-Stack Example: Task Manager
// Compiles from ONE file to:
//   - Backend HTTP + Typed RPC Server (Node/Bun)
//   - Reactive Web App (HTML/CSS/JS)
//   - Mobile App (React Native / Expo)

model Task {
  id: String
  title: String where len(title) >= 1
  done: Bool = false
}

fn format_counter(remaining: Int, total: Int) -> String
  requires total >= 0
{
  "{remaining} pendientes de {total}"
}

service Tasks {
  fn list() -> List<Task> uses [db.read] {
    db.all("Task")
  }

  fn create(title: String) -> Result<Task, String>
    uses [db.write]
    requires len(title.trim()) > 0
  {
    let task = Task(id: uid(), title: title.trim(), done: false)
    db.insert("Task", task)
    ok(task)
  }

  fn toggle(id: String) -> Result<Task, String> uses [db.read, db.write] {
    match db.find("Task", id) {
      Some(task) => {
        let updated = Task(id: task.id, title: task.title, done: !task.done)
        db.update("Task", id, updated)
        ok(updated)
      }
      None => err("Task not found")
    }
  }

  fn remove(id: String) -> Result<Bool, String> uses [db.write] {
    db.delete("Task", id)
    ok(true)
  }
}

view TaskApp() uses [ui, net] {
  state tasks: List<Task> = []
  state draft: String = ""
  state error_msg: String = ""

  derived remaining = tasks.filter((t) => !t.done).len()
  derived summary = format_counter(remaining, tasks.len())

  on_mount {
    tasks = Tasks.list()
  }

  fn add_task() uses [ui, net] {
    match Tasks.create(draft) {
      Ok(task) => {
        tasks.push(task)
        draft = ""
        error_msg = ""
      }
      Err(msg) => {
        error_msg = msg
      }
    }
  }

  fn toggle_task(id: String) uses [ui, net] {
    match Tasks.toggle(id) {
      Ok(updated) => {
        tasks = tasks.map((t) => if t.id == id { updated } else { t })
      }
      Err(msg) => {
        error_msg = msg
      }
    }
  }

  fn delete_task(id: String) uses [ui, net] {
    match Tasks.remove(id) {
      Ok(_) => {
        tasks = tasks.filter((t) => t.id != id)
      }
      Err(msg) => {
        error_msg = msg
      }
    }
  }

  render {
    Page() {
      Column(gap: 16, padding: 24) {
        Heading("Aether Tasks")
        Text(summary)
        if error_msg != "" {
          Banner(tone: "error", text: error_msg)
        }
        Row(gap: 8) {
          Input(value: bind draft, placeholder: "Escribe una nueva tarea...")
          Button(label: "Agregar", on_click: add_task)
        }
        Column(gap: 8) {
          for task in tasks {
            Card() {
              Row(gap: 12, align: "center") {
                Checkbox(checked: task.done, on_change: () => toggle_task(task.id))
                Text(task.title, strike: task.done)
                Button(label: "Eliminar", variant: "ghost", on_click: () => delete_task(task.id))
              }
            }
          }
        }
      }
    }
  }
}

route "/" -> TaskApp

test "format_counter formats remaining and total" {
  assert format_counter(2, 5) == "2 pendientes de 5"
}

test "Tasks service rejects empty titles via contract" {
  let res = Tasks.create("   ")
  assert res.is_err()
}

test "Tasks service creates, toggles, and deletes tasks" {
  let created = Tasks.create("Lanzar Aether v0.1")
  assert created.is_ok()
  let task = created.unwrap()
  assert task.done == false

  let toggled = Tasks.toggle(task.id)
  assert toggled.is_ok()
  assert toggled.unwrap().done == true

  let removed = Tasks.remove(task.id)
  assert removed.is_ok()
  assert Tasks.list().len() == 0
}
