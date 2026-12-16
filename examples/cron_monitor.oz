// Onza v1.8 Example — Uptime & Webhook Health Monitor (@cron + @every + net.get + WebSockets)
// Compiles to a single ~100KB native C11 binary (`onza build examples/cron_monitor.oz --target c`).

@timestamps
model MonitorTarget {
  id: String
  name: String
  url: String
  status: String
  last_checked_ms: Int
}

fn classify_health(ok_resp: Bool) -> String {
  if ok_resp { "healthy" } else { "degraded" }
}

service MonitorApi {
  @get "/api/monitors"
  fn list_monitors() -> List<MonitorTarget> uses [db.read] {
    db.all("MonitorTarget")
  }

  @post "/api/monitors"
  fn add_monitor(name: String, url: String) -> Result<MonitorTarget, String> uses [db.write] {
    let target = MonitorTarget(
      id: uid(),
      name: name.trim(),
      url: url.trim(),
      status: "pending",
      last_checked_ms: 0
    )
    db.insert("MonitorTarget", target)
    ok(target)
  }

  @every 30
  fn poll_targets() -> Int uses [db.read, db.write, net, time] {
    let targets = db.all("MonitorTarget")
    let checked = 0
    for t in targets {
      let resp = net.get(t.url, timeout_ms: 5000)
      let next_status = classify_health(resp.is_ok())
      let updated = t.with(status: next_status, last_checked_ms: time.now())
      db.update("MonitorTarget", t.id, updated)
      if next_status != "healthy" {
        realtime.publish("alerts", "ALERT: {t.name} ({t.url}) is {next_status}")
      }
    }
    targets.len()
  }

  @cron "*/5 * * * *"
  fn five_minute_digest() -> Bool uses [db.read, net] {
    let total = db.count("MonitorTarget")
    realtime.publish("alerts", "Digest: watching {total} target(s)")
    true
  }
}

view MonitorDashboard() uses [ui, net] {
  state targets: List<MonitorTarget> = []
  state alerts: List<String> = []

  on_mount {
    targets = MonitorApi.list_monitors()
  }

  on_channel "alerts" (msg: String) {
    alerts = alerts.concat([msg])
  }

  render {
    Page(title: "Onza Uptime Monitor", theme: "focus", width: "lg") {
      Column(gap: 16) {
        Heading("Service Uptime Monitor")
        Grid(columns: 2, gap: 12) {
          for t in targets {
            Card(padding: 16, radius: "md") {
              Row(justify: "between", align: "center") {
                Column(gap: 4) {
                  Subheading(t.name)
                  Text(t.url, muted: true)
                }
                Badge(t.status, tone: if t.status == "healthy" { "success" } else { "warning" })
              }
            }
          }
        }
        Card(padding: 16, radius: "md") {
          Column(gap: 6) {
            Subheading("Live Alert Stream")
            for a in alerts {
              Text(a)
            }
          }
        }
      }
    }
  }
}

route "/" -> MonitorDashboard

test "monitor health classifier" {
  assert(classify_health(true) == "healthy")
  assert(classify_health(false) == "degraded")
}
