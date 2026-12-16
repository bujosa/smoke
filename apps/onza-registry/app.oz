// Onza Package Registry — Self-hostable full-stack package catalog & JSON API written 100% in Onza (.oz).
// Compiles cleanly to Web SPA + Node/Bun server + Native C11 binary (`onza build --target c`).

theme registry {
  primary: "#6366f1"
  background: "#090b12"
  surface: "#121626"
  text: "#f3f5fc"
  font: "Inter"
  radius: 12
}

@timestamps
model RegistryPackage {
  id: String
  @unique name: String
  version: String
  description: String
  license: String
  permissions: String
  integrity: String
  downloads: Int
}

fn is_pure_package(perms: String) -> Bool {
  perms.trim() == "" || perms.trim() == "[]"
}

fn install_snippet(name: String, version: String) -> String {
  "onza add {name} --registry https://registry.onza.dev --version {version}"
}

service RegistryApi {
  @get "/api/packages"
  fn list_packages() -> List<RegistryPackage> uses [db.read] {
    db.all("RegistryPackage")
  }

  @get "/api/packages/:name"
  fn get_package(name: String) -> Result<RegistryPackage, String> uses [db.read] {
    let items = db.where("RegistryPackage", name: name)
    if items.len() == 0 {
      return err("Package '{name}' not found")
    }
    ok(items[0])
  }

  @post "/api/packages/publish"
  fn publish_package(
    name: String,
    version: String,
    description: String,
    license: String,
    permissions: String,
    integrity: String
  ) -> Result<RegistryPackage, String> uses [db.read, db.write] {
    let clean = name.trim().to_lower()
    if clean.len() < 2 {
      return err("Package name must be at least 2 characters")
    }
    let existing = db.where("RegistryPackage", name: clean)
    let id = if existing.len() > 0 { existing[0].id } else { clean }
    let prev_dl = if existing.len() > 0 { existing[0].downloads } else { 0 }
    let pkg = RegistryPackage(
      id: id,
      name: clean,
      version: version.trim(),
      description: description.trim(),
      license: if license.trim() == "" { "MIT" } else { license.trim() },
      permissions: permissions.trim(),
      integrity: integrity.trim(),
      downloads: prev_dl
    )
    if existing.len() > 0 {
      db.update("RegistryPackage", id, pkg)
    } else {
      db.insert("RegistryPackage", pkg)
    }
    ok(pkg)
  }

  @post "/api/packages/seed"
  fn seed_official() -> Int uses [db.read, db.write] {
    if db.count("RegistryPackage") > 0 {
      return db.count("RegistryPackage")
    }
    db.insert("RegistryPackage", RegistryPackage(
      id: "onza-validate",
      name: "onza-validate",
      version: "1.0.0",
      description: "Pure zero-effect input validation, emails, URLs, slugs, and password scoring",
      license: "MIT",
      permissions: "[]",
      integrity: "sha256:official-pure-validate",
      downloads: 1240
    ))
    db.insert("RegistryPackage", RegistryPackage(
      id: "onza-money",
      name: "onza-money",
      version: "1.0.0",
      description: "Pure integer-cents currency arithmetic, tax, discounts, and DisplayMoney trait",
      license: "MIT",
      permissions: "[]",
      integrity: "sha256:official-pure-money",
      downloads: 980
    ))
    db.insert("RegistryPackage", RegistryPackage(
      id: "onza-datetime",
      name: "onza-datetime",
      version: "1.0.0",
      description: "Pure duration formatting, relative time_ago, and calendar helpers",
      license: "MIT",
      permissions: "[]",
      integrity: "sha256:official-pure-datetime",
      downloads: 860
    ))
    db.insert("RegistryPackage", RegistryPackage(
      id: "onza-http",
      name: "onza-http",
      version: "1.0.0",
      description: "Pure RFC 7807 Problem Details and pagination metadata helpers",
      license: "MIT",
      permissions: "[]",
      integrity: "sha256:official-pure-http",
      downloads: 1105
    ))
    db.insert("RegistryPackage", RegistryPackage(
      id: "onza-ui",
      name: "onza-ui",
      version: "1.0.0",
      description: "Capability-sandboxed SaaS UI components (KpiTile, EmptyNotice, PricingTier)",
      license: "MIT",
      permissions: "ui",
      integrity: "sha256:official-ui-kit",
      downloads: 745
    ))
    db.insert("RegistryPackage", RegistryPackage(
      id: "onza-auth",
      name: "onza-auth",
      version: "1.0.0",
      description: "Pure RBAC role hierarchy and multi-tenant authorization helpers",
      license: "MIT",
      permissions: "[]",
      integrity: "sha256:official-pure-auth",
      downloads: 910
    ))
    db.count("RegistryPackage")
  }
}

view RegistryHome() uses [ui, net] {
  state packages: List<RegistryPackage> = []
  state query: String = ""
  state pure_only: Bool = false
  state selected: String = "onza-money"

  derived visible = packages.filter((p) => {
    let q = query.trim().to_lower()
    let matches_q = q == "" || p.name.to_lower().contains(q) || p.description.to_lower().contains(q)
    let matches_pure = !pure_only || is_pure_package(p.permissions)
    matches_q && matches_pure
  })

  on_mount {
    RegistryApi.seed_official()
    packages = RegistryApi.list_packages()
  }

  fn toggle_pure() uses [ui] {
    pure_only = !pure_only
  }

  fn pick_pkg(name: String) uses [ui] {
    selected = name
  }

  render {
    Page(title: "Onza Package Registry", theme: "registry", width: "lg") {
      Column(gap: 24) {
        Row(justify: "between", align: "center") {
          Column(gap: 6) {
            Badge("Capability-Audited · Zero Postinstall Scripts", tone: "info")
            Heading("Onza Package Registry")
            Text("Every package declares static compile-time capability permissions and SHA-256 content digests.", muted: true)
          }
          Button(
            label: if pure_only { "Showing Pure Only" } else { "Filter Pure []" },
            on_click: toggle_pure
          )
        }

        Input(value: bind query, placeholder: "Search packages (money, auth, http, ui, validate)...")

        Grid(columns: 2, gap: 16) {
          for pkg in visible {
            Card(padding: 18, radius: "lg") {
              Column(gap: 10) {
                Row(justify: "between", align: "center") {
                  Subheading("{pkg.name}@{pkg.version}")
                  Badge(
                    if is_pure_package(pkg.permissions) { "pure []" } else { "[{pkg.permissions}]" },
                    tone: if is_pure_package(pkg.permissions) { "success" } else { "warning" }
                  )
                }
                Text(pkg.description, muted: true)
                CodeBlock(
                  title: "Install",
                  lang: "sh",
                  code: install_snippet(pkg.name, pkg.version)
                )
              }
            }
          }
        }
      }
    }
  }
}

route "/" -> RegistryHome

test "registry pure permission check and install command" {
  assert(is_pure_package("[]"))
  assert(!is_pure_package("ui"))
  assert(install_snippet("onza-money", "1.0.0").contains("onza add onza-money"))
}
