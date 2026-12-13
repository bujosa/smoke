# PostgreSQL y Redis desde Orkalio

Este ejemplo contiene funciones `extern` para programas de consola y servicios. `app.oki` envía un saludo como parámetro SQL, guarda la respuesta en Redis durante 30 segundos, lee la clave y la retira. Los controladores de JavaScript están fijados en `package-lock.json`.

## Prueba aislada

Desde la raíz del kit, con Node, npm, PostgreSQL y Redis en el PATH, ejecuta `bash scripts/test-data.sh` como usuario normal. El script crea dos instancias sin puertos TCP en una carpeta temporal y las detiene al salir. Solo instala los paquetes de npm en esa carpeta. También verifica la consulta con Bun si está instalado, el vencimiento de la caché y las reservas simultáneas de la cola.

## Integra las funciones

1. Copia `conectores.oki` y `datos.mjs` juntos dentro del proyecto. Instala las dependencias `pg` y `redis` del manifiesto en el proyecto que ejecutará el código generado. Para el ejemplo puedes usar `npm ci --ignore-scripts` en esta carpeta.
2. Configura `ORKALIO_POSTGRES_URL` y `ORKALIO_REDIS_URL` en el entorno del servidor. Para sockets locales puedes usar `PGHOST`, `PGPORT`, `PGUSER`, `PGDATABASE` y `ORKALIO_REDIS_SOCKET`. Mantén estos datos fuera de los archivos fuente y los clientes.
3. Ejecuta `orkalio run app.oki`. La salida esperada es `[{"saludo":"Hello, world!"}]`. Para generar un módulo usa `orkalio build app.oki --target console` y `node dist/console/main.mjs` desde esta carpeta.
4. En tu código importa `"./conectores.oki"`. Declara `uses [server.postgres]` para SQL y `uses [server.redis]` para caché. Maneja los errores con `match` o `?`. El saludo usa `unwrap()` para que un fallo interrumpa el ejemplo.

`pg_rows` recibe una consulta fija y una lista de cadenas para los parámetros `$1`, `$2`, etc. Devuelve las filas como JSON dentro de un `Result`. Mantén la consulta y los nombres de tabla en el servidor. Los clientes solo deben aportar los valores. `cache_get` distingue una clave ausente de un error de conexión. Se abre una conexión Redis por operación. Para cargas sostenidas mide la latencia antes de considerar un cliente compartido.

## Consumidores concurrentes

Para habilitar la cola del ejemplo en una base local, revisa `cola.sql` y aplica el esquema una vez a esa base. El saludo no necesita esa tabla.

- `enviar(clave, carga)` devuelve `false` si ya existe la clave, incluso después de terminar. Usa la misma clave para los reintentos de un evento.
- `reservar(segundos)` selecciona el trabajo disponible más antiguo que esté libre. Una reserva dura entre 1 y 86400 segundos. La respuesta contiene la clave, la carga, el número de intento y un identificador de reserva. Una cola vacía devuelve `ok(None)`.
- `confirmar(clave, reserva)` termina el trabajo. `reintentar(clave, reserva)` lo libera. Una reserva vencida o anterior devuelve `false`. El tercer fallo lo deja en estado `agotado`. La siguiente llamada a `reservar` también recoge las reservas vencidas en su último intento.
- La entrega admite duplicados. Haz que el efecto de negocio sea idempotente usando la clave. Con varios consumidores el orden de finalización puede variar. Los trabajos terminados y agotados permanecen en la tabla para revisión.

El módulo se usa explícitamente. Las primitivas `db.*` y `@worker` conservan su implementación local.
