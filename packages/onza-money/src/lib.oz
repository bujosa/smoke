// onza-money — Pure (`permissions: []`) integer-cents currency & billing library for Onza.

trait DisplayMoney {
  fn currency_code(self) -> String
  fn amount_cents(self) -> Int
  fn format(self) -> String {
    format_cents(self.amount_cents(), self.currency_code())
  }
}

model Money {
  cents: Int
  currency: String
}

impl Money {
  fn usd(cents: Int) -> Money {
    Money(cents: cents, currency: "USD")
  }

  fn eur(cents: Int) -> Money {
    Money(cents: cents, currency: "EUR")
  }

  fn zero(currency: String) -> Money {
    Money(cents: 0, currency: currency)
  }

  fn add(self, other: Money) -> Result<Money, String> {
    if self.currency != other.currency {
      return err("Currency mismatch: {self.currency} vs {other.currency}")
    }
    ok(Money(cents: self.cents + other.cents, currency: self.currency))
  }

  fn sub(self, other: Money) -> Result<Money, String> {
    if self.currency != other.currency {
      return err("Currency mismatch: {self.currency} vs {other.currency}")
    }
    ok(Money(cents: self.cents - other.cents, currency: self.currency))
  }

  fn scale(self, qty: Int) -> Money {
    Money(cents: self.cents * qty, currency: self.currency)
  }

  fn apply_bps(self, bps: Int) -> Money {
    let delta = round((self.cents * bps) / 10000)
    Money(cents: self.cents + delta, currency: self.currency)
  }

  fn apply_discount_pct(self, pct: Int) -> Money {
    let clamped = if pct < 0 { 0 } else if pct > 100 { 100 } else { pct }
    let off = round((self.cents * clamped) / 100)
    Money(cents: self.cents - off, currency: self.currency)
  }

  fn is_negative(self) -> Bool {
    self.cents < 0
  }
}

impl DisplayMoney for Money {
  fn currency_code(self) -> String {
    self.currency
  }

  fn amount_cents(self) -> Int {
    self.cents
  }
}

fn currency_symbol(code: String) -> String {
  if code == "USD" {
    "$"
  } else if code == "EUR" {
    "€"
  } else if code == "GBP" {
    "£"
  } else {
    "{code} "
  }
}

fn format_cents(cents: Int, currency: String) -> String {
  let neg = cents < 0
  let total = abs(cents)
  let whole = floor(total / 100)
  let rem = total - whole * 100
  let pad = if rem < 10 { "0{rem}" } else { "{rem}" }
  let sym = currency_symbol(currency)
  if neg {
    "-{sym}{whole}.{pad}"
  } else {
    "{sym}{whole}.{pad}"
  }
}

fn format_price<T: DisplayMoney>(item: T) -> String {
  item.format()
}

test "onza-money arithmetic, tax, discounts, and DisplayMoney trait" {
  let a = Money.usd(1995)
  let b = Money.usd(505)
  let total = a.add(b).unwrap()
  assert(total.cents == 2500)
  assert(format_price(total) == "$25.00")
  assert(total.apply_discount_pct(20).format() == "$20.00")
  assert(Money.usd(10000).apply_bps(825).format() == "$108.25")
  assert(Money.eur(-450).format() == "-€4.50")
  assert(a.add(Money.eur(100)).is_err())
}
