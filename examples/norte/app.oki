// El cielo, las olas y sus reflejos comparten un reloj.
import "./norte.css"

fn cielo(luz: String) -> String {
  if luz == "Aurora" { "aurora" } else {
    if luz == "Noche" { "night" } else { "dawn" }
  }
}

view Norte() uses [ui] {
  state luz: String = "Aurora"
  state pausa: Bool = false
  state calma: Bool = false

  derived titulo = if luz == "Aurora" { "Luz del norte" } else {
    if luz == "Noche" { "Luna de hielo" } else { "Primer sol" }
  }

  fn iluminar(nombre: String) uses [ui] { luz = nombre }
  fn alternar() uses [ui] { pausa = !pausa }
  fn viento() uses [ui] { calma = !calma }

  render {
    Page(title: "Norte · Orkalio", theme: "ocean", class: "norte") {
      Landscape(
        sky: cielo(luz), terrain: "fjord", wind: if calma { 8 } else { 42 },
        paused: pausa, alt: "{titulo} sobre un fiordo con cabañas iluminadas."
      )
      Column(class: "lugar", gap: 6) {
        Subheading("ISLAS LOFOTEN")
        Heading(titulo)
      }
      Row(class: "mandos", gap: 12, align: "center") {
        Tabs(items: ["Aurora", "Noche", "Alba"], active: luz, on_change: iluminar)
        Button(label: if calma { "Más olas" } else { "Calmar mar" }, variant: "secondary", class: "olas", on_click: viento)
        Button(label: if pausa { "Reanudar" } else { "Pausar" }, class: if pausa { "play" } else { "pausa" }, on_click: alternar)
      }
    }
  }
}

route "/" -> Norte

test "los tres cielos" {
  assert cielo("Aurora") == "aurora"
  assert cielo("Noche") == "night"
  assert cielo("Alba") == "dawn"
}
