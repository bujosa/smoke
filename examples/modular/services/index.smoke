// Backend services organized into their own module folder.
import "../models"
import "../middleware" as mw

service Notes {
  @get "/api/notes"
  fn list() -> List<Note> uses [db.read] {
    db.all("Note")
  }

  @get "/api/notes/:id"
  fn by_id(id: String) -> Option<Note> uses [db.read] {
    db.find("Note", id)
  }

  @post "/api/notes"
  fn create(title: String) -> Result<Note, String> uses [db.write] {
    let clean = title.trim()
    if clean.is_empty() {
      return err("Title is required")
    }
    let tenant = http.ctx("tenant").unwrap_or("public")
    let note = Note(id: uid(), title: clean, tenant: tenant, done: false)
    ok(db.insert("Note", note))
  }

  @use(mw.require_api_key)
  @delete "/api/notes/:id"
  fn remove(id: String) -> Result<Bool, String> uses [db.read, db.write] {
    if !db.exists("Note", id) {
      return err("404: Note not found")
    }
    ok(db.delete("Note", id))
  }
}

@use(mw.require_api_key)
service AdminStats {
  @get "/api/admin/stats"
  fn summary() -> Stats uses [db.read] {
    let tenant = http.ctx("tenant").unwrap_or("public")
    Stats(total: db.count("Note"), tenant: tenant)
  }
}
