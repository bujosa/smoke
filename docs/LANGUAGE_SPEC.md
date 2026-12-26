# Smoke · Especificación del lenguaje

Smoke (`.smoke`) comparte modelos, servicios, vistas y pruebas entre servidor, web y móvil. [Primeros pasos y editor](SMOKE.md). También se admiten proyectos de Toco (`.toco`) y Aether (`.ae`).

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

### Contrato de `api` y `page`

- Declara el modelo y su `api` en el mismo archivo. Se aceptan campos `String`, `Bool`, `Int` y `Float`. El nombre del modelo sigue el formato `SalesReport`. La ruta usa el nombre en minúsculas con guiones bajos y añade `s`, por ejemplo `/api/sales_reports`.
- El servidor genera `id: String`. El modelo puede declararlo explícitamente. Los modelos sin `api` conservan sus campos originales.
- `TaskApi` es un servicio normal. `Task.create` y `Task.all` son las formas cortas dentro de `page`. Para llamar al servicio desde otras vistas o pruebas usa `TaskApi.create("Demo")` o `TaskApi.list()`.
- `page` genera la ruta `/` y una sola lista. El título y las etiquetas son literales. `input` es opcional y requiere un único campo obligatorio de tipo `String`. Las demás propiedades necesitan valores por defecto. La fila admite una casilla `Bool` opcional seguida de `text` con un campo `String`. Usa `view` para otras composiciones.
- Al verificar una lista con una cadena obligatoria y valores booleanos iniciales literales, sin relaciones ni restricciones, se ejecuta una prueba generada de creación, lectura, cambio de estado y eliminación. Para otros modelos escribe casos con datos válidos del dominio.
- `E0050` señala una forma incorrecta del bloque. `E0051` indica un modelo incompatible, una ruta repetida o un campo de tipo incorrecto.
- Desde la versión de desarrollo 1.5, `page Home(theme: "Alba", class: "tareas")` acepta dos cadenas literales opcionales en cualquier orden para elegir un [tema compartido](#temas-compartidos) y aplicar [CSS a la página](#css-en-web-y-escritorio).

| Operación | Ruta de la lista | Cuerpo |
| --- | --- | --- |
| `list` | `GET /api/tasks` | Sin cuerpo |
| `by_id` | `GET /api/tasks/:id` | Sin cuerpo |
| `create` | `POST /api/tasks` | `{"title":"Preparar la demo"}` |
| `update` | `PUT /api/tasks/:id` | `{"title":"Revisar","done":false}` |
| `set_done` | `PATCH /api/tasks/:id/done` | `{"done":true}` |
| `remove` | `DELETE /api/tasks/:id` | Sin cuerpo |

`create` toma los campos obligatorios y aplica los valores iniciales del modelo. Recorta las cadenas obligatorias y rechaza las vacías. `update` reemplaza los campos editables. Cada booleano tiene una operación individual. Repetir el mismo valor conserva el estado y los cambios de otros campos. Dos solicitudes de creación pueden crear dos filas.

`Button` acepta `accessibility_label` y `on_long_press`. La pulsación larga dura 500 ms. En la web también puedes usar Mayús+Enter. Ofrece un botón visible alternativo para cualquier acción importante. Consulta `examples/panel.smoke`.

## Smokestack, aplicaciones con cuentas y formularios

El bloque `app` convierte modelos en una herramienta interna completa. La [guía de Smokestack](smokestack.md) explica cada opción y [`examples/taller.smoke`](../examples/taller.smoke) es una aplicación en español lista para ejecutar.

```smoke
model Cliente {
  id: String
  nombre: String
  correo: String = ""
}

app Taller {
  title "Taller Norte"
  lang "es"
  accent "#B45309"
  resource Cliente { title "Clientes" }
}
```

- Un proyecto tiene un solo bloque `app`. Acepta `title`, `lang` (`"en"` o `"es"`), `accent` (`"#RRGGBB"`), `link "Texto" -> "/ruta"` y uno o más `resource Modelo { ... }`.
- `resource` acepta `title` (plural, del que sale la dirección), `one` (singular), `named_by campo`, `columns a, b`, `label campo_o_valor "Texto"` y `write "members"` o `"admin"`.
- El compilador lo sustituye por código Smoke antes de comprobar el programa. `smoke eject` muestra ese código y `smoke eject --write` lo deja en tu archivo junto con `smokestack.css`.
- `app` y `resource` siguen siendo nombres válidos fuera del bloque.
- `E0050` señala una forma incorrecta del bloque. `E0054` señala un modelo, campo, color, idioma o dirección que Smokestack no puede usar.

## Consola y tipos genéricos

`smoke run hola.smoke` ejecuta `print("Hello, world!")`. Las sentencias escritas fuera de una función se ejecutan en orden y forman el punto de entrada del programa. Se admiten `let`, `for`, `while`, `if`, `match`, `spawn`, asignaciones y llamadas. También puedes definir `fn main()` sin parámetros. Elige una de las dos formas. Si aparecen ambas, el compilador lo indica con `E0100`.

- **Constantes.** Un `let` del nivel superior con un valor fijo es una constante. Puede ser un número, un texto, una lista, un mapa, un modelo, un valor de un `enum` o una operación con otras constantes. La leen todas las funciones, las pruebas, las vistas y los archivos que importan el suyo, sin importar el orden en que se escriban. Nadie puede cambiarla (`E0112`). Dos constantes con el mismo nombre, o una constante con el nombre de una función, producen `E0100`. El código del cliente solo incluye las constantes que usa.
- **Ámbito.** Una variable del nivel superior que cambia (`let mut`) o que se calcula al ejecutar, como `let ahora = time.now()`, solo es visible para las sentencias del nivel superior. Pásala a las funciones como argumento.
- **Resultados.** Un `Result` escrito como sentencia produce `E0123`, porque su fallo quedaría oculto. Trátalo con `match`, propágalo con `?` o descártalo a propósito con `let _ = guardar(x)`. En una prueba, `smoke fix` añade `.unwrap()`. En el punto de entrada, `?` detiene el programa, escribe `error: motivo` y termina con código 1. Un `unwrap()` sobre `none`, un `assert` incumplido y un contrato incumplido terminan igual. `SMOKE_DEBUG=1` añade la traza de JavaScript.
- **Efectos.** El punto de entrada no necesita `uses [...]` porque el compilador deduce sus efectos. Las demás funciones los declaran.
- **Módulos.** Solo el archivo que se ejecuta tiene punto de entrada. Un archivo importado puede declarar constantes. Si tiene otras sentencias sueltas produce `E0048`.
- **Salida.** `print` muestra `ok(5)`, `some("x")`, `none` y `["a", "b"]` como se escriben en el código. Un modelo o un mapa se muestra como `{nombre: "Ana"}`. Un `Float` sin decimales se muestra sin ellos, de modo que `9.0` aparece como `9`.
- **Pruebas.** Una aserción `assert a == b` que falla muestra la expresión y los valores de ambos lados. Llama a los métodos de un servicio como `Servicio.metodo(argumentos)`, también en las pruebas.
- **Errores.** Cuando el compilador no puede leer una parte del archivo, informa de un error por línea y omite los errores de tipos derivados hasta que se corrige.

```smoke
fn primero<T>(valores: List<T>, defecto: T) -> T {
  valores.first().unwrap_or(defecto)
}

fn main() {
  print(primero(["Luna", "Sol"], "Sin nombre"))
  print(primero([42, 7], 0))
}

test "usa el valor de respaldo para una lista vacía" {
  assert primero([], 42) == 42
}
```

Cada llamada infiere sus propios argumentos de tipo. En `primero([1], true)` el primer argumento fija `T` a `Int` y el segundo produce `E0111`. Las funciones de nivel superior pueden declarar varios parámetros de tipo. Cada uno debe aparecer en algún parámetro de entrada. Los métodos y las declaraciones `extern` requieren tipos concretos. `outline --json` expone la lista `type_params` de las funciones genéricas.

Para obtener un ejecutable hay tres destinos compilados. La sección [El mismo resultado en cada destino](#el-mismo-resultado-en-cada-destino) dice qué acepta cada uno.

`smoke build --target console` genera `dist/console/main.mjs`. Un programa sin vistas ni servicios que tiene entrada de consola elige ese destino automáticamente. Para una app sin entrada de consola, `run` inicia el servidor. Para una pantalla local en macOS, usa `--target desktop` y luego `bash dist/desktop/build.sh`.

### Números, textos y listas

Estas reglas valen en todos los destinos.

- **División.** `/` siempre da un `Float`: `7 / 2` es `3.5` y `6 / 2` es `3`. Para un entero usa `floor(a / b)`. Dividir por cero da `Infinity`, `-Infinity` o `NaN`. El resto `a % 0` no tiene valor y detiene el programa. `%=` existe, como `+=`.
- **Enteros.** Un `Int` es exacto hasta `9007199254740991`. Un literal mayor es un error (`E0005`). Escribe `1e21` si quieres un `Float`. En los destinos C y Rust un `Int` tiene 64 bits, y un resultado que no cabe detiene el programa.
- **Redondeo.** `round(2.5)` es `3` y `round(-2.5)` es `-2`. `to_fixed` redondea los empates hacia fuera del cero. El cero negativo se muestra como `0`.
- **Posiciones.** `xs[9]`, `m["x"]` y `"abc"[7]` detienen el programa cuando no existe ese elemento, y el mensaje dice cuál falta. Para preguntar antes usa `.get(k)`, `.first()`, `.has(k)` o `.len()`. `take`, `skip` y `repeat` tratan un número negativo como 0. `slice` cuenta desde el final con un número negativo.
- **Textos.** `len()`, `slice` y las posiciones cuentan unidades UTF-16, por eso un emoji ocupa dos. `chars()` da caracteres completos. `<` y `sorted()` usan ese mismo orden. Los caracteres de un texto no cambian: `s[0] = "z"` es un error y `s.replace(...)` crea otro texto.
- **Escapes.** Un texto admite `\n`, `\t`, `\r`, `\"`, `\\`, `\{` y un carácter por su número: `\u{1F600}`, `\u00e9` o `\x1b`. Otra letra detrás de `\` es el error `E0004`. Una expresión regular se escribe mejor sin escapes, como `r"\d+"`.
- **Unir textos.** `"total: " + valor` muestra el valor como lo hace `print`, sea cual sea su tipo.
- **Mapas.** `{}` es el mapa vacío. Las claves que son números enteros van primero, de menor a mayor, y las demás en el orden en que se añadieron.
- **Nombres.** Un nombre tuyo gana a un módulo del lenguaje que se llame igual. Puedes tener una variable `log`, `time`, `queue` o `db`. En un bloque interior, `let x = x + 1` crea otra variable a partir de la de fuera. `none` está reservado.

Dos nombres pueden apuntar a la misma lista, mapa o modelo. Un cambio hecho con un nombre se ve también con el otro:

```smoke
fn main() {
  let mut colores = ["rojo", "azul"]
  let mut otros = colores
  otros.push("verde")
  otros[0] = "negro"
  print(colores)
  let copia = colores.map((c) => c)
  otros.push("blanco")
  print(copia.len())
}
```

El programa muestra `["negro", "azul", "verde"]` y `3`, porque `map` crea otra lista.

### El mismo resultado en cada destino

| Destino | Necesita | Acepta |
| --- | --- | --- |
| `console` y `server` | Node.js o Bun | Todo el lenguaje |
| `c` | un compilador de C | Programas de consola, servicios, SQLite y PostgreSQL |
| `native` | `rustc` | Programas de consola con números, textos, listas, modelos, `Option` y `Result` |
| `bin` | nada | Funciones con `Int`, `Float` y `Bool`, y `print` |

`console` y `server` son la referencia. **Un programa muestra lo mismo en los demás destinos, o el build se detiene.** El error dice la línea y el motivo:

```text
Build failed: app.smoke:5:3: 'a' and 'b' share a value, and this changes both. This target copies lists, maps and records
  a.push(2)
```

- `smoke run app.smoke --target c` prueba un destino sin guardar el ejecutable. `smoke build --target c` lo deja en `dist/c/main`.
- Los destinos compilados copian las listas, los mapas y los modelos. Por eso rechazan una función donde un cambio se vería con otro nombre, y un bucle que cambia la lista que recorre. Devuelve la lista nueva o trabaja sobre una copia.
- Un servicio en C11 comprueba las peticiones como el servidor de Node.js y responde los mismos mensajes. Hay dos diferencias. C11 no admite el carácter `U+0000` en un texto, y la mitad de un emoji cortado con `slice` se convierte en `U+FFFD`.
- `node --test tests/same_everywhere.mjs tests/same_services.mjs` compara los destinos con programas fijos y con programas al azar. `SAME_COUNT` y `SAME_SEED` cambian cuántos y cuáles.

### Modelos parametrizados y límites numéricos

```smoke
model Caja<T> { valor: T }
fn doble<T: Number>(n: T) -> T { n + n }
fn abrir<T>(caja: Caja<T>) -> T { caja.valor }

test "dos cajas independientes" {
  assert abrir(Caja(valor: "Hola")) == "Hola"
  assert doble(abrir(Caja(valor: 21))) == 42
}
```

`Number` permite `Int` y `Float` en funciones. Los parámetros se infieren al construir un modelo. En una firma declara el tipo completo, por ejemplo `Caja<Int>`. Los modelos genéricos son datos transportables. Para persistirlos o indicar un nombre de modelo en `json.decode` o `ai.extract`, usa un modelo concreto que contenga el campo parametrizado. RPC comprueba el tipo interno y OpenAPI genera un esquema para cada especialización utilizada.

### Listas y funciones con nombre

`sorted()` crea una copia ascendente de números, cadenas o booleanos. Para modelos usa un comparador numérico, por ejemplo `items.sorted((a, b) => a.precio - b.precio)`. Las operaciones de listas aceptan funciones síncronas y comprueban sus parámetros y su resultado. Usa un bucle `for` si la operación necesita esperar a una llamada asíncrona.

```smoke
fn par(n: Int) -> Bool { n % 2 == 0 }
fn doble<T: Number>(n: T) -> T { n * 2 }
fn sumar(a: Int, b: Int) -> Int { a + b }

test "ordena y suma una copia" {
  let base = [10, 3, 2]
  let pares = base.filter(par).map(doble).sorted()
  assert pares == [4, 20]
  assert pares.reduce(0, sumar) == 24
  assert base[0] == 10
  assert 42.toFixed(2) == "42.00"
}
```

`concat` verifica el tipo de cada elemento. Acepta varias listas y valores individuales, crea una copia y combina enteros y flotantes como `Float`. `flat()` elimina un nivel de listas. Con una profundidad entera literal el compilador conoce los niveles restantes. Una profundidad menor o igual a cero conserva la estructura. Si la profundidad depende de los datos, el tipo interno de una lista anidada puede quedar sin determinar.

Una función con nombre conserva sus parámetros, su resultado y sus efectos cuando la pasas mediante un `let` inmutable a una operación de lista. `map` y `filter` ofrecen un elemento. `reduce` ofrece el acumulador y el elemento. El comparador de `sorted` recibe dos elementos. Una función anónima puede omitir parámetros finales. Si declara más de los disponibles, se señala `E0102`.

`toFixed` acepta de 0 a 100 decimales. `toString` acepta una base de 2 a 36. Ambos límites son inclusivos y el argumento se puede omitir. `E0145` indica que un literal entero está fuera del intervalo. Cuando el valor se calcula en ejecución, comprueba el intervalo antes de llamar al método.

```smoke
fn cuadrado(n: Int) -> Int { n * n }

test "combina listas y cambia de base" {
  let transformar = cuadrado
  let numeros: List<Int> = [[2], [3]].flat().concat([4])
  let resultado: List<Int> = numeros.map(transformar)
  assert resultado == [4, 9, 16]
  assert resultado[2].toString(16) == "10"
}
```

En `match` e `if let`, puedes usar `ok(n)`, `err(e)`, `some(n)` y `none`, o las grafías `Ok`, `Err`, `Some` y `None`. `none` comprueba la ausencia. Para capturar cualquier valor usa un identificador distinto o `_`. Las variantes de un `enum` llevan el nombre del tipo. `E0124` señala un patrón desconocido o sin calificar.

Cuando una función devuelve un valor, cada rama debe producirlo o salir de la función. Una rama que solo llama a `print` devuelve `Void`. El valor de respaldo de `unwrap_or` debe coincidir con el valor de éxito. En `Result<T, E>`, `?` también comprueba que la función acepta el error propagado.

### Si vienes de otro lenguaje

El compilador reconoce la forma de otros lenguajes y dice cómo se escribe en Smoke. Casi siempre es el error `E0037` y `smoke fix` hace el cambio.

| En otro lenguaje | En Smoke |
|---|---|
| `\|x\| x + 1`, `lambda x: x + 1`, `function(x) { … }` | `(x) => x + 1` o `x => x + 1` |
| `n > 0 ? a : b` | `if n > 0 { a } else { b }` |
| `nombre ?? "Ana"` | `nombre.unwrap_or("Ana")` |
| `usuario?.nombre` | `if let some(u) = usuario { u.nombre }` |
| `String?`, `string \| null` | `Option<String>` |
| `Int[]`, `[Int]`, `Array<Int>`, `Vec<Int>` | `List<Int>` |
| `and`, `or`, `not`, `===` | `&&`, `\|\|`, `!`, `==` |
| `x in lista` | `lista.contains(x)` |
| `lista[1:3]` | `lista.slice(1, 3)` |
| `[...lista, x]`, `{...usuario, nombre: "Ana"}` | `lista.concat([x])`, `usuario.with(nombre: "Ana")` |
| `for (let i = 0; i < 3; i++)`, `for i in range(3)` | `for i in 0..3` |
| `struct`, `class`, `interface` | `model`, con sus funciones en un `impl` |
| `switch`, `when` | `match` |
| `try`, `catch`, `throw` | devuelve `Result` y pasa el error con `?` |
| `<Text>Hola</Text>` | `Text("Hola")` |

`<`, `<=`, `>` y `>=` comparan dos números o dos textos. Para un rango escribe las dos comparaciones: `1 < n && n < 5`.

### Tareas con un plazo compartido

```smoke
fn esperar(n: Int) -> Result<Int, String> uses [time] {
  time.wait(n)
  ok(n)
}

fn lote() -> Result<List<Int>, String> uses [time, server.tasks] {
  parallel.all([esperar(20), esperar(1)], 500)
}

test "respeta el orden de entrada" {
  assert lote().unwrap() == [20, 1]
}
```

En consola y servidor, una función que agrupa tareas declara `server.tasks` y los efectos de cada tarea. El punto de entrada del programa no necesita declararlos. Una tarea devuelve un valor simple cuando no puede fallar, o `Result<T, String>` cuando puede. Una tarea sin valor produce `true`. El compilador infiere la espera de llamadas asíncronas. El límite se aplica a cada grupo por separado.

| Expresión | Tipo de salida | Cuándo se decide el resultado |
| --- | --- | --- |
| `parallel.all([a(), b()], ms)` | `Result<List<T>, String>` | Todos tienen éxito, en orden de entrada, o se observa un error. |
| `parallel.race([a(), b()], ms)` | `Result<T, String>` | Llega la primera respuesta, incluso un error. |
| `parallel.any([a(), b()], ms)` | `Result<T, String>` | Llega el primer éxito. Si todos fallan, se devuelve el error de la primera posición. |
| `parallel.map(ids, limite, ms, tarea)` | `Result<List<T>, String>` | Se completa toda la lista o se observa un error. |
| `parallel.settle(ids, limite, ms, tarea)` | `Result<List<Result<T, String>>, String>` | Se conserva el resultado de cada posición. Un vencimiento falla el grupo completo. |

El plazo y el límite son opcionales. `parallel.all([a(), b()])`, `parallel.race` y `parallel.any` usan 30000 ms. `parallel.map(ids, tarea)` y `parallel.settle(ids, tarea)` usan 8 tareas activas y 30000 ms. Para `map` y `settle` indica los dos valores o ninguno.

Las tres primeras operaciones reciben una lista literal con 1 a 32 llamadas, referencias a funciones sin parámetros o lambdas como `() => esperar(5)`. Cada operación arranca dentro del grupo. Para listas de longitud dinámica, `map` y `settle` toman una función de un parámetro y un límite de 1 a 32 tareas activas. Conservan el orden y los duplicados. Una lista vacía produce `ok([])`.

```smoke
test "una tarea por elemento" {
  let factor = 2
  let doble = (n) => ok(n * factor)
  assert doble(21) == ok(42)
  assert ((n) => n + 1)(4) == 5
  assert parallel.map([3, 1], 2, 1000, doble) == ok([6, 2])
  let filas = parallel.settle([3, 0], 2, 1000, (id) => {
    if id == 0 { return err("id inválido") }
    ok(id)
  })
  assert filas == ok([ok(3), err("id inválido")])
}
```

- **Plazo global.** `ms` es un entero entre 1 y 2147483647. Un literal fuera de rango genera `E0145`. Un plazo o límite dinámico inválido devuelve `err("Invalid task timeout")` o `err("Invalid task limit")` antes de iniciar tareas.
- **Cancelación.** Al vencer el plazo se obtiene `err("Task timed out")`. Cuando se decide el resultado cesa el reparto y se cancelan las esperas, los grupos hijos y las solicitudes HTTP cooperativas. Se espera a todas las tareas iniciadas. Una operación externa que ignore la cancelación puede prolongar la espera y las escrituras realizadas se conservan.
- **Ámbito.** Una lambda local con `let` inmutable puede capturar valores, llamarse directamente y reutilizarse en un lote. Una tarea puede modificar sus propias variables locales. Las asignaciones a variables capturadas se rechazan. En una lambda local o una tarea, `?` termina solo esa llamada. La lambda debe devolver el mismo tipo de contenedor (`Result` u `Option`). Si una tarea devuelve `Result`, su error es de tipo `String`. Una tarea que termina en un `if` con valor necesita un `else` con el otro valor (`E0111`).
- **Ejecución.** Las tareas asíncronas de consola y servidor comparten el hilo de JavaScript. `lista.map`, `filter` y las transacciones exigen callbacks síncronos. Usa `for` para hacer una operación a la vez. Para delegar trabajo persistente usa `queue` y `@worker`.

#### Qué ocurre dentro de una tarea

En `parallel.any([doble(buscar()?), doble(21)], 500)`, la primera tarea evalúa `buscar()?`. Si devuelve `err("sin datos")`, solo termina esa tarea. La segunda puede devolver `ok(42)`. Escribir `() => doble(buscar()?)` tiene el mismo efecto. El error de `buscar` debe ser `String`. Esta regla se aplica también a `parallel.all` y `parallel.race`.

- **Funciones.** Usa `let paso = guardar` y luego `paso(1)` para conservar el retorno, la espera y los efectos de una función asíncrona. El compilador rechaza referencias como `[guardar]` cuando la llamada indirecta perdería ese contrato (`E0305`). Una lambda local con el nombre de otra función usa su propio cuerpo y sus propios efectos.
- **Colecciones.** `let mut copia = valores` crea un alias. Si `valores` es de solo lectura, se rechaza ese alias, igual que `filas[0].push(id)` cuando `filas` es una captura (`E0112`). Para acumular resultados, devuelve un valor por tarea y usa el resultado de `parallel.map`.
- **Fallos.** `err(motivo)` es un resultado que el grupo puede gestionar. Un `assert` fallido o un `unwrap()` sobre `Err` o `None` interrumpe el grupo y se propaga al salir tras esperar a los hijos. También se propaga desde una rutina sin `join()`.
- **Solicitudes.** La cancelación del grupo interrumpe las solicitudes de red e IA que están esperando respuesta. El vencimiento del plazo propio de una solicitud se sigue comunicando como un error de la operación.

### Rutinas y canales

En consola y servidor, una rutina iniciada con `spawn { ... }` pertenece a su bloque léxico. Fuera del punto de entrada, declara `server.tasks` además de los efectos que use el cuerpo. El cuerpo devuelve un valor simple o `Result<T, String>`, y `join()` siempre entrega `Result<T, String>`. Escribe `let tarea = spawn { ... }` para guardar el identificador o `spawn { ... }` como instrucción independiente. El identificador no representa un proceso separado. Las tareas de cálculo intensivo pueden bloquear el hilo de JavaScript.

```smoke
test "seleccionar conserva los mensajes de las otras fuentes" {
  let alertas = channel<String>(1)
  let noticias = channel<String>(1)
  let emisor = spawn { noticias.send("Boletín", 1000) }
  assert emisor.join() == ok(true)
  assert alertas.send("Reunión") == ok(true)
  assert parallel.select([alertas, noticias], 1000) == ok("Reunión")
  assert noticias.receive(1000) == ok("Boletín")
  assert noticias.close()
  assert noticias.receive() == err("Channel closed")
}
```

| Operación | Resultado | Regla |
| --- | --- | --- |
| `let c = channel<T>(capacidad)` | Canal local de `T` | De 0 a 65536. Con 0 hace falta un receptor para completar el envío. `channel<T>()` equivale a capacidad 0. |
| `c.send(valor, ms)` | `Result<Bool, String>` | `ok(true)` cuando se entrega o se encola. Espera si está lleno. |
| `c.receive(ms)` | `Result<T, String>` | Extrae el mensaje más antiguo. Espera si está vacío. |
| `c.close()` | `Bool` | Devuelve `true` solo en el primer cierre. Rechaza los envíos pendientes y futuros. |
| `parallel.select(canales, ms)` | `Result<T, String>` | Escucha entre 1 y 32 canales del mismo tipo. Consume un mensaje. Desempata en orden de entrada. |
| `tarea.cancel()` | `Bool` | Devuelve `true` al solicitar por primera vez la cancelación de una rutina activa. |
| `tarea.join()` | `Result<T, String>` | Espera la terminación y permite consultar varias veces el mismo resultado. |

- `send`, `receive` y `select` usan 30000 ms si se omite el plazo. El intervalo válido es 1 a 2147483647 ms. Una espera vencida devuelve `err("Channel timed out")` y se retira de todos los canales. Las capacidades o plazos literales fuera de rango generan `E0145`. Los valores calculados inválidos producen errores al operar con el canal.
- Tras el cierre se vacía el búfer en orden. `receive` devuelve `err("Channel closed")` al agotarlo. `select` ignora los canales cerrados y vacíos mientras quede alguno disponible. Cuando se agotan todos devuelve el mismo error.
- Las funciones asíncronas necesitan una referencia estable. Usa `let tarea = consultar`. Una referencia mutable a esa función produce `E0305`. Dentro de una rutina, `let mut copia = listaExterna` crea un alias de la lista capturada, por lo que se rechaza con `E0112`. Para obtener una lista independiente de números usa `listaExterna.map((n) => n)`. Es una copia superficial.
- Cada bloque admite 32 rutinas hijas activas. Si se alcanza el límite, la siguiente no se inicia y `join()` devuelve `err("Task limit exceeded")`. Los límites se aplican por bloque y grupo, no al proceso completo.
- Al salir del bloque, incluso por error, se cancela y espera el trabajo pendiente. La cancelación libera las esperas de canales, temporizadores y peticiones HTTP cooperativas. `join()` devuelve `err("Task cancelled")` si se canceló la rutina. Los efectos ya ejecutados permanecen. Para observar un error del hijo, comprueba su resultado con `join()` antes de salir.

## Tu primera app

Desde la carpeta del compilador, instala esta versión de desarrollo con `cargo install --path . --bin smoke`. Necesitas Rust con Cargo y un entorno Bun o Node.js. Compruébalo con `smoke doctor`.

```sh
smoke new hello
cd hello
smoke dev
```

Abre [localhost:3000](http://localhost:3000), crea una nota y cambia el título en `src/views.smoke`. Al guardar verás el cambio. Pulsa **Ctrl+C** para detener el servidor.

- Prueba `smoke help --es` para explorar los comandos por tarea o `smoke help build --es` para consultar un ejemplo concreto.
- Consulta las propiedades de cada componente con `smoke help ui` y `smoke help ui Button --es`. Usa `Heading("Mis notas", control_id: "titulo")` con `ui.focus("titulo")` para enfocar el título al cambiar de sección. `Link(to: "#titulo", label: "Ir a mis notas")` lleva hasta él sin recargar la página.
- Un `Heading` es el título de la página. Usa `level: 2` para sus secciones y `level: 3` para las partes de una sección, hasta 6. Un lector de pantalla recorre la página con esos niveles.
- Usa `smoke check` para revisar el código y `smoke test` para ejecutar las pruebas. Los agentes pueden consultar `smoke help --json` y `smoke test --json`.
- Ejecuta `smoke build` para compilar en `dist/`. En un proyecto usa el campo opcional `target` de `smoke.json`. Sin ese campo, o si indicas el archivo, el destino es `all` (servidor, web y móvil). La opción `--target` tiene prioridad.
- Si quieres empezar con un único archivo, usa `smoke new demo --template minimal`.

La CLI busca `smoke.json`, `toco.json` o `aether.json` en la carpeta actual y usa su campo `entry`. El valor por defecto es `app.smoke` para apps y `src/lib.smoke` para paquetes. Sin manifiesto, busca `app.smoke` y luego `app.ae`. Si indicas un archivo como `smoke check demo.smoke`, se usa ese archivo.

## Elige una plantilla

Usa `smoke new --list --es` para ver las opciones. Ejecuta uno de estos comandos desde la carpeta donde guardarás el proyecto.

| Quiero crear | Comando | Primer archivo que puedo editar |
|---|---|---|
| Un programa de consola | `smoke new console hola` | `app.smoke` |
| Una app de notas con API, web y móvil | `smoke new notas` | `src/views.smoke` |
| Una herramienta interna con cuentas, listas y formularios | `smoke new smokestack taller --es` | `app.smoke` |
| Una API REST con SQLite y OpenAPI | `smoke new api tienda` | `src/services.smoke` |
| Una web con tareas guardadas en el navegador | `smoke new web portada` | `app.smoke` |
| Una app móvil de Expo que funciona sin conexión | `smoke new mobile movil` | `app.smoke` |
| Un servicio HTTP sin estado | `smoke new edge saludo` | `app.smoke` |
| Un procesador de tareas con reintentos | `smoke new worker articulos` | `app.smoke` |
| Un saludo en un archivo | `smoke new minimal hola` | `app.smoke` |
| Una biblioteca reutilizable | `smoke new package utilidades` | `src/lib.smoke` |

Con un nombre, `smoke new tienda` crea la app `fullstack`. Para elegir la API también puedes usar `smoke new tienda --template api`. Revisa qué archivos se crearán con `smoke new api tienda --dry-run --json`. El generador respeta las carpetas con contenido.

Después de crear la API, ejecuta `cd tienda` y `smoke dev`. Abre [la referencia local](http://localhost:3000/_smoke/docs). Las rutas del ejemplo son públicas. En otra terminal puedes crear y consultar un artículo.

```sh
curl -X POST http://localhost:3000/api/items -H 'Content-Type: application/json' -d '{"name":"Cuaderno"}'
curl http://localhost:3000/api/items
```

Para [probar las notas en el móvil](SMOKE.md#prueba-las-notas-en-el-móvil) usa Expo Go para SDK 52 y deja la API en ejecución. Para móvil ejecuta `smoke build` desde el proyecto, entra en `dist/mobile` y usa `npm install`, `npm run typecheck` y `npm start`. Para paquetes usa `smoke test` y `smoke pkg pack`. La plantilla `worker` usa SQLite para conservar las tareas en un archivo local.

## Colas y workers

`@worker "article.slug"` registra un método de servicio por tema. Admite cero parámetros o un `String`. El tema debe contener texto (`E0143` si el tema o la firma son inválidos, `E0144` si está repetido). Los workers se ejecutan sin sesión de usuario. Autoriza la solicitud antes de encolar y pasa un identificador.

| Operación | Efecto | Resultado |
|---|---|---|
| `queue.enqueue(tema, texto)` | `db.write` | `String` con el ID de la tarea. |
| `queue.pending(tema)` | `db.read` | `Int` con las tareas que esperan. |
| `queue.dead_letters(tema)` | `db.read` | `Int` con las tareas que agotaron sus intentos. |
| `queue.retry(id)` | `db.write` | `true` si la tarea agotada vuelve a estar pendiente con el mismo ID y cero intentos consumidos. |
| `queue.drain()` | `db.write` | `Int` con las tareas que terminaron o agotaron sus intentos durante la llamada. |

Encola dentro de `db.transaction` para que una cancelación también descarte la tarea. Ejecuta `queue.drain()` fuera de la transacción. Solo procesa temas con worker. Los trabajos creados durante el procesamiento esperan la próxima llamada. El servidor consulta la cola automáticamente salvo con `AETHER_DISABLE_JOBS=1`. En pruebas y Edge llama a `queue.drain()` de forma explícita.

`@retries 3` fija el máximo de **tres intentos en total**, incluido el primero. Es el valor por defecto. Un `err(...)` o una excepción consume un intento. Los reintentos son inmediatos. Un trabajo agotado pasa a `dead`. Los efectos que ya se confirmaron pueden repetirse si el proceso se interrumpe. Diseña cada operación para que repetirla con la misma clave sea seguro.

Al usar un archivo de SQLite, la cola crea las tablas locales `smoke:jobs` y `smoke:queue_totals`. Un consumidor reserva el trabajo durante 30 segundos y renueva la reserva cada 10. Si deja de renovarla, otro consumidor puede retomarlo tras el vencimiento. La entrega es al menos una vez y el orden de finalización puede variar. Al completarse se elimina el contenido del trabajo y se incrementa un contador. Las tareas agotadas conservan su contenido. Evita encolar secretos.

`GET /_aether/queues` muestra `pending`, `running`, `completed`, `dead`, `total`, `workers` y `storage`. Solo `sqlite` conserva tareas al reiniciar con el mismo archivo. SQLite en memoria, el controlador JSON y Edge usan colas volátiles. No hay replicación de la cola entre archivos o servidores independientes.

## Genera y verifica un módulo

En la carpeta de la API, prueba el generador. La primera orden muestra el código y el cambio propuesto en el archivo de entrada.

```sh
smoke generate crud Product --dry-run
smoke generate crud Product
smoke verify --minify
```

El archivo `src/product.smoke` contiene el modelo, las rutas de `/api/products` y dos pruebas. También puedes generar un `model`, un `service` o una `view`. La verificación se detiene si falla el análisis o una prueba. En bibliotecas omite la compilación por defecto.

## 1. Cómo trabaja un agente con Smoke

1. Lee `smoke spec` y `smoke context --json` para conocer la sintaxis, los módulos, los tipos y las rutas del proyecto.
2. Consulta las propiedades de un componente con `smoke help ui Button --json`. Inspecciona un módulo nuevo con `smoke generate crud Product --dry-run --json`.
3. Revisa los diagnósticos con `smoke check --json`. Tanto `smoke fix` como `smoke fmt --write` modifican el código.
4. En un proyecto de confianza, ejecuta `smoke verify --json`. El comando detiene el proceso si falla la comprobación o una prueba.

El cliente MCP puede [consultar los esquemas de las herramientas y crear una API](SMOKE.md#agentes-de-ia-y-mcp). Para el editor, `smoke lsp` ofrece diagnósticos, definiciones y sugerencias por stdio.

### Decisiones de diseño

- `let` crea un valor inmutable. Declara `let mut` para reasignar. La última expresión devuelve el valor de la función.
- Expresa ausencias con `Option<T>` y errores con `Result<T, E>`. Trata los casos con `match` o propaga un error con `?`.
- El compilador infiere llamadas asíncronas. Las expresiones de `derived` y `render` deben poder calcularse de forma síncrona.
- `uses` declara efectos. El servidor maneja `db.read`, `db.write`, `env` y `secrets`. Las vistas usan `ui` y `storage.local`. Las capacidades `device.*` dependen del dispositivo. El acceso a un servicio desde una vista requiere `net`.

## 2. Referencia del lenguaje

Cada bloque de código de esta sección es independiente. Guárdalo en `demo.smoke` y ejecuta `smoke check demo.smoke`. Si incluye una prueba, ejecútala con `smoke test demo.smoke`. Para los comandos que mencionan `apps` o `examples`, usa la raíz del compilador.

### Comprobaciones de tipos

Todas las comprobaciones están siempre activas en `run`, `check`, `test`, `build` y `verify`. Se revisa también el código importado. Si falla la comprobación, se devuelven diagnósticos antes de ejecutar pruebas o emitir nuevos archivos. La opción `--strict` y el argumento MCP `strict` se siguen aceptando y no cambian nada.

- Se permite usar `Int` donde se espera `Float`. Para convertir de `Float` a `Int` elige `floor`, `ceil` o `round` según el resultado esperado. La división numérica produce `Float`, así que `x /= 2` necesita una variable `Float`.
- Se revisan los elementos de listas y los valores de mapas, incluidas las colecciones anidadas. Los literales numéricos mixtos se infieren como `Float`. `[]` y `None` pueden recibir contexto de una anotación.
- Se revisan las firmas de `Action` y se infieren los parámetros de las funciones anónimas en eventos conocidos. `Checkbox.on_change` entrega `Bool`. `Tabs.on_change`, `FileUpload.on_upload` y `FileUpload.on_error` entregan `String`. El controlador puede ignorar argumentos finales.
- Cuando se desconoce un tipo, el análisis lo acepta. No se validan datos externos en ejecución.

### Importaciones y paquetes

Las rutas relativas parten de la carpeta del archivo que importa. `import "./src/models"` busca primero un módulo con la misma extensión. Escribe la extensión si quieres elegir explícitamente entre `models.smoke` y `models.ae`.

Después de añadir una biblioteca con `smoke add utils --path ../utils`, usa `import "utils"` para cargarla o `import { clamp } from "utils/lib"` para seleccionar una función. El [ejemplo completo](SMOKE.md#comparte-una-función-entre-proyectos) incluye una prueba de la biblioteca. Revisa `smoke.lock` y usa `smoke pkg audit` para inspeccionar los permisos.

### Estados y patrones

`enum` enumera las variantes posibles. Una variante puede transportar un dato. `match` exige cubrir todos los casos, tanto en una función como en `render`. Si falta uno, el compilador emite `E0120`.

```smoke
enum OrderStatus {
  Confirmed
  Shipped
  Cancelled(String)
}

fn describe(status: OrderStatus) -> String {
  match status {
    OrderStatus.Confirmed => "Confirmado"
    OrderStatus.Shipped => "Enviado"
    OrderStatus.Cancelled(reason) => "Cancelado por {reason}"
  }
}

test "explica la cancelación" {
  assert describe(OrderStatus.Cancelled("duplicado")) == "Cancelado por duplicado"
}
```

### Modelos y restricciones

Un modelo con identificador puede guardarse en SQLite. `@unique` exige valores distintos, `@index` crea un índice y `where` restringe los valores admitidos.

```smoke
model Task {
  id: String
  @unique slug: String
  @index category: String = "General"
  title: String where len(title) >= 1
  done: Bool = false
}

test "la tarea nueva empieza pendiente" {
  let task = Task(id: "t1", slug: "leer", title: "Leer la guía")
  assert !task.done
  assert task.category == "General"
}
```

Un campo `@ref(Product, cascade)` referencia un producto y permite eliminar en cascada sus registros relacionados. Elige `restrict` para impedir la eliminación si hay referencias. Usa `set_null` con una referencia opcional si debe conservarse la fila relacionada.

### Migraciones incrementales

```bash
smoke migrate examples/migrations/after.ae --from examples/migrations/before.ae --json
smoke migrate examples/migrations/after.ae --from examples/migrations/before.ae --dialect postgres --out migrations/
```

Cada entrada debe resolver sus propios módulos de la versión correspondiente.
El compilador compara ambos programas sin conectarse a una base de datos. Con
`--from` genera un plan incremental. Sin ese argumento sigue generando el esquema
inicial completo. La herramienta MCP `smoke_migrate` acepta los mismos archivos
en `file` y `from`, además de `dialect`.

| Estado | Resultado |
| --- | --- |
| `ready` | SQL transaccional de una sola aplicación. Las tablas nuevas se crean antes de añadir referencias desde tablas existentes. |
| `unchanged` | No hay operaciones DDL que emitir. No se escribe ningún archivo. |
| `blocked` | `blockers` enumera los motivos. La CLI termina con error y MCP devuelve `isError`. No se emite SQL parcial. |

Se admiten tablas, índices normales, columnas opcionales con valor inicial nulo y
campos obligatorios con literales de texto, número o booleano. El SQL incluye
esos valores predeterminados. Los cambios de tipo, borrados, posibles renombrados,
cambios de unicidad, referencias existentes y rellenos que requieren evaluar
expresiones o restricciones necesitan revisión manual. Para un campo obligatorio
sin valor inicial, añade primero un campo opcional, completa los datos y valida
la restricción antes de imponerla mediante una migración revisada.

Las huellas `from_fingerprint` y `fingerprint` identifican el DDL inicial que
generaría esta versión del compilador para cada entrada. No inspeccionan el
esquema instalado ni verifican los datos JSON anidados o los cambios en reglas
`where` de campos existentes. Revisa el esquema real antes de ejecutar el SQL.
Aplica el archivo una sola vez, antes de iniciar el servidor actualizado, con un
cliente que se detenga ante el primer error y revierta la transacción. El
arranque automático de SQLite es una vía independiente y puede haber aplicado
ya parte de los cambios.

El generador solo crea tablas para modelos sin parámetros de tipo con `id: String` o `id: Id<T>`.
El DDL inicial de SQLite incluye la columna reservada `_seq` para el orden de
inserción. Las bases creadas con SQL antiguo que carezcan de esa columna
requieren una adaptación manual. Un plan incremental no reconstruye el orden
histórico.

### Contratos JSON para agentes

```bash
smoke schema apps/ai-studio.ae --model Insight
smoke schema apps/shop.ae --model OrderStatus --out status.schema.json
```

La herramienta MCP `smoke_schema` acepta `file` y `model`. Tanto la CLI como MCP
devuelven JSON Schema 2020-12. La raíz puede ser un `model` o un `enum`.
Las referencias en `$defs` incluyen solo los tipos alcanzables, incluso cuando
hay ciclos. OpenAPI reutiliza las mismas reglas con referencias a
`#/components/schemas/` y conserva los metadatos de claves foráneas.

- `ai.extract("Insight", texto)` añade el esquema de entrada al mensaje del sistema. El nombre debe ser un literal de un modelo declarado. El decodificador comprueba la respuesta y devuelve `Err` si falla alguna regla.
- Los campos con valor por defecto pueden omitirse. El esquema omite los valores y las expresiones de inicialización. Para `Option<T>`, envía el valor directo, `null` o, en un campo de modelo, omite la propiedad. El decodificador también admite las representaciones internas `Some` y `None`.
- `Map<T>` y `Map<String, T>` validan cada valor como `T`. Al recompilar, un valor incompatible en `Map<T>` produce un error de decodificación. Las variantes simples se envían como cadenas y las variantes con datos como `{"_tag":"Cancelled","value":"motivo"}`.
- Las comparaciones numéricas con literales, las longitudes de listas y las conjunciones con `&&` generan límites en el esquema. En `Insight`, `priority >= 1 && priority <= 5` genera `minimum: 1` y `maximum: 5`.
- `x-aether-runtime-check: true` indica que el esquema solo expresa parte de la regla. Por ejemplo, `len` cuenta unidades UTF-16 en las cadenas y JSON Schema cuenta puntos de código. El compilador emite límites conservadores y mantiene la comprobación exacta de `where` al decodificar.

### Servicios y transacciones

Este servicio reserva existencias. Si la cantidad no es válida o supera las disponibles, devuelve un error. `db.transaction` revierte las escrituras cuando el resultado es `Err`.

```smoke
model Product {
  id: String
  stock: Int
}

service Inventory {
  fn reserve(id: String, qty: Int) -> Result<Product, String> uses [db.read, db.write] {
    db.transaction(() => {
      let p = db.find("Product", id).ok_or("Producto desconocido")?
      if qty < 1 || qty > p.stock { return err("Cantidad no disponible") }
      db.patch("Product", id, stock: p.stock - qty).ok_or("Error al reservar")
    })
  }
}

test "solo descuenta reservas válidas" {
  db.insert("Product", Product(id: "p1", stock: 5))
  assert Inventory.reserve("p1", 2).is_ok()
  assert Inventory.reserve("p1", 4).is_err()
  let p = db.find("Product", "p1").unwrap()
  assert p.stock == 3
}
```

- `db.find` devuelve `Option`. `ok_or` permite convertir la ausencia en un error. `?` propaga el error a la función que llama.
- Usa `db.where` para filtrar, `db.first` para obtener la primera coincidencia y `db.count` para contar resultados.
- Las vistas pueden recargar sus datos con `on_live [Product]` tras una escritura confirmada. El servidor usa `/_aether/events` para estos avisos.

### Datos externos y JSON

Usa `json.decode` para convertir texto en un modelo. En esta prueba `net.mock` responde sin acceder a un servidor externo.

```smoke
model Article {
  id: String
  title: String
}

fn fetch_article() -> Result<Article, String> uses [net] {
  let body = net.get("https://example.test/article")?
  json.decode("Article", body)
}

test "lee un artículo" {
  net.mock("https://example.test/article", 200, r#"{"id":"a1","title":"Smoke"}"#)
  assert fetch_article().unwrap().title == "Smoke"
}
```

Lee la configuración del servidor con `env.get` o `env.require` y declara `uses [env]`. Para llamar a un módulo JavaScript, declara su firma y efectos con `extern fn`. Revisa la implementación del módulo antes de ejecutarlo.

### Vistas para web y móvil

El estado de la vista guarda el texto. `bind` lo mantiene sincronizado con el campo y `derived` recalcula la longitud. Ejecuta `smoke dev demo.smoke` para ver el contador.

```smoke
view HomePage() uses [ui] {
  state note: String = ""
  derived count = note.len()

  render {
    Page(title: "Notas", theme: "focus") {
      Column(gap: 16, width: "lg") {
        Textarea(value: bind note, rows: 3, max_length: 400, label: "Nota")
        Text("{count} / 400")
      }
    }
  }
}

route "/" -> HomePage
```

`smoke help ui` enumera los componentes disponibles. Usa `smoke help ui Textarea --es` para comprobar sus propiedades. El diagnóstico `E0137` identifica valores de diseño incompatibles, trazados SVG literales incorrectos y operaciones no admitidas en una fórmula de color. Las capacidades `device.*` requieren probar el comportamiento en el dispositivo elegido.

### Temas compartidos

Desde `1.5.0-dev.2`, `theme` declara un conjunto de valores de diseño en el nivel superior de un módulo. El nombre distingue mayúsculas de minúsculas y debe ser único entre los módulos cargados. Los nombres `focus`, `store`, `dark`, `ocean` y `docs` están reservados para los temas integrados. Para reutilizar una declaración, importa el módulo que la contiene.

```smoke
theme Claro { primary: "#124951" }
theme Noche { primary: "#8DECCF" background: "#081731" motion: "spring" }

view Inicio() uses [ui] {
  state noche: Bool = false
  render {
    Page(theme: if noche { "Noche" } else { "Claro" }) {
      Motion() { Heading("Orilla") }
      Button(label: "Cambiar tema", on_click: () => { noche = !noche })
    }
  }
}

route "/" -> Inicio
```

Todos los campos son opcionales. Los colores se escriben como cadenas `"#RRGGBB"`. Las medidas son números enteros en píxeles CSS o unidades lógicas de React Native.

| Campo | Valores admitidos | Si se omite |
|---|---|---|
| `primary` | Color de acento y botones principales | `#55368A` |
| `on_primary` | Color del texto sobre el botón principal | Blanco o negro según el contraste con `primary` |
| `background` | Color del fondo | `#F8F8FC` |
| `surface`, `text`, `muted`, `border` | Colores de tarjetas, texto, texto secundario y bordes | Paleta clara u oscura según la luminancia del fondo |
| `font` | `"system"`, `"serif"`, `"mono"` o una familia instalada, hasta 80 bytes con letras, números, espacios, guiones y guiones bajos | `"system"` |
| `font_size` | 8 a 96 para texto base | 16 |
| `title_size` | 8 a 160 para `Heading` | 32 |
| `spacing` | 0 a 256 para separación de elementos y relleno de tarjetas | 16 |
| `radius` | 0 a 999 para las esquinas de tarjetas, campos y botones | 12 |
| `motion` | Un efecto válido de `Motion` | `"rise"` |
| `duration` | 16 a 120000 milisegundos | Duración propia del efecto |

Coloca `Page` en la raíz de `render` de cada pantalla. `Page(theme: ...)` acepta una expresión de tipo `String`. La forma breve `page Home(theme: "Claro")` usa una cadena literal. Una vista hija hereda los estilos y los valores de `Motion` de la pantalla. Cada propiedad explícita, por ejemplo `gap: 8` o `Motion(duration: 900)`, reemplaza solo su valor correspondiente. Se respeta la preferencia del sistema de reducir movimiento. Las fuentes personalizadas deben estar disponibles en el dispositivo. El compilador no descarga fuentes.

En web y macOS, el tema define variables de CSS como `--accent`, `--on-primary`, `--bg`, `--surface`, `--text`, `--muted`, `--surface-border`, `--spacing` y `--radius`. Las hojas importadas se cargan después y siguen las reglas normales de la cascada. En iOS y Android, Smoke genera estilos nativos una vez por tema.

`E0052` señala un campo desconocido, un valor inválido o una declaración duplicada. `E0053` identifica una referencia literal desconocida, también dentro de ramas de `if` y `match`. Un nombre calculado que no se reconoce durante la ejecución usa `dark`. `context --json` enumera los nombres declarados en `themes` y `outline --json` añade el archivo y la línea de cada declaración.

### CSS en web y escritorio

Con `import "./styles.css"` se carga una hoja global. Los componentes integrados que generan un elemento aceptan una propiedad `class` de tipo `String`. Por ejemplo, `Heading("Luna", class: "titulo")` añade la clase `titulo` al encabezado. `Slot` inserta sus hijos sin crear un elemento propio. En una vista reutilizable, pasa la clase como parámetro de tipo `String` con un nombre como `estilo` y usa `class: estilo` en el elemento que quieras personalizar.

- **Organización.** Empieza por una hoja. Al dividirla, importa cada archivo desde un módulo local de la app. Usa una clase raíz por pantalla y selectores como `.lectura .titulo` para evitar que una regla afecte a otras vistas. Los nombres internos `ae-*` pueden cambiar.
- **Carga.** Las rutas parten del archivo que importa y deben resolver a un archivo `.css` UTF-8 dentro de la carpeta de la entrada. El compilador recorre las importaciones en profundidad, incluye una sola copia por ruta canónica y conserva el orden de la primera aparición. Las importaciones de CSS son locales, sin alias, símbolos ni dependencias de paquetes.
- **Cascada.** Tras los estilos de Smoke se añaden las hojas de la app. Se aplican la especificidad y el orden normales de CSS. Los valores de diseño explícitos que generan estilos en línea, como `Column(gap: 12)`, tienen prioridad sobre las reglas ordinarias. Omite el valor si quieres controlarlo desde CSS.
- **Estado.** Una sola cadena admite varias clases, por ejemplo `class: if favorito { "libro marcado" } else { "libro" }`. El cambio se aplica al mismo elemento y conserva las clases base. En `page` abreviado solo se admite una cadena literal.
- **Salidas.** `web` y `desktop` escriben `styles.css`. Con `--minify` se compactan los estilos del compilador y se conserva el CSS de la app. `mobile` usa los estilos nativos de React Native e ignora las clases web. Los destinos comparten las comprobaciones de tipos y archivos.
- **Límites.** El navegador interpreta las reglas. El compilador no valida los selectores, no procesa `@import` de CSS ni copia recursos referenciados por `url()`. Para combinar hojas usa varias declaraciones `import` en Smoke. Las URL relativas de la web se resuelven desde la hoja generada. La app local de macOS restringe los recursos externos.
- **Herramientas.** `smoke context --json` incluye `stylesheets` en orden de carga. `smoke dev` vigila las hojas. `E0041` señala un archivo ausente o ilegible, `E0047` una importación CSS no permitida, `E0111` un tipo incompatible y `E0131` un nombre de propiedad no admitido o una clase duplicada.

### Animaciones y dibujo

`Motion` envuelve una vista o un grupo de componentes. Los tiempos se expresan en milisegundos. Cada animación empieza al montar el grupo. Cambiar `key` lo vuelve a montar y reinicia también el estado local de sus hijos. Una actualización de texto con la misma clave conserva el movimiento.

| Efecto | Comportamiento | Significado de `amount` |
| --- | --- | --- |
| `rise`, `slide` | Entrada vertical u horizontal | Desplazamiento inicial, 22 por defecto |
| `bounce` | Caída y tres rebotes cada vez menores en 780 ms | Altura inicial, 22 por defecto |
| `spring` | Entrada vertical con resorte amortiguado de 780 ms | Desplazamiento inicial, 22 por defecto |
| `flip` | Entrada con perspectiva al montar una vista o cambiar su clave | Sin parámetro |
| `fade`, `pop` | Entrada por opacidad o escala con rebote | Sin parámetro |
| `float`, `drift` | Ciclo vertical u horizontal | Recorrido de ida, 10 por defecto |
| `sway` | Oscilación alrededor del centro | Grados, 4 por defecto |
| `breathe` | Crece y vuelve a la escala inicial | Porcentaje, 6 por defecto |
| `spin`, `twinkle` | Giro continuo o pulso de luz | Sin parámetro |

- `effect` por defecto es `rise`. `duration` va de 16 a 120000. El valor inicial es 520 para entradas salvo `spring` y `bounce`, y 4200 para ciclos completos. `delay` va de 0 a 120000 y solo se aplica al inicio.
- `amount` acepta enteros de −360 a 360. Las traslaciones se miden en píxeles CSS en web y puntos independientes de la densidad en móvil. Un signo negativo invierte la dirección.
- `paused: true` congela el movimiento. Al volver a `false` continúa desde la misma fase. Si el sistema pide reducir movimiento, se muestra el contenido estático. Usa la opción `paused` en bucles largos para que la persona tenga un control propio.

`Solid` proyecta un poliedro con perspectiva y sombreado. Admite `kind` con `crystal`, `cube`, `diamond` o `torus`, `particles` de 0 a 160, `speed` de −180 a 180 grados por segundo, `paused`, `alt` y `key`. Al arrastrar se controlan dos ejes. La velocidad de giro después de soltar decae de forma exponencial. En pausa y con movimiento reducido se permite el giro manual. Consulta `examples/orbita.smoke`.

### Matemáticas y movimiento

Las funciones puras de `math` y `physics` aceptan `Int` o `Float` por posición. Se pueden usar en la consola, en una vista o en una prueba. No requieren declarar efectos.

- `math.pi()` devuelve π. `math.sin(ángulo)` y `math.cos(ángulo)` usan radianes. `math.atan2(y, x)` devuelve el ángulo del vector en radianes. `math.sqrt(x)` calcula la raíz cuadrada. Un valor negativo produce `NaN` fuera de `Shader.field`.
- `math.lerp(inicio, fin, t)` interpola dos números. Para `t = 0.5` devuelve su punto medio. Fuera de [0, 1] extrapola.
- `physics.fall(y, velocidad, gravedad, segundos)` calcula `y + velocidad * segundos + gravedad * segundos² / 2`. En un lienzo el eje vertical crece hacia abajo. Para impulsar una esfera hacia arriba, usa velocidad inicial negativa y gravedad positiva.
- `physics.bounce(y, velocidad, gravedad, suelo, restitución, segundos)` devuelve la posición vertical con rebotes. Usa las unidades de `fall`. El suelo limita el centro del cuerpo. La restitución se limita al intervalo de 0 (se detiene) a 1 (elástico). El tiempo negativo se evalúa en cero. Sin gravedad hay a lo sumo un impacto.
- `physics.hit(x1, y1, radio1, x2, y2, radio2)` devuelve `Bool` e incluye el contacto tangencial. Usa el valor absoluto de cada radio. Calcula la intersección en ese instante. La aplicación decide cómo responder al contacto. En movimientos rápidos puede hacer falta calcular pasos intermedios.

```smoke
test "altura y contacto" {
  assert math.lerp(10, 20, 0.5) == 15.0
  assert physics.fall(384, -640, 640, 1) == 64.0
  assert physics.bounce(384, -640, 640, 384, 1, 3) == 64.0
  assert physics.hit(0, 0, 2, 5, 0, 3)
}
```

### Canvas y tiempo de animación

`Canvas` dibuja las capas en orden. Sus dimensiones son píxeles lógicos, de 1 a 4096 en cada eje. Por defecto mide 960 × 540, con `duration: 10000` ms y `fps: 30`. Acepta ciclos de 16 a 120000 ms y de 1 a 60 fotogramas por segundo. También admite `background`, `alt`, `key`, `class` (web), `paused` y `time`. El instante opcional `time` se limita a la duración y fija un fotograma, incluso en pausa. Sin `time`, la vista respeta la preferencia de movimiento reducido y detiene el reloj al ocultarse.

```smoke
view Orbita() {
  render {
    Canvas(duration: 6000, fps: 30, alt: "Luna en movimiento") {
      Circle(x: 480 + 340 * math.cos(seconds * math.pi() / 3),
        y: 270, radius: 38, fill: "#FFF7D1")
    }
  }
}
route "/" -> Orbita
```

El cuerpo introduce tres variables de solo lectura. `frame_ms: Int` trunca los milisegundos del fotograma, `seconds: Float` conserva los segundos fraccionarios y `progress: Float` indica el tiempo dividido entre la duración. El primer fotograma empieza en 0. El ciclo no repite el extremo final. Para que no haya saltos, define posiciones coincidentes en los dos extremos.

- `Circle(x, y, radius)`, `Rect(width, height)` y `Line(x1, y1, x2, y2)` usan argumentos con nombre y coordenadas enteras o decimales. En `Rect` el origen predeterminado es (0, 0). Usan `stroke`, `weight` y `opacity`. Los círculos y rectángulos también admiten `fill` y `end`.
- `Shape(path: ...)` acepta trazados SVG. El compilador valida los literales. Una ruta calculada en ejecución sigue siendo responsabilidad de la aplicación.
- `Shader(kind: "aurora")` admite `aurora`, `ocean` y `plasma` con `color`, `accent`, `speed` e `intensity`. El entorno elige WebGL cuando está disponible. Para vídeo se usa la variante por CPU. Puede haber diferencias visuales.
- `Shader(field: 0.5 + 0.5 * math.sin(6 * u + seconds), color: "#161642", accent: "#59F6CE")` calcula una mezcla de dos colores. Las coordenadas `u` y `v` van de 0 a 1 desde la esquina superior izquierda y se evalúan en el centro de cada píxel. El resultado se recorta a ese intervalo. Solo en `field`, una división por un valor absoluto menor de 0,000001 y una raíz negativa devuelven cero. Puedes combinar nombres numéricos, números, `+ - * /`, `abs`, `min`, `max`, `math.pi()`, `math.sin`, `math.cos`, `math.sqrt`, `math.lerp` y `math.atan2`. El límite es de 64 instrucciones y 24 entradas numéricas por expresión. Usa `derived` para precalcular constantes. `kind`, `speed` e `intensity` se reservan para los efectos predeterminados. La versión WebGL 2 usa la resolución del lienzo. El cálculo por CPU genera hasta 480 × 360 muestras y escala la imagen al lienzo.
- `Particles(kind: "snow")` admite `snow`, `rain`, `stars` y `sparks`. Ajusta `count` de 0 a 2000, `seed` de 0 a 65535, `size` de 1 a 100, `wind` y `gravity` de −1000 a 1000, `speed` de 0 a 300, `opacity` de 0 a 100 y `color`.
- En los efectos predeterminados, `speed: 100` mantiene el tiempo normal y `speed: 0` fija el efecto. La intensidad de `Shader` empieza en 80. El viento y la gravedad se expresan como porcentajes del movimiento natural de cada tipo. La gravedad de las estrellas es cero por defecto. Las chispas salen del borde inferior y pueden rebotar hasta tres veces. La gravedad negativa cambia el origen al techo.
- El motor funde los efectos predeterminados con el inicio del siguiente ciclo durante el último cuarto, con un máximo de 1,25 segundos. El movimiento sigue hacia delante y conserva la semilla. Para las fórmulas de `field` y las formas que dibujes tú, haz coincidir los extremos de la trayectoria.
- Admite `if`, `for`, `if let` y `match` para decidir qué dibujar. Los controles de interfaz van fuera del lienzo. En Expo, el código de la aplicación calcula las capas y una WebView local las dibuja. La velocidad efectiva depende del dispositivo.

`smoke video app.smoke --out clip.mp4` usa el estado inicial. La opción `--audio pista.mp3` requiere un archivo local y FFmpeg con AAC. Se codifica la primera pista en AAC a 192 kb/s, con recorte o silencio hasta la duración del vídeo. Sin la opción el vídeo carece de pista de audio. La salida tiene `ceil(duration * fps / 1000)` fotogramas. Si las dimensiones son impares, añade un píxel al borde correspondiente para H.264. El destino se crea al terminar y debe estar libre. Consulta la [guía de grabación](SMOKE.md#exporta-un-mp4).

### Paisajes

`Landscape` dibuja una escena 16:9 con un ciclo de 20 segundos. Las olas reflejan el cielo y la costa del fotograma actual. Se usa como elemento sin hijos, con argumentos por nombre. Admite `alt` para describir el paisaje, `key` para reiniciar la instancia y `class` para estilos web. En un recorte con CSS, `--landscape-position` controla el punto de encuadre. Consulta el [ejemplo Norte](SMOKE.md#luz-del-norte).

| Propiedad | Valores | Predeterminado |
| --- | --- | --- |
| `sky` | `"aurora"`, `"night"` o `"dawn"` | `"aurora"` |
| `terrain` | `"fjord"`, `"islands"` u `"open"` | `"fjord"` |
| `wind` | Entero de 0 a 100, amplitud del oleaje | 42 |
| `intensity` | Entero de 0 a 100, brillo de la aurora | 78 |
| `village` | Booleano, muestra las cabañas y las luces si hay costa | `true` |
| `seed` | Entero de 0 a 65535, determina las variaciones del paisaje | 17 |
| `speed` | Entero de 0 a 300, porcentaje de velocidad | 100 |
| `paused` | Booleano, conserva el instante actual | `false` |
| `time` | Entero de 0 a 20000, fija el instante en milisegundos | Ausente |

Los literales inválidos producen un diagnóstico. El motor limita los números dinámicos a su intervalo y usa el valor predeterminado para opciones de texto desconocidas. `time` tiene prioridad sobre la reproducción. Los instantes 0 y 20000 coinciden. Con `speed: 0` o la preferencia de reducir movimiento, el reloj se detiene. Los cambios de cielo se funden durante 850 ms en reproducción y son inmediatos en pausa.

El navegador y la app de escritorio dibujan en Canvas 2D. Expo incorpora `react-native-webview` solo al usar `Landscape`. El reproductor intenta dibujar hasta 30 fotogramas por segundo y reduce la resolución si el trabajo por cuadro supera el presupuesto repetidamente. La frecuencia efectiva depende del dispositivo.

`Scene` superpone capas en orden de dibujo. `width` y `height` son enteros de 1 a 10000 y definen las coordenadas y la proporción. Ambos valen 1000 por defecto. El lienzo se adapta al ancho disponible. `alt` describe la escena completa. Coloca los botones fuera del dibujo. El tema opcional `ocean` usa una paleta azul marino y menta.

```smoke
view Faro() uses [ui] {
  render {
    Page(title: "Faro", theme: "ocean") {
      Scene(width: 160, height: 90, alt: "Un destello sobre el mar") {
        Shape(path: "M0 0H160V90H0Z", fill: "#071632", end: "#216B85")
        Motion(effect: "twinkle", duration: 2200) {
          Shape(path: "M80 22L84 40L102 45L84 50L80 68L76 50L58 45L76 40Z", fill: "#FFF2B5")
        }
      }
    }
  }
}
route "/" -> Faro
```

`Shape` usa un trazado SVG en `path`. `fill`, `end` y `stroke` admiten `#RRGGBB` o `none`. `end` activa un degradado vertical. `opacity` va de 0 a 100 y `weight` de 0 a 1000. Para mover varias figuras juntas, inclúyelas en un solo `Motion`. Extiende las olas o fondos más allá de los bordes cuando se desplacen. En móvil el compilador incluye `react-native-svg` al usar `Scene` o `Shape`. `Motion` por sí mismo utiliza React Native Animated.

### Archivos en web y móvil

`FileUpload(label: "Adjuntar", accept: "image/*,.pdf", on_upload: recibido, on_error: fallo)` selecciona un archivo. `accept` admite tipos MIME, familias y extensiones separados por comas. El selector móvil usa [Expo DocumentPicker](https://docs.expo.dev/versions/latest/sdk/document-picker/). Las extensiones se comprueban después de elegir. El filtro orienta la selección en el cliente. Valida permisos y contenido en tu servidor antes de exponer archivos de usuarios.

El cliente envía `multipart/form-data` a `POST /_aether/upload`. El límite de 5 MiB se aplica al archivo y se reservan hasta 16 KiB adicionales para la envoltura. `on_upload` recibe la ruta relativa `/_aether/files/...`. `Image` y `Avatar` en móvil resuelven estas rutas con la dirección de la API. `on_error` es opcional. La cancelación no llama a ninguno de los dos controladores.

Por defecto las cargas son públicas. `SMOKE_UPLOAD_ACCESS=private` exige un token Bearer para subir y descargar. La ruta pertenece al usuario autenticado. Un cambio de modo no migra los archivos previos. Consulta [Archivos privados](SMOKE.md#archivos-privados).

### Rutas HTTP y tareas programadas

Un segmento literal tiene prioridad sobre un parámetro en la primera posición en que difieren. Puedes declarar `/items/:id` antes de `/items/new` y abrir `/items/new` sin capturar `new` como identificador. Se compara por segmento y se ignora la barra final. `/items/:id` y `/items/:slug/` son equivalentes. El compilador rechaza la segunda ruta para el mismo método HTTP o el mismo enrutador de vistas.

- En una ruta de lectura, los parámetros de consulta son obligatorios salvo que los declares como `Option<T>`. Para los segmentos y la consulta, `Int` exige un entero decimal representable de forma segura en JavaScript y `Bool` acepta `true`, `false`, `1` o `0`. Las entradas inválidas devuelven HTTP 400. Si la ruta existe para otro método, se devuelve 405 con `Allow`.
- En REST, el resultado exterior `Some(valor)` u `Ok(valor)` envía el valor directamente. `None` devuelve 404. RPC conserva las variantes en `result`. Envía `Content-Type: application/json` y un objeto `{"args":[...]}` con los argumentos en orden.
- En una ruta manual `@post`, `@put` o `@patch`, si el único parámetro fuera de la ruta es `body: String` se recibe el cuerpo crudo. Si es un modelo, una lista o un mapa, el cuerpo JSON es ese valor, sin otro objeto alrededor. Un `enum` solo puede venir de las dos formas. Si hay más campos, `body` se lee del objeto JSON. Un `api Modelo { crud }` siempre espera campos JSON, incluso con un único campo llamado `body`.
- El constructor comprueba los campos obligatorios tanto por nombre como por posición. Las restricciones `where` se aplican a las copias tipadas con `.with(...)` y a las escrituras. Una restricción incumplida se comunica con HTTP 400 y un valor `@unique` duplicado con 409. Una modificación fallida conserva la fila anterior.

En `--target edge` los encabezados y la identidad pertenecen a cada petición. Desde `1.5.0-dev.3` las sesiones de desarrollo usan identificadores opacos que duran como máximo 24 horas y se guardan en memoria en una sola instancia. Los tokens anteriores dejan de funcionar. Es necesario volver a iniciar sesión tras actualizar, al reiniciar o al cambiar de instancia. Los datos, la caché y los límites de frecuencia de Edge también son locales a la instancia. `auth.hmac_sha256` funciona igual que en el servidor. `auth.hash_password` y `auth.verify_password` necesitan un servidor, y el build lo indica.


El parámetro `:id` de la ruta corresponde al argumento de la función. `@every` recibe un intervalo en segundos y `@cron` una expresión de cinco campos. Las tareas programadas se declaran sin parámetros.

```smoke
model Product {
  id: String
  name: String
}

service Catalog {
  @get "/api/products/:id"
  fn get_product(id: String) -> Result<Product, String> uses [db.read] {
    db.find("Product", id).ok_or("Producto desconocido")
  }

  @every 60
  fn heartbeat() uses [log] { log.info("Activo") }

  @cron "0 9 * * *"
  fn daily_summary() uses [log] { log.info("Resumen diario") }
}

test "informa si el producto no existe" {
  assert Catalog.get_product("p1").is_err()
}
```

Consulta las operaciones con `smoke openapi demo.smoke`. Las rutas de ejemplo son públicas y el prefijo `/_aether/` está reservado para el servidor.

### Operaciones frecuentes
- **Raw strings:** `r"..."` y `r#"{"a": 1}"#` sin interpolación ni escapes.
- **Map literals:** `{ "k": v }` y mapa vacío `{}` con `m["k"]`, `.get(k)->Option`, `.has(k)`, `.keys()`, `.values()`.
- **Bucles & stdlib `snake_case`:** `while cond {}`, `break`, `continue` (`E0406` fuera de bucles), `.is_empty()`, `.first()`, `.last()`, `.to_lower()`, `.to_upper()`, `.starts_with()`, `.ends_with()`, `.unwrap_or(def)`.
- **Seguridad & FS:** `auth.hash_password` / `auth.verify_password` (`crypto.scryptSync` + `timingSafeEqual`, `uses [secrets]`) y `fs.read_text` / `fs.write_text` / `fs.exists` / `fs.delete` sandboxed en `.aether-data/files/` (en memoria durante `smoke test`).

### Contexto del proyecto y servidor HTTP
- **Relaciones `@ref` y Migraciones (`v0.10`):** `db.children("Child", "fk_field", parent_id) -> List<Child>`, `db.parent("Parent", fk_id) -> Option<Parent>` y `smoke migrate <file.smoke> [--out migrations/]` (DDL SQLite idempotente ordenado topológicamente con huella `sha256:`).
- `smoke context demo.smoke --json` y `smoke_context` resumen archivos, paquetes, diagnósticos, servicios y vistas. El tamaño depende del proyecto.
- `smoke build --minify` reduce los archivos JS y CSS. Mide el resultado de tu proyecto con `smoke bench`.
- **OpenAPI 3.1.0 + Explorer interactivo (`v0.8`):** todo servidor expone `GET /_aether/openapi.json` y `GET /_aether/docs` sin dependencias externas; disponibles también vía `smoke openapi <file.smoke> [--out]` y MCP `smoke_openapi`, más diagnóstico local con `smoke doctor [--json]`.
- **Políticas declarativas (`v0.8`):** `@rate_limit <rpm>` (ventana deslizante por IP con `429` + `Retry-After`) y `@cache <ttl_secs>` (invalidación automática ante escrituras en `db`, cabecera `X-Aether-Cache: HIT|MISS`), más cabeceras de seguridad y logs JSON opcionales (`AETHER_LOG=json`).
- **Integridad relacional & DB (`v0.7.2`):** `@ref(Model[, restrict|cascade|set_null])` en SQLite (`PRAGMA foreign_keys = ON`) y JSON fallback, junto a `db.exists`, `db.patch` y `db.delete_where`.
- **Runtime universal y Webhooks (`v0.7.1`):** `log`, `rand`, `time.now`/`time.iso` en Server/Web/Mobile, rangos inclusivos (`..=`), `list.find` (`Option<T>`), `reduce`, `flat_map`, `sum`, `unique`, `parse_int`, `parse_float`, `map.set`/`remove`, `auth.hmac_sha256`/`timing_safe_eq` y `http.header`/`method`/`path`/`ip`.

### `route` & `test`

En web, los controles se identifican por su posición en el código y el elemento de la lista. Puedes seguir usando `key` para indicar una identidad explícita. Una reconexión del flujo de eventos vuelve a ejecutar `on_live` para actualizar la vista. El bloque `optimistic` restaura el estado local ante `Err`, `None`, una excepción o una salida anticipada con `?`. La copia de estado es superficial y no deshace efectos externos.

`test --json` agrupa los mensajes de consola en `results[].logs` cuando los hay. En un proyecto de confianza, `verify --json` detiene la compilación ante un error y devuelve el informe de pruebas si fallan. Si todo pasa devuelve `tests_passed` y `artifacts`.

- `route "/product/:id" -> ProductPage` valida parámetros en compilación (`E0132`).
- `test "nombre" { ... }` corre en SQLite `:memory:` aislado por test con `auth.act_as(...)`, `env.set(...)`, `http.set_header(...)`, `fs.*` en memoria y `net.mock(...)`.

---

## 3. Historial de funciones

Las siguientes notas agrupan las funciones por versión. Para consultar los comandos y parámetros de tu instalación, ejecuta `smoke help --es`.

### Versión 1.0

1. **UI Optimista declarativa (`optimistic { ... }`):** captura instantáneamente el estado reactivo de la vista (`view`), actualiza la vista antes de recibir la respuesta, y revierte automáticamente el estado ante cualquier `Err` (`E0310` impide su uso fuera de `view`).
2. **WebSockets bidireccionales y presencia (`on_channel` + `realtime.*`):** motor RFC 6455 sin dependencias en Node 24 y `Bun.serve` nativo en Bun en el mismo puerto (`/_aether/ws?channel=...`, `/_aether/ws/publish`, `/_aether/ws/stats`), con `realtime.publish(ch, msg)`, `realtime.presence(ch)` y `on_channel "room" (msg: String) { ... }` en Web y Mobile.
3. **Target Web-Standard Edge (`--target edge`):** compila servicios, REST, OpenAPI 3.1, `@cache`, `@rate_limit` y relaciones `@ref` a `edge/worker.mjs` + `wrangler.toml` con **cero imports `node:*`** listo para Cloudflare Workers, Deno Deploy y Vercel Edge.
4. El ZIP incluye el archivo VSIX. Sigue la [guía de instalación en VS Code y Cursor](SMOKE.md#vs-code-y-cursor). Desde el repositorio, `bash scripts/pack-vsix.sh` genera el VSIX y `install.sh` instala el compilador localmente.

---

### Novedades en `v1.1.0`

1. **Stdlib nativa de IA y extracción tipada (`uses [ai]`):** efecto server-only `ai` (bloqueado en vistas vía `E0301` y sandboxeado en paquetes vía `E0309`), `ai.complete`, `ai.extract("Model", prompt)` con esquema inferido en tiempo de compilación (`E0115`) y validación completa de invariantes `where`, `ai.embed`, similitud coseno pura universal `ai.cosine(a, b)` y `ai.mock(pattern, response)` exclusivo para tests (`E0307`). Enrutamiento multi-proveedor sin dependencias para OpenAI/Ollama, Anthropic y Gemini en Node, Bun y Edge Workers.
2. **Observabilidad de producción:** cabeceras automáticas `X-Request-Id` y `Server-Timing: app;dur=...` en cada respuesta HTTP/RPC/Edge y endpoint `GET /_aether/metrics` (formato Prometheus 0.0.4 o `?format=json`).
3. **SEO, OpenGraph y SSR Shell compilado:** `web/index.html` incluye `<meta name="description">`, etiquetas OpenGraph, `<meta name="theme-color">`, favicon SVG inline sin 404, estilos críticos anti-FOUC y `<div id="app" data-ae-ssr="1">` pre-renderizado antes de hidratar.
4. **Benchmark integrado:** `smoke bench <file.smoke> [--iterations N] [--json]` + herramienta MCP `smoke_bench`.

---

### Novedades en `v1.2.0`

1. **Streaming de tokens de IA (`ai.stream`):** `ai.stream(prompt, channel:, on_token:, system:, model:)` transmite tokens SSE en vivo desde OpenAI/Anthropic/Gemini (o chunks determinísticos de `ai.mock`) directo a canales WebSocket (`on_channel`) y callbacks `on_token`.
2. **Búsqueda full-text, migraciones PostgreSQL y Turso/LibSQL Cloud Sync sin dependencias:** `db.search("Model", query, limit:, offset:)`, `smoke migrate --dialect postgres|sqlite` (`BIGINT`, `DOUBLE PRECISION`, `BOOLEAN`, `JSONB`, FKs), y sincronización write-through + hidratación inicial contra LibSQL `/v2/pipeline` vía `AETHER_DB_URL` + `AETHER_DB_TOKEN`.
3. **Uploads binarios y primitiva UI #33 (`FileUpload`):** `POST /_aether/upload` (binario raw, JSON base64 y `multipart/form-data`, límite 5 MiB) + `GET /_aether/files/:key` (inmutable con ETag 304 y protección contra traversal) + `FileUpload(label:, accept:, on_upload:)` en Web y Mobile.
4. **Empaquetador de despliegue en producción (`smoke deploy`) y herramienta MCP (`smoke_deploy`):** genera `Dockerfile`, `docker-compose.yml`, `fly.toml`, `render.yaml`, `wrangler.toml`, migraciones SQLite + PostgreSQL y builds minificados de 4 targets en un solo paso. Incluye app showcase full-stack [apps/ai-studio.ae](../apps/ai-studio.ae).

---

### Novedades en `v1.3.0`

1. **Colas de trabajo** con `@worker`, `@retries` y `queue.*`. Consulta [colas y workers](#colas-y-workers) para conocer la persistencia y los reintentos.
2. **Email transaccional sin dependencias (`email.*`):** `email.send(to:, subject:, body:, html?:, from?:)` con soporte Resend, SendGrid, Postmark y buzón local (`GET /_aether/mailbox` + `email.sent()`/`last_to()`/`last_subject()` en tests).
3. **Criptografía universal y cookies (`crypto.*` + `http.cookie`):** `crypto.sha256`, `base64_encode`/`decode`, `uuid` universales, cifrado autenticado **AES-256-GCM** (`crypto.encrypt`/`decrypt`, `uses [secrets]`) y `http.cookie(name)`.
4. **Gráficos SVG nativos (`Chart` #34) y `Accordion` (#35):** visualización responsiva bar/line/area sin librerías en Web (SVG VDOM) y Mobile (Expo).
5. **Clientes de TypeScript y Python**. `smoke sdk` y `smoke_sdk` generan clientes desde modelos y servicios. Para archivos `.smoke` puedes importar `SmokeClient` o conservar `AetherClient`. Si ya hay un tipo llamado `SmokeClient`, usa `AetherClient`. Con `--out sdk` los nombres de archivo predeterminados son `aether-client.ts` y `aether_client.py`. Puedes elegirlos pasando una ruta de archivo a `--out`.
