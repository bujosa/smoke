// onza-validate — Pure (`permissions: []`) input validation & sanitization library for Onza.

model ValidationReport {
  valid: Bool
  field: String
  message: String
}

impl ValidationReport {
  fn pass(field: String) -> ValidationReport {
    ValidationReport(valid: true, field: field, message: "ok")
  }

  fn fail(field: String, message: String) -> ValidationReport {
    ValidationReport(valid: false, field: field, message: message)
  }

  fn is_ok(self) -> Bool {
    self.valid
  }
}

fn is_valid_email(raw: String) -> Bool {
  let s = raw.trim()
  if s.len() < 5 || s.contains(" ") {
    return false
  }
  let parts = s.split("@")
  if parts.len() != 2 {
    return false
  }
  let local = parts[0]
  let domain = parts[1]
  local.len() >= 1
    && domain.len() >= 3
    && domain.contains(".")
    && !domain.starts_with(".")
    && !domain.ends_with(".")
}

fn is_valid_url(raw: String) -> Bool {
  let s = raw.trim()
  if s.contains(" ") {
    return false
  }
  let ok_scheme = s.starts_with("https://") || s.starts_with("http://")
  ok_scheme && s.len() >= 11 && s.contains(".")
}

fn slugify(raw: String) -> String {
  raw
    .trim()
    .to_lower()
    .replace(" ", "-")
    .replace("_", "-")
    .replace("--", "-")
}

fn is_strong_password(pw: String) -> Bool {
  pw.len() >= 10
    && pw != pw.to_lower()
    && pw != pw.to_upper()
    && (pw.contains("0")
      || pw.contains("1")
      || pw.contains("2")
      || pw.contains("3")
      || pw.contains("4")
      || pw.contains("5")
      || pw.contains("6")
      || pw.contains("7")
      || pw.contains("8")
      || pw.contains("9"))
}

fn check_length(field: String, value: String, min_len: Int, max_len: Int) -> ValidationReport {
  let n = value.trim().len()
  if n < min_len {
    ValidationReport.fail(field, "{field} must be at least {min_len} characters")
  } else if n > max_len {
    ValidationReport.fail(field, "{field} must be at most {max_len} characters")
  } else {
    ValidationReport.pass(field)
  }
}

fn check_email(field: String, raw: String) -> ValidationReport {
  if is_valid_email(raw) {
    ValidationReport.pass(field)
  } else {
    ValidationReport.fail(field, "{field} must be a valid email address")
  }
}

fn sanitize_filename(raw: String) -> String {
  raw
    .trim()
    .replace("/", "_")
    .replace("\\", "_")
    .replace("..", "_")
    .replace(" ", "-")
}

test "onza-validate emails, urls, slugs, passwords, and reports" {
  assert(is_valid_email("ada@onza.dev"))
  assert(!is_valid_email("not-an-email"))
  assert(!is_valid_email("bad@.com"))
  assert(is_valid_url("https://onza.dev/docs"))
  assert(!is_valid_url("ftp://example.com"))
  assert(slugify("  Hello Onza_World  ") == "hello-onza-world")
  assert(is_strong_password("OnzaLang2026!"))
  assert(!is_strong_password("weak"))
  let ok_rep = check_length("title", "Onza v1.8", 3, 40)
  let bad_rep = check_email("email", "bad")
  assert(ok_rep.is_ok())
  assert(!bad_rep.is_ok())
  assert(sanitize_filename("../../secret file.txt") == "____secret-file.txt")
}
