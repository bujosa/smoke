// Cada consulta devuelve su resultado o el motivo del fallo.
fn consultar(id: Int) -> Result<String, String> uses [time] {
  if id < 1 { return err("Pedido inválido") }
  time.wait(10)
  ok("Pedido {id}")
}

// Procesa una lista de cualquier tamaño con tres consultas activas como máximo.
fn pedidos(ids: List<Int>) -> Result<List<String>, String> uses [time, server.tasks] {
  parallel.map(ids, 3, 2000, consultar)
}

fn main() uses [time, server.tasks] {
  let nombres = pedidos([5, 2, 4, 1])
  match nombres {
    Ok(lista) => print(lista.join(", "))
    Err(motivo) => print(motivo)
  }
}

test "la salida sigue el orden de entrada" {
  assert pedidos([2, 1]).unwrap() == ["Pedido 2", "Pedido 1"]
  assert pedidos([]).unwrap().is_empty()
}

test "cada resultado tiene su posición incluso si falla una consulta" {
  let prefijo = "Envío"
  let lote = parallel.settle([3, 0, 5], 2, 2000, (id) => {
    let nombre = consultar(id)?
    ok("{prefijo} · {nombre}")
  })
  let filas = lote.unwrap()
  assert filas[0] == ok("Envío · Pedido 3")
  assert filas[1] == err("Pedido inválido")
  assert filas[2] == ok("Envío · Pedido 5")
}

test "la primera respuesta puede fallar y el primer éxito puede llegar después" {
  let primera = parallel.race([() => err("sin caché"), consultar(1)], 2000)
  assert primera == err("sin caché")
  let disponible = parallel.any([() => err("sin caché"), consultar(1)], 2000)
  assert disponible == ok("Pedido 1")
}

test "una lambda local puede capturar un valor y llamarse por su nombre" {
  let factor = 2
  let multiplicar = (n) => n * factor
  let total: Int = multiplicar(21)
  assert total == 42
  assert ((a, b) => a + b)(2, 3) == 5
}
