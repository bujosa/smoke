// Demo local. Los pagos usan créditos ficticios y no llaman a un proveedor.
model Reserva {
  id: String
  persona: String
  pagada: Bool = false
}

model Turno {
  hora: String
  estado: String
}

model Resumen {
  ocupados: Int
  cobrados: Int
}

fn horarios() -> List<String> { ["09:00", "11:00", "14:00", "16:00"] }

service Agenda {
  fn entrar() -> Result<String, String> uses [secrets] {
    ok(auth.issue_token(uid(), "user"))
  }

  fn gestionar(clave: String) -> Result<String, String> uses [env, secrets] {
    let esperada = env.get("ORKALIO_DEMO_ADMIN").unwrap_or("")
    if esperada.is_empty() || !auth.timing_safe_eq(esperada, clave) {
      return err("Acceso de administración desactivado o clave incorrecta.")
    }
    ok(auth.issue_token(uid(), "admin"))
  }

  @get "/api/turnos"
  fn lista() -> Result<List<Turno>, String> uses [auth.user, db.read] {
    let mut turnos: List<Turno> = []
    for hora in horarios() {
      let estado = match db.find("Reserva", hora) {
        None => "Libre"
        Some(r) => if r.persona != auth.user.id { "Ocupado" } else {
          if r.pagada { "Confirmado" } else { "Pendiente" }
        }
      }
      turnos.push(Turno(hora: hora, estado: estado))
    }
    ok(turnos)
  }

  @put "/api/turnos/:hora"
  fn reservar(hora: String) -> Result<Reserva, String> uses [auth.user, db.read, db.write] {
    if !horarios().contains(hora) { return err("Ese turno no existe.") }
    db.transaction(() => {
      if let Some(previa) = db.find("Reserva", hora) {
        if previa.persona == auth.user.id { return ok(previa) }
        return err("Otra persona acaba de reservar ese turno.")
      }
      let reserva = Reserva(id: hora, persona: auth.user.id)
      db.insert("Reserva", reserva)
      ok(reserva)
    })
  }

  @put "/api/turnos/:hora/simulacion"
  fn simular_pago(hora: String) -> Result<Reserva, String> uses [auth.user, db.read, db.write] {
    db.transaction(() => {
      let reserva = db.find("Reserva", hora).ok_or("Reserva no encontrada")?
      if reserva.persona != auth.user.id { return err("Reserva no encontrada") }
      if reserva.pagada { return ok(reserva) }
      let cambio = reserva.with(pagada: true)
      db.update("Reserva", hora, cambio)
      ok(cambio)
    })
  }

  @get "/api/resumen"
  fn resumen() -> Result<Resumen, String> uses [auth.admin, db.read] {
    let reservas = db.all("Reserva")
    ok(Resumen(ocupados: len(reservas), cobrados: len(reservas.filter((r) => r.pagada))))
  }
}

view Estudio() uses [ui, net] {
  state turnos: List<Turno> = []
  state aviso: String = ""
  state ocupado: Bool = false
  state clave: String = ""
  state panel: Option<Resumen> = None
  state sesion: Bool = false

  on_mount {
    sesion = ui.get_token() != ""
    if sesion { actualizar() }
  }
  on_live [Reserva] { if sesion { actualizar() } }

  fn actualizar() uses [net] {
    match Agenda.lista() {
      Ok(datos) => { turnos = datos }
      Err(e) => { aviso = e }
    }
    if panel.is_some() {
      match Agenda.resumen() {
        Ok(info) => { panel = Some(info) }
        Err(_) => { panel = None }
      }
    }
  }

  fn entrar(admin: Bool) uses [ui, net] {
    if ocupado { return }
    ocupado = true
    aviso = ""
    let resultado = if admin { Agenda.gestionar(clave) } else { Agenda.entrar() }
    clave = ""
    match resultado {
      Ok(token) => {
        ui.set_token(token)
        sesion = true
        if admin { panel = Some(Resumen(ocupados: 0, cobrados: 0)) }
        actualizar()
      }
      Err(e) => { aviso = e }
    }
    ocupado = false
  }

  fn salir() uses [ui] {
    ui.clear_token()
    sesion = false
    panel = None
    turnos = []
    aviso = ""
  }

  fn elegir(turno: Turno) uses [net] {
    if ocupado { return }
    ocupado = true
    aviso = ""
    let resultado = if turno.estado == "Libre" {
      Agenda.reservar(turno.hora)
    } else {
      Agenda.simular_pago(turno.hora)
    }
    if let Err(e) = resultado { aviso = e }
    actualizar()
    ocupado = false
  }

  render {
    Page(title: "Estudio · Reservas", theme: "focus") {
      Column(gap: 16, width: "md") {
        Heading("Estudio")
        Text("Taller de cerámica · Sesiones de 60 minutos")
        Badge(text: "Demo · Pagos simulados", tone: "warning")
        if aviso != "" { Banner(text: aviso, tone: "error") }
        if !sesion {
          Button(label: "Entrar como visitante", disabled: ocupado, on_click: () => entrar(false))
          Accordion(title: "Administración", open: false) {
            Input(value: bind clave, kind: "password", label: "Clave local", placeholder: "Clave local")
            Button(label: "Abrir panel", disabled: ocupado, on_click: () => entrar(true))
          }
        } else {
          if let Some(datos) = panel {
            Chart(kind: "bar", title: "Reservas de hoy", labels: ["Reservadas", "Pagadas"], values: [datos.ocupados, datos.cobrados], tone: "accent")
          }
          for turno in turnos {
            Card(key: turno.hora, padding: 14) {
              Row(align: "center", justify: "between", compact: "keep") {
                Subheading(turno.hora)
                if turno.estado == "Libre" || turno.estado == "Pendiente" {
                  Button(label: if turno.estado == "Libre" { "Reservar" } else { "Simular pago" }, disabled: ocupado, on_click: () => elegir(turno))
                } else {
                  Badge(text: turno.estado, tone: if turno.estado == "Confirmado" { "success" } else { "neutral" })
                }
              }
            }
          }
          Button(label: "Actualizar", variant: "secondary", disabled: ocupado, on_click: actualizar)
          Text("La visita es anónima. Si sales, perderás el acceso a tus reservas.", muted: true)
          Button(label: "Salir", variant: "ghost", disabled: ocupado, on_click: salir)
        }
      }
    }
  }
}

route "/" -> Estudio

test "no hay reservas ni panel sin autorización" {
  assert Agenda.lista().is_err()
  assert Agenda.reservar("11:00").is_err()
  assert Agenda.resumen().is_err()
  assert Agenda.gestionar("").is_err()
  assert auth.verify_token(Agenda.entrar().unwrap()).is_some()
}

test "cada turno tiene un dueño y cada pago simulado cuenta una sola vez" {
  auth.act_as("a", "user")
  assert Agenda.reservar("01:00").is_err()
  assert Agenda.reservar("09:00").is_ok()
  assert Agenda.reservar("09:00").is_ok()
  assert Agenda.resumen().is_err()
  auth.act_as("b", "user")
  assert Agenda.reservar("09:00").is_err()
  assert Agenda.simular_pago("09:00").is_err()
  assert Agenda.lista().unwrap().first().unwrap().estado == "Ocupado"
  auth.act_as("a", "user")
  assert Agenda.simular_pago("09:00").is_ok()
  assert Agenda.simular_pago("09:00").is_ok()
  auth.act_as("admin-demo", "admin")
  let datos = Agenda.resumen().unwrap()
  assert datos.ocupados == 1
  assert datos.cobrados == 1
}
