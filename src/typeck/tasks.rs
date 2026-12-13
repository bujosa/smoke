use super::*;
use crate::tasks::{pool, MAX_ACTIVE};

impl TypeChecker {
    fn task_integer(
        &mut self,
        expr: &Expr,
        upper: i64,
        label: &str,
        env: &HashMap<String, Binding>,
    ) {
        self.task_bound(expr, 1, upper, label, env)
    }

    pub(super) fn task_bound(
        &mut self,
        expr: &Expr,
        lower: i64,
        upper: i64,
        label: &str,
        env: &HashMap<String, Binding>,
    ) {
        let ty = self.infer_expr(expr, env);
        if ty != Ty::Unknown && ty != Ty::Int {
            self.diagnostics.push(Diagnostic::error(
                "E0111",
                "type",
                format!("{label} must be Int, found {}", ty.display()),
                expr.span,
            ));
        } else if integer_literal(expr).is_some_and(|n| !(lower..=upper).contains(&n)) {
            self.diagnostics.push(Diagnostic::error(
                "E0145",
                "type",
                format!("{label} must be between {lower} and {upper}"),
                expr.span,
            ));
        }
    }

    /// What a task contributes to its group. A Result reports success or a
    /// String failure. Any other value is a success, and a task that returns
    /// nothing reports `true` when it finishes.
    fn task_value(&mut self, ty: Ty, span: Span) -> Ty {
        match ty {
            Ty::Result(value, error) => {
                self.expect_type(&Ty::Str, &error, span, "task error");
                *value
            }
            Ty::Void => Ty::Bool,
            other => other,
        }
    }

    fn task_arity(&mut self, params: &[String], types: &[Ty], span: Span) {
        if params.len() != types.len() {
            self.diagnostics.push(Diagnostic::error(
                "E0102",
                "type",
                format!(
                    "Task callback expects {} parameter(s), got {}",
                    types.len(),
                    params.len()
                ),
                span,
            ));
        }
    }

    /// A task that ends in `if cond { value }` has a result on one path only.
    fn task_without_else(&mut self, body: &Expr, ty: &Ty) {
        fn tail(expr: &Expr) -> Option<&Expr> {
            match &expr.kind {
                ExprKind::Lambda { body, .. } => tail(body),
                ExprKind::Block(block) => match block.stmts.last() {
                    Some(Stmt::Expr(last)) => tail(last),
                    _ => None,
                },
                ExprKind::If {
                    else_block: None, ..
                } => Some(expr),
                _ => None,
            }
        }
        if *ty != Ty::Void {
            return;
        }
        if let Some(branch) = tail(body).filter(|e| self.valued_ifs.contains(&e.span)) {
            self.diagnostics.push(
                Diagnostic::error(
                    "E0111",
                    "type",
                    "This task has a result only when the condition is true",
                    branch.span,
                )
                .with_hint("Add an 'else' branch with the other result."),
            );
        }
    }

    pub(super) fn task_callback(
        &mut self,
        expr: &Expr,
        types: &[Ty],
        env: &HashMap<String, Binding>,
    ) -> Ty {
        if let ExprKind::Ident(name) = &expr.kind {
            if let Some(closure) = env.get(name).and_then(|b| b.closure.as_ref()) {
                self.task_arity(&closure.params, types, expr.span);
                let ty = self.infer_stored(closure, types, true);
                let body = closure.body.clone();
                self.task_without_else(&body, &ty);
                return self.task_value(ty, expr.span);
            }
        }
        let ty = match &expr.kind {
            ExprKind::Lambda { params, body } => {
                self.task_arity(params, types, expr.span);
                self.infer_closure(params, body, types, env, true)
            }
            // Codegen wraps the entire call, including argument evaluation,
            // in a child callback. The task owns its captures and '?' boundary.
            ExprKind::Call { .. } if types.is_empty() => {
                self.infer_closure(&[], expr, &[], env, true)
            }
            _ => self.infer_list_callback(expr, types, env),
        };
        self.task_without_else(expr, &ty);
        self.task_value(ty, expr.span)
    }

    pub(super) fn infer_parallel(
        &mut self,
        method: &str,
        args: &[CallArg],
        env: &HashMap<String, Binding>,
    ) -> Ty {
        let pooled = pool(method);
        let Some(shape) = crate::tasks::shape(method, args.len()) else {
            for a in args {
                self.infer_expr(&a.value, env);
            }
            return Ty::Unknown;
        };
        if let Some(timeout) = shape.timeout {
            self.task_integer(
                &args[timeout].value,
                i32::MAX.into(),
                "Task timeout (ms)",
                env,
            );
        }
        let input = &args[0].value;
        let result = |value| Ty::Result(Box::new(value), Box::new(Ty::Str));
        if pooled {
            if let Some(limit) = shape.limit {
                self.task_integer(&args[limit].value, MAX_ACTIVE as i64, "Task limit", env);
            }
            let item = match self.infer_expr(input, env) {
                Ty::List(t) => *t,
                other => {
                    self.expect_type(
                        &Ty::List(Box::new(Ty::Unknown)),
                        &other,
                        input.span,
                        "parallel input",
                    );
                    Ty::Unknown
                }
            };
            let callback = shape.callback.unwrap_or(args.len() - 1);
            let value = self.task_callback(&args[callback].value, &[item], env);
            let element = if method == "settle" {
                result(value)
            } else {
                value
            };
            return result(Ty::List(Box::new(element)));
        }
        let mut element = Ty::Unknown;
        if let ExprKind::List(calls) = &input.kind {
            for call in calls {
                let value = self.task_callback(call, &[], env);
                self.expect_type(&element, &value, call.span, "parallel task result");
                element = join_types(&element, &value);
            }
        }
        result(if method == "all" {
            Ty::List(Box::new(element))
        } else {
            element
        })
    }
}

impl TypeChecker {
    pub(super) fn infer_task_method(
        &mut self,
        span: Span,
        receiver: &Ty,
        method: &str,
        args: &[CallArg],
        env: &HashMap<String, Binding>,
    ) -> Ty {
        let result = |inner: &Ty| Ty::Result(Box::new(inner.clone()), Box::new(Ty::Str));
        let (op, required, timeout, ret) = match (receiver, method) {
            (Ty::Channel(inner), "send") => {
                if let Some(first) = args.first() {
                    let ty = self.infer_expr(&first.value, env);
                    self.expect_type(inner, &ty, first.value.span, "channel message");
                }
                (TaskOp::Send, 1, true, result(&Ty::Bool))
            }
            (Ty::Channel(inner), "receive") => (TaskOp::Receive, 0, true, result(inner)),
            (Ty::Channel(_), "close") => (TaskOp::Close, 0, false, Ty::Bool),
            (Ty::Routine(inner), "join") => (TaskOp::Join, 0, false, result(inner)),
            (Ty::Routine(_), "cancel") => (TaskOp::Cancel, 0, false, Ty::Bool),
            _ => {
                let methods: &[&str] = if matches!(receiver, Ty::Channel(_)) {
                    &["send", "receive", "close"]
                } else {
                    &["join", "cancel"]
                };
                self.emit_unknown_method(receiver, method, methods, field_tail_span(span, method));
                return Ty::Unknown;
            }
        };
        self.task_ops.insert(span, op);
        self.method_arity(
            method,
            span,
            args.len(),
            required,
            required + usize::from(timeout),
        );
        if args.iter().any(|arg| arg.name.is_some()) {
            self.diagnostics.push(Diagnostic::error(
                "E0102",
                "type",
                format!("{method} expects positional arguments"),
                span,
            ));
        }
        if timeout {
            if let Some(arg) = args.get(required) {
                self.task_integer(&arg.value, i32::MAX.into(), "Timeout (ms)", env);
            }
        }
        ret
    }

    pub(super) fn infer_select(&mut self, args: &[CallArg], env: &HashMap<String, Binding>) -> Ty {
        if args.is_empty() || args.len() > 2 {
            return Ty::Unknown;
        }
        if let Some(timeout) = args.get(1) {
            self.task_integer(&timeout.value, i32::MAX.into(), "Timeout (ms)", env);
        }
        let items = &args[0].value;
        if let ExprKind::List(elements) = &items.kind {
            if !(1..=MAX_ACTIVE).contains(&elements.len()) {
                self.diagnostics.push(Diagnostic::error(
                    "E0145",
                    "type",
                    format!("Select expects 1 to {MAX_ACTIVE} channels"),
                    items.span,
                ));
            }
        }
        if let Ty::List(element) = self.infer_expr(items, env) {
            if let Ty::Channel(inner) = *element {
                return Ty::Result(inner, Box::new(Ty::Str));
            }
        }
        self.diagnostics.push(Diagnostic::error(
            "E0111",
            "type",
            "Select expects a list of channels of the same type",
            items.span,
        ));
        Ty::Unknown
    }
}
