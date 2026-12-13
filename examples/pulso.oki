// Pulso polar · las distancias se expresan en píxeles y el tiempo en segundos.
theme Polar {
  background: "#071328"
  surface: "#10223B"
  primary: "#93F9E4"
  text: "#F3FAFF"
  muted: "#BCDAEF"
  border: "#294565"
  spacing: 18
  title_size: 36
}

// Un salto dura dos segundos. El suelo está en y = 412 y el radio es 28.
fn altura(t: Float) -> Float {
  physics.bounce(384, -640, 640, 384, 1, t)
}

fn posicion(t: Float) -> Float {
  480.0 - 312.0 * math.cos(math.pi() * t / 4.0)
}

fn toca(t: Float, marca: Int) -> Bool {
  physics.hit(posicion(t), altura(t), 28, marca, 420, 18)
}

view Pulso() uses [ui] {
  state pausa: Bool = false
  state cielo: String = "Aurora"
  state nieve: Bool = true
  derived fondo = if cielo == "Aurora" { "aurora" } else {
    if cielo == "Mar" { "ocean" } else { "plasma" }
  }
  fn cambiar(nombre: String) uses [ui] { cielo = nombre }
  fn congelar() uses [ui] { pausa = !pausa }
  fn clima() uses [ui] { nieve = !nieve }

  render {
    Page(title: "Pulso polar", theme: "Polar") {
      Column(width: "lg", gap: 16) {
        Heading("Pulso polar")
        Canvas(width: 960, height: 540, duration: 8000, fps: 30, paused: pausa,
          alt: "Una esfera luminosa salta sobre tres plataformas de hielo") {
          Shader(kind: fondo, color: "#49F2C7", accent: "#A688FF")
          Particles(kind: "stars", count: 170, size: 2, seed: 27, color: "#D6F9FF")
          Circle(x: 865, y: 107, radius: 78, fill: "#97D5FF", opacity: 9)
          Circle(x: 865, y: 107, radius: 61, fill: "#ADF6FB", opacity: 12)
          Circle(x: 865, y: 107, radius: 46, fill: "#FEFBE3", end: "#B4F6F3")
          Shape(path: "M0 268L91 197L146 261L255 182L278 188L318 158L397 261L523 209L588 269L678 189L817 279L906 204L960 248V416H0Z", fill: "#698CC5", end: "#21345B")
          Shape(path: "M221 207L255 182L278 188L318 158L365 218L322 190L327 211L305 193L266 214L251 200ZM614 246L678 189L751 236L700 216L703 229L670 207Z", fill: "#C9E8FD")
          Shape(path: "M0 194L100 294L160 251L277 325L426 273L499 316L627 246L699 308L757 293L859 221L939 276L960 263V420H0Z", fill: "#283565", end: "#162741")
          Shape(path: "M0 303L63 295L173 336L258 308L385 352L442 340L519 365L686 308L760 339L893 260L960 249V431H0Z", fill: "#0A152F", end: "#0E2641")
          Rect(y: 408, width: 960, height: 132, fill: "#306980", end: "#07162D")
          for i in 0..22 {
            Line(x1: i * 47 - 80, y1: 540, x2: 480 + (i - 10) * 12, y2: 408, stroke: "#67DEE3", opacity: 12)
          }
          for marca in [168, 480, 792] {
            if toca(seconds, marca) {
              Circle(x: marca, y: 420, radius: 58, fill: "#FCBD6A", opacity: 19)
              Circle(x: marca, y: 420, radius: 37, fill: "#FFF1AE", opacity: 27)
            }
            Rect(x: marca - 56, y: 412, width: 112, height: 17, fill: "#5ABBBF", end: "#0D3352")
            Line(x1: marca - 55, y1: 412, x2: marca + 55, y2: 412, weight: 4,
              stroke: if toca(seconds, marca) { "#FFF4B2" } else { "#87FBFF" })
          }
          // La estela vuelve a muestrear la misma trayectoria unos instantes antes.
          for i in 0..15 {
            Circle(x: posicion(seconds - 0.35 + i * 0.022),
              y: altura(seconds - 0.35 + i * 0.022), radius: 2 + i,
              fill: "#FFAD66", opacity: 6 + i * 2)
          }
          Circle(x: posicion(seconds), y: altura(seconds), radius: 50, fill: "#FFAA44", opacity: 13)
          Circle(x: posicion(seconds), y: altura(seconds), radius: 36, fill: "#FFE57D", opacity: 32)
          Circle(x: posicion(seconds), y: altura(seconds), radius: 28, fill: "#FFFFF1", end: "#FF9658")
          Circle(x: posicion(seconds) - 8, y: altura(seconds) - 9, radius: 8, fill: "#FFFFF9", opacity: 64)
          if nieve {
            Particles(kind: "snow", count: 166, size: 5, wind: 14, seed: 42, opacity: 78)
          }
        }
        Tabs(items: ["Aurora", "Mar", "Plasma"], active: cielo, on_change: cambiar)
        Row(gap: 12) {
          Button(label: if pausa { "Reanudar" } else { "Pausar" }, active: pausa, on_click: congelar)
          Button(label: if nieve { "Quitar nieve" } else { "Añadir nieve" }, variant: "secondary", on_click: clima)
        }
      }
    }
  }
}
route "/" -> Pulso

test "la esfera vuelve al suelo cada dos segundos" {
  assert altura(0.0) == 384.0
  assert altura(1.0) == 64.0
  assert altura(2.0) == 384.0
}

test "cada salto toca la plataforma esperada" {
  assert toca(0.0, 168)
  assert toca(2.0, 480)
  assert toca(4.0, 792)
  assert !toca(1.0, 480)
}

test "al cerrar el ciclo coinciden posición y altura" {
  assert altura(8.0) == altura(0.0)
  assert posicion(8.0) == posicion(0.0)
}
