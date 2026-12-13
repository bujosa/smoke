//! Operations scoped to the calling server request or console program.
//! Each operation has one deadline. Pools also cap the number of active callbacks.
pub(crate) const METHODS: &[&str] = &["all", "race", "any", "map", "settle", "select"];
pub(crate) const MAX_ACTIVE: usize = 32;

/// Used when a call leaves the limit or the deadline out.
pub(crate) const DEFAULT_ACTIVE: usize = 8;
pub(crate) const DEFAULT_TIMEOUT_MS: i64 = 30_000;

pub(crate) fn pool(method: &str) -> bool {
    matches!(method, "map" | "settle")
}

/// Argument positions of one call. The limit and the deadline are optional:
/// `parallel.map(items, work)` and `parallel.all([a(), b()])` use the defaults.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Shape {
    pub limit: Option<usize>,
    pub timeout: Option<usize>,
    pub callback: Option<usize>,
}

pub(crate) fn shape(method: &str, count: usize) -> Option<Shape> {
    let positions = |limit, timeout, callback| {
        Some(Shape {
            limit,
            timeout,
            callback,
        })
    };
    match (pool(method), count) {
        (true, 4) => positions(Some(1), Some(2), Some(3)),
        (true, 2) => positions(None, None, Some(1)),
        (false, 2) => positions(None, Some(1), None),
        (false, 1) => positions(None, None, None),
        _ => None,
    }
}

pub(crate) fn arity(method: &str) -> &'static str {
    if pool(method) {
        "2 or 4"
    } else {
        "1 or 2"
    }
}

pub(crate) fn signature(method: &str) -> String {
    if method == "select" {
        return "parallel.select(channels: List<Channel<T>>, timeout_ms: Int = 30000) -> Result<T, String>"
            .into();
    }
    let inputs = if pool(method) {
        "items: List<T>, [limit: Int = 8, timeout_ms: Int = 30000,] (item: T) => U | Result<U, String>"
    } else {
        "tasks: [call() | callback | () => T | Result<T, String>, ...], timeout_ms: Int = 30000"
    };
    let value = match method {
        "map" => "List<U>",
        "settle" => "List<Result<U, String>>",
        "all" => "List<T>",
        _ => "T",
    };
    format!("parallel.{method}({inputs}) -> Result<{value}, String>")
}
