fn trabajo(nombre: String, ms: Int) -> Result<String, String> uses [time] {
  time.wait(ms)
  ok(nombre)
}

fn cargar() -> Result<List<String>, String> uses [time, server.tasks] {
  parallel.all([trabajo("primero", 30), trabajo("segundo", 5)], 1000)
}

fn main() uses [time, server.tasks] {
  print(cargar().unwrap().join(", "))
}

test "conserva el orden de entrada" {
  assert cargar().unwrap().join("/") == "primero/segundo"
}
test "cancela al agotar el plazo" {
  let r = parallel.all([trabajo("lento", 5000)], 5)
  assert r.is_err()
}

fn fallo() -> Result<String, String> { err("fallo") }

test "propaga el primer error y cancela las esperas" {
  let r = parallel.all([trabajo("lento", 5000), fallo()], 1000)
  assert r == err("fallo")
}
