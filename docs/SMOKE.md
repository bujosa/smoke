# Smoke · Primeros pasos

Un proyecto puede compartir modelos y lógica entre una API, una web y una app móvil. Los archivos usan la extensión **`.smoke`**. Empieza con la tienda incluida para probar una API, o salta a [Crea tu propia app](#crea-tu-propia-app) para trabajar en un proyecto nuevo.

## Hello, world!

Guarda esta línea en `hola.smoke`.

```smoke
print("Hello, world!")
```

Ejecuta `smoke run hola.smoke` en la misma carpeta. Verás `Hello, world!` y volverás a la terminal. Si quieres un proyecto con una prueba incluida, ejecuta

```sh
smoke new console hola --es
cd hola
smoke run
smoke verify
```

También puedes generar un ejecutable de consola con `smoke build hola.smoke --target native`. Requiere `rustc` y un enlazador local. Ejecuta `./dist/native/main` o `dist/native/main.exe` en Windows. Este destino experimental acepta funciones puras, `let` inmutable, `print` e interpolación con `String`, `Int` y `Bool`. Para las demás funciones de consola usa `smoke run`.

## Tu primer programa

Un archivo `.smoke` puede mezclar declaraciones y sentencias. Las sentencias sueltas se ejecutan en orden, de arriba abajo. Guarda esto en `compra.smoke` y ejecuta `smoke run compra.smoke`.

```smoke
model Producto { nombre: String precio: Float }

let envio_gratis = 10.0

fn total(productos: List<Producto>) -> Float {
  productos.map((p) => p.precio).sum()
}

fn resumen(suma: Float) -> String {
  if suma > envio_gratis { "Total {suma}, envío gratis" } else { "Total {suma}" }
}

let cesta = [Producto(nombre: "Té", precio: 4.5), Producto(nombre: "Taza", precio: 9.0)]
for producto in cesta {
  print("{producto.nombre}: {producto.precio}")
}
print(resumen(total(cesta)))

test "suma los precios" {
  assert total([Producto(nombre: "A", precio: 1.5), Producto(nombre: "B", precio: 2.5)]) == 4.0
}
```

Verás los dos productos y `Total 13.5, envío gratis`. Ejecuta `smoke test compra.smoke` para comprobar la prueba.

| Para | Escribe |
| --- | --- |
| Una variable | `let nombre = "Ana"`. Si va a cambiar, `let mut contador = 0` |
| Una función | `fn doble(n: Int) -> Int { n * 2 }`. Cada parámetro lleva su tipo y la última expresión es el resultado |
| Datos con campos | `model Producto { nombre: String }` y luego `Producto(nombre: "Té")` |
| Repetir | `for x in lista { }`, `for i in 0..3 { }` o `while condición { }` |
| Un valor que puede faltar | `some(valor)` o `none`, de tipo `Option<T>` |
| Una operación que puede fallar | `ok(valor)` o `err("motivo")`, de tipo `Result<T, String>` |
| Texto con valores | `"Hola {nombre}"`. Muestra cada valor como `print`. Para una comilla dentro de las llaves escribe `\"` |

Un `let` suelto con un valor fijo, como `envio_gratis`, es una constante. La ven todas las funciones, las pruebas y los archivos que importan el tuyo. Vale un número, un texto, una lista, un mapa, un modelo o una cuenta con otras constantes, y no importa en qué orden las escribas. Un valor que cambia (`let mut`) o que se calcula al ejecutar, como `let ahora = time.now()`, se queda con las sentencias sueltas. Para usarlo en una función, pásalo como argumento. Lo mismo ocurre si el nombre coincide con uno integrado, como `email`, `max` o `time`. Cámbialo, por ejemplo a `email_cliente`, para que lo vean las funciones.

Si prefieres una función de entrada, escribe `fn main() { ... }` en lugar de sentencias sueltas. Solo el archivo que ejecutas puede tener sentencias sueltas. Los archivos importados contienen declaraciones y constantes.

Cuando algo falle, `smoke check compra.smoke` explica el error y propone el cambio. `smoke fix compra.smoke` aplica las correcciones seguras, como cambiar `const` por `let`, `var` por `let mut`, `===` por `==` o `i++` por `i += 1`.

### Cuando una operación puede fallar

Una función que puede fallar devuelve `Result`. El compilador no deja pasar un `Result` sin usar, porque un fallo quedaría oculto (`E0123`).

```smoke
fn precio(texto: String) -> Result<Float, String> {
  if texto.is_empty() { return err("falta el precio") }
  ok(4.5)
}

let base = precio("4.5")?
print(base)

match precio("") {
  Ok(valor) => print(valor)
  Err(motivo) => print("No se pudo leer: {motivo}")
}

let _ = precio("9")
```

| Quieres | Escribe |
| --- | --- |
| Seguir solo si salió bien | `let base = precio("4.5")?` |
| Decidir qué hacer en cada caso | `match precio("") { Ok(v) => ..., Err(motivo) => ... }` |
| Descartar el resultado a propósito | `let _ = precio("9")` |
| Que una prueba falle en ese paso | `precio("4.5").unwrap()` |

En el programa principal, `?` detiene el programa en el primer fallo. Escribe una sola línea, como `error: falta el precio`, y termina con código 1. Dentro de una función, `?` devuelve el fallo a quien la llamó, así que esa función también declara `Result`. Un `unwrap()` sobre `none` o un `assert` que no se cumple terminan igual, con una línea clara. Define `SMOKE_DEBUG=1` si necesitas la traza de JavaScript.

## Tu primer endpoint HTTP

Un endpoint es una combinación de método y ruta. Al abrir `/hello` en el navegador, este envía una petición `GET`. El servidor ejecuta una función y devuelve el saludo como texto JSON. Solo necesitas el compilador y Node.js o Bun.

### La forma rápida

Con `smoke` en el PATH y desde una carpeta de trabajo, ejecuta

```sh
smoke new endpoint saludo --es
cd saludo
smoke test
smoke dev
```

El primer comando crea `saludo`. Entra en esa carpeta y verás el código en `app.smoke` y la configuración en `smoke.json`. La prueba llama a la función y el último comando inicia el servidor. Abre [el saludo](http://localhost:3000/hello) o ejecuta `curl -i http://localhost:3000/hello` en otra terminal. Recibirás `200 OK` y `"Hello, world!"`.

Con la plantilla lista, puedes ir directamente al paso 3 y editar `app.smoke`. Para construirlo a mano en una carpeta vacía, sigue los pasos desde el principio.

### 1. Crea el archivo

En una carpeta vacía, guarda este código en `hello.smoke`. También puedes usar la copia incluida en `examples/hello.smoke` desde la raíz del kit.

```smoke
service Saludos {
  @get "/hello"
  fn saludar() -> String {
    "Hello, world!"
  }
}

test "devuelve el saludo" {
  assert Saludos.saludar() == "Hello, world!"
}
```

| Parte | Qué hace |
|---|---|
| `service Saludos` | Agrupa las funciones del servidor. El nombre del servicio no se añade a la URL. |
| `@get "/hello"` | Conecta las peticiones GET a esa ruta con la función que aparece justo debajo. |
| `fn saludar()` | Declara la función. Los paréntesis vacíos indican que no necesita argumentos. |
| `-> String` | Indica que el resultado es texto. Smoke lo convierte a JSON al responder por HTTP. |
| `"Hello, world!"` | Es el resultado de la función. La última expresión se devuelve automáticamente. |
| `test` y `assert` | Llaman a la función y comprueban el saludo. El bloque de prueba es opcional y no crea una ruta adicional. |

### 2. Comprueba el código e inicia el servidor

Ejecuta estos comandos en la carpeta de `hello.smoke`. El primero comprueba la función. El segundo mantiene el servidor activo y recarga tus cambios al guardar.

```sh
smoke test hello.smoke
smoke dev hello.smoke
```

### 3. Llama al endpoint

Abre [http://localhost:3000/hello](http://localhost:3000/hello) o usa una segunda terminal. `curl` hace un GET por defecto. La opción `-i` incluye las cabeceras de la respuesta.

```sh
curl -i http://localhost:3000/hello
```

Entre las cabeceras verás el estado y el tipo de contenido. Después de una línea en blanco aparece el cuerpo.

```http
HTTP/1.1 200 OK
Content-Type: application/json; charset=utf-8

"Hello, world!"
```

`200 OK` confirma que la petición funcionó. Las comillas forman parte de la representación JSON de una cadena. Puedes inspeccionar la ruta en [la documentación automática](http://localhost:3000/_smoke/docs). Para guardar el contrato ejecuta `smoke openapi hello.smoke --out openapi.json`.

### 4. Personaliza el saludo

Reemplaza el contenido de `hello.smoke` (o `app.smoke` si usaste la plantilla) por este ejemplo. El nombre después de `:` en la ruta coincide con el argumento de la función.

```smoke
service Saludos {
  @get "/hello/:nombre"
  fn saludar(nombre: String) -> String {
    "Hola, {nombre}!"
  }
}

test "saludo con nombre" {
  assert Saludos.saludar("David") == "Hola, David!"
}
```

Guarda el archivo y abre [http://localhost:3000/hello/David](http://localhost:3000/hello/David). Verás `"Hola, David!"`. Ahora debes incluir el nombre en la URL.

- Si ves `404`, revisa que el archivo abierto y la ruta coincidan con la variante que estás probando.
- Si el puerto está ocupado, ejecuta `smoke dev hello.smoke --port 4000` y cambia el puerto de la URL a `4000`.
- Para apagar el servidor pulsa **Ctrl+C** en la primera terminal. Las dos rutas de ejemplo son públicas. Úsalas en local.

### 5. Prueba el endpoint completo

Desde la raíz del kit ejecuta `node scripts/check-hello.mjs 250 8 node`. El script compila el ejemplo incluido, abre un puerto temporal local y revisa la respuesta, el contrato OpenAPI, los orígenes y el rechazo de `POST` con estado 405. Después del calentamiento mide 250 consultas con hasta ocho simultáneas y detiene el servidor. Cambia `node` por `bun` al final para probar ese entorno.

Para limitar un servidor Node o Bun a tu equipo, usa `SMOKE_HOST=127.0.0.1 smoke dev hello.smoke`. `SMOKE_ORIGINS` admite orígenes HTTP o HTTPS separados por comas, por ejemplo `https://app.example,https://admin.example`. Si la configuras, el servidor rechaza orígenes ajenos en HTTP y WebSocket. Una petición sin cabecera `Origin` puede entrar. Protege datos privados con permisos como `auth.user`.

El [ejemplo de Checkout](../examples/checkout/README.md) añade un visitante, una sesión de pago de prueba y una confirmación. Las pruebas funcionan sin enviar pagos ni registrar una cuenta.

## Una lista compartida en un archivo

```sh
smoke new simple tareas --es
cd tareas
smoke verify
smoke dev
```

Abre [Mis tareas](http://localhost:3000), escribe una tarea y pulsa **Enter** o **+**. Márcala y recarga la página. La lista se conserva en SQLite. En el proyecto solo necesitas editar `app.smoke`.

```smoke
model Task {
  title: String
  done: Bool = false
}

api Task {
  crud
}

page Home {
  title "Mis tareas"

  input "Nueva tarea" -> Task.create

  for task in Task.all {
    checkbox task.done
    text task.title
  }
}
```

`api` añade el identificador y las operaciones de lectura y escritura. `page` conecta el formulario, la lista y la barra de progreso al modelo. Los cambios llegan a la web mediante eventos del servidor. En móvil se consulta la lista cada cuatro segundos.

La API de esta plantilla es pública. Cualquier cliente con acceso al servidor puede consultar y modificar la lista. Para separar los datos por usuario, usa un `service` con permisos como en el ejemplo de reservas.

### Otros ejemplos

En la raíz del kit ejecuta `smoke dev examples/reservas.smoke`. Prueba un turno como visitante y pulsa **Simular pago**. Se guarda una confirmación ficticia. La interfaz no pide tarjetas ni mueve dinero. La visita queda vinculada a esa sesión. Si cierras sesión, no podrás recuperar esos turnos como otro visitante. Para probar el panel administrativo configura `SMOKE_DEMO_ADMIN` en el entorno local del servidor. Sin esa variable, el acceso al panel permanece desactivado.

| Ejemplo | Comando | Qué probar |
| --- | --- | --- |
| Sala pública | `smoke dev examples/chat.smoke` | Escribe un mensaje y abre la misma dirección en otra ventana. |
| Gastos ficticios | `smoke dev examples/panel.smoke` | Mantén pulsado **Añadir gasto** para ver el detalle. En web usa **Mayús+Enter**. Al recargar se restablecen los importes. |
| Tienda | `smoke dev apps/shop.ae` | Explora el catálogo y añade productos al carrito de demostración. |

Detén cada servidor antes de abrir otro en el mismo puerto.

## Del saludo a una aplicación

Desde la carpeta descomprimida, en Windows x64 abre PowerShell y ejecuta `.\bin\smoke.exe run .\examples\hola.smoke`. Para los siguientes ejemplos usa Node.js o Bun. Los comandos de terminal de esta guía usan una shell de macOS o Linux con `bin` en el PATH.

| Quiero probar | Comando |
| --- | --- |
| Escribir un programa con sentencias sueltas, un lote y un canal | `smoke run examples/guion.smoke` |
| Guardar valores de distinto tipo en cajas | `smoke run examples/cajas.smoke` |
| [Pasar un mensaje entre dos rutinas](#envía-un-mensaje-entre-rutinas) | `smoke run examples/canales.smoke` |
| [Consultar pedidos por lotes](#lambda-y-rutinas-concurrentes) | `smoke run examples/rutinas.smoke` |
| Esperar tareas en paralelo y cancelar la más lenta | `smoke test examples/paralelo.smoke` |
| Animar el cielo y el oleaje | `smoke build examples/norte/app.smoke --target html --minify` |
| Combinar un cielo programable, islas y reflejos | `smoke build examples/eclipse.smoke --target html` |
| Dibujar un salto con gravedad y nieve | `smoke build examples/pulso.smoke --target html` |
| Animar una fórmula de color por píxel | `smoke build examples/ondas.smoke --target html` |
| Girar una figura con el dedo o el ratón | `smoke build examples/orbita.smoke --target web` |
| Crear un servidor PostgreSQL para una cola | `smoke new worker articulos --es` y luego `smoke build articulos/app.smoke --target postgres` |

## Lambda y rutinas concurrentes

Crea un proyecto de consola con una prueba incluida. Necesitas Node o Bun.

```sh
smoke new routines demo --es
cd demo
smoke verify --minify
smoke run
```

El programa imprime `20`, la suma de duplicar 1, 2, 3 y 4. Una lambda es una función escrita donde la necesitas. Guárdala en `let` para llamarla varias veces o pásala a `parallel.map`. Puedes probar este ejemplo completo en otro archivo.

```smoke
let factor = 2
let tarea = (n) => {
  time.wait(5)
  n * factor
}

print(tarea(21))
match parallel.map([3, 1, 3], tarea) {
  ok(valores) => print(valores.sum())
  err(motivo) => print(motivo)
}
```

La llamada directa imprime `42`. La segunda salida es `14` porque el lote conserva las tres posiciones, incluido el 3 repetido. `time.wait(5)` simula una consulta. Smoke deduce dónde esperar la respuesta.

`parallel.map(lista, tarea)` ejecuta hasta 8 tareas a la vez y da 30 segundos al lote completo. Para elegir ambos límites escribe `parallel.map([3, 1, 3], 2, 1000, tarea)`, con dos tareas activas y 1000 milisegundos para la lista entera. Una tarea devuelve su valor directamente. Si puede fallar, devuelve `ok(valor)` o `err("motivo")`. Fuera del punto de entrada, una función que use `parallel`, `spawn` o canales declara `uses [server.tasks]` junto con los efectos de sus tareas.

Para ver cómo se trata un fallo, ejecuta `smoke test examples/rutinas.smoke` desde la raíz del kit. Con `parallel.map` un error detiene el reparto de tareas. Con `parallel.settle` obtienes un `Result` por elemento. Para consultar dos fuentes, `parallel.race` acepta la primera respuesta aunque falle y `parallel.any` espera el primer éxito. Consulta los [tipos y reglas de cancelación](LANGUAGE_SPEC.md#tareas-con-un-plazo-compartido).

Si quieres reutilizar una función asíncrona como `consultar` en `examples/rutinas.smoke`, escribe `let buscar = consultar` y luego `buscar(1)`. Smoke espera su respuesta. Para procesar varios pedidos a la vez usa `parallel.map(ids, buscar)`. Guarda los identificadores en la lista y pasa la función por separado.

Dentro de una tarea, `?` permite devolver un error esperado y dejar que `parallel.any` siga buscando un éxito. Esto incluye los argumentos de las llamadas. Un `assert` fallido o un `unwrap()` sin valor hace fallar la prueba incluso cuando otra tarea gana.

### Envía un mensaje entre rutinas

Usa `spawn` para iniciar una rutina y `channel<T>` para intercambiar mensajes tipados. Guarda el siguiente programa en `saludo.smoke` y ejecuta `smoke run saludo.smoke` con Node o Bun.

```smoke
let mensajes = channel<String>()
let emisor = spawn {
  mensajes.send("Hola desde otra rutina")
}
match mensajes.receive() {
  ok(texto) => print(texto)
  err(motivo) => print(motivo)
}
emisor.join()
```

Verás `Hola desde otra rutina`. Con `channel<String>()`, el emisor espera a que alguien reciba su mensaje. Si escribes `channel<String>(2)`, se guardan hasta dos mensajes. El tercero espera a que se libere espacio. Cada envío y cada recepción espera 30 segundos como máximo. Para cambiarlo añade los milisegundos, como en `mensajes.receive(1000)`.

- `emisor.join()` espera el resultado. Usa `emisor.cancel()` para solicitar la cancelación. Al salir del bloque se cancelan las rutinas que sigan activas y se espera su finalización, también si se sale con `return` o `?`.
- `mensajes.close()` cierra el canal. Aún se pueden recibir los mensajes guardados.
- `parallel.select([avisos, correo])` recibe un único mensaje. Acepta un plazo en milisegundos como segundo argumento. Cuando ambos canales ya tienen datos, gana el primero de la lista. El mensaje del otro canal sigue disponible.

Prueba `smoke test examples/canales.smoke` desde el kit. La plantilla `routines` también incluye una prueba de envío. Consulta los [límites y casos de error](LANGUAGE_SPEC.md#rutinas-y-canales).

### Procesa una lista desde una API

Desde la raíz del kit, ejecuta `smoke dev examples/lotes.smoke`. En otra terminal envía un arreglo de identificadores como cuerpo JSON.

```sh
curl -s http://localhost:3000/api/lotes -H 'Content-Type: application/json' -d '[3,1,3]'
```

Recibirás `["Producto 3","Producto 1","Producto 3"]`. El ejemplo limita cada petición a 100 productos y cuatro consultas activas. Prueba `[1,0]` para ver un error HTTP 400. Cada petición tiene su propio grupo. Ajusta también los límites del servicio si necesitas controlar el total de conexiones.

Estas rutinas son útiles cuando se espera a una API o a un temporizador. Comparten el hilo de ejecución de JavaScript. Para continuar un trabajo después de responder al cliente, usa la [cola de trabajos](#procesa-tareas-en-segundo-plano).

## Prueba el paquete local

Descomprime el ZIP y abre la carpeta que contiene `bin` y `ejemplos` en la terminal. Para ejecutar las pruebas y el servidor usa [Bun con SQLite](https://bun.sh/docs/runtime/sqlite) o [Node.js con SQLite](https://nodejs.org/api/sqlite.html). En la rama 22 de Node usa 22.13 o posterior para disponer de SQLite sin activar una opción experimental. Estos comandos usan el binario del paquete durante la sesión actual.

```sh
export PATH="$PWD/bin:$PATH"
smoke doctor
smoke run examples/hola.smoke
cd ejemplos/tienda
smoke verify --minify
smoke dev
```

La tienda incluye cuatro pruebas y las rutas de artículos y productos. Abre [la referencia de la API](http://localhost:3000/_smoke/docs). Usa otra terminal para añadir un producto y consultar la lista.

```sh
curl -X POST http://localhost:3000/api/products -H 'Content-Type: application/json' -d '{"name":"Café"}'
curl http://localhost:3000/api/products
```

Pulsa **Ctrl+C** en la primera terminal para detener el servidor. Las rutas de ejemplo son públicas. Añade permisos antes de exponerlas a terceros.

Si estás en el repositorio del compilador, usa `cargo build --release --bins` y `export PATH="$PWD/target/release:$PATH"` en lugar del paso del ZIP. Genera el paquete con `bash scripts/pack-smoke.sh`.

## Comprueba los ejemplos

Desde la raíz del kit, `node scripts/check-examples.mjs` verifica los 25 proyectos de referencia en directorios temporales. Usa Node para ejecutar el script. Para probar con Bun como entorno del lenguaje, ejecuta `AETHER_TEST_RUNTIME=bun node scripts/check-examples.mjs`. Los campos `projects` y `tests_passed` resumen el resultado. Consulta el [estado de la versión](ESTADO.md) antes de actualizar una aplicación existente.

## Consulta el portal

Si el paquete incluye `portal`, abre `portal/leer.html` directamente para leer, buscar y copiar los ejemplos sin conexión. Para usar el playground, vuelve a la raíz del ZIP en la terminal en la que configuraste el PATH y ejecuta

```sh
cd portal
smoke dev --port 3125
```

En [localhost:3125](http://localhost:3125) abre **Prueba el compilador**, elige **Check** y pulsa **Ejecutar**. El servidor invoca el compilador local. Usa código de confianza y mantén este servidor en tu equipo. Pulsa **Ctrl+C** al terminar.

## Crea tu propia app

Desde una carpeta de trabajo, elige **una** de estas opciones. Añade `--dry-run` para ver los archivos antes de crearlos. Usa `smoke new --list --es` para consultar la lista desde la terminal.

| Proyecto | Comando | Primer archivo para editar |
|---|---|---|
| Programa de consola | `smoke new console hola --es` | `app.smoke` |
| Funciones y tareas concurrentes | `smoke new routines demo --es` | `app.smoke` |
| Tareas compartidas en un archivo | `smoke new simple tareas --es` | `app.smoke` |
| Notas con API, web y móvil | `smoke new notas --es` | `src/views.smoke` |
| API con SQLite y OpenAPI | `smoke new api tienda --es` | `src/services.smoke` |
| Web con almacenamiento local | `smoke new web portada --es` | `app.smoke` |
| Contador móvil con Expo | `smoke new mobile movil --es` | `app.smoke` |
| Servicio HTTP para Edge | `smoke new edge saludo --es` | `app.smoke` |
| Cola de SQLite con reintentos | `smoke new worker articulos --es` | `app.smoke` |
| Web de un archivo | `smoke new minimal saludo --es` | `app.smoke` |
| Biblioteca | `smoke new package utilidades --es` | `src/lib.smoke` |

Entra en la carpeta creada y ejecuta `smoke verify`. Primero revisa el código. Si pasa, ejecuta las pruebas y, si pasan, compila para el destino de `smoke.json`. Las bibliotecas omiten la compilación por defecto y se empaquetan con `smoke pkg pack`. Para móvil, entra en `dist/mobile` tras compilar y ejecuta `npm install`, `npm run typecheck` y `npm start` para abrir [Expo](https://docs.expo.dev/get-started/start-developing/). Compilar genera el proyecto móvil. Instalarlo y probarlo en un dispositivo son pasos posteriores.

## Temas compartidos

Para compartir el diseño entre web, macOS, iOS y Android, declara un `theme` en tu archivo `.smoke`. Puedes empezar con un solo color. Smoke completa los valores que omitas.

Guarda este ejemplo en `app.smoke` y ejecuta `smoke dev` en esa carpeta.

```smoke
theme Alba {
  primary: "#124951"
  background: "#FFF5E4"
  font: "serif"
  spacing: 18
  radius: 18
  motion: "rise"
  duration: 520
}

view Home() uses [ui] {
  render {
    Page(title: "Orilla", theme: "Alba") {
      Motion() { Heading("Mar abierto") }
      Card() { Text("El sol asoma detrás de la isla.") }
      Button(label: "Saludar", on_click: () => { ui.toast("¡Hola!") })
    }
  }
}

route "/" -> Home
```

Cambia `primary` para personalizar el botón. Prueba `font: "mono"` o `motion: "spring"`. El efecto de entrada del tema se aplica a los elementos que envuelvas en `Motion`. Para cambiar la duración de un elemento concreto, escribe `Motion(duration: 900)` y conservará el efecto del tema.

En la lista de tareas del primer ejemplo, añade el bloque `theme Alba` y cambia `page Home {` por `page Home(theme: "Alba") {`. También puedes guardar el tema en `diseno.smoke` e incluirlo con `import "./diseno.smoke"`.

### Cambia el tema mientras usas la app

Desde la raíz del kit o del repositorio, ejecuta `smoke dev examples/aurora.smoke`. En [Orilla](../examples/aurora.smoke) pulsa **Pausar el velero** y luego **Ver la aurora**. El paisaje, los colores y el título cambian. El barco sigue en pausa hasta que pulses **Reanudar el velero**.

El ejemplo guarda dos valores independientes, `noche` y `pausa`. Con `Page(theme: if noche { "Aurora" } else { "Alba" })` elige el tema y con `Motion(effect: "float", duration: 3800, paused: pausa)` controla el barco. Para compilar la misma pantalla para Expo, ejecuta `smoke build examples/aurora.smoke --target mobile`.

Las plantillas `smoke new web` y `smoke new mobile` incluyen temas editables. En VS Code y Cursor escribe `theme` y elige el fragmento de la extensión Smoke. Si trabajas con un agente, `smoke context --json` enumera los temas del proyecto. Consulta los [campos y valores admitidos](LANGUAGE_SPEC.md#temas-compartidos).

## Diseña con CSS

La versión de desarrollo 1.5 incluye CSS en la plantilla web. Crea una página con estos comandos.

```sh
smoke new web portada --es
cd portada
smoke dev
```

Abre [la página local](http://localhost:3000). En `styles.css` cambia el color de `.checklist .headline` y guarda el archivo. El servidor recompila la interfaz y recarga la página. Con `smoke build` se incluyen los estilos en `dist/web/styles.css`. Edita siempre la hoja original.

Para empezar con una carpeta vacía, guarda este ejemplo en `app.smoke`.

```smoke
import "./styles.css"

view Home() uses [ui] {
  render {
    Page(title: "Luna", theme: "focus") {
      Heading("Club de lectura", class: "titulo")
    }
  }
}

route "/" -> Home
```

Crea `styles.css` en la misma carpeta y ejecuta `smoke dev`.

```css
.titulo {
  color: #55368a;
  font-family: Georgia, serif;
  font-size: clamp(2rem, 6vw, 4rem);
}
```

En una lista de tareas también puedes usar `page Home(class: "tareas")` y escribir `.tareas h1` para el título. Para un diseño compartido con iOS y Android, conserva las propiedades de los componentes, como `theme`, `gap` y `radius`. El CSS se aplica en la web y en las ventanas de macOS generadas con `--target desktop`.

Para ver un ejemplo interactivo ejecuta `smoke dev examples/luna/app.smoke` desde la raíz del kit. La portada de [Luna](../examples/luna/app.smoke) está dibujada con degradados en [tema.css](../examples/luna/tema.css). Al marcar el libro como favorito, el botón gana la clase `marcado`. El estado de esta demo se reinicia al recargar.

## Comprueba, prueba y compila en un paso

Ejecuta `smoke check` para revisar el código sin correr las pruebas. Para comprobarlo, probarlo y compilarlo en un solo paso, usa `smoke verify --minify`.

Todas las comprobaciones están siempre activas. Por ejemplo, `fn paginas() -> Int { 7 / 2 }` falla con `E0111`, porque la división produce un decimal. Si necesitas el número de páginas para siete elementos a dos por página, usa `fn paginas() -> Int { ceil(7 / 2) }`. Si necesitas el cociente, declara `Float`. La opción `--strict` de versiones anteriores se sigue aceptando y no cambia nada.

En MCP, usa `smoke_check`, `smoke_test`, `smoke_build` y `smoke_verify`. Con un proyecto existente, llama a `smoke_verify` con `{"dir":"notas","minify":true}`.

En una prueba puedes usar `print(...)` o llamar a un servicio que use `log.info(...)`. El comando `smoke test --json` y la herramienta `smoke_test` conservan la salida en el campo opcional `logs` de cada caso. Una verificación correcta devuelve `tests_passed` y `artifacts`. Si falla una prueba, `verify` se detiene antes de compilar. Para diagnosticarlo, revisa `results` y el código de salida: cada caso con `ok: false` indica en `file`, `line` y `column` dónde está el fallo.

## Cambia la pantalla de notas

Si elegiste `smoke new notas --es`, entra en `notas` y ejecuta `smoke dev`. Abre [la web](http://localhost:3000) y guarda una nota. En `src/views.smoke` cambia `Heading("notas")` por `Heading("Mis notas")`. Al guardar, comprueba el título en la web.

El archivo `app.smoke` reúne las rutas y las importaciones. Sigue `import "./src/models"` para ver los campos de `Note` y `import "./src/services"` para encontrar las operaciones que guardan y consultan las notas. Edita los archivos `.smoke`. Al compilar de nuevo se regenera `dist/`.

## Prueba las notas en el móvil

Usa la misma carpeta `notas` de la sección anterior. Deja `smoke dev` en marcha. Abre otra terminal en `notas` y asegúrate de que `smoke` esté en su `PATH`.

```sh
smoke build
cd dist/mobile
npm install
npm run typecheck
npm start
```

Usa Expo Go compatible con SDK 52. En la terminal de Expo, pulsa `i` para el simulador de iOS o `a` para el emulador de Android. La plantilla `mobile` incluye un contador sin servidor. El proyecto de notas `fullstack` necesita la API.

| Dónde pruebas | Dirección de la API en desarrollo |
|---|---|
| Simulador de iOS | `http://localhost:3000` |
| Emulador de Android | `http://10.0.2.2:3000`, [alias del equipo anfitrión](https://developer.android.com/studio/run/emulator-networking-address) |
| Teléfono físico u otro puerto | Define `EXPO_PUBLIC_SMOKE_API_URL` con la URL que el dispositivo pueda alcanzar. |

Por ejemplo, si usaste `smoke dev --port 4000` y pruebas en el emulador de Android, inicia Expo con `EXPO_PUBLIC_SMOKE_API_URL=http://10.0.2.2:4000 npm start`. Esta variable tiene prioridad sobre `EXPO_PUBLIC_AETHER_API_URL`. Usa una URL sin credenciales porque [Expo incorpora las variables públicas al código de la app](https://docs.expo.dev/guides/environment-variables/).

1. Pulsa **Guardar nota** sin título. Debe aparecer un aviso y la lista no debe cambiar.
2. Empieza a escribir en el móvil. Guarda otra nota desde la web. La lista usa `on_live [Note]` y debe actualizarse sin borrar lo escrito. En móvil, si no hay `EventSource`, se consulta la API cada cuatro segundos.
3. Detén solo `smoke dev`. Mantén abierta la pantalla para conservar el borrador en memoria. Reinicia el servidor en la misma carpeta y comprueba la lista antes de volver a guardar. No se reenvían escrituras automáticamente.

## Crea una app local para macOS

Desde la raíz del kit, con las herramientas de desarrollo de Apple instaladas, ejecuta

```sh
smoke build examples/marea.smoke --target desktop --minify
bash dist/desktop/build.sh
open dist/desktop/Marea.app
```

El primer comando genera los archivos de la app. El segundo compila una ventana de AppKit con WebKit y firma la aplicación para uso local. Usa las flechas para cambiar la luz tras elegir una pestaña. Esta primera versión admite una página con `uses [ui]`, sin servicios, módulos externos ni rutas adicionales. La distribución en la tienda requiere preparación independiente.

## Anima una escena

Prueba **Marea** desde la carpeta del kit o del compilador. El ejemplo dibuja una orca en movimiento con trazados vectoriales. Puedes cambiar la luz entre Alba, Ocaso y Noche, pausar y continuar. Todo el dibujo se encuentra en `examples/marea.smoke`.

```sh
mkdir marea
cp examples/marea.smoke marea/app.smoke
cd marea
smoke verify --minify
smoke dev
```

Abre [la demo](http://localhost:3000). Para verla en el simulador, abre otra terminal en `marea/dist/mobile` y ejecuta `npm install`, `npm run typecheck` y `npm start` con Expo Go para SDK 52. La escena funciona sin una API de datos.

Para empezar con algo pequeño, coloca este bloque en el `render` de una vista.

```smoke
Motion(effect: "float", duration: 3200, amount: 8) {
  Heading("Flotando")
}
```

Prueba `rise` para una entrada o `breathe` para una pulsación suave. El sistema respeta la preferencia de reducir movimiento. Consulta [los doce efectos y sus parámetros](LANGUAGE_SPEC.md#animaciones-y-dibujo) o usa `smoke help ui Motion --es`.

### Luz del norte

Abre `Norte.html` en la raíz del kit. Alterna entre Aurora, Noche y Alba. Pulsa **Calmar mar** y observa el reflejo de las cabañas. **Pausar** detiene el oleaje y el cielo en el mismo instante.

Para empezar con tu propia escena, guarda este código en `mar.smoke`.

```smoke
view Norte() {
  render {
    Landscape(sky: "aurora", terrain: "fjord", wind: 42, alt: "Aurora sobre el mar")
  }
}

route "/" -> Norte
```

Ejecuta `smoke build mar.smoke --target html --minify` y abre `dist/html/index.html`. Puedes compartir ese archivo sin instalar un servidor. El destino `html` integra el código y el CSS de una pantalla local. Solo admite el efecto `ui`, sin servicios, almacenamiento, módulos externos ni otras rutas. Si tu diseño incluye imágenes o fuentes, usa datos incrustados. Para recursos externos o API elige `--target web`.

Cambia `terrain` a `"open"` para ver el horizonte o a `"islands"` para ver islas. Para componer una portada, prueba `sky: "dawn", time: 8000`. Al quitar `time` vuelve la animación. Usa `smoke help ui Landscape --es` para consultar las opciones.

El [ejemplo completo](../examples/norte/app.smoke) enlaza las propiedades del paisaje al estado de la vista. La [hoja CSS](../examples/norte/norte.css) organiza los controles en web y macOS. En Expo se usa la disposición nativa y el paisaje se dibuja en una WebView local. Puedes generar esos proyectos con `smoke build examples/norte/app.smoke --target mobile` o `--target desktop`. El kit local para Mac también incluye `Norte.app`.

### Dibuja cada fotograma

```sh
smoke new animation luna --es
cd luna
smoke verify
```

Abre `dist/html/index.html`. Para ver cambios mientras editas, ejecuta `smoke dev`. Puedes hacer una compilación independiente con `smoke build`. La plantilla tiene una prueba de la trayectoria y controles de pausa. La prueba se ejecuta con Node o Bun.

En el cuerpo de `Canvas`, `seconds` da los segundos transcurridos, `progress` indica la fracción completada del ciclo y `frame_ms` el instante en milisegundos enteros. Para probar una sola posición, añade `time: 1500`. Quita `time` para volver a reproducir.

En [Ondas de tinta](../examples/ondas.smoke) puedes escribir tu propia fórmula de color. Prueba `Shader(field: u, color: "#100F42", accent: "#66EFCD")` para ver una transición de izquierda a derecha. Sustituye `u` por `v` para cambiar de eje o por `0.5 + 0.5 * math.sin(6 * u + 2 * math.pi() * progress)` para animarla. El motor compila la fórmula para WebGL 2 y dispone de un cálculo por CPU para exportar y para equipos sin aceleración.

En [Pulso polar](../examples/pulso.smoke) la expresión `physics.bounce(384, -640, 640, 384, 1, t)` calcula el salto completo. Reduce el quinto argumento a `0.65` para perder altura en cada rebote. Ajusta entonces las pruebas de contacto y de cierre del ciclo. La detección de contacto con `physics.hit` enciende la plataforma. La trayectoria y la respuesta al contacto las define el programa.

En el cielo de Pulso prueba `Shader(kind: "aurora")`, `Shader(kind: "ocean")` o `Shader(kind: "plasma")`. Para cambiar la nieve por lluvia, usa `Particles(kind: "rain", count: 180, wind: 25, seed: 42)`. Con la misma semilla y el mismo instante, el efecto repite las posiciones. `speed: 0` detiene esa capa sin pausar el resto del lienzo.

### Exporta un MP4

Instala Node y FFmpeg con libx264. Ejecuta estos comandos en la carpeta del proyecto.

```sh
npm install --prefix target/render --no-save @napi-rs/canvas@0.1.100
smoke video --out luna.mp4
```

Elige otro nombre si el archivo existe. El comando ejecuta código local, así que úsalo con programas de confianza. La salida contiene un ciclo con los valores iniciales y sin botones. Por defecto es silenciosa. Para incluir una pista local usa `smoke video --out musica.mp4 --audio pista.mp3`. FFmpeg usa su primera pista de audio, la recorta o completa con silencio según dure el dibujo y la codifica en AAC a 192 kb/s. Si el nombre empieza con guion usa `./-pista.mp3`. Se admite un solo `Canvas` o `Landscape` en la vista raíz, directamente o dentro de contenedores estáticos. Los efectos de red, las importaciones externas de JavaScript y los eventos de montaje quedan fuera de esta exportación. Usa `--target html` para conservar la interacción.

### Órbita y movimiento 3D

Si tu kit incluye `Orbita.app`, ábrela en el Mac. Para compilarla desde el código fuente usa los pasos de Marea con `examples/orbita.smoke` y abre `dist/desktop/Orbita.app`. Selecciona Cristal, Cubo, Diamante o Anillo, arrastra la figura y suéltala. Pausa el giro para examinar una cara. En la web también puedes enfocar la figura con Tab y usar las flechas. El ejemplo completo está en `examples/orbita.smoke`. En el `render` de una vista basta con esta línea.

```smoke
Solid(kind: "torus", particles: 90, speed: 18, alt: "Anillo en rotación")
```

Para probarlo desde el código fuente ejecuta `smoke build examples/orbita.smoke --target mobile`. En `dist/mobile` instala las dependencias con `npm install` y ejecuta `npm run typecheck` y `npm start`.

### Prepara una copia para las tiendas

Desde la raíz del kit, con la compilación móvil anterior disponible, ejecuta `node scripts/preparar-tiendas.mjs dist/mobile entrega com.empresa.orbita 1`. Sustituye el identificador de ejemplo por el de tu app y elige un número de compilación nuevo. La carpeta de salida debe ser nueva.

Ejecuta `node scripts/preparar-tiendas.mjs --check entrega` para comprobar la coincidencia de los identificadores y números de compilación y revisar los perfiles generados. En `entrega` revisa `app.json`, los permisos y los perfiles `simulator` y `production` de `eas.json`. Instala las dependencias en esa copia. El script no inicia una compilación remota ni sube archivos. Para distribuir la app faltan las credenciales de firma, las pruebas en dispositivos y la revisión de requisitos de las tiendas.

## Sube un archivo

En una terminal con `smoke` en el PATH, desde la raíz del ZIP o del repositorio, copia el ejemplo en una carpeta nueva. Usa un documento de prueba que no contenga datos privados. Las rutas de esta demo son públicas.

```sh
mkdir adjuntos
cp examples/archivos.smoke adjuntos/app.smoke
cd adjuntos
smoke build
smoke dev
```

Abre [la web](http://localhost:3000) y pulsa **Elegir y subir archivo**. Elige una imagen, un PDF, un TXT o un JSON de hasta 5 MiB. Pulsa **Copiar ruta** y añade el resultado al final de `http://localhost:3000` para descargar el archivo.

Para probar en Expo, mantén el servidor activo y usa otra terminal en `adjuntos/dist/mobile`. Ejecuta `npm install`, `npm run typecheck` y `npm start`. Prueba primero a cancelar el selector y luego a elegir un archivo. Al cancelar no se envía nada. En una subida correcta, `on_upload` recibe la ruta del servidor. Si falla, `on_error` recibe el mensaje.

Si actualizas una app existente, vuelve a compilar e instala las dependencias de `dist/mobile`. En móvil, `FileUpload` ahora abre el selector de documentos y devuelve la misma clase de ruta que en web. Para tomar una foto y conservar la URI local usa `device.camera.capture()` con su permiso correspondiente.

### Archivos privados

El servidor usa `SMOKE_UPLOAD_ACCESS=public` por defecto. Para guardar archivos por usuario, configura `SMOKE_UPLOAD_ACCESS=private` al arrancarlo. Usa una aplicación que ya autentique al usuario y una clave de firma estable en `AETHER_AUTH_SECRET`. La demo pública de archivos carece de inicio de sesión.

La subida y la descarga requieren `Authorization: Bearer …`. `FileUpload` envía el token de la sesión. Para leer el contenido haz una petición autenticada a la ruta devuelta. Abrir esa ruta sin cabecera da 401. Un usuario diferente recibe 404. Cada archivo privado se descarga como adjunto sin caché. Cambiar el modo mantiene separadas las carpetas y no migra los archivos existentes.

## PostgreSQL, Redis y trabajos concurrentes

Consulta `examples/datos/README.md`. El ejemplo combina consultas con parámetros, una caché con caducidad y una cola con reservas temporales. Con PostgreSQL, Redis y Node instalados, `bash scripts/test-data.sh` prueba los conectores en instancias temporales locales. El ejemplo amplía los servicios mediante `extern`. El destino `server` conserva el motor local.

### Usa PostgreSQL con la API habitual

Elige `postgres` al compilar. Las llamadas `db.*` y `queue.*` del servidor generado usan PostgreSQL. El ejemplo siguiente guarda cada artículo y su tarea dentro de la misma transacción.

```sh
smoke new worker articulos --es
cd articulos
smoke build --target postgres
cd dist/postgres
npm install --ignore-scripts
```

Revisa `schema.sql`. Selecciona una base de desarrollo vacía mediante las variables de conexión de PostgreSQL. Aplica el esquema con `psql -X -v ON_ERROR_STOP=1 -1 -f schema.sql`. Para iniciar el servidor configura `SMOKE_POSTGRES_URL` mediante tu entorno privado y ejecuta `node server.mjs`. También puedes usar un socket local con `PGHOST` absoluto, `PGDATABASE` y `PGUSER`. Asegúrate de que `psql` y el servidor apuntan a la misma base.

Los trabajos se reservan durante 30 segundos y se renuevan cada 10. La entrega puede repetirse si un proceso se detiene entre el efecto y la confirmación. Haz que el manejador sea idempotente y procesa la cola después de confirmar la transacción. Para comprobar el servidor con dos consumidores y datos de prueba, ejecuta `bash scripts/test-data.sh` desde la raíz del kit. El esquema de instalación no reemplaza una migración de datos existentes.


## Añade un recurso a la API

Desde una carpeta distinta de `ejemplos`, crea una API con `smoke new api tienda --es`. El proyecto `ejemplos/tienda` del ZIP ya trae el recurso Product, así que ahí puedes probar con `Supplier`.

```sh
cd tienda
smoke generate crud Product --dry-run
smoke generate crud Product
smoke verify --minify
```

Revisa `src/product.smoke`. Incluye el modelo, cinco operaciones HTTP y dos pruebas. El generador añade la importación al archivo de entrada y rechaza módulos duplicados. Ejecuta `smoke dev` y prueba los dos comandos `curl` del inicio de la guía. Para generar una pieza por separado, prueba `smoke generate model Invoice`, `smoke generate service Health` o `smoke generate view Dashboard` en una app de página completa.

## Usa la API desde Python o TypeScript

En la carpeta `ejemplos/tienda` del ZIP o en tu API tras generar `Product`, crea los clientes y deja el servidor en ejecución.

```sh
smoke sdk --lang python --out tienda.py
smoke sdk --lang ts --out tienda.ts
smoke dev
```

En otra terminal entra en la misma carpeta y consulta la lista desde Python 3.10 o posterior.

```sh
python3 -c 'from tienda import SmokeClient; print(SmokeClient("http://localhost:3000").Products.list())'
```

En TypeScript, importa `SmokeClient` desde `./tienda`. Crea el cliente con la URL del servidor y ejecuta `await cliente.Products.list()`. Ambos clientes conservan `AetherClient` para los proyectos existentes. Si el proyecto declara su propio tipo `SmokeClient`, usa `AetherClient`.

## Procesa tareas en segundo plano

Crea un servicio que guarda un artículo y convierte su título en un identificador para la URL. Desde una carpeta de trabajo, ejecuta lo siguiente.

```sh
smoke new worker articulos --es
cd articulos
smoke verify
smoke dev
```

Abre otra terminal y crea un artículo.

```sh
curl -X POST http://localhost:3000/api/articles -H 'Content-Type: application/json' -d '{"title":"Hello World"}'
curl http://localhost:3000/_smoke/queues
```

Copia el `id` de la primera respuesta y sustituye `:id` en `GET /api/articles/:id`. Tras procesar la tarea verás `"slug":"hello-world"`. La segunda respuesta muestra cuántas tareas están pendientes, en curso, terminadas o agotadas.

En `app.smoke`, `db.transaction` guarda el artículo y su tarea juntos. El worker recibe el ID del artículo y comprueba si ya tiene un `slug`. Así puede retomar la tarea tras una interrupción aunque ya hubiera guardado el resultado. Con `storage: "sqlite"`, vuelve a abrir el mismo archivo de base de datos para recuperar los trabajos. Con `storage: "memory"` se pierden al cerrar el proceso.

`@retries 2` permite dos intentos en total. Para reactivar una tarea agotada, conserva el **ID de la tarea** que devuelve `queue.enqueue` y llama a `queue.retry(id)` desde una operación autorizada del servidor. El ID del artículo sirve para consultar el artículo. [Referencia de colas](LANGUAGE_SPEC.md#colas-y-workers).

## Comparte una función entre proyectos

Abre una carpeta vacía y ejecuta

```sh
smoke new package utils --es
smoke new web portada --es
cd portada
smoke add utils --path ../utils
smoke pkg audit --locked
```

Añade `import "utils"` al principio de `app.smoke`. Al final del archivo agrega esta prueba y ejecuta `smoke verify`.

```smoke
test "limita la cantidad" {
  assert clamp(12, 0, 10) == 10
}
```

Revisa las dependencias en `smoke.json` y `smoke.lock`. Prueba a añadir un comentario al archivo `../utils/src/lib.smoke` y repite `smoke pkg audit --locked --json`. El comando indica qué dependencia cambió, devuelve `ok: false` y conserva el archivo de bloqueo. Si aceptas el cambio después de revisarlo, ejecuta `smoke install` para actualizar el archivo y repite la auditoría.

`--locked` compara las dependencias directas instaladas con el archivo de bloqueo, incluida la huella del contenido y la revisión local de Git cuando corresponde. También puedes usar `smoke_pkg_audit` con `{"dir":"portada","locked":true}` desde el directorio padre. Las dependencias transitivas se revisan por permisos y errores de compilación. Usa archivos normales en los paquetes. La auditoría y el empaquetado rechazan los enlaces simbólicos del árbol que se inspecciona.

Para crear el archivo distribuible, entra en `../utils` y ejecuta `smoke pkg pack`. El comando genera un archivo local.

## VS Code y Cursor

Instala el archivo `.vsix` con **Extensions → Install from VSIX**. En **Smoke › Binary Path** configura la ruta absoluta del ejecutable `bin/smoke` si tu editor no lo encuentra. Abre una carpeta de confianza y usa la paleta de comandos.

- **Smoke: New Project** muestra las trece plantillas.
- **Smoke: Generate Module** previsualiza el archivo y su importación antes de pedir confirmación.
- **Smoke: Verify Project** informa de las pruebas y los archivos compilados.

En un archivo `.smoke` escribe `model`, `get`, `fn`, `view` o `test` para insertar un ejemplo.

## Comparte versiones en un registro local

En una carpeta de trabajo nueva ejecuta

```sh
smoke new package utilidades --es
smoke pkg publish utilidades --registry ./registro
smoke new console saludo --es
smoke add utilidades --registry ./registro --version 0.1.0 --dir saludo
smoke pkg audit saludo --locked
```

El registro admite [dependencias del mismo registro](REGISTRO.md) con versiones y huellas fijadas en cada nivel. Cada biblioteca debe declarar los permisos que concede a sus dependencias. El límite es de 64 paquetes incluyendo la raíz. Usa versiones exactas `X.Y.Z`. Para cambiar una versión publicada crea otra. El comando `add` verifica la huella del contenido y registra la ruta local absoluta. Mantén el registro disponible en ese equipo. La huella detecta cambios respecto al contenido registrado. Solo usa registros de confianza. Ejecuta `smoke pkg audit --locked` antes de compilar. La compilación por sí sola no recalcula huellas.

### Comparte una biblioteca firmada

Usa el registro del ejemplo anterior. El autor firma con una clave privada Ed25519 en formato PEM guardada fuera del proyecto. El cliente debe obtener la clave **pública** del autor por un canal de confianza independiente. El script firma las dependencias que falten y el cliente verifica la cadena antes de instalarla. Cada versión se distribuye como un único JSON de hasta 4 MiB. Se admiten hasta 256 archivos y rutas sencillas con letras ASCII, números, guiones, puntos y guiones bajos.

```sh
node scripts/registro.mjs firmar registro utilidades@0.1.0 /ruta/privada.pem catalogo
node scripts/registro.mjs servir catalogo 8787
```

En otra terminal del kit, descarga una versión exacta en una caché nueva. Revisa su contenido y sus permisos antes de añadirla.

```sh
node scripts/registro.mjs traer http://127.0.0.1:8787 utilidades@0.1.0 /ruta/publica.pem cache
smoke new console consumidor --es
smoke add utilidades --version 0.1.0 --registry cache --dir consumidor
smoke pkg audit consumidor --locked
```

El servidor de pruebas escucha en la interfaz local y acepta solo lecturas. Para compartir entre máquinas, sirve los JSON firmados por HTTPS. La firma vincula la clave, el nombre, la versión y el contenido. La revisión de los módulos externos y la decisión de confiar en el autor siguen a cargo del consumidor.

## Agentes de IA y MCP

Para probar la integración local, ejecuta `node scripts/check-mcp.mjs` desde la raíz del ZIP. El script crea las trece plantillas en una carpeta temporal, genera un recurso, invoca las 23 herramientas por stdio y comprueba las respuestas. Con esta versión verás `{"ok":true,"tools":23,"starters":13,"tests_passed":18}`. El script usa el compilador local y no requiere un proveedor de IA. La herramienta de despliegue solo escribe archivos temporales.

Para crear el ejemplo de concurrencia usa `smoke_new` con `{"template":"routines","name":"demo","es":true}` y después `smoke_verify` con `{"dir":"demo"}`.

Para generar el primer endpoint desde un agente usa `smoke_plan` con `{"template":"endpoint","name":"saludo","es":true}`. Pasa los mismos datos a `smoke_new` y comprueba el resultado con `smoke_verify` y `{"dir":"saludo"}`.

Para evaluar soluciones de un agente, `node scripts/eval-agents.mjs --prompts` enumera seis ejercicios y los nombres de archivo. Guarda una respuesta por ejercicio. Tras revisar el código, ejecuta `node scripts/eval-agents.mjs --reviewed respuestas`. El informe separa respuestas que pasan la comprobación estricta y respuestas que superan los casos de prueba. El sexto ejercicio requiere una prueba y verifica la ruta `GET /hello` en un servidor temporal, incluidos el contrato OpenAPI y la respuesta JSON. El modo `--reference` comprueba el evaluador con soluciones incluidas. No llama a ningún modelo. Los programas se ejecutan localmente con tus permisos.

En tu cliente MCP configura un servidor local por entrada y salida estándar (stdio). Usa la ruta absoluta a `bin/smoke` como ejecutable, `mcp` como único argumento y una carpeta de confianza como directorio de trabajo. El cliente inicia el proceso. Tras la inicialización, consulta [`tools/list`](https://modelcontextprotocol.io/specification/2024-11-05/server/tools) para obtener los esquemas de sus 23 herramientas. La versión del protocolo de este compilador es `2024-11-05`. Las pruebas ejecutan código local.

Si tu cliente acepta `mcpServers` y encuentra `smoke` en su PATH, puedes usar esta configuración.

```json
{
  "mcpServers": {
    "smoke": { "command": "smoke", "args": ["mcp"] }
  }
}
```

Para ver el código de la app de notas en español sin escribir archivos, llama a `smoke_examples` con `{"template":"fullstack","es":true}`. Para el contador sustituye `fullstack` por `mobile`.

En una carpeta vacía, ejecuta cada fila como una llamada `tools/call`. Comprueba `isError` y lee el resultado de cada paso antes de seguir.

| Paso | Herramienta | Argumentos |
|---|---|---|
| Consultar plantillas | `smoke_examples` | `{}` |
| Consultar un componente | `smoke_ui` | `{"component":"Button"}` |
| Previsualizar el proyecto | `smoke_plan` | `{"template":"api","name":"tienda","es":true}` |
| Crearlo | `smoke_new` | `{"template":"api","name":"tienda","es":true}` |
| Previsualizar el recurso | `smoke_plan` | `{"dir":"tienda","kind":"crud","name":"Product"}` |
| Añadir el recurso | `smoke_generate` | `{"dir":"tienda","kind":"crud","name":"Product"}` |
| Comprobar y compilar | `smoke_verify` | `{"dir":"tienda","minify":true}` |

El agente puede consultar `smoke_context` o `smoke_openapi` con `{"file":"tienda/app.smoke"}`. En la terminal, `smoke help --es` explica los comandos y `smoke help --json` expone la referencia estructurada.

## Si algo falla

| Síntoma | Qué revisar |
|---|---|
| La terminal no encuentra `smoke` | Vuelve a la raíz del ZIP y ejecuta `export PATH="$PWD/bin:$PATH"` en esa terminal. |
| Falla la carga de SQLite | Ejecuta `smoke doctor` y comprueba la versión de Bun o Node.js. |
| El puerto 3000 está ocupado | Usa `smoke dev --port 4000` y cambia también el puerto en los comandos `curl`. |
| Expo Go sigue cargando al cambiar de proyecto | Guarda los borradores que quieras conservar. Verifica que el proyecto actual sigue abierto en la terminal de Expo. Cierra y vuelve a abrir Expo Go para SDK 52 y selecciona el proyecto de esa terminal. |
| La app abre pero no aparecen las notas | Comprueba que `smoke dev` sigue activo y revisa [la dirección de la API](#prueba-las-notas-en-el-móvil). Si modificaste `EXPO_PUBLIC_SMOKE_API_URL`, reinicia Expo y vuelve a cargar la app. |
| El generador detecta un archivo existente | Revisa la importación y el módulo antes de elegir otro nombre. La tienda incluida ya tiene `Product`. |
| El compilador indica `E0201` | Revisa la operación y el efecto requerido en `uses`. `smoke fix` modifica los archivos. |
| El playground no responde | Abre la URL de `smoke dev` en la carpeta `portal`. El archivo `leer.html` sirve para consulta. |

## Compatibilidad

Los proyectos nuevos usan `smoke.json` y `.smoke`. Los proyectos anteriores siguen funcionando con sus nombres: `onza.json` y `.oz`, `orkalio.json` y `.oki`, `toco.json` y `.toco` o `aether.json` y `.ae`. Usa un solo manifiesto por carpeta. En importaciones sin extensión tiene prioridad la del archivo que importa. Si hay dos módulos con el mismo nombre, indica la extensión para elegir, por ejemplo `import "./src/models.ae"`.

Cada comando anterior (`onza`, `orkalio`, `toco` y `aether`) nombra sus herramientas MCP con su propio prefijo, como `onza_check`. Las rutas internas y los ajustes del servidor admiten todos los nombres. `/_onza/docs` responde igual que `/_smoke/docs`, y `ONZA_DB_PATH` equivale a `SMOKE_DB_PATH`. Usa un solo nombre por ajuste.

Lo que un programa ya guardó conserva su sitio y su nombre. Si existe `.onza-data` y no `.smoke-data`, el servidor sigue usando `.onza-data`, y dentro abre `onza.db` si no hay `smoke.db`. Las tablas de las colas se siguen llamando `onza:jobs` y `onza:queue_totals`, y las apps de macOS conservan su identificador `local.onza.*`.

## Antes de empaquetar una biblioteca

Desde la carpeta de la biblioteca, `smoke pkg pack --dry-run --json` muestra los archivos, los permisos declarados y la huella SHA-256 del contenido. `smoke_pkg_preview` ofrece la misma información a un agente. Revisa la lista y ejecuta `smoke pkg pack --json` para generar el archivo local. Si las fuentes no cambiaron, ambas huellas coinciden. La huella corresponde al contenido seleccionado antes de comprimirlo.
