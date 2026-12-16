// onza-http — Pure (`permissions: []`) RFC 7807 Problem Details & API pagination helpers.

model ProblemDetails {
  status: Int
  code: String
  title: String
  detail: String
}

model PageMeta {
  page: Int
  per_page: Int
  total: Int
  total_pages: Int
  has_next: Bool
  has_prev: Bool
}

impl ProblemDetails {
  fn bad_request(detail: String) -> ProblemDetails {
    ProblemDetails(status: 400, code: "BAD_REQUEST", title: "Bad Request", detail: detail)
  }

  fn unauthorized(detail: String) -> ProblemDetails {
    ProblemDetails(status: 401, code: "UNAUTHORIZED", title: "Unauthorized", detail: detail)
  }

  fn forbidden(detail: String) -> ProblemDetails {
    ProblemDetails(status: 403, code: "FORBIDDEN", title: "Forbidden", detail: detail)
  }

  fn not_found(resource: String) -> ProblemDetails {
    ProblemDetails(status: 404, code: "NOT_FOUND", title: "Not Found", detail: "{resource} was not found")
  }

  fn conflict(detail: String) -> ProblemDetails {
    ProblemDetails(status: 409, code: "CONFLICT", title: "Conflict", detail: detail)
  }

  fn is_client_error(self) -> Bool {
    self.status >= 400 && self.status < 500
  }
}

fn clamp_page_size(per_page: Int, max_limit: Int) -> Int {
  if per_page < 1 {
    20
  } else if per_page > max_limit {
    max_limit
  } else {
    per_page
  }
}

fn build_page_meta(page: Int, per_page: Int, total: Int) -> PageMeta {
  let safe_page = if page < 1 { 1 } else { page }
  let safe_size = clamp_page_size(per_page, 100)
  let total_pages = if total <= 0 { 1 } else { ceil(total / safe_size) }
  PageMeta(
    page: safe_page,
    per_page: safe_size,
    total: total,
    total_pages: total_pages,
    has_next: safe_page < total_pages,
    has_prev: safe_page > 1
  )
}

fn offset_for_page(page: Int, per_page: Int) -> Int {
  let safe_page = if page < 1 { 1 } else { page }
  (safe_page - 1) * clamp_page_size(per_page, 100)
}

test "onza-http problem details and pagination" {
  let nf = ProblemDetails.not_found("Invoice")
  assert(nf.status == 404)
  assert(nf.is_client_error())
  let meta = build_page_meta(2, 25, 60)
  assert(meta.total_pages == 3)
  assert(meta.has_next)
  assert(meta.has_prev)
  assert(offset_for_page(2, 25) == 25)
  assert(clamp_page_size(500, 100) == 100)
}
