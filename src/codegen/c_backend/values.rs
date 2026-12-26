//! Values as text and `==` between any two values, as the JavaScript targets do them.
//!
//! Each type gets its own C function the first time a program needs it.

use super::*;

impl CScope<'_> {
    /// A C text with the value as `print` shows it.
    pub(super) fn text(&mut self, value: &str, ty: &CTy) -> Result<String, &'static str> {
        Ok(match ty {
            CTy::Str => value.to_string(),
            CTy::Int => format!("ae_i64_to_str(__a, {value})"),
            CTy::Float => format!("ae_f64_to_str(__a, {value})"),
            CTy::Bool => format!("(({value}) ? \"true\" : \"false\")"),
            CTy::Enum(n) if !has_payload(self.models.enums[n.as_str()]) => {
                format!("ae_str_E_{n}({value})")
            }
            CTy::Void => return Err(C_LIMIT),
            _ => {
                let name = self.show(ty)?;
                format!("ae_text_{name}(__a, {value})")
            }
        })
    }

    /// A C text with the value as it is shown inside another one.
    pub(super) fn quoted(&mut self, value: &str, ty: &CTy) -> Result<String, &'static str> {
        let text = self.text(value, ty)?;
        Ok(match ty {
            CTy::Str => format!("ae_quoted(__a, {text})"),
            CTy::Enum(n) if has_payload(self.models.enums[n.as_str()]) => {
                format!("({value}.payload ? {text} : ae_quoted(__a, {text}))")
            }
            CTy::Enum(_) => format!("ae_quoted(__a, {text})"),
            _ => text,
        })
    }

    /// A statement that writes a value inside another one.
    fn nested(&mut self, of: &str, ty: &CTy) -> Result<String, &'static str> {
        Ok(match ty {
            CTy::Str => format!("ae_sb_json_str(b, {of});"),
            CTy::Int => format!("ae_sb_i64(b, {of});"),
            CTy::Float => format!("ae_sb_f64_text(b, {of});"),
            CTy::Bool => format!("ae_sb_text(b, {of} ? \"true\" : \"false\");"),
            CTy::Enum(n) if !has_payload(self.models.enums[n.as_str()]) => {
                format!("ae_sb_json_str(b, ae_str_E_{n}({of}));")
            }
            _ => format!("ae_show_{}(b, {of});", self.show(ty)?),
        })
    }

    /// The C function that writes a value inside another one, where a text has quotes.
    fn show(&mut self, ty: &CTy) -> Result<String, &'static str> {
        let name = ty.tag_suffix()?;
        self.reg.register(ty);
        if !self.reg.seen.insert(format!("show {name}")) {
            return Ok(name);
        }
        let models = self.models;
        let body = match ty {
            CTy::Option(inner) => format!(
                "  if (!v.some) {{ ae_sb_text(b, \"none\"); return; }}\n  ae_sb_text(b, \"some(\");\n  {}\n  ae_sb_putc(b, ')');\n",
                self.nested("v.val", inner)?
            ),
            CTy::Result(ok, err) => format!(
                "  ae_sb_text(b, v.ok ? \"ok(\" : \"err(\");\n  if (v.ok) {{ {} }} else {{ {} }}\n  ae_sb_putc(b, ')');\n",
                self.nested("v.val", ok)?,
                self.nested("v.err", err)?
            ),
            CTy::Map(value) => format!(
                "  ae_sb_putc(b, '{{');\n  AE_MAP_TIDY(v);\n  for (size_t i = 0; i < v.len; ++i) {{\n    if (i) ae_sb_text(b, \", \");\n    ae_sb_key(b, v.data[i].key);\n    {}\n  }}\n  ae_sb_putc(b, '}}');\n",
                self.nested("v.data[i].val", value)?
            ),
            CTy::Model(m) => {
                let model = *models.records.get(m.as_str()).ok_or(C_LIMIT)?;
                let mut body = String::from("  (void)v;\n  ae_sb_putc(b, '{');\n");
                for (i, field) in model.fields.iter().enumerate() {
                    let comma = if i > 0 { ", " } else { "" };
                    body.push_str(&format!(
                        "  ae_sb_text(b, {});\n  {}\n",
                        c_escape(&format!("{comma}{}: ", field.name)),
                        self.nested(
                            &format!("v.f_{}", field.name),
                            &map_c_ty(&field.ty, models)?
                        )?
                    ));
                }
                body + "  ae_sb_putc(b, '}');\n"
            }
            CTy::Enum(n) => {
                let e = models.enums[n.as_str()];
                let mut body = String::new();
                for variant in e.variants.iter() {
                    let Some(payload) = &variant.payload else {
                        continue;
                    };
                    let ty = map_c_ty(payload, models)?;
                    body.push_str(&format!(
                        "  if (v.tag == E_{n}_{0}) {{\n    ae_sb_text(b, \"{0}(\");\n    {1}\n    ae_sb_putc(b, ')');\n    return;\n  }}\n",
                        variant.name,
                        self.nested(&format!("(*({} const *)v.payload)", ty.c_type()), &ty)?
                    ));
                }
                body + &format!("  ae_sb_json_str(b, ae_str_E_{n}(v));\n")
            }
            _ => {
                let elem = ty.element()?;
                format!(
                    "  ae_sb_putc(b, '[');\n  for (size_t i = 0; i < v.len; ++i) {{\n    if (i) ae_sb_text(b, \", \");\n    {}\n  }}\n  ae_sb_putc(b, ']');\n",
                    self.nested("v.data[i]", &elem)?
                )
            }
        };
        // An option without a value has no quotes when it is printed alone.
        let alone = match ty {
            CTy::Enum(n) => format!("  if (!v.payload) return ae_str_E_{n}(v);\n"),
            _ => String::new(),
        };
        let ct = ty.c_type();
        self.reg.value_decls.push_str(&format!(
            "static void ae_show_{name}(AeStrBuf *, {ct});\nstatic const char *ae_text_{name}(AeArena *, {ct});\n"
        ));
        self.reg.value_fns.push_str(&format!(
            "static void ae_show_{name}(AeStrBuf *b, {ct} v) {{\n{body}}}\n\
             static const char *ae_text_{name}(AeArena *a, {ct} v) {{\n{alone}  AeStrBuf b; ae_sb_init(&b, 64);\n  ae_show_{name}(&b, v);\n  const char *text = ae_arena_strdup(a, b.data);\n  free(b.data);\n  return text;\n}}\n"
        ));
        Ok(name)
    }

    /// `a == b` in C.
    /// The result is always between parentheses, ready for `if`.
    pub(super) fn same(&mut self, a: &str, b: &str, ty: &CTy) -> Result<String, &'static str> {
        Ok(match ty {
            CTy::Int | CTy::Float | CTy::Bool => format!("(({a}) == ({b}))"),
            CTy::Str => format!("(strcmp({a}, {b}) == 0)"),
            CTy::Enum(n) if !has_payload(self.models.enums[n.as_str()]) => {
                format!("(({a}) == ({b}))")
            }
            CTy::Void => return Err(C_LIMIT),
            _ => format!("(ae_same_{}({a}, {b}))", self.same_fn(ty)?),
        })
    }

    fn same_fn(&mut self, ty: &CTy) -> Result<String, &'static str> {
        let name = ty.tag_suffix()?;
        self.reg.register(ty);
        if !self.reg.seen.insert(format!("same {name}")) {
            return Ok(name);
        }
        let body = match ty {
            CTy::Option(inner) => format!(
                "  return x.some == y.some && (!x.some || {});\n",
                self.same("x.val", "y.val", inner)?
            ),
            CTy::Result(ok, err) => format!(
                "  if (x.ok != y.ok) return false;\n  return x.ok ? {} : {};\n",
                self.same("x.val", "y.val", ok)?,
                self.same("x.err", "y.err", err)?
            ),
            CTy::Map(value) => format!(
                "  if (x.len != y.len) return false;\n  for (size_t i = 0; i < x.len; ++i) {{\n    size_t j = AE_MAP_FIND(y, x.data[i].key);\n    if (j == AE_NO_ENTRY || !{}) return false;\n  }}\n  return true;\n",
                self.same("x.data[i].val", "y.data[j].val", value)?
            ),
            CTy::Model(m) => {
                let model = *self.models.records.get(m.as_str()).ok_or(C_LIMIT)?;
                let mut body = String::from("  (void)x; (void)y;\n");
                for field in &model.fields {
                    let ty = map_c_ty(&field.ty, self.models)?;
                    let same = self.same(
                        &format!("x.f_{}", field.name),
                        &format!("y.f_{}", field.name),
                        &ty,
                    )?;
                    body.push_str(&format!("  if (!{same}) return false;\n"));
                }
                body + "  return true;\n"
            }
            CTy::Enum(n) => {
                let e = self.models.enums[n.as_str()];
                let mut body = String::from("  if (x.tag != y.tag) return false;\n");
                for variant in e.variants.iter() {
                    let Some(payload) = &variant.payload else {
                        continue;
                    };
                    let ty = map_c_ty(payload, self.models)?;
                    let ct = ty.c_type();
                    let same = self.same(
                        &format!("(*({ct} const *)x.payload)"),
                        &format!("(*({ct} const *)y.payload)"),
                        &ty,
                    )?;
                    body.push_str(&format!(
                        "  if (x.tag == E_{n}_{}) return {same};\n",
                        variant.name
                    ));
                }
                body + "  return true;\n"
            }
            _ => {
                let elem = ty.element()?;
                format!(
                    "  if (x.len != y.len) return false;\n  for (size_t i = 0; i < x.len; ++i) if (!{}) return false;\n  return true;\n",
                    self.same("x.data[i]", "y.data[i]", &elem)?
                )
            }
        };
        let ct = ty.c_type();
        self.reg
            .value_decls
            .push_str(&format!("static bool ae_same_{name}({ct}, {ct});\n"));
        self.reg.value_fns.push_str(&format!(
            "static bool ae_same_{name}({ct} x, {ct} y) {{\n{body}}}\n"
        ));
        Ok(name)
    }
}

/// Whether C may evaluate this more than once: a name or a field of one.
pub(super) fn is_place(c: &str) -> bool {
    let mut before = ' ';
    c.chars().all(|ch| {
        let plain = ch.is_ascii_alphanumeric()
            || matches!(ch, '_' | '.' | ')')
            || ch == '(' && !before.is_ascii_alphanumeric() && before != '_';
        before = ch;
        plain
    })
}
