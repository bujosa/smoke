// onza-auth — Pure (`permissions: []`) RBAC policy & role-hierarchy library for Onza services.

enum Role {
  Viewer
  Member
  Admin
  Owner
}

model Principal {
  user_id: String
  tenant_id: String
  role: Role
}

impl Role {
  fn rank(self) -> Int {
    match self {
      Role.Viewer => 1,
      Role.Member => 2,
      Role.Admin => 3,
      Role.Owner => 4,
    }
  }

  fn at_least(self, required: Role) -> Bool {
    self.rank() >= required.rank()
  }

  fn from_claim(raw: String) -> Role {
    let norm = raw.trim().to_lower()
    if norm == "owner" {
      Role.Owner
    } else if norm == "admin" {
      Role.Admin
    } else if norm == "member" {
      Role.Member
    } else {
      Role.Viewer
    }
  }
}

impl Principal {
  fn can_access_tenant(self, target_tenant: String) -> Bool {
    self.tenant_id == target_tenant || self.role.at_least(Role.Owner)
  }

  fn require_role(self, min_role: Role) -> Result<Bool, String> {
    if self.role.at_least(min_role) {
      ok(true)
    } else {
      err("Forbidden: insufficient role")
    }
  }

  fn require_tenant_role(self, target_tenant: String, min_role: Role) -> Result<Bool, String> {
    if !self.can_access_tenant(target_tenant) {
      return err("Forbidden: cross-tenant access denied")
    }
    self.require_role(min_role)
  }
}

test "onza-auth RBAC hierarchy and tenant isolation" {
  let member = Principal(user_id: "u1", tenant_id: "org-a", role: Role.from_claim("member"))
  let admin = Principal(user_id: "u2", tenant_id: "org-a", role: Role.from_claim("ADMIN"))
  assert(member.require_role(Role.Viewer).is_ok())
  assert(member.require_role(Role.Admin).is_err())
  assert(admin.require_tenant_role("org-a", Role.Admin).is_ok())
  assert(admin.require_tenant_role("org-b", Role.Admin).is_err())
}
