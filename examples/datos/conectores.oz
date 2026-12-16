// Importa este módulo en el servidor o en un programa de consola.
extern fn pg_rows(sql: String, params: List<String>) -> Result<String, String> from "./datos.mjs" uses [server.postgres]
extern fn cache_put(key: String, value: String, seconds: Int) -> Result<Bool, String> from "./datos.mjs" uses [server.redis]
extern fn cache_get(key: String) -> Result<Option<String>, String> from "./datos.mjs" uses [server.redis]
extern fn cache_remove(key: String) -> Result<Bool, String> from "./datos.mjs" uses [server.redis]

model Trabajo {
  clave: String
  carga: String
  intento: Int
  reserva: String
}

extern fn enviar(clave: String, carga: String) -> Result<Bool, String> from "./datos.mjs" uses [server.postgres]
extern fn reservar(segundos: Int) -> Result<Option<Trabajo>, String> from "./datos.mjs" uses [server.postgres]
extern fn confirmar(clave: String, reserva: String) -> Result<Bool, String> from "./datos.mjs" uses [server.postgres]
extern fn reintentar(clave: String, reserva: String) -> Result<Bool, String> from "./datos.mjs" uses [server.postgres]
