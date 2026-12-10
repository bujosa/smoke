# Aether Language Specification (v0.1)

**Aether** (`.ae`) es un lenguaje de programación **full-stack (Backend, Web, Mobile)** diseñado desde cero para ser **extraordinariamente fácil de leer, escribir, refactorizar y verificar para agentes de IA y humanos**.

---

## 1. Filosofía: ¿Por qué Aether es "AI-Agent First"?

1. **Localidad de razonamiento (Cero magia implícita):**
   Cada función y vista declara sus efectos (`uses [...]`), contratos (`requires` / `ensures`) y tipos en su firma. Un agente nunca necesita adivinar si una función toca base de datos, red o UI.
2. **Sin "function coloring" (`async`/`await` invisible):**
   En Aether el programador/agente escribe `Tasks.create(draft)` de forma directa. El compilador sabe qué llamadas cruzan la red (RPC) o hacen I/O y genera `async`/`await` automáticamente en los targets que lo requieren.
3. **Sin `null` ni `undefined`:**
   Solo `Option<T>` (`Some(x)` / `None`) y `Result<T, E>` (`Ok(x)` / `Err(e)`) con `match`.
4. **Fronteras Server / Web / Mobile verificadas al compilar:**
   - Efectos server-only: `db.read`, `db.write`, `fs.read`, `fs.write`, `env`, `secrets`, `auth.user`, `auth.admin`.
   - Efectos client-only: `ui`, `storage.local`.
   - Efectos mobile-only: `device.camera`, `device.gps`, `device.haptics`, `device.push`, `device.biometrics`.
   - Efectos universales: `net`, `time`, `rand`, `log`.
   El compilador impide estáticamente usar `db.*` dentro de un `view` (`E0301`) o `ui` dentro de un `service` (`E0302`).
5. **Protocolo de Compilador para Agentes (`--json`):**
   - `aether check <file> --json`: diagnósticos estructurados con código, span exacto en bytes/líneas, explicación y `suggested_fixes` (parches deterministas aplicables por un agente en 1 paso).
   - `aether outline <file> --json`: mapa semántico compacto (~5% de los tokens del código fuente) con modelos, endpoints RPC, vistas, estados, efectos y rangos de líneas.
   - `aether test <file> --json`: ejecuta tests inline junto al código con DB aislada por test.

---

## 2. Primitivas Full-Stack del Lenguaje

### `model` (Esquema compartido: Server + Web + Mobile)
```aether
model Task {
  id: String
  title: String where len(title) >= 1
  done: Bool = false
}
```
Genera validación automática de constraints `where`, valores por defecto y tipos compartidos entre backend, web y mobile.

### `service` (Backend API / RPC automático — `@server`)
```aether
service Tasks {
  fn create(title: String) -> Result<Task, String>
    uses [db.write]
    requires len(title.trim()) > 0
  {
    let task = Task(id: uid(), title: title.trim(), done: false)
    db.insert("Task", task)
    ok(task)
  }
}
```
Expone automáticamente `POST /_aether/rpc/Tasks/create` y genera clientes tipados en Web y Mobile sin escribir ni una línea de `fetch`, REST, OpenAPI ni serializers manuales.

### `view` (UI Reactiva Multi-plataforma — `@web` + `@mobile`)
```aether
view TaskApp() uses [ui, net] {
  state draft: String = ""
  derived is_valid = len(draft.trim()) > 0

  on_mount { ... }

  fn submit() uses [ui, net] { ... }

  render {
    Page() {
      Column(gap: 12) {
        Input(value: bind draft, placeholder: "Nueva tarea...")
        Button(label: "Guardar", on_click: submit)
      }
    }
  }
}
```
- **Target Web:** Compila a HTML + CSS + JS con patching DOM ligero sin dependencias ni trampas de `useEffect`.
- **Target Mobile:** Compila a React Native / Expo (`App.tsx`) conectado al mismo backend RPC.

### `route` (Enrutamiento declarativo)
```aether
route "/" -> TaskApp
```

### `test` (Verificación inline)
```aether
test "rechaza títulos vacíos" {
  assert Tasks.create("   ").is_err()
}
```

---

## 3. Ideas Avanzadas para Próximas Fases (Roadmap)

1. **Super-velocidad Web (mejor que React + Node):**
   - **Zero-Glue RPC + Streaming + Optimistic UI declarativo:** `optimistic tasks.push(draft_task)` en acciones de vista para feedback en 0ms con rollback automático si el `service` devuelve `Err(...)`.
   - **Live Queries (`live state tasks = Tasks.list()`):** Suscripción reactiva en tiempo real vía WebSockets/SSE; cuando un cliente muta `db.insert("Task", ...)`, todos los clientes Web y Mobile se actualizan solos.
   - **SSR + Islands automáticos:** El servidor pre-renderiza el HTML inicial de cada `route` y solo hidrata las partes con `state`.
   - **Tailwind-like Design Tokens integrados y verificados en compilación:** Sin clases CSS rotas ni strings mágicos.
   - **Base de datos y migraciones derivadas de `model`:** Cambiar un campo en `model Task` genera migración SQLite/Postgres automáticamente.
2. **Super-poderes para Agentes de IA:**
   - **`aether fix <file>`:** Aplica automáticamente los `suggested_fixes` deterministas del compilador.
   - **`aether edit --symbol Tasks.create`:** Edición por símbolo semántico (sin fallos de números de línea ni diffs rotos).
   - **Servidor MCP nativo (`aether mcp`):** Cualquier agente de IA consulta el grafo de tipos, efectos, endpoints y ejecuta tests como herramientas MCP nativas.
   - **Mocking automático basado en efectos:** Como cada función declara `uses [db.write, net]`, los tests pueden inyectar mocks deterministas de red/reloj/DB con 0 boilerplate.
3. **Multi-target Avanzado (Fase 3+):**
   - Backend compilable también a **WASM / Rust nativo** para ultra-baja latencia.
   - Interop directa con paquetes **npm** (Web/Node/Expo) mediante `extern` tipado con efectos explícitos.
   - Target Mobile con bindings tipados para `device.camera`, `device.gps`, `device.haptics`, `device.push`.
