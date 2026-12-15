// Reactive Web UI connected to the Tickets service.
import "../models"
import "../services"

view TicketBoard() uses [ui, net] {
  state items: List<Ticket> = []
  state title: String = ""
  state priority: String = "normal"
  state error: String = ""

  derived count = items.len()

  fn reload() uses [net] {
    items = Tickets.list()
  }

  fn submit() uses [net] {
    match Tickets.create(title, priority) {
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
    Page(title: "Onza Middleware Board", lang: "en", theme: "focus") {
      Column(gap: 16, width: "md") {
        Heading("Onza Support Tickets ({count})")
        if error != "" {
          Banner(text: error, tone: "error")
        }
        Row(gap: 8, align: "end") {
          Input(value: bind title, label: "New ticket", placeholder: "Describe an issue...", grow: true, on_submit: submit)
          Button(label: "Create", variant: "primary", on_click: submit)
        }
        for item in items {
          Card(key: item.id, padding: 12) {
            Row(justify: "between", align: "center") {
              Text(item.title)
              Row(gap: 8) {
                Badge(text: item.priority, tone: if item.priority == "urgent" { "warning" } else { "info" })
                Badge(text: item.tenant, tone: "neutral")
              }
            }
          }
        }
      }
    }
  }
}
