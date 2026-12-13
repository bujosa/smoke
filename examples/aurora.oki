// Un solo archivo para web, macOS, iOS y Android.
theme Alba {
  background: "#FFF5E4"
  surface: "#FFFCF5"
  primary: "#124951"
  text: "#123540"
  muted: "#6B4C43"
  border: "#E4D6BF"
  font: "serif"
  font_size: 18
  title_size: 40
  spacing: 18
  radius: 18
  motion: "rise"
  duration: 520
}

theme Aurora {
  background: "#081731"
  surface: "#132947"
  primary: "#8DECCF"
  text: "#F2F6FE"
  muted: "#A9C4DF"
  border: "#2B4665"
  font: "system"
  font_size: 17
  title_size: 36
  spacing: 22
  radius: 26
  motion: "spring"
  duration: 840
}

view Horizonte(noche: Bool, pausa: Bool) {
  render {
    Scene(width: 800, height: 600, alt: "Un velero navega entre montañas frente al horizonte") {
      Shape(path: "M0 0H800V600H0Z", fill: if noche { "#141136" } else { "#E67660" }, end: if noche { "#6257A3" } else { "#FFE794" })
      if noche {
        Shape(path: "M-30 30Q160 300 380 125T835 75L830 310Q630 25 380 210T-30 100Z", fill: "#66FFD5", end: "#7672E9", opacity: 72)
        Shape(path: "M95 72h6v6h-6ZM261 155h4v4h-4ZM466 42h6v6h-6ZM704 165h5v5h-5ZM389 82h4v4h-4ZM125 230h5v5h-5Z", fill: "#FFFFFF")
      }
      Shape(path: "M410 216a118 118 0 1 0 236 0a118 118 0 1 0 -236 0", fill: "#FFF4B5", opacity: 20)
      Shape(path: "M433 216a95 95 0 1 0 190 0a95 95 0 1 0 -190 0", fill: if noche { "#D9F6F4" } else { "#FFF1BE" })
      Shape(path: "M0 235Q100 170 192 234T375 278L486 298Q582 211 630 246L800 186V380H0Z", fill: if noche { "#444389" } else { "#B05B66" })
      Shape(path: "M0 170Q106 195 159 258Q204 283 282 298L445 350H0ZM800 225L657 271Q624 321 514 341L800 345Z", fill: if noche { "#23275B" } else { "#574063" })
      Shape(path: "M0 330H800V600H0Z", fill: if noche { "#5F89B6" } else { "#F79D71" }, end: if noche { "#142E54" } else { "#196979" })
      Shape(path: "M439 344h167l-110 6ZM473 361h100l-40 6ZM421 382h175l-75 9ZM476 407h88l-36 6ZM443 433h136l-82 8ZM479 465h80l-34 8ZM390 493h160l-104 6Z", fill: "#FFF1BD", opacity: 82)
      Motion(effect: "float", duration: 3800, amount: 4, paused: pausa) {
        Shape(path: "M246 435L318 292V435Z", fill: "#FFF6DA")
        Shape(path: "M328 323Q378 361 393 433H328Z", fill: if noche { "#99ECCF" } else { "#F3B15F" })
        Shape(path: "M220 442H415L376 465H263Z", fill: "#15243B")
      }
      Shape(path: "M0 475Q87 455 218 512T532 533Q685 522 800 447V600H0Z", fill: if noche { "#103051" } else { "#26536A" })
      Shape(path: "M0 541Q148 510 286 554T620 552L800 500V600H0Z", fill: if noche { "#081E40" } else { "#143448" })
    }
  }
}

view Orilla() uses [ui] {
  state noche: Bool = false
  state pausa: Bool = false

  render {
    Page(title: "Orilla", theme: if noche { "Aurora" } else { "Alba" }) {
      Column(width: "md") {
        Subheading("ORILLA    /    PAISAJES")
        Motion() {
          Heading(if noche { "Luz del norte" } else { "Mar abierto" })
        }
        Horizonte(noche: noche, pausa: pausa)
        Card() {
          Text(if noche { "La aurora ilumina la bahía." } else { "El sol asoma detrás de la isla." })
        }
        Button(label: if noche { "Volver al amanecer" } else { "Ver la aurora" }, on_click: () => { noche = !noche })
        Button(label: if pausa { "Reanudar el velero" } else { "Pausar el velero" }, variant: "secondary", on_click: () => { pausa = !pausa })
      }
    }
  }
}

route "/" -> Orilla
