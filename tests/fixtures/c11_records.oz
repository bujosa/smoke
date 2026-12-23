// What the JavaScript server and a C11 binary must answer alike about records.
enum Stage { New, Won, Lost }

model Company {
  id: String
  name: String
}

@timestamps
model Deal {
  id: String
  name: String where name.len() >= 1
  @unique code: Option<String> = None
  @ref(Company) @index company: Option<String> = None
  stage: Option<Stage> = None
  amount: Float where amount >= 0.0 = 0.0
  units: Option<Int> = None
}

model Reading { value: Float text: String }

@soft_delete
model Memo {
  id: String
  topic: String
}

model Brief {
  name: String
  code: Option<String>
  units: Option<Int>
}

service Deals {
  @post "/deals"
  fn add(id: String, name: String, code: Option<String> = None, company: Option<String> = None, stage: Option<Stage> = None, amount: Float = 0.0, units: Option<Int> = None) -> Result<Brief, String> uses [db.write] {
    let deal = Deal(id: id, name: name, code: code, company: company, stage: stage, amount: amount, units: units)
    db.insert("Deal", deal)
    ok(Brief(name: deal.name, code: deal.code, units: deal.units))
  }

  @post "/companies"
  fn company(id: String, name: String) -> Bool uses [db.write] {
    db.insert("Company", Company(id: id, name: name))
    true
  }

  // The list is known only at run time.
  @get "/companies-with-deals"
  fn companies() -> List<String> uses [db.read] {
    let ids = db.where("Deal", order_by: "name").map((d) => d.company.unwrap_or(""))
    db.where("Company", id_in: ids, order_by: "name").map((c) => c.name)
  }

  @get "/count"
  fn count(only: Option<Stage> = None) -> String uses [db.read] {
    let stages = match only {
      Some(one) => [one]
      None => Stage.values()
    }
    let units = [1, 2].map((n) => n * 2)
    let amounts = [2.5].concat([1.0, 0.5]).map((n) => n * 2.0)
    let nobody: List<String> = []
    let by_stage = db.count("Deal", stage_in: stages)
    let by_units = db.count("Deal", units_in: units)
    let by_amount = db.count("Deal", amount_in: amounts)
    let by_none = db.count("Deal", id_in: nobody)
    "{by_stage} {by_units} {by_amount} {by_none}"
  }

  // Without a body, the values come from the address.
  @delete "/deals"
  fn clear(name: String, below: Float = 100.0) -> Int uses [db.write] {
    db.delete_where("Deal", name: name, amount_lt: below)
  }

  @post "/amount"
  fn set_amount(id: String, amount: Float, how: String) -> Result<Float, String> uses [db.read, db.write] {
    if how == "patch" {
      let patched = db.patch("Deal", id, amount: amount).ok_or("404: no deal")?
      return ok(patched.amount)
    }
    let deal = db.find("Deal", id).ok_or("404: no deal")?
    let changed = deal.with(amount: amount)
    db.update("Deal", id, changed)
    ok(changed.amount)
  }

  @post "/import"
  fn load(deals: List<Deal>, extra: Int = 0) -> Int { deals.len() + extra }

  @post "/memos"
  fn memo(id: String, topic: String) -> Int uses [db.read, db.write] {
    db.insert("Memo", Memo(id: id, topic: topic))
    db.count("Memo")
  }

  @delete "/memos"
  fn forget(topic: String) -> String uses [db.read, db.write] {
    let gone = db.delete_where("Memo", topic: topic)
    let left = db.count("Memo")
    "{gone} {left}"
  }

  // A price must come back as it was sent.
  @get "/number"
  fn number(value: Float) -> Reading { Reading(value: value, text: "{value}") }

  @get "/lists"
  fn lists(n: Int) -> String uses [db.read] {
    let xs = [3, 1, 2, 3, n]
    let words = ["b", "a", "b"]
    let empty: List<Int> = []
    let sum = xs.reduce(0, (total, x) => total + x)
    let amounts = db.where("Deal", order_by: "name").reduce(0.0, (total, deal) => total + deal.amount)
    let left = empty.reduce(7, (total, x) => total * x)
    let places = "{xs.index_of(2)} {xs.index_of(99)} {xs.find_index((x) => x > n)} {xs.find_index((x) => x > 99)}"
    let known = words.contains("a")
    let found = "{known} {xs.contains(n)} {empty.contains(1)}"
    let once = xs.unique().join("") + words.unique().join("-") + empty.unique().join(",")
    let stages = Stage.values().join(" ")
    "{sum} {amounts} {left} | {places} | {found} | {once} | {stages}"
  }
}
