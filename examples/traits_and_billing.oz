// Onza v1.8 Example — Traits, Default Methods, Inherent impl & Multi-Trait Generic Bounds
// Compiles cleanly to JS, WASM, Rust, Zig, and Native C11 (`onza build --target c`).

trait Printable {
  fn label(self) -> String
  fn badge(self) -> String {
    "[{self.label()}]"
  }
}

trait Billable {
  fn cents(self) -> Int
}

enum PlanTier {
  Starter
  Growth
  Enterprise
}

model SeatSubscription {
  customer: String
  seats: Int
  unit_cents: Int
  tier: PlanTier
}

model UsageAddon {
  name: String
  units: Int
  cents_per_unit: Int
}

impl PlanTier {
  fn discount_pct(self) -> Int {
    match self {
      PlanTier.Starter => 0,
      PlanTier.Growth => 10,
      PlanTier.Enterprise => 20,
    }
  }
}

impl Printable for SeatSubscription {
  fn label(self) -> String {
    "{self.customer} ({self.seats} seats)"
  }
}

impl Billable for SeatSubscription {
  fn cents(self) -> Int {
    let gross = self.seats * self.unit_cents
    let pct = self.tier.discount_pct()
    gross - round((gross * pct) / 100)
  }
}

impl Printable for UsageAddon {
  fn label(self) -> String {
    "{self.name} x{self.units}"
  }

  fn badge(self) -> String {
    "<ADDON:{self.label()}>"
  }
}

impl Billable for UsageAddon {
  fn cents(self) -> Int {
    self.units * self.cents_per_unit
  }
}

fn format_usd(cents: Int) -> String {
  let dollars = floor(cents / 100)
  let rem = cents - dollars * 100
  let pad = if rem < 10 { "0{rem}" } else { "{rem}" }
  "${dollars}.{pad}"
}

fn render_line_item<T: Printable + Billable>(item: T) -> String {
  "{item.badge()} => {format_usd(item.cents())}"
}

fn main() {
  let sub = SeatSubscription(
    customer: "Acme Corp",
    seats: 10,
    unit_cents: 2900,
    tier: PlanTier.Growth
  )
  let addon = UsageAddon(name: "GPU Minutes", units: 50, cents_per_unit: 40)
  print(render_line_item(sub))
  print(render_line_item(addon))
}

test "traits, default methods, overrides, and multi-bound generics" {
  let sub = SeatSubscription(
    customer: "Acme Corp",
    seats: 10,
    unit_cents: 2900,
    tier: PlanTier.Growth
  )
  let addon = UsageAddon(name: "GPU Minutes", units: 50, cents_per_unit: 40)
  assert(sub.cents() == 26100)
  assert(render_line_item(sub) == "[Acme Corp (10 seats)] => $261.00")
  assert(render_line_item(addon) == "<ADDON:GPU Minutes x50> => $20.00")
}
