// onza-ui — Capability-sandboxed (`permissions: ["ui"]`) reusable SaaS UI components.

view KpiTile(label: String, value: String, delta: String) uses [ui] {
  render {
    Card(padding: 18, radius: "lg") {
      Column(gap: 6) {
        Text(label, muted: true)
        Heading(value)
        Badge(delta, tone: "success")
      }
    }
  }
}

view EmptyNotice(title: String, hint: String) uses [ui] {
  render {
    Card(padding: 28, radius: "lg") {
      Column(gap: 8) {
        Subheading(title)
        Text(hint, muted: true)
      }
    }
  }
}

view PermissionBadge(perms: List<String>) uses [ui] {
  render {
    if perms.len() == 0 {
      Badge("pure []", tone: "success")
    } else {
      Badge(perms.join(", "), tone: "warning")
    }
  }
}

view PricingTier(name: String, price: String, summary: String, features: List<String>) uses [ui] {
  render {
    Card(padding: 22, radius: "lg") {
      Column(gap: 12) {
        Subheading(name)
        Heading(price)
        Text(summary, muted: true)
        Divider()
        for f in features {
          Text("✓ {f}")
        }
      }
    }
  }
}

fn format_perm_label(perms: List<String>) -> String {
  if perms.len() == 0 {
    "pure []"
  } else {
    perms.join(", ")
  }
}

test "onza-ui helper formatting" {
  assert(format_perm_label([]) == "pure []")
  assert(format_perm_label(["db.read", "net"]) == "db.read, net")
}
