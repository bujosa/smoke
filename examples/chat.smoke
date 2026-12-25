// Sala pública de demostración. Cada mensaje es visible para todos.
model Message {
  body: String
}

api Message { crud }

page Chat {
  title "Sala abierta"
  input "Escribe un mensaje" -> Message.create
  for message in Message.all {
    text message.body
  }
}
