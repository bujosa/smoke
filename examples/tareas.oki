model Task {
  title: String
  done: Bool = false
}

api Task {
  crud
}

page Home {
  title "Mis tareas"

  input "Nueva tarea" -> Task.create

  for task in Task.all {
    checkbox task.done
    text task.title
  }
}
