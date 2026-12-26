//! The part of the C server that turns a request into a call to a service method.
//!
//! The order of the checks and every message follow the JavaScript server: who is asking,
//! how often, the body, the arguments, the hooks, and then the method.

use super::decode::{read_keys, read_param, From};
use super::*;

pub(super) struct Routes<'a> {
    pub(super) methods: &'a [(&'a ServiceDecl, &'a FnDecl, String, CTy)],
    pub(super) functions: &'a HashMap<String, (String, CTy)>,
    pub(super) models: &'a CTypes<'a>,
    /// Whether the program has `@before`, `@after`, `@on_error` or `@use`.
    pub(super) hooks: bool,
}

/// A segment that starts with `:` accepts any text.
fn is_param(segment: &str) -> bool {
    segment.starts_with(':')
}

fn segments(path: &str) -> Vec<&str> {
    path.trim_matches('/')
        .split('/')
        .filter(|s| !s.is_empty())
        .collect()
}

/// C that is true when the request path has the shape of a route.
fn path_matches(path: &str) -> String {
    let parts = segments(path);
    let each: String = parts
        .iter()
        .enumerate()
        .map(|(i, part)| {
            if is_param(part) {
                format!(" && *segs[{i}]")
            } else {
                format!(" && strcmp(segs[{i}], {}) == 0", c_escape(part))
            }
        })
        .collect();
    format!("nsegs == {}{each}", parts.len())
}

impl Routes<'_> {
    /// Ends a REST request with an error, after the hooks that want to know.
    fn refuse(&self, status: &str, message: &str) -> String {
        if self.hooks {
            format!("return ae_finish_err(arena, path, {status}, {message}, out);")
        } else {
            format!("return ae_error(out, {status}, {message});")
        }
    }

    fn sign_in(&self, m: &FnDecl, refuse: impl Fn(&str, &str) -> String) -> String {
        let admin = m.uses.iter().any(|u| u.name == "auth.admin");
        let mut out = String::new();
        if admin || m.uses.iter().any(|u| u.name == "auth.user") {
            out.push_str(&format!(
                "    if (!ae_tls_user.valid) {}\n",
                refuse("401", "\"Unauthorized: missing or invalid token\"")
            ));
        }
        if admin {
            out.push_str(&format!(
                "    if (strcmp(ae_tls_user.role, \"admin\") != 0) {}\n",
                refuse("403", "\"Forbidden: admin role required\"")
            ));
        }
        out
    }

    fn rate_limit(&self, m: &FnDecl, id: usize, refuse: &str) -> String {
        let Some((per_minute, _)) = m.rate_limit_rpm else {
            return String::new();
        };
        format!(
            "    if (!ae_rl_check(meta->peer_ip, {id}, {per_minute}, &meta->rl_limit, &meta->rl_rem)) {{\n      __atomic_fetch_add(&ae_stat_rate_limited, 1, __ATOMIC_RELAXED);\n      {refuse}\n    }}\n"
        )
    }

    /// `@before` and `@use`, which can stop the request.
    fn guards(&self, s: &ServiceDecl, m: &FnDecl) -> Result<String, &'static str> {
        if !self.hooks {
            return Ok(String::new());
        }
        let mut out = String::from(
            "    {\n      const char *reason = NULL;\n      int status = ae_run_global_before(arena, path, &reason);\n      if (status) return ae_finish_err(arena, path, status, reason, out);\n    }\n",
        );
        for (name, _) in s.middlewares.iter().chain(m.middlewares.iter()) {
            let (cname, ret) = self.functions.get(name).ok_or(C_LIMIT)?;
            if matches!(ret, CTy::Result(..)) {
                out.push_str(&format!(
                    "    {{\n      {} guard = {cname}(arena);\n      if (!guard.ok) {{\n        int status = 400;\n        const char *reason = NULL;\n        ae_parse_hook_err(guard.err, &status, &reason);\n        return ae_finish_err(arena, path, status, reason, out);\n      }}\n    }}\n",
                    ret.c_type()
                ));
            } else {
                out.push_str(&format!("    {cname}(arena);\n"));
            }
        }
        Ok(out)
    }

    fn after(&self) -> &'static str {
        if self.hooks {
            "    ae_run_after_hooks(arena, path, 200);\n"
        } else {
            ""
        }
    }

    /// Every `@get`, `@post`, `@put`, `@patch` and `@delete`.
    pub(super) fn rest(&self) -> Result<String, &'static str> {
        let mut routes: Vec<(usize, Vec<bool>)> = self
            .methods
            .iter()
            .enumerate()
            .filter_map(|(i, (_, m, _, _))| {
                let route = m.http_route.as_ref()?;
                Some((
                    i,
                    segments(&route.path).iter().map(|s| is_param(s)).collect(),
                ))
            })
            .collect();
        // A fixed segment wins over a parameter, wherever each route was written.
        routes.sort_by(|a, b| a.1.cmp(&b.1));
        let mut out = String::new();
        for (i, _) in &routes {
            out.push_str(&self.route(*i)?);
        }
        out.push_str(&self.no_route(&routes));
        Ok(out)
    }

    fn route(&self, index: usize) -> Result<String, &'static str> {
        let (s, m, cname, ret) = &self.methods[index];
        let route = m.http_route.as_ref().ok_or(C_LIMIT)?;
        let parts = segments(&route.path);
        let mut out = format!(
            "  if (strcmp(method, {}) == 0 && {}) {{\n    AeArena *__a = arena;\n    const char *wrong = NULL;\n    (void)__a; (void)wrong;\n",
            c_escape(&route.method),
            path_matches(&route.path)
        );
        out.push_str(&self.sign_in(m, |status, message| self.refuse(status, message)));
        out.push_str(&self.rate_limit(m, index, &self.refuse("429", "\"Too Many Requests\"")));

        let ttl = m
            .cache_ttl_secs
            .filter(|_| route.method == "GET")
            .map(|(ttl, _)| ttl);
        let cached = if ttl.is_some() {
            format!(
                "    char cache_key[256];\n    int key_len = snprintf(cache_key, sizeof(cache_key), \"%d:%s?%s\", {index}, path, query);\n    bool shared = !ae_tls_user.valid && key_len >= 0 && (size_t)key_len < sizeof(cache_key);\n    ae_tls_http.private_response = false;\n    uint64_t written = __atomic_load_n(&ae_db_write_gen, __ATOMIC_RELAXED);\n    if (shared && ae_cache_get(cache_key, written, out)) {{\n      __atomic_fetch_add(&ae_stat_cache_hits, 1, __ATOMIC_RELAXED);\n      meta->cache_hdr = \"HIT\";\n{}      return 200;\n    }}\n",
                self.after()
            )
        } else {
            String::new()
        };
        if !self.hooks {
            out.push_str(&cached);
        }

        let has_body = matches!(route.method.as_str(), "POST" | "PUT" | "PATCH");
        let rest: Vec<&Param> = m
            .params
            .iter()
            .filter(|p| !parts.iter().any(|s| s.strip_prefix(':') == Some(&p.name)))
            .collect();
        let raw_body = route.takes_raw_body(&rest);
        let one_value = has_body && !raw_body && rest.len() == 1 && {
            let ty = map_c_ty(&rest[0].ty, self.models)?;
            let inner = match &ty {
                CTy::Option(inner) => inner,
                other => other,
            };
            !matches!(inner, CTy::Int | CTy::Float | CTy::Bool | CTy::Str)
        };
        if has_body {
            out.push_str(&format!(
                "    if (meta->req_body_len > AE_MAX_BODY) {}\n",
                self.refuse("413", "\"Request payload exceeds 1 MiB limit\"")
            ));
            if raw_body {
                out.push_str(&format!(
                    "    body = ae_body_text(__a, body, meta->req_body_len);\n    if (body == ae_has_nul) {}\n",
                    self.refuse("400", "\"body: \" AE_NO_NUL")
                ));
            } else {
                out.push_str(&format!(
                    "    const char *json = ae_body_json(__a, body, meta->req_body_len);\n    if (json == ae_not_json) {}\n",
                    self.refuse("400", "\"Invalid JSON body\"")
                ));
                if !one_value && !rest.is_empty() {
                    let names: Vec<&str> = rest.iter().map(|p| p.name.as_str()).collect();
                    out.push_str(&read_keys("    ", "json", "fields", &names));
                }
            }
        }
        let refuse = self.refuse("400", "wrong");
        let mut call = vec!["arena".to_string()];
        for (i, p) in m.params.iter().enumerate() {
            let var = format!("arg_{i}");
            let from = if let Some(at) = parts
                .iter()
                .position(|s| s.strip_prefix(':') == Some(&p.name))
            {
                From::Path(at)
            } else if raw_body {
                From::RawBody
            } else if one_value {
                From::Body
            } else if has_body {
                From::Field(rest.iter().position(|r| r.name == p.name).ok_or(C_LIMIT)?)
            } else {
                From::Query
            };
            out.push_str(&read_param(p, &var, from, &refuse, self.models)?);
            call.push(var);
        }
        out.push_str(&self.guards(s, m)?);
        if self.hooks {
            out.push_str(&cached);
        }

        let mut done = String::new();
        if let Some(ttl) = ttl {
            done.push_str(&format!(
                "    __atomic_fetch_add(&ae_stat_cache_misses, 1, __ATOMIC_RELAXED);\n    if (shared && !ae_tls_http.private_response) ae_cache_put(cache_key, out->data, out->len, {ttl}, written);\n    meta->cache_hdr = \"MISS\";\n"
            ));
        }
        done.push_str(self.after());
        done.push_str("    return 200;\n");
        let call = format!("{cname}({})", call.join(", "));
        out.push_str(&match ret {
            CTy::Void => format!("    {call};\n    ae_sb_puts(out, \"null\", 4);\n{done}"),
            CTy::Option(inner) => format!(
                "    {} result = {call};\n    if (!result.some) {}\n{}{done}",
                ret.c_type(),
                self.refuse("404", "\"Not found\""),
                emit_c_json_write("out", "result.val", inner)
            ),
            CTy::Result(inner, err) if **err == CTy::Str => format!(
                "    {} result = {call};\n    if (!result.ok) {{\n      int status = 400;\n      const char *reason = NULL;\n      ae_parse_hook_err(result.err, &status, &reason);\n      {}\n    }}\n{}{done}",
                ret.c_type(),
                self.refuse("status", "reason"),
                emit_c_json_write("out", "result.val", inner)
            ),
            CTy::Result(inner, err) => format!(
                "    {} result = {call};\n    if (!result.ok) {{\n      ae_sb_puts(out, \"{{\\\"error\\\":\", 9);\n{}      ae_sb_putc(out, '}}');\n      return 400;\n    }}\n{}{done}",
                ret.c_type(),
                emit_c_json_write("out", "result.err", err),
                emit_c_json_write("out", "result.val", inner)
            ),
            _ => format!(
                "    {} result = {call};\n{}{done}",
                ret.c_type(),
                emit_c_json_write("out", "result", ret)
            ),
        });
        out.push_str("  }\n");
        Ok(out)
    }

    /// The path exists with another method, or nothing answers there.
    fn no_route(&self, routes: &[(usize, Vec<bool>)]) -> String {
        if routes.is_empty() {
            return String::new();
        }
        let mut shapes: Vec<(String, Vec<&str>)> = Vec::new();
        let mut list = Vec::new();
        for (i, _) in routes {
            let Some(route) = &self.methods[*i].1.http_route else {
                continue;
            };
            let shape = path_matches(&route.path);
            match shapes.iter_mut().find(|(known, _)| *known == shape) {
                Some((_, methods)) => methods.push(&route.method),
                None => shapes.push((shape, vec![&route.method])),
            }
        }
        for (_, m, _, _) in self.methods {
            if let Some(route) = &m.http_route {
                list.push(crate::json::escape_str(&format!(
                    "{} {}",
                    route.method, route.path
                )));
            }
        }
        let mut out = String::from("  if (!ae_builtin(path)) {\n");
        for (shape, methods) in &shapes {
            for method in methods {
                out.push_str(&format!(
                    "    if ({shape}) ae_allow(meta, {});\n",
                    c_escape(method)
                ));
            }
        }
        let list = format!(",\"routes\":[{}]}}", list.join(","));
        out + &format!(
            "    if (*meta->allow) return ae_error(out, 405, ae_text4(arena, \"Method Not Allowed: \", method, \" \", path));\n    if (strcmp(method, \"GET\") != 0) {{\n      ae_error(out, 404, ae_text4(arena, \"No route for \", method, \" \", path));\n      out->len--;\n      ae_sb_puts(out, {}, {});\n      return 404;\n    }}\n  }}\n",
            c_escape(&list),
            list.len()
        )
    }

    /// `POST /_smoke/rpc/<Service>/<method>` with `{"args": [...]}`, also under an earlier prefix.
    pub(super) fn rpc(&self) -> Result<String, &'static str> {
        if self.methods.is_empty() {
            return Ok(String::new());
        }
        let refuse =
            |status: &str, message: &str| format!("return ae_error(out, {status}, {message});");
        let mut out = String::from(
            r#"  if (ae_is_rpc(path)) {
    const char *service = nsegs > 2 ? segs[2] : "", *called = nsegs > 3 ? segs[3] : "";
    const char *wrong = NULL;
    AeArena *__a = arena;
    if (strcmp(method, "POST") != 0) return ae_error(out, 405, "Method Not Allowed: RPC endpoints require POST");
    if (!ae_sent_json(meta)) return ae_error(out, 415, "Content-Type must be application/json");
"#,
        );
        for (index, (s, m, cname, ret)) in self.methods.iter().enumerate() {
            let name = format!("{}.{}", s.name, m.name);
            out.push_str(&format!(
                "    if (strcmp(service, {}) == 0 && strcmp(called, {}) == 0) {{\n",
                c_escape(&s.name),
                c_escape(&m.name)
            ));
            out.push_str(&self.sign_in(m, refuse));
            out.push_str(&format!(
                "    if (meta->req_body_len > AE_MAX_BODY) {}\n    const char *json = ae_body_json(__a, body, meta->req_body_len);\n    if (json == ae_not_json || (!json && meta->req_body_len)) {}\n",
                refuse("413", "\"Request payload exceeds 1 MiB limit\""),
                refuse("400", "\"Invalid JSON body\"")
            ));
            out.push_str(&self.rate_limit(
                m,
                10_000 + index,
                &refuse("429", "\"Too Many Requests\""),
            ));
            let fail = format!(
                "return ae_rpc_wrong(__a, out, {}, wrong, {});",
                c_escape(&name),
                matches!(ret, CTy::Result(..))
            );
            out.push_str(&format!(
                "    const char *args[{}] = {{0}};\n    wrong = ae_rpc_args(__a, json, args, {});\n    if (wrong) {{ {fail} }}\n",
                m.params.len().max(1),
                m.params.len()
            ));
            let mut call = vec!["arena".to_string()];
            for (i, p) in m.params.iter().enumerate() {
                let var = format!("arg_{i}");
                let given = Param {
                    default: None,
                    ..p.clone()
                };
                out.push_str(&read_param(
                    &given,
                    &var,
                    From::Argument(i, "args"),
                    &fail,
                    self.models,
                )?);
                call.push(var);
            }
            out.push_str(&self.guards(s, m)?);
            let call = format!("{cname}({})", call.join(", "));
            out.push_str(&if *ret == CTy::Void {
                format!("    {call};\n    ae_sb_puts(out, \"{{\\\"result\\\":null}}\", 15);\n")
            } else {
                format!(
                    "    {} result = {call};\n{}",
                    ret.c_type(),
                    emit_c_rpc_json_write("out", "result", ret)
                )
            });
            out.push_str(self.after());
            out.push_str("    return 200;\n    }\n");
        }
        out.push_str(
            "    return ae_error(out, 404, ae_text4(arena, \"Unknown RPC endpoint \", service, \".\", called));\n  }\n",
        );
        Ok(out)
    }
}
