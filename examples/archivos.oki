view Archivos() uses [ui, net] {
  state ruta: String = ""
  state aviso: String = ""

  fn recibido(url: String) {
    ruta = url
    aviso = ""
  }

  fn fallo(mensaje: String) {
    aviso = mensaje
  }

  render {
    Page(title: "Archivos", theme: "focus") {
      Column(gap: 16, width: "md") {
        Heading("Compartir un archivo")
        Subheading("Elige una imagen, un PDF o un documento de texto de hasta 5 MiB.")
        Card(padding: 16, variant: "elevated") {
          Column(gap: 12) {
            FileUpload(
              label: "Elegir y subir archivo",
              accept: "image/*,application/pdf,text/plain,application/json",
              control_id: "adjunto",
              on_upload: recibido,
              on_error: fallo
            )
            if aviso != "" {
              Banner(tone: "error", text: aviso)
            }
            if ruta != "" {
              Heading("Último archivo subido")
              Text(ruta)
              Button(label: "Copiar ruta", on_click: () => ui.copy(ruta))
            }
          }
        }
      }
    }
  }
}

route "/" -> Archivos
