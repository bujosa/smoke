model Caja<T> {
  valor: T
}

fn abrir<T>(caja: Caja<T>) -> T { caja.valor }
fn doble<T: Number>(n: T) -> T { n + n }

fn main() {
  let saludo = Caja(valor: "Hello, world!")
  let numero = Caja(valor: 21)
  print(abrir(saludo))
  print(doble(abrir(numero)))
}

test "datos tipados" {
  let caja: Caja<List<Int>> = Caja(valor: [3, 4])
  assert abrir(caja).first().unwrap_or(0) == 3
  assert doble(1.25) == 2.5
}
