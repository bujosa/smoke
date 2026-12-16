// Declarative HTTP filters, route middleware, and global error handler.
import "../models"

@before "/api/*"
fn attach_tenant() {
  let tenant = http.header("x-tenant").unwrap_or("public")
  http.set_ctx("tenant", tenant)
  http.set_response_header("X-Powered-By", "Orkalio")
}

@middleware
fn require_api_key() -> Result<Bool, String> {
  match http.header("x-api-key") {
    some(key) => if key == "demo-key" {
      http.set_ctx("actor", "api-client")
      ok(true)
    } else {
      err("401: Invalid API key")
    }
    none => err("401: Missing x-api-key header")
  }
}

@after "/api/*"
fn tag_status(status: Int) {
  http.set_response_header("X-Orkalio-Status", "{status}")
}

@on_error
fn format_error(status: Int, message: String, path: String) -> ErrorEnvelope {
  ErrorEnvelope(status: status, error: message, path: path)
}
