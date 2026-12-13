//! Lower a bounded, pure numeric expression to a shared CPU/GPU stack program.
//! Runtime data only becomes uniform values, never shader source.
use super::js_expr::{emit_expr, EmitCtx};
use crate::ast::{BinaryOp, Expr, ExprKind, UnaryOp};

#[derive(Default)]
pub(crate) struct Field<'a> {
    ops: String,
    values: Vec<&'a Expr>,
}
impl<'a> Field<'a> {
    pub(crate) fn compile(expr: &'a Expr) -> Result<Self, &'static str> {
        let mut result = Field::default();
        result.visit(expr, 0)?;
        Ok(result)
    }

    fn visit(&mut self, expr: &'a Expr, depth: usize) -> Result<(), &'static str> {
        const UNSUPPORTED:&str="Shader.field supports numbers, variables, u, v, +, -, *, /, abs, min, max, math.sin, math.cos, math.sqrt, math.atan2, math.lerp and math.pi";
        if depth > 32 || self.ops.len() >= 64 {
            return Err(
                "Shader.field is too complex. Calculate part of the formula in a derived value.",
            );
        }
        let op = match &expr.kind {
            ExprKind::Ident(name) if name == "u" => 'u',
            ExprKind::Ident(name) if name == "v" => 'v',
            ExprKind::Int(_) | ExprKind::Float(_) | ExprKind::Ident(_) => {
                if self.values.len() >= 24 {
                    return Err("Shader.field accepts up to 24 numeric inputs.");
                }
                self.values.push(expr);
                'p'
            }
            ExprKind::Unary {
                op: UnaryOp::Neg,
                expr: arg,
            } => {
                self.visit(arg, depth + 1)?;
                '~'
            }
            ExprKind::Binary { left, op, right } => {
                self.visit(left, depth + 1)?;
                self.visit(right, depth + 1)?;
                match op {
                    BinaryOp::Add => '+',
                    BinaryOp::Sub => '-',
                    BinaryOp::Mul => '*',
                    BinaryOp::Div => '/',
                    _ => return Err(UNSUPPORTED),
                }
            }
            ExprKind::Call { callee, args } => {
                let op = match &callee.kind {
                    ExprKind::Ident(name) => match (name.as_str(), args.len()) {
                        ("abs", 1) => 'a',
                        ("max", 2) => 'M',
                        ("min", 2) => 'm',
                        _ => return Err(UNSUPPORTED),
                    },
                    ExprKind::Field { object, field } if matches!(&object.kind,ExprKind::Ident(n) if n=="math") => {
                        match (field.as_str(), args.len()) {
                            ("sin", 1) => 's',
                            ("cos", 1) => 'c',
                            ("sqrt", 1) => 'r',
                            ("atan2", 2) => 't',
                            ("lerp", 3) => 'l',
                            ("pi", 0) => 'i',
                            _ => return Err(UNSUPPORTED),
                        }
                    }
                    _ => return Err(UNSUPPORTED),
                };
                for arg in args {
                    self.visit(&arg.value, depth + 1)?;
                }
                op
            }
            _ => return Err(UNSUPPORTED),
        };
        self.ops.push(op);
        if self.ops.len() > 64 {
            return Err("Shader.field supports up to 64 operations.");
        }
        Ok(())
    }

    pub(super) fn emit(&self, ctx: &EmitCtx) -> String {
        let values = self
            .values
            .iter()
            .map(|v| emit_expr(v, ctx))
            .collect::<Vec<_>>()
            .join(", ");
        format!("{{ops: \"{}\", values: [{values}]}}", self.ops)
    }
}
