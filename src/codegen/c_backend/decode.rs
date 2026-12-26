//! Decoders that turn a JSON value into a C value, or into the text that says what is
//! wrong with it. The rules and the messages are those of `__ae_decode_*` in JavaScript.
//!
//! Each type gets its own C function, only when something in the program reads it.

use super::*;

#[derive(Default)]
pub(super) struct Decoders {
    seen: HashSet<String>,
    waiting: Vec<CTy>,
}

fn decoder(ty: &CTy) -> Result<String, &'static str> {
    Ok(format!("ae_dec_{}", ty.tag_suffix()?))
}

/// The name of a type as the program wrote it, without the arguments of a generic one.
pub(super) fn written(name: &str) -> &str {
    name.split("__G__").next().unwrap_or(name)
}

impl Decoders {
    pub(super) fn need(&mut self, ty: &CTy) -> Result<String, &'static str> {
        let name = decoder(ty)?;
        if !matches!(ty, CTy::Int | CTy::Float | CTy::Bool | CTy::Str)
            && self.seen.insert(name.clone())
        {
            self.waiting.push(ty.clone());
        }
        Ok(name)
    }

    /// The declarations and the bodies of every decoder asked for, and of those they use.
    pub(super) fn emit<'a>(
        &mut self,
        scope: &mut CScope<'a>,
        consts: &[&'a ConstDecl],
    ) -> Result<(String, String), &'static str> {
        let (mut declarations, mut bodies) = (String::new(), String::new());
        while let Some(ty) = self.waiting.pop() {
            scope.reg.register(&ty);
            let head = format!(
                "static const char *{}(AeArena *__a, const char *v, const AeAt *at, {} *out)",
                decoder(&ty)?,
                ty.c_type()
            );
            declarations.push_str(&format!("{head};\n"));
            let body = self.body(&ty, scope, consts)?;
            bodies.push_str(&format!(
                "{head} {{\n  memset(out, 0, sizeof(*out));\n{body}}}\n"
            ));
        }
        Ok((declarations, bodies))
    }

    fn body<'a>(
        &mut self,
        ty: &CTy,
        scope: &mut CScope<'a>,
        consts: &[&'a ConstDecl],
    ) -> Result<String, &'static str> {
        Ok(match ty {
            CTy::Option(inner) => format!(
                r#"  if (!v || *v == 'n') return NULL;
  if (*v == '{{') {{
    const char *tag = ae_json_get(__a, v, "_tag");
    if (ae_json_is(__a, tag, "None")) return NULL;
    if (ae_json_is(__a, tag, "Some")) v = ae_json_get(__a, v, "value");
  }}
  const char *wrong = {}(__a, v, at, &out->val);
  out->some = !wrong;
  return wrong;
"#,
                self.need(inner)?
            ),
            CTy::Map(value) => format!(
                r#"  if (!v || *v != '{{') return ae_dec_wrong(__a, at, "Map", v);
  AeAt here = {{ at, "", 0 }};
  AeJsonPair pair;
  for (const char *p = v + 1; (p = ae_json_pair(__a, p, &pair));) {{
    if (pair.key == ae_has_nul) return ae_json_wrong(__a, at, AE_NO_NUL);
    if (AE_KEY_IS(pair, "__proto__") || AE_KEY_IS(pair, "constructor") || AE_KEY_IS(pair, "prototype")) continue;
    char *key = ae_arena_alloc(__a, pair.len + 1);
    memcpy(key, pair.key, pair.len);
    key[pair.len] = '\0';
    here.name = key;
    {} item;
    const char *wrong = {}(__a, pair.value, at ? &here : NULL, &item);
    if (wrong) return wrong;
    ae_map_{}_set(__a, out, key, item);
  }}
  return NULL;
"#,
                value.c_type(),
                self.need(value)?,
                value.tag_suffix()?
            ),
            CTy::Enum(name) => self.variants(name, scope)?,
            CTy::Model(name) => self.fields(name, scope, consts)?,
            CTy::Void | CTy::Result(..) => return Err(C_LIMIT),
            _ => {
                let item = ty.element()?;
                format!(
                    r#"  if (!v || *v != '[') return ae_dec_wrong(__a, at, "List", v);
  AeAt here = {{ at, NULL, 0 }};
  for (const char *p = ae_json_first(v); p; p = ae_json_after(p), ++here.index) {{
    {} item;
    const char *wrong = {}(__a, p, at ? &here : NULL, &item);
    if (wrong) return wrong;
    AE_PUSH(__a, *out, item);
  }}
  return NULL;
"#,
                    item.c_type(),
                    self.need(&item)?
                )
            }
        })
    }

    fn variants(&mut self, name: &str, scope: &CScope<'_>) -> Result<String, &'static str> {
        let e = scope.models.enums[name];
        let shown = written(name);
        let mut body = format!(
            r#"  if (v && *v == '"') {{
    const char *text = ae_json_text(__a, v);
    if (ae_unit_E_{name}(text, out)) return NULL;
    return ae_json_wrong(__a, at, ae_str_cat(__a, ae_str_cat(__a, "'", text), "' is not a variant of {shown}"));
  }}
"#
        );
        if has_payload(e) {
            body.push_str(
                r#"  const char *tag = v ? ae_json_get(__a, v, "_tag") : NULL;
  if (tag && *tag == '"') {
    const char *kind = ae_json_text(__a, tag), *value = ae_json_get(__a, v, "value"), *wrong;
    AeAt inside = { at, kind, 0 };
    const AeAt *here = at ? &inside : NULL;
"#,
            );
            for variant in &e.variants {
                let Some(payload) = &variant.payload else {
                    continue;
                };
                let ty = map_c_ty(payload, scope.models)?;
                body.push_str(&format!(
                    r#"    if (!strcmp(kind, {})) {{
      {} *held = ae_arena_alloc(__a, sizeof(*held));
      if ((wrong = {}(__a, value, here, held))) return wrong;
      *out = (E_{name}){{ E_{name}_{}, held }};
      return NULL;
    }}
"#,
                    c_escape(&variant.name),
                    ty.c_type(),
                    self.need(&ty)?,
                    variant.name
                ));
            }
            body.push_str("  }\n");
        }
        body.push_str(&format!(
            "  return ae_dec_wrong(__a, at, {}, v);\n",
            c_escape(shown)
        ));
        Ok(body)
    }

    fn fields<'a>(
        &mut self,
        name: &str,
        scope: &mut CScope<'a>,
        consts: &[&'a ConstDecl],
    ) -> Result<String, &'static str> {
        let model = *scope.models.records.get(name).ok_or(C_LIMIT)?;
        let shown = c_escape(&format!("{} object", written(name)));
        let mut body = format!(
            "  if (!v || *v != '{{') return ae_dec_wrong(__a, at, {shown}, v);\n{}  AeAt inside = {{ at, NULL, 0 }};\n  const AeAt *here = at ? &inside : NULL;\n  const char *wrong = NULL;\n  (void)here;\n",
            read_keys(
                "  ",
                "v",
                "f",
                &model
                    .fields
                    .iter()
                    .map(|f| f.name.as_str())
                    .collect::<Vec<_>>()
            )
        );
        if model.fields.iter().any(|f| f.default.is_some()) {
            scope.declare_consts(consts)?;
            body.push_str(&std::mem::take(&mut scope.pending));
        }
        for (i, f) in model.fields.iter().enumerate() {
            let ty = map_c_ty(&f.ty, scope.models)?;
            let read = format!(
                "wrong = {}(__a, f[{i}], here, &out->f_{});",
                self.need(&ty)?,
                f.name
            );
            body.push_str(&format!("  inside.name = {};\n", c_escape(&f.name)));
            if matches!(ty, CTy::Option(_)) && f.default.is_none() {
                body.push_str(&format!("  {read}\n"));
            } else {
                let absent = if let Some(value) = &f.default {
                    let value = scope.typed_expr(value, ty)?;
                    format!(
                        "{}    out->f_{} = {value};\n",
                        std::mem::take(&mut scope.pending),
                        f.name
                    )
                } else {
                    "    wrong = ae_json_wrong(__a, here, \"missing required field\");\n".into()
                };
                body.push_str(&format!(
                    "  if (f[{i}] && *f[{i}] != 'n') {read}\n  else {{\n{absent}  }}\n"
                ));
            }
            body.push_str("  if (wrong) return wrong;\n");
        }
        if has_rules(model) {
            body.push_str(&format!(
                "  if (at && (wrong = ae_check_M_{name}(__a, out))) return ae_json_wrong(__a, at, wrong);\n"
            ));
        }
        body.push_str("  return NULL;\n");
        Ok(body)
    }
}

/// C that points `into[i]` at the value of each key of an object, in one pass.
pub(super) fn read_keys(indent: &str, object: &str, into: &str, keys: &[&str]) -> String {
    let mut out = format!(
        "{indent}const char *{into}[{}] = {{0}};\n",
        keys.len().max(1)
    );
    if keys.is_empty() {
        return out + &format!("{indent}(void){into};\n");
    }
    out.push_str(&format!(
        "{indent}if ({object} && *{object} == '{{') {{\n{indent}  AeJsonPair pair;\n{indent}  for (const char *p = {object} + 1; (p = ae_json_pair(__a, p, &pair));) {{\n"
    ));
    for (i, key) in keys.iter().enumerate() {
        out.push_str(&format!(
            "{indent}    {}if (AE_KEY_IS(pair, {})) {into}[{i}] = pair.value;\n",
            if i > 0 { "else " } else { "" },
            c_escape(key)
        ));
    }
    out + &format!("{indent}  }}\n{indent}}}\n")
}

/// Where the arguments of a service method come from.
pub(super) enum From<'a> {
    /// A segment of the path, already as text.
    Path(usize),
    /// `?name=` in the address.
    Query,
    /// The whole body as text.
    RawBody,
    /// The whole body as one JSON value.
    Body,
    /// A field of the JSON body, or the query parameter with that name.
    Field(usize),
    /// An item of `args` in a typed call.
    Argument(usize, &'a str),
}

/// C that declares `var` and fills it, or leaves the reason in `wrong` and runs `fail`.
pub(super) fn read_param(
    p: &Param,
    var: &str,
    from: From<'_>,
    fail: &str,
    models: &CTypes<'_>,
) -> Result<String, &'static str> {
    let ty = map_c_ty(&p.ty, models)?;
    let name = c_escape(&p.name);
    let ct = ty.c_type();
    let mut out = format!("    {ct} {var};\n    memset(&{var}, 0, sizeof({var}));\n");
    let default = |out: &mut String| -> Result<bool, &'static str> {
        if let Some(value) = &p.default {
            out.push_str(&format!(
                "    {var} = {};\n",
                emit_c_const_expr(value, &ty, models)?
            ));
        }
        Ok(p.default.is_some())
    };
    let json = |value: &str| -> Result<String, &'static str> {
        Ok(format!(
            "wrong = {}(__a, {value}, &(AeAt){{ NULL, {name}, 0 }}, &{var});",
            decoder(&ty)?
        ))
    };
    match from {
        From::RawBody => {
            out.push_str(&format!("    {var} = body;\n"));
            return Ok(out);
        }
        From::Path(_) | From::Query => {
            let text = match from {
                From::Path(i) => format!("segs[{i}]"),
                _ => format!("ae_query_param(__a, query, {name})"),
            };
            let (inner, optional) = match &ty {
                CTy::Option(inner) => (&**inner, true),
                _ => (&ty, false),
            };
            let target = if optional {
                format!("{var}.val")
            } else {
                var.to_string()
            };
            let read = match inner {
                CTy::Enum(n) => {
                    format!("wrong = ae_param_E_{n}(__a, {var}_text, {name}, &{target});")
                }
                CTy::Int | CTy::Float | CTy::Bool | CTy::Str => format!(
                    "wrong = ae_param_{}(__a, {var}_text, {name}, &{target});",
                    inner.tag_suffix()?
                ),
                _ => return Err(C_LIMIT),
            };
            out.push_str(&format!("    const char *{var}_text = {text};\n"));
            if default(&mut out)? || optional {
                let some = if optional {
                    format!(" {var}.some = true;")
                } else {
                    String::new()
                };
                out.push_str(&format!("    if ({var}_text) {{ {read}{some} }}\n"));
            } else {
                out.push_str(&format!("    {read}\n"));
            }
        }
        From::Body => {
            let is_enum = match &ty {
                CTy::Option(inner) => matches!(**inner, CTy::Enum(_)),
                other => matches!(other, CTy::Enum(_)),
            };
            let value = if is_enum {
                json(&format!("ae_enum_body(__a, json, {name})"))?
            } else {
                json("json")?
            };
            out.push_str(&format!("    {value}\n"));
        }
        From::Field(i) => {
            out.push_str(&format!(
                "    const char *{var}_json = fields[{i}] ? fields[{i}] : ae_query_json(__a, query, {name});\n"
            ));
            let read = json(&format!("{var}_json"))?;
            if default(&mut out)? {
                out.push_str(&format!("    if (*{var}_json != 'n') {read}\n"));
            } else {
                out.push_str(&format!("    {read}\n"));
            }
        }
        From::Argument(i, args) => {
            out.push_str(&format!("    {}\n", json(&format!("{args}[{i}]"))?))
        }
    }
    out.push_str(&format!("    if (wrong) {{ {fail} }}\n"));
    Ok(out)
}
