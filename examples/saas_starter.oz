// Onza v1.9 Example — Production Multi-Tenant SaaS Starter
// Demonstrates: @prefix, type aliases, default params, read-only db.sql DTOs (no fake id),
// Middleware (@before, @middleware, @use, @on_error), @rate_limit, @cache, @worker, @cron.

type TenantId = String
type ApiResult<T> = Result<T, String>

@timestamps
@soft_delete
model Project {
  id: String
  @index tenant_id: TenantId
  name: String
  status: String
  monthly_budget_cents: Int
}

model TenantSummary {
  tenant_id: TenantId
  total_projects: Int
}

model ApiError {
  status: Int
  message: String
  path: String
}

@before "/api/*"
fn attach_request_headers() -> Result<Bool, String> uses [net] {
  http.set_response_header("X-Powered-By", "Onza-1.8")
  ok(true)
}

@middleware
fn require_tenant() -> Result<Bool, String> uses [net] {
  let tenant = http.header("x-tenant-id").unwrap_or("")
  if tenant.trim() == "" {
    return err("401: Missing X-Tenant-Id header")
  }
  http.set_ctx("tenant_id", tenant.trim())
  ok(true)
}

@on_error
fn format_api_error(status: Int, message: String, path: String) -> ApiError {
  ApiError(status: status, message: "SaaS Error: {message}", path: path)
}

@prefix "/api"
@use(require_tenant)
service ProjectsApi {
  @get "/projects"
  @cache 15
  @rate_limit 120
  fn list(limit: Int = 50) -> List<Project> uses [db.read, net] {
    let tid = http.ctx("tenant_id").unwrap_or("default")
    db.where("Project", tenant_id: tid, limit: limit)
  }

  @post "/projects"
  @rate_limit 30
  fn create(name: String, monthly_budget_cents: Int = 0) -> ApiResult<Project> uses [db.write, net] {
    let tid = http.ctx("tenant_id").unwrap_or("default")
    let clean = name.trim()
    if clean.len() < 2 {
      return err("Project name must be at least 2 characters")
    }
    let proj = Project(
      id: uid(),
      tenant_id: tid,
      name: clean,
      status: "active",
      monthly_budget_cents: monthly_budget_cents
    )
    db.insert("Project", proj)
    queue.enqueue("project.welcome", "{tid}:{proj.id}")
    ok(proj)
  }

  @get "/analytics/tenants"
  fn tenant_totals() -> List<TenantSummary> uses [db.read] {
    db.sql(
      "TenantSummary",
      "SELECT tenant_id, COUNT(*) AS total_projects FROM Project WHERE deleted_at IS NULL GROUP BY tenant_id",
      []
    )
  }

  @worker "project.welcome"
  @retries 3
  fn on_project_created(payload: String) -> Result<Bool, String> uses [log] {
    log.info("Provisioned welcome workflow for {payload}")
    ok(true)
  }

  @cron "0 2 * * *"
  fn nightly_audit() -> Bool uses [db.read, log] {
    let n = db.count("Project")
    log.info("Nightly audit verified {n} active projects")
    true
  }
}

fn is_over_budget(cents: Int, cap_cents: Int) -> Bool {
  cents > cap_cents
}

test "saas starter budget guard and error formatter" {
  assert(is_over_budget(55000, 50000))
  assert(!is_over_budget(10000, 50000))
  let e = format_api_error(401, "Unauthorized", "/api/projects")
  assert(e.status == 401 && e.message == "SaaS Error: Unauthorized")
}
