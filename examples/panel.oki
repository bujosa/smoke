// Presupuesto de un viaje con cantidades ficticias, sin conexión bancaria.
model Gasto {
  concepto: String
  importe: Int
}

fn total(gastos: List<Gasto>) -> Int {
  gastos.map((g) => g.importe).sum()
}

view Viaje() uses [ui] {
  state gastos: List<Gasto> = [
    Gasto(concepto: "Tren", importe: 46),
    Gasto(concepto: "Hotel", importe: 92),
    Gasto(concepto: "Café", importe: 12)
  ]
  state borrador: String = ""
  state importe: String = ""
  state aviso: String = ""
  state detalle: Bool = false
  derived gastado = total(gastos)

  fn registrar() uses [ui] {
    let valor = importe.trim().parse_int().unwrap_or(0)
    if valor < 1 || valor > 10000 || borrador.trim().is_empty() {
      aviso = "Escribe el concepto y un número entero de 1 a 10000."
      return
    }
    gastos.push(Gasto(concepto: borrador.trim(), importe: valor))
    borrador = ""
    importe = ""
    aviso = ""
  }

  fn mostrar() uses [ui] { detalle = !detalle }

  render {
    Page(title: "Escapada · Demo", theme: "focus") {
      Column(gap: 16, width: "md") {
        Heading("Escapada")
        Text("Presupuesto de prueba · Solo en esta pantalla", muted: true)
        Motion(effect: "bounce", amount: 22, duration: 760) {
          Grid(columns: 2, gap: 10) {
            Stat(label: "Gastado", value: "{gastado} €", tone: "accent")
            Stat(label: "Disponible", value: "{400 - gastado} €", tone: if gastado > 400 { "warning" } else { "success" })
          }
        }
        Chart(kind: "bar", title: "Últimos gastos", labels: gastos.reverse().take(5).map((g) => g.concepto), values: gastos.reverse().take(5).map((g) => g.importe), tone: "accent")
        Input(value: bind borrador, label: "Concepto", placeholder: "Concepto")
        Input(value: bind importe, label: "Importe en euros", placeholder: "Euros", kind: "number", on_submit: registrar)
        if aviso != "" { Banner(text: aviso, tone: "error") }
        Button(label: "Añadir gasto", on_click: registrar, on_long_press: mostrar)
        Button(label: if detalle { "Ocultar detalle" } else { "Ver detalle" }, variant: "secondary", on_click: mostrar)
        Text("También puedes mantener pulsado Añadir gasto para ver el detalle.", muted: true)
        if detalle {
          for gasto in gastos { Text("{gasto.concepto} · {gasto.importe} €") }
        }
      }
    }
  }
}

route "/" -> Viaje

test "el total se calcula en unidades enteras" {
  assert total([]) == 0
  assert total([Gasto(concepto: "Bus", importe: 7), Gasto(concepto: "Cena", importe: 21)]) == 28
}
