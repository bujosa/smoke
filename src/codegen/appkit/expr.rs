use super::*;
impl Emitter<'_> {
    pub(super) fn function(&self, f: &FnDecl, method: bool) -> Code {
        if !f.requires.is_empty()
            || !f.ensures.is_empty()
            || f.type_params
                .iter()
                .any(|t| t.numeric || !t.bounds.is_empty())
            || !method && f.extern_from.is_none() && !f.uses.is_empty()
        {
            return Err(format!(
                "Unsupported AppKit signature for '{}'. Use a pure function or view action.",
                f.name
            ));
        }
        let mut params = vec![];
        for p in &f.params {
            params.push(format!("_ oz_{}: {}", p.name, ty(&p.ty)?));
        }
        let generics = if f.type_params.is_empty() {
            String::new()
        } else {
            format!(
                "<{}>",
                f.type_params
                    .iter()
                    .map(|p| format!("oz_{}", p.name))
                    .collect::<Vec<_>>()
                    .join(", ")
            )
        };
        let ret = f
            .return_type
            .as_ref()
            .map(ty)
            .transpose()?
            .unwrap_or_else(|| "Void".into());
        let prefix = if method || f.extern_from.is_some() {
            "@MainActor "
        } else {
            ""
        };
        let suspend = if prefix.is_empty() { "" } else { "async " };
        let body = if f.extern_from.is_some() {
            let args = f
                .params
                .iter()
                .map(|p| format!("oz_{}", p.name))
                .collect::<Vec<_>>()
                .join(", ");
            format!("return await OzBindings.`{}`({args})", f.name)
        } else {
            self.block(&f.body, ret != "Void")?
        };
        Ok(format!(
            "{prefix}func oz_{}{generics}({}) {suspend}-> {ret} {{\n{body}\n}}\n",
            f.name,
            params.join(", ")
        ))
    }
    pub(super) fn block(&self, b: &Block, value: bool) -> Code {
        let mut out = String::new();
        for (i, s) in b.stmts.iter().enumerate() {
            let line = match s {
                Stmt::Let {
                    mutable,
                    name,
                    ty,
                    value,
                    ..
                } => format!(
                    "{} oz_{name}{} = {}",
                    if *mutable { "var" } else { "let" },
                    annotation(ty.as_ref())?,
                    self.expr(value)?
                ),
                Stmt::Return { value: Some(v), .. } => format!("return {}", self.expr(v)?),
                Stmt::Return { value: None, .. } => "return".into(),
                Stmt::Assign { target, value, .. } => {
                    format!("{} = {}", self.expr(target)?, self.expr(value)?)
                }
                Stmt::For {
                    var, iter, body, ..
                } => format!(
                    "for oz_{var} in {} {{\n{}\n}}",
                    self.expr(iter)?,
                    self.block(body, false)?
                ),
                Stmt::While { cond, body, .. } => format!(
                    "while !Task.isCancelled && {} {{\n{}\n}}",
                    self.expr(cond)?,
                    self.block(body, false)?
                ),
                Stmt::Break(_) => "break".into(),
                Stmt::Continue(_) => "continue".into(),
                Stmt::Assert {
                    cond,
                    text,
                    message,
                    ..
                } => {
                    let check = if self.testing {
                        "try ozCheck"
                    } else {
                        "precondition"
                    };
                    let reason = match message {
                        Some(msg) => self.expr(msg)?,
                        None => literal(text),
                    };
                    format!("{check}({}, {reason})", self.expr(cond)?)
                }
                Stmt::Expr(e) => {
                    let tail = value && i + 1 == b.stmts.len();
                    match &e.kind {
                        ExprKind::If {
                            cond,
                            then_block,
                            else_block,
                        } => {
                            let mut branch = format!(
                                "if {} {{\n{}\n}}",
                                self.expr(cond)?,
                                self.block(then_block, tail)?
                            );
                            if let Some(other) = else_block {
                                branch.push_str(&format!(
                                    " else {{\n{}\n}}",
                                    self.block(other, tail)?
                                ));
                            }
                            branch
                        }
                        ExprKind::Match { subject, arms } => {
                            let mut result = format!("switch {} {{\n", self.expr(subject)?);
                            for arm in arms {
                                let pat = match &arm.pattern {
                                    Pattern::Wildcard(_) => "default".into(),
                                    Pattern::Variant { tag, binding, .. } => {
                                        let bind = binding
                                            .as_deref()
                                            .filter(|s| *s != "_")
                                            .map(|s| format!("let oz_{s}"))
                                            .unwrap_or_else(|| "_".into());
                                        format!("case .{}({bind})", tag.to_lowercase())
                                    }
                                    _ => {
                                        return Err(
                                            "AppKit supports Result patterns and a wildcard."
                                                .into(),
                                        )
                                    }
                                };
                                let body = match &arm.body.kind {
                                    ExprKind::Block(b) => self.block(b, tail)?,
                                    _ if tail => format!("return {}", self.expr(&arm.body)?),
                                    _ => self.expr(&arm.body)?,
                                };
                                result.push_str(&format!(
                                    "{pat}: {}\n",
                                    if body.is_empty() { "break" } else { &body }
                                ));
                            }
                            result + "}"
                        }
                        _ if tail => format!("return {}", self.expr(e)?),
                        _ => self.expr(e)?,
                    }
                }
            };
            out.push_str(&line);
            out.push('\n');
        }
        Ok(out)
    }
    fn branch(&self, b: &Block) -> Code {
        if let [Stmt::Expr(e)] = b.stmts.as_slice() {
            return self.expr(e);
        }
        Ok(format!("{{\n{}\n}}()", self.block(b, true)?))
    }
    pub(super) fn expr(&self, e: &Expr) -> Code {
        Ok(match &e.kind {
            ExprKind::Int(i) => i.to_string(),
            ExprKind::Float(v) => format!("{v:?}"),
            ExprKind::Bool(b) => b.to_string(),
            ExprKind::Str(s) => literal(s),
            ExprKind::Ident(name) => format!("oz_{name}"),
            ExprKind::Bind(name) => format!("$oz_{name}"),
            ExprKind::List(xs) => format!(
                "[{}]",
                xs.iter()
                    .map(|x| self.expr(x))
                    .collect::<Result<Vec<_>, _>>()?
                    .join(", ")
            ),
            ExprKind::Template(parts) => {
                let mut text = String::from("\"");
                for part in parts {
                    match part {
                        TemplatePart::Literal(s) => {
                            let q = literal(s);
                            text.push_str(&q[1..q.len() - 1]);
                        }
                        TemplatePart::Expr(v) => text.push_str(&format!("\\({})", self.expr(v)?)),
                    }
                }
                text + "\""
            }
            ExprKind::Unary { op, expr } => format!(
                "({}{})",
                match op {
                    UnaryOp::Neg => "-",
                    UnaryOp::Not => "!",
                },
                self.expr(expr)?
            ),
            ExprKind::Binary { left, op, right } => {
                use BinaryOp::*;
                let lhs = self.expr(left)?;
                let rhs = self.expr(right)?;
                let token = match op {
                    Add => "+",
                    Sub => "-",
                    Mul => "*",
                    Div => "/",
                    Mod => "%",
                    Eq => "==",
                    Neq => "!=",
                    Lt => "<",
                    LtEq => "<=",
                    Gt => ">",
                    GtEq => ">=",
                    And => "&&",
                    Or => "||",
                    Range | RangeInclusive => {
                        return Ok(format!("ozRange({lhs}, {rhs}, {})", *op == RangeInclusive))
                    }
                };
                format!("({lhs} {token} {rhs})")
            }
            ExprKind::Field { object, field } => format!("{}.oz_{field}", self.expr(object)?),
            ExprKind::Index { object, index } => {
                format!("{}[{}]", self.expr(object)?, self.expr(index)?)
            }
            ExprKind::Call { callee, args } => self.call(callee, args)?,
            ExprKind::Lambda { params, body } => {
                let names = params
                    .iter()
                    .map(|n| format!("oz_{n}"))
                    .collect::<Vec<_>>()
                    .join(", ");
                let head = if names.is_empty() {
                    String::new()
                } else {
                    format!("{names} in ")
                };
                let code = if let ExprKind::Block(b) = &body.kind {
                    self.block(b, false)?
                } else {
                    self.expr(body)?
                };
                format!("{{ {head}{code} }}")
            }
            ExprKind::If {
                cond,
                then_block,
                else_block: Some(other),
            } => format!(
                "({} ? {} : {})",
                self.expr(cond)?,
                self.branch(then_block)?,
                self.branch(other)?
            ),
            _ => {
                return Err(format!(
                    "Unsupported AppKit expression at byte {}.",
                    e.span.start
                ))
            }
        })
    }
    fn call(&self, callee: &Expr, args: &[CallArg]) -> Code {
        let values = args
            .iter()
            .map(|a| self.expr(&a.value))
            .collect::<Result<Vec<_>, _>>()?;
        let list = values.join(", ");
        match &callee.kind {
            ExprKind::Ident(name) => {
                if let Some(model) = self.program.items.iter().find_map(|item| match item {
                    Item::Model(m) if m.name == *name => Some(m),
                    _ => None,
                }) {
                    let mut fields = Vec::new();
                    for (i, field) in model.fields.iter().enumerate() {
                        let index = args
                            .iter()
                            .position(|a| a.name.as_ref() == Some(&field.name))
                            .unwrap_or(i);
                        let value = values.get(index).ok_or("Missing AppKit model argument.")?;
                        fields.push(format!("oz_{}: {value}", field.name));
                    }
                    return Ok(format!("oz_{name}({})", fields.join(", ")));
                }
                if matches!(name.as_str(), "ok" | "err") {
                    return Ok(format!(".{name}({list})"));
                }
                if name == "print" {
                    return Ok(format!("print({list})"));
                }
                if args.iter().any(|a| a.name.is_some()) {
                    return Err(format!(
                        "Use positional arguments to call '{name}' on AppKit."
                    ));
                }
                let asynchronous = self.actions.contains(name)
                    || self.program.items.iter().any(
                        |i| matches!(i,Item::Fn(f) if f.name==*name && f.extern_from.is_some()),
                    );
                Ok(format!(
                    "{}oz_{name}({list})",
                    if asynchronous { "await " } else { "" }
                ))
            }
            ExprKind::Field { object, field } => {
                if self.program.clipboard_calls.contains(&callee.span) {
                    return Ok(format!(
                        "{}OzClipboard.{field}({list})",
                        if field == "next_text" { "await " } else { "" }
                    ));
                }
                if matches!(&object.kind,ExprKind::Ident(s) if s=="ui") && field == "focus" {
                    return Ok(format!("OzUI.focus({list})"));
                }
                if matches!(&object.kind, ExprKind::Ident(s) if s == "storage") {
                    let arity = match field.as_str() {
                        "get" | "remove" => 1,
                        "set" => 2,
                        _ => {
                            return Err(format!("Unsupported AppKit storage operation '{field}'."))
                        }
                    };
                    if args.len() != arity {
                        return Err(format!("storage.{field} expects {arity} arguments."));
                    }
                    return Ok(format!("OzStorage.{field}({list})"));
                }
                let obj = self.expr(object)?;
                Ok(match field.as_str() {
                    "len" => format!("{obj}.count"),
                    "is_empty" => format!("{obj}.isEmpty"),
                    "first" | "last" => format!("{obj}.{field}"),
                    "to_string" => format!("String(describing: {obj})"),
                    "to_lower" => format!("{obj}.lowercased()"),
                    "to_upper" => format!("{obj}.uppercased()"),
                    "parse_int" => format!("Int({obj})"),
                    "starts_with" => format!("{obj}.hasPrefix({list})"),
                    "ends_with" => format!("{obj}.hasSuffix({list})"),
                    "any" => format!("{obj}.contains(where: {list})"),
                    "join" => format!("{obj}.joined(separator: {list})"),
                    "push" => format!("{obj}.append({list})"),
                    "filter" | "map" | "contains" => format!("{obj}.{field}({list})"),
                    "slice" | "replace" | "split" | "concat" | "trim" | "repeat" | "unwrap_or"
                    | "appended" => format!("{obj}.oz_{field}({list})"),
                    _ => return Err(format!("Unsupported AppKit method '{field}'.")),
                })
            }
            _ => Err("Unsupported AppKit function expression.".into()),
        }
    }
}
