// Un guion se ejecuta de arriba abajo. No necesita fn main ni uses.
model Pedido {
  id: Int
  total: Float
}

fn con_propina(total: Float, propina: Float) -> Float {
  total * (1 + propina)
}

let propina = 0.25
let pedidos = [Pedido(id: 1, total: 100), Pedido(id: 2, total: 240)]

for pedido in pedidos {
  print("Pedido {pedido.id}: {con_propina(pedido.total, propina)}")
}

// Hasta ocho consultas a la vez. Cada tarea devuelve su valor directamente.
let consultar = (pedido) => {
  time.wait(5)
  pedido.total
}
print(parallel.map(pedidos, consultar))

// Una rutina envía un aviso por un canal y el guion lo recibe.
let avisos = channel<String>()
spawn { avisos.send("Listo") }
print(avisos.receive())

test "suma la propina" {
  assert con_propina(100, 0.25) == 125
}
