// Ondas de tinta. Cada píxel toma un valor entre el azul y el verde.
theme Tinta {
  background: "#090F26"
  surface: "#13213E"
  text: "#EDF6FC"
  primary: "#72F5CD"
  muted: "#AEC4E3"
  border: "#344666"
}

view Ondas() uses [ui] {
  state pausa: Bool = false
  state tono: String = "Menta"
  derived tinta = if tono == "Menta" { "#66EFCD" } else { "#FFB681" }
  fn elegir(nuevo: String) uses [ui] { tono = nuevo }
  fn alternar() uses [ui] { pausa = !pausa }

  render {
    Page(title: "Ondas de tinta", theme: "Tinta") {
      Column(width: "lg", gap: 16) {
        Heading("Ondas de tinta")
        Canvas(width: 800, height: 450, duration: 6000, fps: 24, paused: pausa,
          alt: "Bandas de color que se pliegan como seda sobre un fondo azul") {
          Shader(color: "#100F42", accent: tinta,
            field: 0.5 + 0.5 * math.cos(
              14.0 * u + 3.0 * math.sin(5.0 * v + 2.0 * math.pi() * progress)
              + 3.0 * math.cos(u * 6.0 + v * 4.0 - 2.0 * math.pi() * progress)
              - 2.0 * math.pi() * progress))
        }
        Tabs(items: ["Menta", "Cobre"], active: tono, on_change: elegir)
        Button(label: if pausa { "Reanudar" } else { "Pausar" }, on_click: alternar)
      }
    }
  }
}
route "/" -> Ondas
