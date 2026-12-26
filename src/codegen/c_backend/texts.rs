//! The methods of texts, `assert`, and the function given to a list method.

use super::*;
use std::borrow::Cow;

impl CScope<'_> {
    /// `None` when texts have no such method on this target.
    pub(super) fn text_method(
        &mut self,
        obj: &str,
        field: &str,
        args: &[CallArg],
    ) -> Result<Option<(String, CTy)>, &'static str> {
        let mut values = Vec::new();
        let fits = match field {
            "slice" => (1..=2).contains(&args.len()),
            "split" | "repeat" => args.len() == 1,
            "chars" | "parse_int" | "parse_float" => args.is_empty(),
            _ => false,
        };
        if !fits {
            return Ok(None);
        }
        for arg in args {
            values.push(self.expr(&arg.value)?.0);
        }
        let first = values.first().map_or("", String::as_str);
        Ok(Some(match field {
            "slice" => {
                let end = values.get(1).map_or("INT64_MAX", String::as_str);
                (
                    format!("ae_str_slice(__a, {obj}, {first}, {end})"),
                    CTy::Str,
                )
            }
            "split" => (format!("ae_str_split(__a, {obj}, {first})"), CTy::ListStr),
            "repeat" => (format!("ae_str_repeat(__a, {obj}, {first})"), CTy::Str),
            "chars" => (format!("ae_str_chars(__a, {obj})"), CTy::ListStr),
            _ => {
                let (kind, inner) = match field {
                    "parse_int" => ("int", CTy::Int),
                    _ => ("float", CTy::Float),
                };
                let ty = CTy::Option(Box::new(inner));
                self.reg.register(&ty);
                let read = self.materialize("{0}", &ty);
                self.pending.push_str(&format!(
                    "  {read}.some = ae_str_{kind}(__a, {obj}, &{read}.val);\n"
                ));
                (read, ty)
            }
        }))
    }

    /// Two values that are compared, with the type both have in C.
    pub(super) fn pair(
        &mut self,
        left: &Expr,
        right: &Expr,
    ) -> Result<(String, String, CTy), &'static str> {
        // `none` and the empty list take the type of the other side.
        let open = |e: &Expr| match &e.kind {
            ExprKind::List(items) => items.is_empty(),
            ExprKind::Map(items) => items.is_empty(),
            ExprKind::Ident(name) => name == "none" || name == "None",
            _ => false,
        };
        if open(left) && !open(right) {
            let (r, ty) = self.expr(right)?;
            return Ok((self.typed_expr(left, ty.clone())?, r, ty));
        }
        let (l, lt) = self.expr(left)?;
        if open(right) {
            return Ok((l, self.typed_expr(right, lt.clone())?, lt));
        }
        let (r, rt) = self.expr(right)?;
        if matches!((&lt, &rt), (CTy::Int, CTy::Float) | (CTy::Float, CTy::Int)) {
            return Ok((l, r, CTy::Float));
        }
        if lt != rt {
            return Err(C_LIMIT);
        }
        Ok((l, r, lt))
    }

    /// A list made of the items of other lists.
    pub(super) fn joined(&mut self, xs: &str, part: &CTy, item: &CTy) -> (String, CTy) {
        let list = CTy::list_of(item.clone());
        self.reg.register(&list);
        let dest = self.fresh("flat");
        self.pending.push_str(&format!(
            "  {} {dest} = {{0}};\n  for (size_t i = 0; i < {xs}.len; ++i) {{\n    {} part = {xs}.data[i];\n    for (size_t j = 0; j < part.len; ++j) AE_PUSH(__a, {dest}, part.data[j]);\n  }}\n",
            list.c_type(),
            part.c_type()
        ));
        (dest, list)
    }

    pub(super) fn assertion(
        &mut self,
        cond: &Expr,
        message: Option<&Expr>,
        text: &str,
    ) -> Result<(), &'static str> {
        let label = format!("Assertion failed: {text}");
        let (holds, why) = match (&cond.kind, message) {
            // A failed comparison reports both values.
            (
                ExprKind::Binary {
                    op: op @ (BinaryOp::Eq | BinaryOp::Neq),
                    left,
                    right,
                },
                None,
            ) => {
                let (left, right, ty) = self.pair(left, right)?;
                let (left, right) = (self.materialize(&left, &ty), self.materialize(&right, &ty));
                let same = self.same(&left, &right, &ty)?;
                let not = if *op == BinaryOp::Eq { "" } else { "!" };
                let shown = format!(
                    "ae_unequal(__a, {}, {}, {})",
                    c_escape(&label),
                    self.quoted(&left, &ty)?,
                    self.quoted(&right, &ty)?
                );
                (format!("{not}{same}"), shown)
            }
            _ => (self.expr(cond)?.0, c_escape(&label)),
        };
        let Some(message) = message else {
            self.pending
                .push_str(&format!("  if (!({holds})) ae_stop(\"%s\", {why});\n"));
            return Ok(());
        };
        let outer = std::mem::take(&mut self.pending);
        let (message, _) = self.expr(message)?;
        let inner = std::mem::replace(&mut self.pending, outer);
        self.pending.push_str(&format!(
            "  if (!({holds})) {{\n{inner}  ae_stop(\"%s\", {message});\n  }}\n"
        ));
        Ok(())
    }

    /// The function given to a list method: `(n) => n + 1`, or the name of one.
    pub(super) fn callback<'e>(
        &mut self,
        arg: &'e Expr,
        takes: usize,
    ) -> Result<(Cow<'e, [String]>, Cow<'e, Expr>), &'static str> {
        match &arg.kind {
            ExprKind::Lambda { params, body } if params.len() == takes => {
                Ok((Cow::Borrowed(params), Cow::Borrowed(body)))
            }
            ExprKind::Ident(name)
                if !self.locals.contains_key(name)
                    && self
                        .fn_params
                        .get(name)
                        .is_some_and(|params| params.len() == takes) =>
            {
                let params: Vec<String> = (0..takes).map(|i| format!("{name} {i}")).collect();
                let at = |kind| Expr {
                    kind,
                    span: arg.span,
                };
                let args = params
                    .iter()
                    .map(|p| CallArg {
                        name: None,
                        name_span: None,
                        value: at(ExprKind::Ident(p.clone())),
                        span: arg.span,
                    })
                    .collect();
                let body = at(ExprKind::Call {
                    callee: Box::new(arg.clone()),
                    args,
                });
                Ok((Cow::Owned(params), Cow::Owned(body)))
            }
            _ => Err(C_LIMIT),
        }
    }

    /// The value of a callback. One with a block can leave it early with `return`.
    pub(super) fn callback_value(&mut self, body: &Expr) -> Result<(String, CTy), &'static str> {
        let ExprKind::Block(block) = &body.kind else {
            return self.expr(body);
        };
        let label = self.fresh("done");
        let locals = self.locals.clone();
        let start = self.pending.len();
        // The first pass finds the type of the value, the second one uses it.
        let ty = self.leaving_block(block, "", &label, CTy::Void)?;
        self.pending.truncate(start);
        self.locals.clone_from(&locals);
        let dest = self.fresh("value");
        self.leaving_block(block, &dest, &label, ty.clone())?;
        self.locals = locals;
        let body = self.pending.split_off(start);
        if ty == CTy::Void {
            self.pending
                .push_str(&format!("  {{\n{body}  }}\n  {label}: ;\n"));
            return Ok(("0".into(), ty));
        }
        self.pending.push_str(&format!(
            "  {} {dest} = {{0}};\n  {{\n{body}  }}\n  {label}: ;\n",
            ty.c_type()
        ));
        Ok((dest, ty))
    }

    fn leaving_block(
        &mut self,
        block: &Block,
        dest: &str,
        label: &str,
        ty: CTy,
    ) -> Result<CTy, &'static str> {
        let exit = self.callback.replace(CallbackExit {
            dest: dest.to_string(),
            label: label.to_string(),
        });
        let ret = std::mem::replace(&mut self.function_ret, ty.clone());
        let hint = std::mem::replace(&mut self.expected_ret, Some(ty).filter(|t| *t != CTy::Void));
        let found = self.block_value(block, dest);
        self.callback = exit;
        self.function_ret = ret;
        self.expected_ret = hint;
        found
    }

    fn block_value(&mut self, block: &Block, dest: &str) -> Result<CTy, &'static str> {
        let Some((last, before)) = block.stmts.split_last() else {
            return Ok(CTy::Void);
        };
        self.statements(before, false)?;
        match last {
            Stmt::Expr(e) => {
                let (value, ty) = self.expr(e)?;
                self.pending.push_str(&if ty == CTy::Void {
                    format!("  (void)({value});\n")
                } else {
                    format!("  {dest} = {value};\n")
                });
                Ok(ty)
            }
            Stmt::Return { value: Some(e), .. } => {
                let (value, ty) = self.expr(e)?;
                self.pending.push_str(&format!("  {dest} = {value};\n"));
                Ok(ty)
            }
            _ => {
                self.statements(std::slice::from_ref(last), false)?;
                Ok(CTy::Void)
            }
        }
    }
}
