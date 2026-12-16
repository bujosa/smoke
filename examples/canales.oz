// El canal de capacidad cero entrega el mensaje directamente al receptor.
fn saludo() -> Result<String, String> uses [server.tasks] {
  let mensajes = channel<String>(0)
  let productor = spawn {
    mensajes.send("Hola desde otra rutina", 1000)
  }
  let texto = mensajes.receive(1000)?
  productor.join()?
  ok(texto)
}

fn main() uses [server.tasks] {
  match saludo() {
    Ok(texto) => print(texto)
    Err(motivo) => print(motivo)
  }
}

test "entrega directa" {
  assert saludo() == ok("Hola desde otra rutina")
}

test "seleccionar una respuesta conserva la otra" {
  let correo = channel<String>(1)
  let avisos = channel<String>(1)
  assert correo.send("Mensaje") == ok(true)
  assert avisos.send("Alerta") == ok(true)
  assert parallel.select([avisos, correo], 1000) == ok("Alerta")
  assert correo.receive(1000) == ok("Mensaje")
}

test "cancelar libera al productor en espera" {
  let mensajes = channel<String>(0)
  let productor = spawn { mensajes.send("Pendiente") }
  assert productor.cancel()
  assert productor.join() == err("Task cancelled")
  assert mensajes.close()
  assert mensajes.receive() == err("Channel closed")
}
