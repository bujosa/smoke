// Una entrada de demostración por pedido y sesión de visitante. Solo modo de prueba.
model Sesion {
  referencia: String
  enlace: String
}

model Pedido {
  id: String
  sesion: Sesion
  pagado: Bool = false
}

extern fn crear_checkout(clave: String) -> Result<Sesion, String> from "./stripe.mjs" uses [server.checkout]
extern fn consultar_checkout(clave: String, referencia: String) -> Result<Bool, String> from "./stripe.mjs" uses [server.checkout]

service Tienda {
  @post "/api/visitas"
  @rate_limit 10
  fn entrar() -> Result<String, String> uses [secrets] {
    ok(auth.issue_token(uid(), "user", 3600000))
  }

  @post "/api/pagos/:pedido"
  @rate_limit 20
  fn iniciar(pedido: String) -> Result<Sesion, String> uses [auth.user, db.read, db.write, server.checkout] {
    if pedido.trim().is_empty() || pedido.len() > 64 { return err("Revisa el pedido.") }
    let clave = "{auth.user.id}:{pedido}"
    if let Some(previo) = db.find("Pedido", clave) {
      return ok(previo.sesion)
    }
    // La llamada externa se hace fuera de la transacción local.
    let nueva = crear_checkout(clave)?
    db.transaction(() => {
      if let Some(actual) = db.find("Pedido", clave) {
        return ok(actual.sesion)
      }
      db.insert("Pedido", Pedido(id: clave, sesion: nueva))
      ok(nueva)
    })
  }

  @post "/api/pagos/:pedido/confirmar"
  @rate_limit 30
  fn confirmar(pedido: String) -> Result<Bool, String> uses [auth.user, db.read, db.write, server.checkout] {
    let clave = "{auth.user.id}:{pedido}"
    let orden = db.find("Pedido", clave).ok_or("Pedido no encontrado")?
    if orden.pagado { return ok(true) }
    let pagado = consultar_checkout(clave, orden.sesion.referencia)?
    if !pagado { return ok(false) }
    db.update("Pedido", clave, orden.with(pagado: true))
    ok(true)
  }
}

test "un visitante solo puede consultar sus propios pedidos" {
  assert Tienda.iniciar("abc").is_err()
  auth.act_as("ana", "user")
  assert Tienda.iniciar(" ").is_err()
  assert Tienda.confirmar("otra").is_err()
  let prueba = Sesion(referencia: "demo", enlace: "https://example.org/")
  db.insert("Pedido", Pedido(id: "ana:uno", sesion: prueba, pagado: true))
  assert Tienda.iniciar("uno").unwrap().referencia == "demo"
  assert Tienda.confirmar("uno").unwrap()
  auth.act_as("bea", "user")
  assert Tienda.confirmar("uno").is_err()
}
