// Entry point: clean folder barrel imports stitch models, middleware, services, and views together.
import "./models"
import "./middleware" as mw
import "./services"
import "./views"

route "/" -> NotesBoard

test "modular notes CRUD and middleware guards" {
  http.set_header("x-tenant", "acme")
  mw.attach_tenant()
  assert http.ctx("tenant") == some("acme")

  assert mw.require_api_key().is_err()
  http.set_header("x-api-key", "demo-key")
  assert mw.require_api_key().is_ok()
  assert http.ctx("actor") == some("api-client")

  let created = Notes.create("Ship modular imports").unwrap()
  assert created.title == "Ship modular imports"
  assert created.tenant == "acme"
  assert Notes.list().len() == 1

  let stats = AdminStats.summary()
  assert stats.total == 1
  assert stats.tenant == "acme"

  assert Notes.remove(created.id).unwrap()
  assert Notes.list().is_empty()

  let formatted = mw.format_error(401, "Invalid API key", "/api/admin/stats")
  assert formatted.status == 401
  assert formatted.path == "/api/admin/stats"
}
