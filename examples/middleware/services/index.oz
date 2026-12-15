// Multi-tenant REST services protected with declarative middleware, caching, and rate limits.
import "../models"
import "../middleware" as mw

service Tickets {
  @cache 15
  @get "/api/tickets"
  fn list() -> List<Ticket> uses [db.read] {
    db.all("Ticket")
  }

  @get "/api/tickets/:id"
  fn by_id(id: String) -> Option<Ticket> uses [db.read] {
    db.find("Ticket", id)
  }

  @rate_limit 60
  @post "/api/tickets"
  fn create(title: String, priority: String) -> Result<Ticket, String> uses [db.write] {
    let clean = title.trim()
    if clean.is_empty() {
      return err("400: Ticket title is required")
    }
    let tenant = http.ctx("tenant").unwrap_or("public")
    let level = if priority == "urgent" { "urgent" } else { "normal" }
    let ticket = Ticket(id: uid(), title: clean, tenant: tenant, priority: level, done: false)
    ok(db.insert("Ticket", ticket))
  }

  @use(mw.require_api_key)
  @delete "/api/tickets/:id"
  fn remove(id: String) -> Result<Bool, String> uses [db.read, db.write] {
    if !db.exists("Ticket", id) {
      return err("404: Ticket not found")
    }
    ok(db.delete("Ticket", id))
  }
}

// Service-level middleware stack: runs require_api_key, then require_admin.
@use(mw.require_api_key)
@use(mw.require_admin)
service AdminMetrics {
  @get "/api/admin/metrics"
  fn summary() -> TenantMetrics uses [db.read] {
    let tenant = http.ctx("tenant").unwrap_or("public")
    let actor = http.ctx("actor").unwrap_or("unknown")
    let all = db.all("Ticket")
    let open = all.filter((t) => !t.done).len()
    TenantMetrics(tenant: tenant, total: all.len(), open: open, actor: actor)
  }
}
