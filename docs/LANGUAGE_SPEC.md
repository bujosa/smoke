# Aether Language Specification (v0.4)

**Aether** (`.ae`) es un lenguaje de programación **full-stack (Backend, Web, Mobile)** diseñado desde cero para ser **extraordinariamente fácil de leer, escribir, refactorizar y verificar para agentes de IA y humanos**.

---

## 1. Filosofía: ¿Por qué Aether es "AI-Agent First"?

1. **Localidad de razonamiento (Cero magia implícita):**
   Cada función, servicio y vista declara sus efectos (`uses [...]`), contratos (`requires` / `ensures`) y tipos en su firma. Un agente nunca necesita adivinar si una función toca base de datos, red, secretos o UI.
2. **Sin "function coloring" (`async`/`await` invisible):**
   En Aether se llama `Store.checkout(...)` o `time.wait(1100)` de forma directa. El compilador analiza qué llamadas cruzan la red (RPC) o son asíncronas y genera `async`/`await` automáticamente en los targets que lo requieren (rechazando llamadas async dentro de `derived`/`render` con `E0304`).
3. **Sin `null` ni `undefined`:**
   Solo `Option<T>` (`some(x)` / `None`) y `Result<T, E>` (`ok(x)` / `err(e)`), con `match` exhaustivo (`E0120`), `if let`, y propagación temprana con `?` y `.ok_or("msg")`.
4. **Fronteras Server / Web / Mobile verificadas al compilar:**
   - Efectos server-only: `db.read`, `db.write`, `fs.read`, `fs.write`, `env`, `secrets`, `auth.user`, `auth.admin`.
   - Efectos client-only: `ui`, `storage.local`.
   - Efectos mobile-only: `device.camera`, `device.gps`, `device.haptics`, `device.push`, `device.biometrics`.
   - Efectos universales: `net`, `time`, `rand`, `log`.
   El compilador impide estáticamente usar `db.*` o `secrets` dentro de un `view` (`E0301`), o `ui` dentro de un `service` (`E0302`), y elimina funciones server-only de los bundles de cliente.
5. **Protocolo de Compilador para Agentes (`--json`):**
   - `aether spec`: referencia compacta de ~1,000 tokens pensada para entrar limpia en la ventana de contexto.
   - `aether check <file> --json`: diagnósticos estructurados con archivo exacto, span en bytes/líneas, explicación y `suggested_fixes` deterministas.
   - `aether fix <file> --json`: aplica automáticamente los `suggested_fixes` a través de proyectos de uno o múltiples módulos.
   - `aether outline <file> --json`: mapa semántico compacto multi-archivo con modelos, enums, endpoints RPC, vistas, rutas y rangos de líneas exactos por archivo.
   - `aether test <file> --json`: ejecuta tests inline con SQLite `:memory:` y auth limpio por test.

---

## 2. Primitivas Full-Stack del Lenguaje (v0.4)

### `import` (Sistema de módulos multi-archivo)
```aether
import "./shop/models.ae"
import "./shop/store.ae"
import "./shop/components.ae"
```
Soporta deduplicación de diamantes, detección de ciclos (`E0040`), archivos faltantes (`E0041`) y diagnósticos/outline/auto-fix con coordenadas exactas por archivo.

### `enum` + `match` exhaustivo (`E0120`)
```aether
enum OrderStatus {
  Confirmed
  Shipped
  Cancelled(String)
}
```
Variantes unitarias serializan como strings y exponen `Enum.values()`; variantes con payload transportan 1 valor tipado. `match` funciona tanto en expresiones como dentro de `render {}` con verificación exhaustiva obligatoria (`E0120`).

### `model` (Esquema compartido: Server + Web + Mobile)
```aether
model Task {
  id: String
  title: String where len(title) >= 1
  done: Bool = false
}
```
Genera validación automática de constraints `where`, valores por defecto, `.with(...)` inmutable y verificación gradual de tipos (`E0110`–`E0115`).

### `service` (Backend HTTP + RPC + SQLite WAL + Auth HMAC-SHA256)
```aether
service Store {
  fn admin_login(pin: String) -> Result<String, String> uses [secrets, net] {
    if pin.trim() != "aether-admin" {
      return err("PIN inválido")
    }
    ok(auth.issue_token("admin-1", "admin"))
  }

  fn restock() -> Result<List<Product>, String> uses [db.read, db.write, auth.admin, net] {
    // Enforced automatically via HTTP 401/403 + AsyncLocalStorage
    ok(db.all("Product"))
  }
}
```
- Persiste en **SQLite nativo (WAL)** vía `bun:sqlite` o `node:sqlite` (con fallback automático a JSON atómico) y cero paquetes npm.
- Expone `POST /_aether/rpc/<Service>/<method>` con límite de body 1 MiB (`413`), validación `application/json` (`415`) y verificación Bearer HMAC-SHA256 (`401`/`403`).

### `view` (Componentes con estado, `Slot()`, `match`/`if let` en `render`)
```aether
view Panel(title: String) uses [ui] {
  render {
    Card(padding: 16) {
      Text(title)
      Slot()
    }
  }
}

view ReviewComposer(product_id: String, on_posted: Action) uses [ui, net] {
  state author: String = ""
  state comment: String = ""

  fn submit() uses [ui, net] { ... }

  render {
    Panel(title: "Escribe una reseña") {
      Input(value: bind author, placeholder: "Tu nombre")
      Input(value: bind comment, placeholder: "Comentario", on_submit: submit)
      Button(label: "Publicar", on_click: submit)
    }
  }
}
```
- **Target Web:** Compila a HTML + CSS + JS con patching DOM keyed, ciclo de vida de estado por instancia de componente (`__compCtx`), motor de animaciones y router SPA History API.
- **Target Mobile:** Compila a React Native / Expo (`App.tsx`) con componentes React de nivel superior (`__Views.<Name>`) y stack router nativo.

### `route` (Enrutamiento multi-ruta con parámetros dinámicos)
```aether
route "/" -> ShopApp
route "/product/:id" -> ProductPage
```
Valida en compilación que los parámetros `:param` coincidan exactamente con los parámetros `String` de la vista destino (`E0132`). Navegación con `ui.navigate("/product/{id}")` y `ui.back()`.

### `test` (Verificación inline)
```aether
test "restock exige rol admin" {
  assert Store.restock().is_err()
  auth.act_as("admin-1", "admin")
  assert Store.restock().is_ok()
}
```

---

## 3. Roadmap hacia v0.5 – v1.0

1. **Base de datos avanzada:** Transacciones SQLite (`db.transaction { ... }`), queries filtradas/indexadas en SQL y migraciones automáticas derivadas de `model`.
2. **DX & Tooling:** Hot-reload con file watcher en `aether dev`, edición por símbolo (`aether edit --symbol`), y servidor MCP nativo (`aether mcp`).
3. **Real-Time & Interop:** Live Queries reactivas vía SSE/WebSockets, UI optimista declarativa (`optimistic`), y FFI tipado con paquetes npm vía `extern`.
