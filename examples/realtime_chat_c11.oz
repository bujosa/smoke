// Onza v1.8 Example — Real-Time Multi-Room WebSocket Chat (Node + Native C11!)
// Run locally: `onza dev examples/realtime_chat_c11.oz`
// Or compile to native C11 binary: `onza build examples/realtime_chat_c11.oz --target c`

@timestamps
model ChatMessage {
  id: String
  @index room: String
  author: String
  body: String
}

fn format_wire_msg(author: String, body: String) -> String {
  "{author}: {body}"
}

service ChatApi {
  @get "/api/rooms/:room/messages"
  fn history(room: String) -> List<ChatMessage> uses [db.read] {
    db.where("ChatMessage", room: room)
  }

  @post "/api/rooms/:room/send"
  fn send_message(room: String, author: String, body: String) -> Result<ChatMessage, String> uses [db.write, net] {
    let clean_author = author.trim()
    let clean_body = body.trim()
    if clean_author == "" || clean_body == "" {
      return err("Author and message body are required")
    }
    let msg = ChatMessage(
      id: uid(),
      room: room,
      author: clean_author,
      body: clean_body
    )
    db.insert("ChatMessage", msg)
    realtime.publish(room, format_wire_msg(clean_author, clean_body))
    ok(msg)
  }

  @get "/api/rooms/:room/presence"
  fn online_count(room: String) -> Int uses [net] {
    realtime.presence(room)
  }
}

view ChatApp() uses [ui, net] {
  state author: String = "Ada"
  state draft: String = ""
  state feed: List<String> = []
  state online: Int = 0

  on_mount {
    let saved = ChatApi.history("lobby")
    feed = saved.map((m) => format_wire_msg(m.author, m.body))
    online = ChatApi.online_count("lobby")
  }

  on_channel "lobby" (incoming: String) {
    feed = feed.concat([incoming])
  }

  fn submit() uses [ui, net] {
    let text = draft.trim()
    if text == "" {
      return
    }
    let res = ChatApi.send_message("lobby", author, text)
    if res.is_ok() {
      draft = ""
    }
  }

  render {
    Page(title: "Onza Realtime Chat", theme: "focus", width: "md") {
      Column(gap: 16) {
        Row(justify: "between", align: "center") {
          Heading("Lobby Chat")
          Badge("{online} online", tone: "success")
        }
        Card(padding: 16, radius: "lg") {
          Column(gap: 8) {
            for line in feed {
              Text(line)
            }
          }
        }
        Row(gap: 8) {
          Input(value: bind author, placeholder: "Your name")
          Input(value: bind draft, placeholder: "Type a message...")
          Button(label: "Send", on_click: submit)
        }
      }
    }
  }
}

route "/" -> ChatApp

test "chat wire message formatting" {
  assert(format_wire_msg("Ada", "Hello C11 WebSockets!") == "Ada: Hello C11 WebSockets!")
}
