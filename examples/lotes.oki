// API de demostración. El tiempo de espera simula una consulta de inventario.
fn consultar(id: Int) -> Result<String, String> uses [time] {
  if id < 1 { return err("Producto inválido") }
  time.wait(5)
  ok("Producto {id}")
}

service Inventario {
  @post "/api/lotes"
  @rate_limit 60
  fn lote(ids: List<Int>) -> Result<List<String>, String> uses [time, server.tasks] {
    if ids.len() > 100 { return err("Máximo 100 productos") }
    parallel.map(ids, 4, 2000, consultar)
  }
}

test "el lote conserva posiciones y duplicados" {
  assert Inventario.lote([3, 1, 3]) == ok(["Producto 3", "Producto 1", "Producto 3"])
}

test "propaga el primer error" {
  assert Inventario.lote([0, 2]) == err("Producto inválido")
}
