//! Whole numbers that do not fit.
//!
//! An Int of 64 bits that grows too much starts again from the other end. The compiled
//! targets stop the program instead of going on with a wrong number.

use crate::ast::{BinaryOp, Expr, ExprKind};

/// Whether this operation between two Int needs the check. Adding a small number does not:
/// it would take thousands of millions of steps to get there.
pub fn may_overflow(left: &Expr, op: BinaryOp, right: &Expr) -> bool {
    let small = |e: &Expr| matches!(e.kind, ExprKind::Int(n) if n.unsigned_abs() < 1 << 31);
    match op {
        BinaryOp::Add => !small(left) && !small(right),
        BinaryOp::Sub => !small(right),
        BinaryOp::Mul => !(small(left) && small(right)),
        _ => false,
    }
}
