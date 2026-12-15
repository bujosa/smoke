// Shared data models for the modular Onza middleware demo.

model Ticket {
  id: String
  title: String
  tenant: String = "public"
  priority: String = "normal"
  done: Bool = false
}

model TenantMetrics {
  tenant: String
  total: Int
  open: Int
  actor: String
}

model ApiError {
  status: Int
  error: String
  path: String
}
