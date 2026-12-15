// Entry point: clean folder barrel imports stitch models, middleware, services, and views.
import "./models"
import "./middleware" as mw
import "./services"
import "./views"

route "/" -> TicketBoard

test "middleware pipeline, guards, CRUD, and error formatting" {
  // 1. @before attaches tenant context from x-tenant header
  http.set_header("x-tenant", "jaguar-corp")
  mw.attach_tenant()
  assert http.ctx("tenant") == some("jaguar-corp")

  // 2. @middleware guards fail closed without headers, succeed with valid credentials
  assert mw.require_api_key().is_err()
  http.set_header("x-api-key", "onza-secret-key")
  assert mw.require_api_key().is_ok()
  assert http.ctx("actor") == some("service-client")

  assert mw.require_admin().is_err()
  http.set_header("x-role", "admin")
  assert mw.require_admin().is_ok()
  assert http.ctx("actor") == some("admin")

  // 3. Multi-tenant SQLite CRUD & metrics
  let created = Tickets.create("Add mobile guide", "urgent").unwrap()
  assert created.tenant == "jaguar-corp"
  assert created.priority == "urgent"
  assert Tickets.list().len() == 1

  let metrics = AdminMetrics.summary()
  assert metrics.tenant == "jaguar-corp"
  assert metrics.actor == "admin"
  assert metrics.total == 1
  assert metrics.open == 1

  assert Tickets.remove(created.id).unwrap()
  assert Tickets.list().is_empty()

  // 4. @on_error shapes clean API error envelopes
  let envelope = mw.format_error(403, "Admin role required", "/api/admin/metrics")
  assert envelope.status == 403
  assert envelope.path == "/api/admin/metrics"
}
