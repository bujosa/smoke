// onza-datetime — Pure (`permissions: []`) duration, relative time & calendar library for Onza.

model Duration {
  ms: Int
}

impl Duration {
  fn from_seconds(s: Int) -> Duration {
    Duration(ms: s * 1000)
  }

  fn from_minutes(m: Int) -> Duration {
    Duration(ms: m * 60000)
  }

  fn from_hours(h: Int) -> Duration {
    Duration(ms: h * 3600000)
  }

  fn to_seconds(self) -> Int {
    floor(self.ms / 1000)
  }

  fn human(self) -> String {
    format_duration_ms(self.ms)
  }
}

fn format_duration_ms(ms: Int) -> String {
  if ms < 1000 {
    "{ms}ms"
  } else if ms < 60000 {
    let s = floor(ms / 1000)
    "{s}s"
  } else if ms < 3600000 {
    let m = floor(ms / 60000)
    let rem = floor((ms - m * 60000) / 1000)
    if rem == 0 { "{m}m" } else { "{m}m {rem}s" }
  } else {
    let h = floor(ms / 3600000)
    let rem_m = floor((ms - h * 3600000) / 60000)
    if rem_m == 0 { "{h}h" } else { "{h}h {rem_m}m" }
  }
}

fn time_ago(now_ms: Int, then_ms: Int) -> String {
  let diff = now_ms - then_ms
  if diff < 0 {
    "in the future"
  } else if diff < 5000 {
    "just now"
  } else if diff < 60000 {
    let s = floor(diff / 1000)
    "{s}s ago"
  } else if diff < 3600000 {
    let m = floor(diff / 60000)
    "{m}m ago"
  } else if diff < 86400000 {
    let h = floor(diff / 3600000)
    "{h}h ago"
  } else {
    let d = floor(diff / 86400000)
    "{d}d ago"
  }
}

fn is_leap_year(year: Int) -> Bool {
  (year % 4 == 0 && year % 100 != 0) || (year % 400 == 0)
}

fn days_in_month(year: Int, month: Int) -> Int {
  if month == 2 {
    if is_leap_year(year) { 29 } else { 28 }
  } else if month == 4 || month == 6 || month == 9 || month == 11 {
    30
  } else {
    31
  }
}

test "onza-datetime durations, time_ago, and calendar helpers" {
  assert(Duration.from_minutes(5).to_seconds() == 300)
  assert(Duration.from_hours(2).human() == "2h")
  assert(format_duration_ms(125000) == "2m 5s")
  assert(time_ago(100000, 98000) == "just now")
  assert(time_ago(300000, 120000) == "3m ago")
  assert(is_leap_year(2024))
  assert(!is_leap_year(2025))
  assert(days_in_month(2024, 2) == 29)
  assert(days_in_month(2025, 2) == 28)
}
