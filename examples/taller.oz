// Una aplicación completa con Zarpa: cuentas, permisos, API, listas y formularios.
//   onza dev examples/taller.oz
// `onza eject examples/taller.oz` muestra el código Onza que escribe por ti.
enum Estado { Pendiente, EnCurso, Listo }

model Cliente {
  id: String
  nombre: String
  telefono: String = ""
  @unique correo: Option<String> = None
}

model Repuesto {
  id: String
  nombre: String
  precio: Float where precio >= 0.0
  existencias: Int where existencias >= 0 = 0
}

@timestamps
model Orden {
  id: String
  titulo: String
  @ref(Cliente) @index cliente: String
  @ref(ZarpaAccount, set_null) @index responsable: Option<String> = None
  estado: Estado = Estado.Pendiente
  horas: Float where horas >= 0.0 = 0.0
  fecha_entrega: String = ""
  notas: String = ""
}

app Taller {
  title "Taller Norte"
  lang "es"
  accent "#B45309"

  link "Resumen" -> "/resumen"
  resource Orden {
    title "Órdenes de trabajo"
    columns cliente, estado, responsable, fecha_entrega
    label titulo "Trabajo"
    label EnCurso "En curso"
    label fecha_entrega "Entrega"
  }
  resource Cliente { label telefono "Teléfono" }
  resource Repuesto { write "admin" }
}

// Lo que es propio de este taller se escribe con Onza normal, en el mismo programa.
model Cuentas { pendientes: Int, horas: Float }

service Resumen {
  @get "/api/resumen"
  fn ver() -> Result<Cuentas, String> uses [auth.user, db.read] {
    let _ = zarpa_member()?
    let abiertas = db.where("Orden", estado_ne: Estado.Listo)
    ok(Cuentas(pendientes: abiertas.len(), horas: abiertas.reduce(0.0, (suma, orden) => suma + orden.horas)))
  }
}

view PaginaResumen() uses [ui, net, storage.local] {
  state pendientes: Int = 0
  state horas: Float = 0.0
  fn cargar() uses [ui, net] {
    if let Ok(cuentas) = Resumen.ver() {
      pendientes = cuentas.pendientes
      horas = cuentas.horas
    }
  }
  on_mount { cargar() }
  on_live [Orden] { cargar() }
  render {
    ZarpaShell(section: "/resumen", title: "Resumen") {
      Heading("Resumen")
      Text("Órdenes sin terminar: {pendientes}")
      Text("Horas previstas: {horas}")
    }
  }
}

route "/resumen" -> PaginaResumen

test "solo entra quien tiene una cuenta" {
  assert Resumen.ver().is_err()
  auth.act_as("nadie", "session")
  assert Resumen.ver().is_err()
}

test "el resumen cuenta las órdenes sin terminar" {
  db.insert("ZarpaAccount", ZarpaAccount(id: "ana", name: "Ana", email: "ana@taller.example", password: "x"))
  db.insert("ZarpaSession", ZarpaSession(id: "s", account: "ana", expires: now() + 60000))
  auth.act_as("s", "session")
  let cliente = ClienteApi.create("Rosa").unwrap()
  let _ = OrdenApi.create(titulo: "Frenos", cliente: cliente.id, horas: 1.5).unwrap()
  let _ = OrdenApi.create(titulo: "Aceite", cliente: cliente.id, estado: Estado.Listo, horas: 1.0).unwrap()
  let cuentas = Resumen.ver().unwrap()
  assert cuentas.pendientes == 1
  assert cuentas.horas == 1.5
  // Solo un administrador cambia los repuestos.
  assert RepuestoApi.create("Filtro", 12.0).is_err()
}
