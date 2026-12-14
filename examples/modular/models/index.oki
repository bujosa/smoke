// Shared data models for the modular notes application.

model Note {
  id: String
  title: String
  tenant: String = "public"
  done: Bool = false
}

model Stats {
  total: Int
  tenant: String
}

model ErrorEnvelope {
  status: Int
  error: String
  path: String
}
