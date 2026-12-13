# Orkalio 1.5.0-dev.12 · Estado de la compilación local

Esta versión de desarrollo se probó en macOS con Apple Silicon. El kit incluye la extensión para VS Code y Cursor, el portal escrito en Orkalio, trece plantillas y proyectos de ejemplo. En el kit, abre `portal/leer.html` para consultar las guías sin arrancar un servidor.

## Programas sin ceremonia

Ejecuta `orkalio run examples/guion.oki`. El archivo mezcla un modelo, una función y sentencias sueltas, sin `fn main` ni `uses`. La guía empieza ahora por [Tu primer programa](ORKALIO.md#tu-primer-programa).

- Las sentencias sueltas (`let`, `for`, `while`, `if`, `match`, `spawn`, asignaciones y llamadas) se ejecutan en orden.
- El punto de entrada no declara `uses [...]`. Las demás funciones sí.
- `parallel.map(lista, tarea)` usa 8 tareas activas y 30 segundos. Las tareas devuelven su valor directamente. `channel<String>()` crea un canal sin búfer.
- `print(ok(5))` muestra `ok(5)`. Las listas y las variantes se muestran como se escriben. Un modelo o un mapa se muestra como `{nombre: "Ana"}`.
- Un error de sintaxis produce un solo mensaje por línea, con el nombre del símbolo tal como se escribe. Los hábitos de otros lenguajes (`i++`, `and`, `elif`, `range(3)`, `for (...)`, `null`, `{nombre: "Ana"}`, parámetros sin tipo) reciben una indicación propia.
- Una prueba que falla en `assert a == b` muestra la expresión tal como la escribiste y los dos valores.
- `orkalio fix` repara `var` seguido de una reasignación, añade `let mut` cuando modificas un mapa y completa `Servicio.metodo` si llamas a un método de servicio sin su nombre.

Novedades de `1.5.0-dev.12`:

- Un `let` del nivel superior con un valor fijo, como `let iva = 0.21`, es una constante. La ven todas las funciones, las pruebas y los archivos que importan el suyo. Un valor que cambia (`let mut`) o que se calcula con una llamada pertenece solo a las sentencias sueltas.
- Un `Result` que nadie usa es un error (`E0123`). Trátalo con `match`, pásalo con `?` o descártalo a propósito con `let _ = ...`. En una prueba, `orkalio fix` añade `.unwrap()`.
- `?` funciona en el programa principal. Ante el primer fallo escribe una línea, como `error: falta el precio`, y termina con código 1. Un `unwrap()` sobre `none` y un `assert` incumplido terminan igual. Con `ORKALIO_DEBUG=1` se muestra la traza.
- Todas las comprobaciones de tipos están siempre activas. La opción `--strict` se sigue aceptando y no cambia nada.
- Un `let` del nivel superior puede llamarse como un nombre integrado (`email`, `max`, `time`). Ese valor queda para las sentencias sueltas. Si una función lo lee, el compilador explica que debes cambiarle el nombre para compartirlo. Usar un módulo integrado como si fuera un valor, por ejemplo `"para " + email`, es ahora un error (`E0105`).
- `Producto { nombre: "Té" }` recibe un mensaje propio y `orkalio fix` lo convierte en `Producto(nombre: "Té")`.
- Un texto muestra los valores igual que `print`. `"{producto}"` da `{nombre: "Té"}` y `"{lista}"` da `[10, 20]`. Antes salían `[object Object]` y `10,20`.
- Tres errores de sintaxis traen ahora su salida: una variante con varios valores (`Rect(Float, Float)`), una comilla dentro de `{...}` y un `assert` suelto tras `=>`.
- `orkalio fix` muestra los errores que no pudo reparar, sin necesidad de ejecutar `orkalio check` después. Un mismo error ya no aparece dos veces.
- `orkalio spec --core` imprime la parte esencial de la referencia, unos 12 KB de los 29 KB completos.
- Las rutas internas responden también en `/_orkalio/...`, por ejemplo `/_orkalio/docs`. Un ajuste `AETHER_X` se puede escribir `ORKALIO_X`. Una petición POST, PUT, PATCH o DELETE a una ruta que no existe recibe un 404 en JSON con la lista de rutas declaradas.

## Canales y rutinas con ámbito

Ejecuta `orkalio run examples/canales.oki` para enviar un saludo. El ejemplo también prueba la selección de un solo mensaje y la cancelación. La [guía de canales](ORKALIO.md#envía-un-mensaje-entre-rutinas) incluye los límites del búfer y del bloque.

## Rutinas y lambdas

Ejecuta `orkalio new routines demo --es`, entra con `cd demo` y usa `orkalio run`. El ejemplo imprime `20`. La [guía de concurrencia](ORKALIO.md#lambda-y-rutinas-concurrentes) muestra una llamada directa, un lote limitado y la API `POST /api/lotes`.

## Primera API

Con `orkalio` en el PATH, ejecuta `orkalio new endpoint saludo --es` y entra con `cd saludo`. Comprueba el ejemplo con `orkalio test`. Deja `orkalio dev` activo y abre [GET /hello](http://localhost:3000/hello). El [tutorial](ORKALIO.md#tu-primer-endpoint-http) explica cómo cambiar el mensaje, recibir un nombre y comprobar el JSON con curl. En el kit también tienes `ejemplos/mi-saludo` preparado.

## Animación en Orkalio

Abre `Eclipse.html` para alinear los discos sobre el mar y modificar los reflejos en `examples/eclipse.oki`. Abre `Pulso.html` para elegir Aurora, Mar o Plasma, quitar la nieve y pausar el salto. En `examples/pulso.oki` puedes cambiar la gravedad, los contactos y la semilla de las partículas. `Ondas.html` muestra una fórmula por píxel escrita en `examples/ondas.oki`. Para empezar desde cero usa `orkalio new animation viaje --es`. La [guía](ORKALIO.md#exporta-un-mp4) explica cómo grabar una escena en vídeo.

## Luz del norte

Abre `Norte.html` para probar la aurora, el amanecer y los reflejos. El ejemplo completo está en `examples/norte/app.oki`. La pestaña Motion de la guía de componentes muestra una versión interactiva escrita en Orkalio. Para exportar tu propia pantalla local en un archivo usa `orkalio build app.oki --target html --minify`.

## Prueba rápida

Dentro de la carpeta del kit ejecuta

```sh
export PATH="$PWD/bin:$PATH"
orkalio doctor --es
orkalio new simple mis-tareas --es
cd mis-tareas
orkalio verify --minify
orkalio dev
```

Abre [localhost:3000](http://localhost:3000), añade una tarea y márcala. El servidor de esta plantilla permite lectura y escritura públicas. Úsalo en una red de confianza.

## Antes de actualizar

- En `1.5.0-dev.12` un `Result` sin usar deja de compilar (`E0123`). Ejecuta `orkalio check` y decide en cada aviso entre `match`, `?` y `let _ = ...`. `orkalio fix` repara las pruebas con `.unwrap()`. Las reglas que antes pedían `--strict` se aplican siempre: un `Float` no cabe en un `Int`, `/` devuelve `Float` y `x /= 2` necesita una variable `Float`. Un `let` fijo del nivel superior pasa a ser visible en todo el programa, así que dos archivos del mismo proyecto no pueden declarar el mismo nombre (`E0100`). Una función no puede reasignar una constante (`E0112`). El mensaje de un `unwrap()` fallido cambia a `unwrap failed: the value is none`, y un programa de consola que falla escribe `error: ...` en lugar de una traza. Las rutas HTTP de un servicio no pueden empezar por `/_orkalio/` (`E0138`). Un POST a una ruta inexistente recibía la página web con 200 y ahora recibe 404. Un módulo integrado escrito sin punto, como `email` a secas, deja de compilar (`E0105`). La opción `--strict` ya no aparece en la ayuda ni en los esquemas MCP, aunque se sigue aceptando. Una lista dentro de un texto, como `"ids={ids}"`, se escribe ahora `[1, 2]` en lugar de `1,2`. Usa `ids.join(",")` si necesitas el formato anterior.
- En `1.5.0-dev.11` cambia la salida de `print` para `Result`, `Option`, listas, mapas, modelos y variantes. Revisa los programas que comparan esa salida como texto. `orkalio fix` ya no sustituye un nombre desconocido por otro que solo se le parece, así que algunos errores `E0105` que antes se corregían solos ahora requieren tu decisión. Con un error de sintaxis, el compilador deja de informar de los errores de tipos del resto del archivo hasta que lo corrijas. Un archivo importado con sentencias sueltas se rechaza con `E0048`. Los nombres de método de otros lenguajes, como `.upper()`, se corrigen ahora a la forma `snake_case` (`.to_upper()`). El texto de una aserción fallida cambia de `Assertion failed: __ae_eq(f(), 2)` a `Assertion failed: f() == 2` seguido de los valores `left` y `right`. Ajusta las herramientas que lean ese texto.
- En `1.5.0-dev.10`, guarda una función asíncrona en un `let` inmutable y llámala por su nombre. El compilador rechaza referencias asíncronas en listas y otros usos que pierden la información necesaria para esperar la respuesta (`E0305`). Para procesar varios elementos, pasa la función directamente a `parallel.map`.
- Una llamada dentro de `parallel.all`, `parallel.race` o `parallel.any` empieza una tarea antes de evaluar sus argumentos. El operador `?` termina esa tarea y las variables capturadas son de solo lectura. Para un fallo esperado, devuelve `err(motivo)`. Si falla un `assert` o un `unwrap()`, fallará también la prueba aunque otra tarea haya tenido éxito.
- Un `let mut` sobre una lista, mapa o registro de solo lectura conserva la referencia original. El compilador ahora rechaza esos alias directos y las mutaciones a través de índices y campos de solo lectura (`E0112`). Para copiar una lista de valores simples puedes usar `let mut copia = valores.map((x) => x)`. Los elementos anidados siguen compartidos.
- Evita los nombres integrados como `http` al declarar funciones, servicios y tipos en el nivel superior. Ahora se diagnostican colisiones antes de generar JavaScript (`E0036`).

- En `1.5.0-dev.9` usa `let` inmutable para guardar una función asíncrona. También se detectan alias mutables directos de colecciones capturadas en una tarea. Cada bloque con `spawn` cancela y espera a sus hijos pendientes al salir. Si necesitas su resultado, llama a `join()` antes de salir del bloque.

- En `1.5.0-dev.8` las lambdas locales comprueban los parámetros y los valores devueltos por cada rama. Usa un `let` inmutable sin anotación para conservar la inferencia. En `parallel.all` un plazo literal fuera de rango ahora genera `E0145` al compilar.

- Para consumir [dependencias del registro](REGISTRO.md), declara los permisos que necesitan y verifica las versiones con `orkalio pkg audit --locked`. El manifiesto de cada biblioteca publicada fija la versión y la huella de cada dependencia.
- Desde `1.5.0-dev.6`, `orkalio verify` detecta listas incompatibles en `concat`, asignaciones incorrectas tras `flat` y funciones usadas a través de un `let` inmutable. En los callbacks de listas, `map` recibe un elemento y `reduce` recibe el acumulador y el elemento. `E0145` señala literales fuera de rango en `toFixed` (0 a 100) y `toString` (2 a 36). Valida los valores calculados en ejecución.

- `math` y `physics` son nombres integrados. Cambia esos nombres si los usabas para declaraciones globales o alias de importaciones. Los parámetros y variables locales pueden seguir usándolos. El compilador verifica los literales de `Shape.path` y señala el comando o número incorrecto. Usa una condición para omitir una capa en vez de escribir `Shape(path: "")`.

- En Edge hay que volver a iniciar sesión. Las sesiones locales caducan a las 24 horas como máximo y se pierden al cambiar o reiniciar la instancia. Los datos en memoria de Edge, las sesiones y la caché no se comparten entre réplicas.
- Las rutas literales se resuelven antes que los parámetros. Sustituye las rutas equivalentes por una sola y usa `Option<T>` cuando un parámetro de consulta pueda faltar. Los valores REST de tipo `Option` se devuelven directamente, con 404 si faltan. RPC conserva las variantes.
- Las restricciones `where` se evalúan en las copias tipadas y las escrituras. El cliente debe manejar HTTP 400 si se infringe una regla y 409 si ya existe un valor único. Revisa las aplicaciones que esperaban un 500 para esos conflictos.
- En `match` e `if let`, `none` significa ausencia. Para enlazar cualquier valor elige otro nombre. Ahora se detectan más errores de tipos antes de generar JavaScript. Ejecuta `orkalio verify --minify` en cada proyecto antes de actualizarlo.

## Mediciones locales del endpoint en 1.5.0-dev.7

`node scripts/check-hello.mjs 100000 32 node` y el mismo comando terminado en `bun` hicieron 100.000 solicitudes por entorno con 32 en paralelo, tras 100 de calentamiento. Los 200.000 resultados devolvieron 200 y el saludo JSON esperado. La latencia del percentil 95 fue de 3,83 ms en Node 24.1.0 y 3,96 ms en Bun 1.3.11. Cada ejecución duró unos seis segundos. El cliente fue Node en la misma máquina. Es una prueba breve en la interfaz local sin consultas a base de datos ni tráfico de red externo.

## Comprobaciones de esta revisión

- `cargo fmt --check` y `cargo clippy --all-targets -- -D warnings` pasaron. Las 279 pruebas de `cargo test` pasaron con Node 24.1.0 y con Bun 1.3.11. Doce son nuevas y cubren las constantes, los resultados sin usar, `?` en el programa principal, la referencia breve, los dos nombres de rutas y ajustes, los nombres compartidos con funciones integradas, los textos con valores compuestos y las pistas de sintaxis.
- En una pasada anterior con Node falló una prueba de colas. La respuesta 404 venía de otro programa del equipo que ocupaba el mismo puerto en `127.0.0.1`. Cinco arneses de JavaScript arrancaban el servidor en todas las interfaces y ahora fijan `ORKALIO_HOST=127.0.0.1`. Tras el cambio la prueba pasó tres veces seguidas y la batería completa volvió a pasar. El arnés de PostgreSQL recibió el mismo cambio y no se pudo ejecutar.
- `node scripts/check-examples.mjs` comprobó 26 proyectos y 46 pruebas con Node y con Bun. `node scripts/check-mcp.mjs` ejercitó las 23 herramientas y las 13 plantillas con 18 pruebas. Pasaron las seis soluciones de referencia, las siete pruebas del portal, sus 27 ejemplos de las guías y 58 pruebas de integración con Node.
- Ocho salidas móviles de Expo (tareas, aurora, panel, reservas, chat, archivos, órbita y pulso) superaron `tsc --noEmit`. No se probó en un dispositivo ni en un simulador.
- En un ensayo independiente, Fable 5.2 recibió solo `orkalio spec --core` y nueve ejercicios. Terminó los nueve. Cuatro de los ocho programas que escribió desde cero pasaron sin cambios y ninguno necesitó más de dos rondas. Solo el servicio HTTP con base de datos requirió la referencia completa. El ensayo señaló errores sin pista (variantes con varios valores, comillas dentro de `{...}`, `assert` tras `=>`), textos que mostraban `[object Object]` y un error repetido. Esta revisión corrige esos puntos. El ensayo no se repitió después de corregirlos. La muestra cubre un solo modelo y un intento por ejercicio.
- No se ejecutó en esta revisión `bash scripts/test-data.sh`: PostgreSQL no pudo arrancar en el entorno de pruebas. Tampoco se repitieron la exportación a MP4, las 14 salidas de Expo restantes ni las aplicaciones de escritorio.

## Validaciones anteriores con 1.5.0-dev.11

- `cargo fmt --check` y `cargo clippy --all-targets -- -D warnings` pasaron. Las 267 pruebas de `cargo test` pasaron dos veces seguidas con Node 24.1.0 y otras dos con Bun 1.3.11. Catorce son nuevas y cubren los programas con sentencias sueltas, los efectos del punto de entrada, los mensajes, `orkalio fix` y los ejemplos de `orkalio spec`, que se ejecutan tal como están escritos.
- Antes de esas cuatro pasadas, dos pruebas con servidor en vivo fallaron una vez cada una en Node. La respuesta procedía de otro programa del equipo que ocupaba el mismo número de puerto en `127.0.0.1`. En esta máquina, 11 de 12.000 servidores abiertos en todas las interfaces recibieron un puerto ocupado, y ninguno de 20.000 abiertos solo en `127.0.0.1`. Los arneses de prueba fijan ahora `ORKALIO_HOST=127.0.0.1`. El servidor generado sigue escuchando en todas las interfaces si no defines esa variable.
- `node scripts/check-examples.mjs` comprobó 26 proyectos y 46 pruebas con Node y con Bun. `node scripts/check-mcp.mjs` ejercitó las 23 herramientas y las 13 plantillas con 18 pruebas. Pasaron las seis soluciones de referencia, las siete pruebas del portal y 58 pruebas de integración con Node.
- Ocho salidas móviles de Expo (tareas, aurora, panel, reservas, chat, archivos, órbita y pulso) superaron `tsc --noEmit`. No se probó en un dispositivo ni en un simulador.
- En un ensayo independiente, Fable 5.2 recibió solo `orkalio spec` y ocho ejercicios. Los siete programas que escribió (FizzBuzz, lista de libros, validación con `Result`, figuras con `enum`, conteo de palabras, lote concurrente con canal y un servicio HTTP con pruebas) pasaron al primer intento sin edición. Reparar un archivo escrito al estilo de JavaScript necesitó tres rondas. Con el compilador de `1.5.0-dev.10`, cuatro de esos siete programas daban entre 38 y 99 errores porque usan sentencias sueltas. La muestra cubre un solo modelo y un intento por ejercicio, y los ejercicios se parecen a los ejemplos de la referencia.
- No se ejecutó en esta revisión `bash scripts/test-data.sh`: PostgreSQL no pudo arrancar en el entorno de pruebas. Tampoco se repitieron la exportación a MP4, las 14 salidas de Expo restantes ni las aplicaciones de escritorio. Esta revisión no cambia esos destinos, salvo el texto de `print` y de las aserciones, que comparten todos.

## Validaciones anteriores con 1.5.0-dev.10

- `cargo fmt --check` y `cargo clippy --all-targets -- -D warnings` pasaron. Las 253 pruebas de `cargo test` pasaron con Node 24.1.0 y se repitieron con Bun 1.3.11. La suite incluye 19 pruebas específicas de rutinas, canales y lambdas.
- Se reprodujeron los casos de la auditoría de `1.5.0-dev.8`. El compilador detectó los usos indirectos de funciones asíncronas, los argumentos de tareas incompatibles y los alias mutables de colecciones capturadas. Los casos deliberadamente incorrectos con `assert` y `unwrap()` fallaron como se esperaba. También se verificó que una lambda local puede tener el mismo nombre que una función asíncrona global.
- Pasaron 31 pruebas de integración con Node. Se comprobó el aislamiento de 24 peticiones simultáneas y se repitió la suite de grupos de tareas con Bun. Para distinguir el plazo propio de una petición de la cancelación de todo el grupo se usó un transporte simulado, sin contactar a servicios externos de IA.
- Pasaron 45 pruebas en 25 proyectos de ejemplo, 18 pruebas del flujo MCP con 23 herramientas y 13 plantillas, seis soluciones de referencia y las siete pruebas del portal. También se verificaron 26 ejemplos de la documentación, 27 pruebas de animación y la exportación a MP4 con y sin audio.
- Las 22 salidas móviles de Expo superaron `tsc --noEmit`. La aplicación de prueba mantuvo el código de las rutinas en el servidor, fuera de los clientes web y móvil. No se probó en un dispositivo ni en un simulador en esta revisión.
- Se probaron PostgreSQL y Redis temporales, incluidos los reintentos y los trabajos fallidos. La lectura privada tras reiniciar el servidor pasó en otras 36 ejecuciones aisladas. Sigue sin conocerse la causa del HTTP 400 observado una vez en `1.5.0-dev.9`.

## Validaciones anteriores con 1.5.0-dev.9

- `cargo fmt --check` y `cargo clippy --all-targets -- -D warnings` terminaron sin avisos. Las 249 pruebas de `cargo test` pasaron con Node 24.1.0 y se repitieron con Bun 1.3.11.
- El servidor generado atendió 24 peticiones simultáneas. Cada cliente recibió el mensaje de su propia rutina. Se comprobaron el cierre, la cancelación, la espera cuando se llena el canal y la liberación de esperas al vencer el plazo. También se verificó que un temporizador puede avanzar durante el intercambio de 4096 mensajes.
- Se comprobaron 25 proyectos con 45 pruebas, 23 herramientas MCP con 13 plantillas y 18 pruebas, y seis ejercicios con soluciones de referencia. El portal pasó siete pruebas y se verificaron 26 ejemplos de las guías.
- Se comprobó TypeScript en 22 salidas de Expo. En una aplicación con una vista y un servicio que usa `spawn`, el código de las rutinas se incluyó únicamente en el servidor. No se ejecutó esta revisión en un simulador ni en un dispositivo físico.
- En una ejecución de `tests/private_uploads.mjs`, la lectura del archivo del propietario tras reiniciar el servidor respondió HTTP 400. El fallo no volvió a aparecer en 36 ejecuciones aisladas ni al repetir la suite completa. La causa está pendiente de diagnóstico.
- En la ejecución final pasaron 30 pruebas de integración de Node, 27 de animación, la exportación de vídeo con y sin audio y el script de PostgreSQL y Redis en servicios locales temporales. Estas comprobaciones locales no certifican una instalación de producción.

## Validaciones anteriores con 1.5.0-dev.8

- `cargo fmt --check` y `cargo clippy --all-targets -- -D warnings` terminaron sin avisos. Las 243 pruebas de `cargo test` pasaron tanto con Node 24.1.0 como con Bun 1.3.11. El portal pasó siete pruebas y se verificaron 25 ejemplos de las guías.
- Una prueba de diez trabajos registró tres llamadas simultáneas con límite tres, diez entradas distintas y ninguna llamada pendiente al finalizar. También se comprobó que una escritura externa ya iniciada termina antes de entregar el resultado de `parallel.race`.
- Con Node y Bun, el ejemplo de inventario pasó seis solicitudes simultáneas. Las entradas inválidas devolvieron HTTP 400 y los demás lotes conservaron el orden. El contrato OpenAPI indica un arreglo de enteros.
- Se comprobaron 24 proyectos con 42 pruebas, 23 herramientas MCP con 13 plantillas y 17 pruebas, y seis ejercicios con soluciones de referencia.
- Pasaron 29 pruebas de integración de Node, 27 de animación, la exportación de vídeo y el script de PostgreSQL y Redis con servicios locales temporales.

## Validaciones anteriores con 1.5.0-dev.7

- Pasaron las 234 pruebas de Rust con Node y las mismas 234 con Bun, sin exclusiones. También pasaron `cargo fmt --check` y `cargo clippy --all-targets -- -D warnings`.
- La suite cubre los seis programas que pasaban `check --strict` y fallaban en ejecución. Verifica tanto el código de error como el fragmento de origen. También comprueba los límites numéricos válidos, el tipo de los parámetros genéricos y los efectos de funciones usadas a través de alias.
- Pasaron 28 pruebas adicionales en Node, incluidos el editor, el registro firmado, la preparación móvil, las peticiones concurrentes al módulo Edge y la aplicación web en jsdom. Se comprobó la recuperación al reconectar el flujo de eventos y que el cursor conserva su posición al escribir.
- El portal, escrito en Orkalio, pasó siete pruebas y se verificaron 25 ejemplos de las guías. `node scripts/check-examples.mjs` comprobó 22 proyectos y 36 pruebas con compilación estricta y minimizada.
- `node scripts/check-mcp.mjs` ejercitó las 23 herramientas, las doce plantillas y sus 16 pruebas. Pasaron los seis ejercicios del evaluador con las soluciones incluidas. En un ensayo independiente Fable 5.2 recibió la referencia `orkalio spec` de dev.6 y los enunciados. Sus seis primeras respuestas pasaron sin edición. La muestra cubre un solo modelo y un intento por ejercicio.
- Las 27 pruebas de animación de Node verifican el reloj, las respuestas tardías, los píxeles, las instrucciones para WebGL y la continuidad de los tres fondos y cuatro tipos de partículas. `node scripts/check-video.mjs` prueba el MP4, el avance del reloj, la pausa, la posición fija, las muestras de color, la repetición con una misma semilla y la protección contra sobrescritura. También comprueba el recorte del audio, el relleno con silencio y los fotogramas decodificados con y sin audio.
- Se comprobó TypeScript en 22 salidas de Expo, incluidos Norte, Eclipse, Ondas, Pulso y el portal. Metro generó los paquetes de Pulso y Órbita para iOS y Android. El kit para Mac comprueba la firma local de Orilla, Marea, Órbita, Norte, EclipseMarino y Pulso.
- `bash scripts/test-data.sh` pasó con PostgreSQL y Redis temporales, incluidas las pruebas de transacciones, conflictos de unicidad, validación de datos, concurrencia, reintentos y cola de fallos. Estas pruebas requieren los servicios y dependencias que usa el script.

## Validaciones anteriores con 1.5.0-dev.5

- Metro generó los paquetes de Eclipse y Pulso para iOS y Android. La revisión visual del HTML cubrió varios anchos. En Expo Go se comprobó Pulso en el simulador de iPhone 18 Pro con iOS 27 y en el emulador de Android 15. En ambos se probaron Aurora, Mar, Plasma, la nieve, la pausa y la reanudación. Falta medir el rendimiento en teléfonos físicos.
- Se decodificaron los 288 fotogramas de Eclipse, los 144 de Ondas y los 240 de cada uno de los ciclos de Pulso y Luna. Las nueve combinaciones de cielo y relieve repiten el fotograma inicial a los 20 segundos. Se verificó la decodificación de los 600 fotogramas del vídeo de referencia a 1920 × 1080 y 30 fps.

## Medición local de 1.5.0-dev.5

`orkalio bench examples/eclipse.oki --iterations 100 --json` registró 310 microsegundos de media para el análisis del código con el compilador optimizado. En `examples/norte/app.oki`, `examples/tareas.oki`, `examples/aurora.oki` y `apps/shop.ae`, las medias fueron 180, 483, 209 y 7107 microsegundos. Son medidas locales y varían con la carga del equipo.

En una ejecución local con Node y Canvas, el dibujo de 120 fotogramas de Norte a 960 × 540 tardó 15,68 ms de mediana y 16,92 ms en el percentil 95, tras diez cuadros de calentamiento. La preparación se midió aparte y tardó 117 ms. El ensayo de las fuentes `scripts/render-landscape.mjs` excluye la codificación de vídeo y la presentación en pantalla. Los tiempos dependen del hardware.

## Alcance y límites

La forma breve `page` cubre una lista raíz en un archivo. Para pantallas personalizadas y reglas de permisos específicas se conservan `view` y `service`. El ejemplo de reservas crea sesiones de visita y tiene un panel de administración opcional. En reservas los pagos son simulados. `examples/checkout` añade otro servicio con validación del pago de prueba en el servidor mediante un adaptador JavaScript. Sus pruebas HTTP simulan el proveedor. No se conectó una cuenta de Stripe. La revisión no incluye una auditoría externa de seguridad, ensayo de carga de producción ni publicación en tiendas.

- El destino experimental `native` solo genera ejecutables para un subconjunto de consola. Requiere `rustc` y el enlazador. Las aplicaciones web, servidor y móvil siguen usando sus destinos actuales.
- Los parámetros de tipo se aplican a modelos y funciones de nivel superior. `Number` admite enteros y flotantes. Los métodos y los módulos externos requieren tipos concretos. Los esquemas de aplicaciones genéricas recursivas que crezcan indefinidamente tienen límites de expansión.
- La concurrencia de `parallel`, `spawn` y `channel<T>` requiere consola o servidor y la cancelación es cooperativa. Un efecto completado no se revierte automáticamente.
- `--target postgres` requiere instalar `pg` y aplicar el esquema explícitamente. Las pruebas en línea del lenguaje usan el entorno local. El script `bash scripts/test-data.sh` prueba el servidor real con datos temporales. La entrega de trabajos permite repeticiones. La caché y los avisos de cambios de cada proceso son locales. Quedan pruebas de carga sostenida y recuperación ante fallos de infraestructura.
- `Canvas` ofrece un reloj de dibujo, trazados, partículas, fórmulas por píxel y primitivas 2D. `physics.bounce` calcula el movimiento en un eje contra un suelo con gravedad constante. `physics.hit` detecta contacto entre dos círculos. El programa decide la respuesta. El exportador MP4 ejecuta código de confianza con el estado inicial de un lienzo o paisaje. La opción `--audio` añade una pista local en AAC. Requiere Node, Canvas y FFmpeg con libx264. El vídeo usa CPU. La resolución de los efectos y el resultado pueden variar con WebGL. Falta medir el rendimiento en distintas GPU y teléfonos.
- `Landscape` es un generador de paisajes 16:9 con tres cielos y tres tipos de costa. El agua simula reflejos mediante ondas. El movimiento se reduce según las preferencias del sistema. La resolución del reproductor es adaptable y su límite es de 30 fps. En móvil emplea una WebView local. El destino `html` comparte las restricciones de página local del destino de escritorio.
- `Solid` ofrece cuatro geometrías y partículas orbitales. Las transiciones de entrada se aplican a grupos con clave. Órbita usa el giro de la propia geometría al cambiar de figura. En WebKit se observó que una entrada CSS con perspectiva podía quedarse en el primer fotograma en segundo plano. El destino de escritorio admite una página local de macOS.
- El registro firmado distribuye bibliotecas con dependencias del mismo registro y una clave pública de confianza. No hay un servicio público de registro ni gestión centralizada de identidades o revocaciones. Quedan pendientes la firma de distribución y la publicación en tiendas. La preparación local de Expo no produce un IPA o AAB. Falta validar Windows nativo y dispositivos físicos.
- Las soluciones de referencia del evaluador permiten verificar el entorno. Una estimación general de la tasa de aciertos requiere más modelos, proyectos e intentos. Genera los ejercicios con `node scripts/eval-agents.mjs --prompts` y revisa las respuestas antes de ejecutar `node scripts/eval-agents.mjs --reviewed carpeta`.
