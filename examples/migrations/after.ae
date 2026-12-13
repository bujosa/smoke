model Task {
  id: String
  @index title: String
  @ref(Team, set_null) @index team_id: Option<String> = None
  @index seq: Option<Int>
  active: Bool = true
  priority: Int = -2
  weight: Float = 0.5
  owner: String = "O'Brien"
}
model Team { id: String; @unique name: String }
