
// $many_note$
model $Model$Page {
  items: List<$Model$>
  total: Int
$page_fields$
}

$helpers$
@prefix "/api/$slug$"
service $Model$Api {
  @get "/"
  fn list(q: String = ""$filter_param$, page: Int = 1) -> Result<$Model$Page, String> uses [auth.user, db.read] {
    let _ = zarpa_member()?
$filter_values$
    let items = db.where("$Model$", $named_by$_contains: q.trim()$filter_where$, order_by: "$order$", limit: 25, offset: (max(page, 1) - 1) * 25)
    ok($page_result$)
  }

$lookups$
  @get "/:id"
  fn by_id(id: String) -> Result<$Model$, String> uses [auth.user, db.read] {
    let _ = zarpa_member()?
    db.find("$Model$", id).ok_or("404: $not_found$")
  }

  @post "/"
  fn create($create_params$) -> Result<$Model$, String> uses [auth.user, db.read, db.write] {
    let _ = $writer$()?
$create_checks$
    let _record = $Model$(id: uid(), $create_values$)
    db.insert("$Model$", _record)
    ok(_record)
  }

  @put "/:id"
  fn update(id: String, $update_params$) -> Result<$Model$, String> uses [auth.user, db.read, db.write] {
    let _ = $writer$()?
$update_checks$
    db.transaction(() => {
      let _old = db.find("$Model$", id).ok_or("404: $not_found$")?
      let _record = _old.with($update_values$)
      db.update("$Model$", id, _record)
      ok(_record)
    })
  }

  @delete "/:id"
  fn remove(id: String) -> Result<Bool, String> uses [auth.user, db.read, db.write] {
    let _ = $writer$()?
$remove_checks$
    if !db.delete("$Model$", id) { return err("404: $not_found$") }
    ok(true)
  }
}

view $Model$List() uses [ui, net, storage.local] {
  state items: List<$Model$> = []
$name_states$
  state total: Int = 0
  state page: Int = 1
  state q: String = ""
$filter_state$
  state loading: Bool = true
  state reading: Bool = false
  state again: Bool = false
  state problem: String = ""
$write_state$

  on_mount {
    if ui.get_token() != "" {
$write_mount$
      reload()
    }
  }
  on_live [$watched$] { if ui.get_token() != "" { reload() } }

  // One request at a time. A change made meanwhile asks for another one, so the last wins.
  fn reload() uses [ui, net] {
    again = true
    if reading { return }
    reading = true
    while again {
      again = false
      match $Model$Api.list(q$filter_argument$, page) {
        Ok(found) => {
          items = found.items
          total = found.total
$name_loads$
          problem = ""
          if items.is_empty() && total > 0 && page > 1 {
            page = 1
            again = true
          }
        }
        Err(reason) => { problem = zarpa_failed(reason) }
      }
      loading = false
    }
    reading = false
  }
  fn search() uses [ui, net] {
    page = 1
    reload()
  }
$filter_action$
  fn turn(step: Int) uses [ui, net] {
    page = page + step
    reload()
  }

  render {
    ZarpaShell(section: "/$slug$", title: "$many$") {
      Row(class: "z-header", justify: "between") {
        Heading("$many$")
        $if_write$Link("$add$", to: "/$slug$/new", class: "z-primary")$end_write$
      }
      Row(class: "z-tools") {
        Input(value: bind q, kind: "search", label: "$search$", placeholder: "$search$", class: "z-search", on_change: (_) => search())
$filter_buttons$
      }
      Column(class: "z-table z-cols-$column_count$") {
        Row(class: "z-row z-head") {
$headers$
        }
        if loading {
          for line in 1..=6 { Row(class: "z-row z-skeleton", key: line.to_string()) { Text("", class: "z-cell") } }
        } else if problem != "" {
          Column(class: "z-notice") {
            Text(problem)
            Button(label: "$try_again$", variant: "secondary", size: "sm", on_click: reload)
          }
        } else if items.is_empty() {
          Column(class: "z-notice") {
            if q.trim() != ""$filter_used$ {
              Text("$no_match$")
            } else {
              Text("$empty$")
              $if_write$Link("$add$", to: "/$slug$/new", class: "z-secondary")$end_write$
            }
          }
        } else {
          for item in items {
            Link(to: "/$slug$/{item.id}", class: "z-row z-item", key: item.id) {
$cells$
            }
          }
        }
      }
      if total > 25 {
        Row(class: "z-pages", justify: "between") {
          Text("{(page - 1) * 25 + 1}–{min(page * 25, total)} $range$ {total}", class: "z-quiet")
          Row(gap: 8) {
            Button(label: "$previous$", variant: "secondary", size: "sm", disabled: page <= 1, on_click: () => turn(-1))
            Button(label: "$next$", variant: "secondary", size: "sm", disabled: page * 25 >= total, on_click: () => turn(1))
          }
        }
      }
    }
  }
}

view $Model$Form(id: String) uses [ui, net, storage.local] {
  state record_name: String = ""
$form_states$
  state loading: Bool = true
  state missing: String = ""
  state busy: Bool = false
  state asking: Bool = false
  state problem: String = ""
$write_state$
  derived heading = if id == "" { "$add$" } else { if record_name == "" { "$one$" } else { record_name } }

  on_mount {
    if ui.get_token() != "" {
$write_mount$
      load()
    }
  }
$related_live$

  fn load() uses [ui, net] {
    if id != "" {
      match $Model$Api.by_id(id) {
        Ok(found) => {
          record_name = found.$named_by$
$form_loads$
        }
        Err(reason) => { missing = zarpa_failed(reason) }
      }
    }
$choice_loads$
    loading = false
$related_load$
  }
$choice_actions$
$related_action$
  fn save() uses [ui, net] {
    if busy { return }
    problem = ""
$form_checks$
    busy = true
    let sent = if id == "" { $Model$Api.create($create_arguments$) } else { $Model$Api.update(id, $update_arguments$) }
    busy = false
    match sent {
      Ok(_) => {
        ui.toast("$saved$")
        ui.navigate("/$slug$")
      }
      Err(reason) => { problem = zarpa_failed(reason) }
    }
  }
  fn remove() uses [ui, net] {
    if busy { return }
    busy = true
    let sent = $Model$Api.remove(id)
    busy = false
    asking = false
    match sent {
      Ok(_) => {
        ui.toast("$deleted$")
        ui.navigate("/$slug$")
      }
      Err(reason) => { problem = zarpa_failed(reason) }
    }
  }

  render {
    ZarpaShell(section: "/$slug$", title: heading) {
      Column(class: "z-narrow") {
        Link("$many$", to: "/$slug$", class: "z-back")
        Heading(heading)
        if missing != "" {
          Column(class: "z-notice z-panel") {
            Text(missing)
            Link("$back$", to: "/$slug$", class: "z-secondary")
          }
        } else {
          Column(class: if loading { "z-form z-waiting" } else { "z-form" }) {
$controls$
            if problem != "" { Banner(text: problem, tone: "error") }
            $if_write$Row(class: "z-actions", justify: "between") {
              Row(gap: 8) {
                Button(label: if busy { "$saving$" } else { "$save$" }, disabled: busy || loading, on_click: save)
                Link("$cancel$", to: "/$slug$", class: "z-secondary")
              }
              if id != "" { Button(label: "$delete$", variant: "danger", disabled: busy || loading, on_click: () => { asking = true }) }
            }$end_write$
          }
$related_sections$
        }
      }
      Modal(open: asking, title: "$delete_title$", subtitle: record_name, on_close: () => { asking = false }) {
        Text("$delete_help$")
        Row(class: "z-actions", justify: "end") {
          Button(label: "$cancel$", variant: "secondary", on_click: () => { asking = false })
          Button(label: "$delete$", variant: "danger", class: "z-danger", disabled: busy, on_click: remove)
        }
      }
    }
  }
}

view $Model$New() uses [ui, net, storage.local] { render { $Model$Form(id: "") } }
