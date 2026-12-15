// Declarative HTTP middleware pipeline: @before, @after, @middleware, and @on_error.
// Compiles cleanly to Node/Bun Server, Cloudflare Edge, and single-binary Native C11.
import "../models"

// 1. Runs before every /api/* handler — sets tenant context & security headers.
@before "/api/*"
fn attach_tenant() {
  let tenant = http.header("x-tenant").unwrap_or("public")
  http.set_ctx("tenant", tenant)
  http.set_response_header("X-Powered-By", "Onza")
  http.set_response_header("X-Content-Type-Options", "nosniff")
}

// 2. Reusable route/service guard attached with @use(mw.require_api_key).
@middleware
fn require_api_key() -> Result<Bool, String> {
  match http.header("x-api-key") {
    some(key) => if key == "onza-secret-key" {
      http.set_ctx("actor", "service-client")
      ok(true)
    } else {
      err("401: Invalid x-api-key header")
    }
    none => err("401: Missing x-api-key header")
  }
}

// 3. Second reusable guard composable via @use(mw.require_api_key) + @use(mw.require_admin).
@middleware
fn require_admin() -> Result<Bool, String> {
  match http.header("x-role") {
    some(role) => if role == "admin" {
      http.set_ctx("actor", "admin")
      ok(true)
    } else {
      err("403: Admin role required")
    }
    none => err("403: Missing x-role header")
  }
}

// 4. Runs after every /api/* response — stamps status & sets session hint cookie.
@after "/api/*"
fn audit_response(status: Int) {
  http.set_response_header("X-Onza-Status", "{status}")
  if status == 200 {
    http.set_cookie("onza_seen", "1", "Path=/; HttpOnly; SameSite=Lax")
  }
}

// 5. Global error envelope formatter for any Err("401: ...") or unhandled status.
@on_error
fn format_error(status: Int, message: String, path: String) -> ApiError {
  ApiError(status: status, error: message, path: path)
}
