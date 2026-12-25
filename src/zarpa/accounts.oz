// Accounts. Sessions are rows, so signing out or removing a person takes effect at once.
@timestamps
model ZarpaAccount {
  id: String
  name: String
  @unique email: String
  role: String = "member"
  @secret password: String
}

model ZarpaSession {
  id: String
  @ref(ZarpaAccount, cascade) @index account: String
  expires: Int
}

model ZarpaEntry { token: String name: String admin: Bool }
model ZarpaOption { id: String label: String }

// The signed-in account. Call it first in your own services: let me = zarpa_member()?
fn zarpa_member() -> Result<ZarpaAccount, String> uses [auth.user, db.read] {
  let session = db.find("ZarpaSession", auth.user.id).ok_or("401: $signed_out$")?
  if session.expires < now() { return err("401: $signed_out$") }
  db.find("ZarpaAccount", session.account).ok_or("401: $signed_out$")
}

// The same, only for administrators. The role is read from the database on every request.
fn zarpa_admin() -> Result<ZarpaAccount, String> uses [auth.user, db.read] {
  let account = zarpa_member()?
  if account.role != "admin" { return err("403: $only_admin$") }
  ok(account)
}

fn zarpa_check_password(password: String) -> Result<Bool, String> {
  if password.len() < 10 { return err("$password_short$") }
  if password.len() > 200 { return err("$password_long$") }
  ok(true)
}

fn zarpa_check_person(name: String, email: String, role: String) -> Result<Bool, String> {
  if name.trim().is_empty() { return err("$name_missing$") }
  if !email.contains("@") || email.trim().len() < 5 { return err("$email_invalid$") }
  if role != "admin" && role != "member" { return err("$role_invalid$") }
  ok(true)
}

fn zarpa_enter(account: ZarpaAccount) -> ZarpaEntry uses [db.write, secrets] {
  db.delete_where("ZarpaSession", account: account.id, expires_lt: now())
  let session = ZarpaSession(id: uid(), account: account.id, expires: now() + 7 * 24 * 60 * 60 * 1000)
  db.insert("ZarpaSession", session)
  ZarpaEntry(token: auth.issue_token(session.id, "session"), name: account.name, admin: account.role == "admin")
}

@prefix "/api/zarpa"
service ZarpaAccounts {
  @get "/setup"
  fn needs_setup() -> Result<Bool, String> uses [db.read] { ok(db.count("ZarpaAccount") == 0) }

  @post "/setup"
  @rate_limit 10
  fn setup(name: String, email: String, password: String) -> Result<ZarpaEntry, String> uses [db.read, db.write, secrets] {
    let _ = zarpa_check_person(name, email, "admin")?
    let _ = zarpa_check_password(password)?
    if db.count("ZarpaAccount") > 0 { return err("403: $setup_done$") }
    // The fixed id lets only one of two simultaneous requests succeed.
    let account = ZarpaAccount(id: "owner", name: name.trim(), email: email.trim().to_lower(), role: "admin", password: auth.hash_password(password))
    db.insert("ZarpaAccount", account)
    ok(zarpa_enter(account))
  }

  @post "/session"
  @rate_limit 10
  fn sign_in(email: String, password: String) -> Result<ZarpaEntry, String> uses [db.read, db.write, secrets] {
    let found = db.first("ZarpaAccount", email: email.trim().to_lower())
    // Check a password even without an account, so both answers take the same time.
    let stored = match found {
      Some(account) => account.password
      None => "scrypt$00000000000000000000000000000000$00000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000"
    }
    let valid = auth.verify_password(password, stored)
    if let Some(account) = found {
      if valid { return ok(zarpa_enter(account)) }
    }
    err("$sign_in_failed$")
  }

  @delete "/session"
  fn sign_out() -> Result<Bool, String> uses [auth.user, db.write] {
    db.delete("ZarpaSession", auth.user.id)
    ok(true)
  }

  @get "/me"
  fn me() -> Result<ZarpaAccount, String> uses [auth.user, db.read] { zarpa_member() }

  @put "/me/password"
  @rate_limit 10
  fn change_password(current: String, password: String) -> Result<Bool, String> uses [auth.user, db.read, db.write, secrets] {
    let account = zarpa_member()?
    if !auth.verify_password(current, account.password) { return err("$current_wrong$") }
    let _ = zarpa_check_password(password)?
    db.update("ZarpaAccount", account.id, account.with(password: auth.hash_password(password)))
    // Every other device has to sign in again.
    db.delete_where("ZarpaSession", account: account.id, id_ne: auth.user.id)
    ok(true)
  }

  @get "/people"
  fn people() -> Result<List<ZarpaAccount>, String> uses [auth.user, db.read] {
    let _ = zarpa_admin()?
    ok(db.where("ZarpaAccount", order_by: "name", limit: 500))
  }

  @get "/people/:id"
  fn person(id: String) -> Result<ZarpaAccount, String> uses [auth.user, db.read] {
    let _ = zarpa_admin()?
    db.find("ZarpaAccount", id).ok_or("404: $not_found$")
  }

  @post "/people"
  fn add_person(name: String, email: String, role: String, password: String) -> Result<ZarpaAccount, String> uses [auth.user, db.read, db.write, secrets] {
    let _ = zarpa_admin()?
    let _ = zarpa_check_person(name, email, role)?
    let _ = zarpa_check_password(password)?
    if db.count("ZarpaAccount", email: email.trim().to_lower()) > 0 { return err("409: $email_taken$") }
    let account = ZarpaAccount(id: uid(), name: name.trim(), email: email.trim().to_lower(), role: role, password: auth.hash_password(password))
    db.insert("ZarpaAccount", account)
    ok(account)
  }

  // An empty password keeps the current one. A new one signs the person out everywhere.
  @put "/people/:id"
  fn change_person(id: String, name: String, email: String, role: String, password: String = "") -> Result<ZarpaAccount, String> uses [auth.user, db.read, db.write, secrets] {
    let _ = zarpa_admin()?
    let _ = zarpa_check_person(name, email, role)?
    if password != "" { let _ = zarpa_check_password(password)? }
    let hash = if password == "" { "" } else { auth.hash_password(password) }
    if db.count("ZarpaAccount", email: email.trim().to_lower(), id_ne: id) > 0 { return err("409: $email_taken$") }
    db.transaction(() => {
      let account = db.find("ZarpaAccount", id).ok_or("404: $not_found$")?
      if role != "admin" && db.count("ZarpaAccount", role: "admin", id_ne: id) == 0 { return err("$last_admin$") }
      let changed = account.with(name: name.trim(), email: email.trim().to_lower(), role: role, password: if hash == "" { account.password } else { hash })
      db.update("ZarpaAccount", id, changed)
      if hash != "" { db.delete_where("ZarpaSession", account: id, id_ne: auth.user.id) }
      ok(changed)
    })
  }

  @delete "/people/:id"
  fn remove_person(id: String) -> Result<Bool, String> uses [auth.user, db.read, db.write] {
    let _ = zarpa_admin()?
    db.transaction(() => {
      if db.count("ZarpaAccount", role: "admin", id_ne: id) == 0 { return err("$last_admin$") }
      if !db.delete("ZarpaAccount", id) { return err("404: $not_found$") }
      ok(true)
    })
  }
}

// Interface
fn zarpa_optional(text: String) -> Option<String> { if text.trim().is_empty() { None } else { Some(text.trim()) } }

// Errors carry their HTTP status, as in "404: ...". People only read the text.
fn zarpa_text(reason: String) -> String { if reason.starts_with("40") && reason.contains(": ") { reason.slice(5, reason.len()) } else { reason } }

// Sends people without a session to the sign-in page and returns the text to show.
fn zarpa_failed(reason: String) -> String uses [ui] {
  if reason.starts_with("401") || reason.starts_with("Unauthorized") {
    ui.clear_token()
    ui.navigate("/sign-in")
  }
  zarpa_text(reason)
}

// The frame of every page. Use it for your own views: ZarpaShell(section: "/reports", title: "Reports") { ... }
view ZarpaShell(section: String, title: String) uses [ui, net, storage.local] {
  state name: String = ""
  state admin: Bool = false
  state menu: Bool = false

  on_mount {
    if ui.get_token() == "" { ui.navigate("/sign-in") return }
    name = storage.get("zarpa.name")
    admin = storage.get("zarpa.admin") == "true"
  }
  fn leave() uses [ui, net, storage.local] {
    let _ = ZarpaAccounts.sign_out()
    storage.remove("zarpa.name")
    storage.remove("zarpa.admin")
    ui.clear_token()
    ui.navigate("/sign-in")
  }
  render {
    Page(title: "{title} · $app$", lang: "$lang$", width: "full", class: "zarpa") {
      Column(class: if menu { "z-side z-side-open" } else { "z-side" }) {
        Row(class: "z-brand", compact: "keep") {
          Text("$mark$", class: "z-mark")
          Text("$app$", class: "z-brand-name")
        }
        Column(class: "z-nav") {
$nav$
        }
        Column(class: "z-nav z-nav-end") {
          if admin { Link("$team$", to: "/team", class: "z-nav-link", current: section == "/team") }
          Link("$account$", to: "/account", class: "z-nav-link", current: section == "/account")
          Row(class: "z-who", compact: "keep") {
            Text(name, class: "z-who-name")
            Button(label: "$sign_out$", variant: "ghost", size: "sm", on_click: leave)
          }
        }
      }
      if menu { Button(label: "", accessibility_label: "$close_menu$", variant: "ghost", class: "z-scrim", on_click: () => { menu = false }) }
      Column(class: "z-main") {
        Row(class: "z-topbar", compact: "keep") {
          Button(label: "$menu$", variant: "secondary", size: "sm", on_click: () => { menu = true })
          Text("$app$", class: "z-brand-name")
        }
        Column(class: "z-content") { Slot() }
      }
    }
  }
}

view ZarpaSignIn() uses [ui, net, storage.local] {
  state name: String = ""
  state email: String = ""
  state password: String = ""
  state ready: Bool = false
  state first: Bool = false
  state busy: Bool = false
  state problem: String = ""

  on_mount {
    if ui.get_token() != "" { ui.navigate("/") return }
    match ZarpaAccounts.needs_setup() {
      Ok(answer) => { first = answer }
      Err(reason) => { problem = zarpa_text(reason) }
    }
    ready = true
  }
  fn enter() uses [ui, net, storage.local] {
    if busy { return }
    busy = true
    problem = ""
    let answer = if first { ZarpaAccounts.setup(name, email, password) } else { ZarpaAccounts.sign_in(email, password) }
    busy = false
    match answer {
      Ok(entry) => {
        ui.set_token(entry.token)
        storage.set("zarpa.name", entry.name)
        storage.set("zarpa.admin", entry.admin.to_string())
        ui.navigate("/")
      }
      Err(reason) => { problem = zarpa_text(reason) }
    }
  }
  render {
    Page(title: "$app$", lang: "$lang$", width: "full", class: "zarpa z-entry") {
      Column(class: if ready { "z-card" } else { "z-card z-waiting" }) {
        Text("$mark$", class: "z-mark")
        Heading(if first { "$first_account$" } else { "$sign_in_to$" })
        if first {
          Text("$first_account_help$", class: "z-quiet")
          Column(class: "z-field") {
            Text("$name$", class: "z-label")
            Input(value: bind name, label: "$name$", autocomplete: "name", on_submit: enter)
          }
        }
        Column(class: "z-field") {
          Text("$email$", class: "z-label")
          Input(value: bind email, label: "$email$", kind: "email", autocomplete: "username", on_submit: enter)
        }
        Column(class: "z-field") {
          Text("$password$", class: "z-label")
          Input(value: bind password, label: "$password$", kind: "password", autocomplete: if first { "new-password" } else { "current-password" }, on_submit: enter)
          if first { Text("$password_help$", class: "z-hint") }
        }
        if problem != "" { Banner(text: problem, tone: "error") }
        Button(label: if busy { "$one_moment$" } else { if first { "$create_account$" } else { "$sign_in$" } }, disabled: busy, on_click: enter)
      }
    }
  }
}

view ZarpaTeam() uses [ui, net, storage.local] {
  state people: List<ZarpaAccount> = []
  state loading: Bool = true
  state problem: String = ""

  on_mount { if ui.get_token() != "" { reload() } }

  fn reload() uses [ui, net] {
    match ZarpaAccounts.people() {
      Ok(found) => { people = found problem = "" }
      Err(reason) => { problem = zarpa_failed(reason) }
    }
    loading = false
  }
  render {
    ZarpaShell(section: "/team", title: "$team$") {
      Row(class: "z-header", justify: "between") {
        Heading("$team$")
        Link("$add_person$", to: "/team/new", class: "z-primary")
      }
      Column(class: "z-table z-cols-3") {
        Row(class: "z-row z-head") {
          Text("$name$", class: "z-cell")
          Text("$email$", class: "z-cell")
          Text("$role$", class: "z-cell")
        }
        if loading {
          for line in 1..=3 { Row(class: "z-row z-skeleton", key: line.to_string()) { Text("", class: "z-cell") } }
        } else {
          if problem != "" {
            Column(class: "z-notice") {
              Text(problem)
              Button(label: "$try_again$", variant: "secondary", size: "sm", on_click: reload)
            }
          }
          for person in people {
            Link(to: "/team/{person.id}", class: "z-row z-item", key: person.id) {
              Text(person.name, class: "z-cell z-first")
              Row(class: "z-cell") { Text("$email$", class: "z-tag") Text(person.email) }
              Row(class: "z-cell z-state") { Text("$role$", class: "z-tag") Badge(text: if person.role == "admin" { "$admin$" } else { "$member$" }, tone: "neutral") }
            }
          }
        }
      }
    }
  }
}

view ZarpaPerson(id: String) uses [ui, net, storage.local] {
  state person: String = ""
  state name: String = ""
  state email: String = ""
  state role: String = "member"
  state password: String = ""
  state loading: Bool = true
  state missing: String = ""
  state busy: Bool = false
  state asking: Bool = false
  state problem: String = ""

  on_mount { if ui.get_token() != "" { load() } }

  fn load() uses [ui, net] {
    if id != "" {
      match ZarpaAccounts.person(id) {
        Ok(found) => {
          person = found.name
          name = found.name
          email = found.email
          role = found.role
        }
        Err(reason) => { missing = zarpa_failed(reason) }
      }
    }
    loading = false
  }
  fn save() uses [ui, net] {
    if busy { return }
    busy = true
    problem = ""
    let sent = if id == "" { ZarpaAccounts.add_person(name, email, role, password) } else { ZarpaAccounts.change_person(id, name, email, role, password) }
    busy = false
    match sent {
      Ok(_) => { ui.toast("$saved$") ui.navigate("/team") }
      Err(reason) => { problem = zarpa_failed(reason) }
    }
  }
  fn remove() uses [ui, net] {
    if busy { return }
    busy = true
    let sent = ZarpaAccounts.remove_person(id)
    busy = false
    asking = false
    match sent {
      Ok(_) => { ui.toast("$deleted$") ui.navigate("/team") }
      Err(reason) => { problem = zarpa_failed(reason) }
    }
  }
  render {
    ZarpaShell(section: "/team", title: if id == "" { "$add_person$" } else { person }) {
      Column(class: "z-narrow") {
        Link("$team$", to: "/team", class: "z-back")
        Heading(if id == "" { "$add_person$" } else { person })
        if missing != "" {
          Column(class: "z-notice z-panel") { Text(missing) }
        } else {
          Column(class: if loading { "z-form z-waiting" } else { "z-form" }) {
            Column(class: "z-field") {
              Text("$name$", class: "z-label")
              Input(value: bind name, label: "$name$", disabled: loading, autocomplete: "off")
            }
            Column(class: "z-field") {
              Text("$email$", class: "z-label")
              Input(value: bind email, label: "$email$", kind: "email", disabled: loading, autocomplete: "off")
            }
            Column(class: "z-field") {
              Text("$role$", class: "z-label")
              Select(value: bind role, options: ["member", "admin"], labels: ["$member$", "$admin$"], label: "$role$", disabled: loading)
              Text("$role_help$", class: "z-hint")
            }
            Column(class: "z-field") {
              Text(if id == "" { "$password$" } else { "$new_password$" }, class: "z-label")
              Input(value: bind password, label: if id == "" { "$password$" } else { "$new_password$" }, kind: "password", disabled: loading, autocomplete: "new-password")
              Text(if id == "" { "$password_share$" } else { "$password_keep$" }, class: "z-hint")
            }
            if problem != "" { Banner(text: problem, tone: "error") }
            Row(class: "z-actions", justify: "between") {
              Row(gap: 8) {
                Button(label: if busy { "$saving$" } else { "$save$" }, disabled: busy || loading, on_click: save)
                Link("$cancel$", to: "/team", class: "z-secondary")
              }
              if id != "" { Button(label: "$remove$", variant: "danger", disabled: busy || loading, on_click: () => { asking = true }) }
            }
          }
        }
      }
      Modal(open: asking, title: "$remove_person$", subtitle: person, on_close: () => { asking = false }) {
        Text("$remove_person_help$")
        Row(class: "z-actions", justify: "end") {
          Button(label: "$cancel$", variant: "secondary", on_click: () => { asking = false })
          Button(label: "$remove$", variant: "danger", class: "z-danger", disabled: busy, on_click: remove)
        }
      }
    }
  }
}

view ZarpaNewPerson() uses [ui, net, storage.local] { render { ZarpaPerson(id: "") } }

view ZarpaMyAccount() uses [ui, net, storage.local] {
  state name: String = ""
  state email: String = ""
  state current: String = ""
  state password: String = ""
  state busy: Bool = false
  state problem: String = ""

  on_mount { if ui.get_token() != "" { load() } }

  fn load() uses [ui, net, storage.local] {
    match ZarpaAccounts.me() {
      Ok(found) => {
        name = found.name
        email = found.email
        storage.set("zarpa.name", found.name)
        storage.set("zarpa.admin", (found.role == "admin").to_string())
      }
      Err(reason) => { problem = zarpa_failed(reason) }
    }
  }
  fn save() uses [ui, net] {
    if busy { return }
    busy = true
    problem = ""
    let sent = ZarpaAccounts.change_password(current, password)
    busy = false
    match sent {
      Ok(_) => { current = "" password = "" ui.toast("$password_changed$") }
      Err(reason) => { problem = zarpa_failed(reason) }
    }
  }
  render {
    ZarpaShell(section: "/account", title: "$account$") {
      Column(class: "z-narrow") {
        Heading("$account$")
        Text("{name} · {email}", class: "z-quiet")
        Column(class: "z-form") {
          Column(class: "z-field") {
            Text("$current_password$", class: "z-label")
            Input(value: bind current, label: "$current_password$", kind: "password", autocomplete: "current-password", on_submit: save)
          }
          Column(class: "z-field") {
            Text("$new_password$", class: "z-label")
            Input(value: bind password, label: "$new_password$", kind: "password", autocomplete: "new-password", on_submit: save)
            Text("$password_help$", class: "z-hint")
          }
          if problem != "" { Banner(text: problem, tone: "error") }
          Row(class: "z-actions") { Button(label: if busy { "$saving$" } else { "$change_password$" }, disabled: busy, on_click: save) }
        }
      }
    }
  }
}
