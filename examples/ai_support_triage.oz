// Onza v1.8 Example — Structured AI Support Triage Pipeline (Node + Native C11!)
// Demonstrates: ai.extract into typed models, ai.stream over WebSocket channel,
// durable @worker triage queue, and pure ai.cosine similarity matching.

model SupportTicket {
  id: String
  customer_email: String
  message: String
  category: String
  priority: Int
  suggested_reply: String
}

model TriageExtraction {
  category: String
  priority: Int
  suggested_reply: String
}

fn urgency_label(priority: Int) -> String {
  if priority <= 1 {
    "P1 - Critical"
  } else if priority == 2 {
    "P2 - High"
  } else {
    "P3 - Standard"
  }
}

service SupportApi {
  @post "/api/tickets/triage"
  fn triage(customer_email: String, message: String) -> Result<SupportTicket, String> uses [ai, db.write, net] {
    let extracted = ai.extract(
      "TriageExtraction",
      "Classify this customer support ticket: {message}",
      system: "Classify into billing, bug, or feature with priority 1 (urgent) to 3 (normal).",
      model: "gpt-4o-mini"
    )?
    let ticket = SupportTicket(
      id: uid(),
      customer_email: customer_email.trim(),
      message: message.trim(),
      category: extracted.category,
      priority: extracted.priority,
      suggested_reply: extracted.suggested_reply
    )
    db.insert("SupportTicket", ticket)
    realtime.publish("support-ops", "{urgency_label(ticket.priority)}: {ticket.category}")
    ok(ticket)
  }

  @post "/api/tickets/draft"
  fn stream_draft(prompt: String) -> Result<String, String> uses [ai, net] {
    ai.stream(prompt, channel: "support-drafts", model: "gpt-4o-mini")
  }

  @get "/api/tickets"
  fn list_tickets() -> List<SupportTicket> uses [db.read] {
    db.all("SupportTicket")
  }
}

test "ai support triage urgency labels and cosine similarity" {
  assert(urgency_label(1) == "P1 - Critical")
  assert(urgency_label(2) == "P2 - High")
  assert(urgency_label(3) == "P3 - Standard")
  let sim = ai.cosine([1.0, 0.0, 0.0], [1.0, 0.0, 0.0])
  assert(sim > 0.99)
}
