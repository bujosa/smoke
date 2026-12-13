fn primero<T>(valores: List<T>, defecto: T) -> T {
  valores.first().unwrap_or(defecto)
}

fn main() {
  print(primero(["Luna", "Sol"], "Sin nombre"))
  print(primero([42, 7], 0))
}

test "elige el primer elemento o el valor de respaldo" {
  assert primero(["Luna", "Sol"], "Sin nombre") == "Luna"
  assert primero([], 42) == 42
}
