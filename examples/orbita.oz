view Orbita() uses [ui] {
  state pausa: Bool = false
  state forma: String = "Cristal"
  derived figura = if forma == "Cubo" { "cube" } else { if forma == "Diamante" { "diamond" } else { if forma == "Anillo" { "torus" } else { "crystal" } } }
  fn alternar() uses [ui] { pausa = !pausa }
  fn elegir(nombre: String) uses [ui] { forma = nombre }

  render {
    Page(title: "Órbita · Orkalio", theme: "ocean") {
      Column(gap: 16) {
        Row(justify: "between", compact: "keep") {
          Heading("Órbita")
          Button(label: if pausa { "Reanudar" } else { "Pausar" }, on_click: alternar)
        }
        Solid(kind: figura, alt: "{forma} en rotación", speed: 18, particles: 90, paused: pausa)
        Tabs(items: ["Cristal", "Cubo", "Diamante", "Anillo"], active: forma, on_change: elegir)
        Text("Arrastra la figura para girarla. Suéltala para ver cómo frena.")
      }
    }
  }
}
route "/" -> Orbita
