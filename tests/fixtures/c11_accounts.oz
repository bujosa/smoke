// Runs on the JavaScript server and as a C11 binary: see tests/c11_accounts_tests.rs.
model Team { id: String @unique name: String }
model Player { id: String @ref(Team, cascade) team: String @index nick: String }
model Coach { id: String @ref(Team, set_null) team: Option<String> }
model Badge { id: String @ref(Team, restrict) team: String }
model Log { id: String msg: String }

fn save_team(id: String, name: String) -> Result<Bool, String> uses [db.write] {
  if name == "" { return err("blank name") }
  db.insert("Team", Team(id: id, name: name))
  ok(true)
}

service Api {
  @post "/hash" fn hash(p: String) -> String uses [secrets] { auth.hash_password(p) }
  @post "/verify" fn verify(p: String, h: String) -> Bool uses [secrets] { auth.verify_password(p, h) }
  @post "/hmac" fn hmac(k: String, m: String) -> String uses [secrets] { auth.hmac_sha256(k, m) }
  @post "/same" fn same(a: String, b: String) -> Bool uses [secrets] { auth.timing_safe_eq(a, b) }
  @get "/math" fn math(a: Int, b: Float) -> String { "{max(a, 3)} {min(a, 3)} {max(a, 1, 9)} {min(b, 1.5)} {round(b)} {round(-2.5)} {abs(a)} {floor(b)}" }
  @post "/echo" fn echo(s: String) -> Log { Log(id: "x", msg: s) }

  @post "/team" fn team(id: String, name: String) -> Result<Bool, String> uses [db.write] { save_team(id, name) }
  @post "/tx/commit" fn tx_commit(a: String, b: String) -> Result<Int, String> uses [db.read, db.write] {
    let n = db.transaction(() => {
      db.insert("Team", Team(id: a, name: a))
      db.insert("Team", Team(id: b, name: b))
      ok(db.count("Team"))
    })?
    ok(n)
  }
  @post "/tx/rollback" fn tx_rollback(a: String) -> Result<Int, String> uses [db.read, db.write] {
    let r = db.transaction(() => {
      db.insert("Team", Team(id: a, name: a))
      if db.count("Team") > 0 { return err("no thanks") }
      ok(1)
    })
    r
  }
  @post "/tx/question" fn tx_question(a: String, name: String) -> Result<Int, String> uses [db.read, db.write] {
    let r = db.transaction(() => {
      db.insert("Log", Log(id: a, msg: "in tx"))
      for n in ["{a}-1", "{a}-2"] {
        let _ = save_team(n, name)?
        if name == "stop" { return err("stopped at {n}") }
        if name == "early" { return ok(7) }
      }
      ok(2)
    })
    if r.is_err() { return err("wrapped") }
    r
  }
  @post "/tx/nested" fn tx_nested(a: String) -> Result<Int, String> uses [db.read, db.write] {
    db.transaction(() => {
      db.insert("Log", Log(id: "{a}-outer", msg: "outer"))
      let inner = db.transaction(() => {
        db.insert("Log", Log(id: "{a}-inner", msg: "inner"))
        if a != "" { return err("undo inner") }
        ok(1)
      })
      if inner.is_ok() { return err("inner should fail") }
      ok(db.count("Log"))
    })
  }
  @post "/tx/crash" fn tx_crash(a: String) -> Result<Int, String> uses [db.read, db.write] {
    db.transaction(() => {
      db.insert("Log", Log(id: a, msg: "crash"))
      db.insert("Player", Player(id: a, team: "missing", nick: "x"))
      ok(1)
    })
  }
  @get "/logs" fn logs() -> Int uses [db.read] { db.count("Log") }
  @get "/teams" fn teams() -> List<Team> uses [db.read] { db.all("Team") }

  @post "/player" fn player(id: String, team: String) -> Bool uses [db.write] { db.insert("Player", Player(id: id, team: team, nick: id)) true }
  @post "/coach" fn coach(id: String, team: String) -> Bool uses [db.write] { db.insert("Coach", Coach(id: id, team: some(team))) true }
  @post "/badge" fn badge(id: String, team: String) -> Bool uses [db.write] { db.insert("Badge", Badge(id: id, team: team)) true }
  @post "/drop" fn drop(id: String) -> Bool uses [db.write] { db.delete("Team", id) }
  @get "/players" fn players() -> List<Player> uses [db.read] { db.all("Player") }
  @get "/coaches" fn coaches() -> List<Coach> uses [db.read] { db.all("Coach") }
}

service Sessions {
  @post "/login" fn login(id: String) -> String uses [secrets] { auth.issue_token(id, "user") }
  @get "/whoami" fn whoami() -> String uses [auth.user] { auth.user.id }
  @get "/admin" fn admin() -> String uses [auth.admin] { auth.user.id }
}

service Jobs {
  @post "/enqueue" fn enqueue(team: String) -> String uses [db.write] { queue.enqueue("add_player", team) }
  @worker "add_player"
  @retries 1
  fn add_player(team: String) -> Result<Bool, String> uses [db.write] {
    db.insert("Player", Player(id: "job-{team}", team: team, nick: "job"))
    ok(true)
  }
}
