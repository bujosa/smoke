import "./conectores.oz"

fn saludo(nombre: String) -> Result<String, String> uses [server.postgres, server.redis] {
  let filas = pg_rows("SELECT $1::text AS saludo", [nombre])?
  let clave = "orkalio:demo:{uid()}"
  let guardado = cache_put(clave, filas, 30)?
  let copia = cache_get(clave)?
  let borrado = cache_remove(clave)?
  copia.ok_or("No se encontró el saludo en Redis")
}

fn main() uses [server.postgres, server.redis] {
  print(saludo("Hello, world!").unwrap())
}
