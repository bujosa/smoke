import "./tema.css"

view Lectura() uses [ui] {
  state favorito: Bool = false

  fn alternar() uses [ui] {
    favorito = !favorito
  }

  render {
    Page(title: "Luna · Club de lectura", theme: "focus", class: "luna") {
      Column(class: "ficha") {
        Subheading("LUNA   /   CLUB DE LECTURA", class: "club")
        Heading("La isla del viento", class: "titulo")
        Text("Una farera encuentra una carta del futuro en una botella. La firma es suya.")
        Button(
          label: if favorito { "Quitar de favoritos" } else { "Añadir a favoritos" },
          class: if favorito { "favorito marcado" } else { "favorito" },
          active: favorito,
          on_click: alternar
        )
      }
    }
  }
}

route "/" -> Lectura
