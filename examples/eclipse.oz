// El reflejo y la posición se calculan en Orkalio, sin imágenes ni JavaScript.
theme Eclipse {
  background: "#090F21"
  surface: "#142039"
  text: "#F7FAFF"
  primary: "#FFD797"
  muted: "#93B7D7"
  border: "#334463"
}

fn fase(t: Float) -> Float {
  let k = 1.0 - abs(2.0 * t - 1.0)
  k * k * (3.0 - 2.0 * k)
}

fn brisa(t: Float, n: Int) -> Float {
  let ola = t + n * 0.347
  fase(ola - floor(ola)) - 0.5
}

view EclipseMarino() uses [ui] {
  state pausa: Bool = false
  state total: Bool = false
  derived luz = if total { 0.0 } else { 1.0 }
  fn detener() uses [ui] { pausa = !pausa }
  fn alinear() uses [ui] { total = !total }

  render {
    Page(title: "Eclipse en el mar", theme: "Eclipse") {
      Column(width: "lg", gap: 16) {
        Heading("Eclipse en el mar")
        Canvas(width: 960, height: 540, duration: 12000, fps: 24, paused: pausa,
          alt: "Un eclipse anular sobre un archipiélago con reflejos dorados en el agua") {
          Shader(field: 0.62 * v * v + 0.07 * v +
            (0.47 + luz * 0.53 * abs(0.5 - abs(2 * progress - 1))) /
            (1 + 15 * (u - 0.5) * (u - 0.5) + 12 * (v - 0.57) * (v - 0.57)),
            color: "#030C2A", accent: "#FFA873")
          for i in 0..116 {
            Circle(x: (i * 419) % 961, y: (i * i * 27 + i * 94) % 211,
              radius: 0.42 + i % 3 * 0.26, fill: "#FFF4E2", opacity: 66)
          }
          for i in 0..32 {
            Circle(x: 480, y: 184, radius: 97 + i * (2.7 + brisa(progress * 3, 1) * 0.7), fill: "#FFB951", opacity: 2)
          }
          Circle(x: 480, y: 184, radius: 99, fill: "#FFCE6E")
          Circle(x: 480, y: 184, radius: 96, fill: "#FFFFF9", end: "#FFDC83")
          Circle(x: if total { 480.0 } else { 438 + 84 * fase(progress) },
            y: 184, radius: 93, fill: "#0C102C", end: "#3C1E37")
          Shape(path: "M0 265L61 269L94 260L164 292L199 288L291 324L331 321L395 342L0 353Z", fill: "#795067")
          Shape(path: "M960 238L890 264L858 260L811 284L780 281L680 322L657 319L576 343L960 351Z", fill: "#845465")
          Shape(path: "M0 231L95 277L150 275L237 317L267 315L347 339L398 344H0Z", fill: "#2C2949")
          Shape(path: "M960 257L885 307L836 293L727 336L667 344H960Z", fill: "#3A304D")
          Rect(y: 343, width: 960, height: 197, fill: "#724964", end: "#09132D")
          Line(x1: 0, y1: 343, x2: 960, y2: 343, stroke: "#FFC57A")
          for i in 0..68 {
            Rect(x: 461 - i * 0.63 + brisa(progress * 5, i) * (38 + i * 1.7),
              y: 344 + i * 1.12 + i * i * 0.027, width: 36 + i * 1.1, height: 1.6,
              fill: "#FFB148", opacity: 27)
            Rect(x: 470 + brisa(progress * 6, i + 3) * (24 + i * 1.8),
              y: 344 + i * 1.12 + i * i * 0.027, width: 6 + i % 10 * 3.2, height: 1.3,
              fill: "#FFEF98", opacity: 83)
          }
          for i in 0..220 {
            Rect(x: (i * 313) % 979 - 12 + brisa(progress * 3, i) * 22,
              y: 347 + ((i * 139) % 191), width: 6 + (i * 151) % 54, height: 1.3,
              fill: "#999DC5", opacity: 22)
          }
          Shape(path: "M0 276L43 298L69 326L116 337L154 351L176 350L259 371L0 381Z", fill: "#0D1430")
          Shape(path: "M960 303L916 327L858 336L822 363L779 364L732 385L960 401Z", fill: "#11132B")
        }
        Row(gap: 12) {
          Button(label: if pausa { "Reanudar" } else { "Pausar" }, active: pausa, on_click: detener)
          Button(label: if total { "Volver al ciclo" } else { "Alinear los discos" }, variant: "secondary", on_click: alinear)
        }
      }
    }
  }
}
route "/" -> EclipseMarino

test "la trayectoria cierra el ciclo" {
  assert fase(0.0) == fase(1.0)
  assert fase(0.5) == 1.0
}
