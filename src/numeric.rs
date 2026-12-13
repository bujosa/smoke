//! Signatures of the pure numeric namespaces `math` and `physics`.
//!
//! Every parameter accepts Int or Float. The functions need no capability and
//! run the same way on every target. `CORE_RUNTIME_JS` holds their bodies.
//!
//! `physics` has no fixed unit of length. Positions share one unit, such as
//! pixels. Velocity is that unit per second, acceleration is that unit per
//! second squared and time is in seconds. A positive acceleration pulls toward
//! larger coordinates, which is down on a Canvas.

pub struct NumericFn {
    pub name: &'static str,
    pub params: &'static [&'static str],
    /// `physics.hit` answers a question. Every other function returns Float.
    pub returns_bool: bool,
}

impl NumericFn {
    /// For example `math.atan2(y: Float, x: Float) -> Float`.
    pub fn signature(&self, namespace: &str) -> String {
        let params: Vec<String> = self.params.iter().map(|p| format!("{p}: Float")).collect();
        format!(
            "{namespace}.{}({}) -> {}",
            self.name,
            params.join(", "),
            if self.returns_bool { "Bool" } else { "Float" }
        )
    }
}

const fn float(name: &'static str, params: &'static [&'static str]) -> NumericFn {
    NumericFn {
        name,
        params,
        returns_bool: false,
    }
}

const MATH: &[NumericFn] = &[
    float("sin", &["x"]),
    float("cos", &["x"]),
    float("sqrt", &["x"]),
    float("atan2", &["y", "x"]),
    float("pi", &[]),
    float("lerp", &["a", "b", "t"]),
];

const PHYSICS: &[NumericFn] = &[
    float("fall", &["y0", "vy", "g", "t"]),
    // `restitution` is rebound speed over impact speed: 0 stops, 1 loses nothing.
    float("bounce", &["y0", "vy", "g", "floor", "restitution", "t"]),
    NumericFn {
        name: "hit",
        params: &["x1", "y1", "r1", "x2", "y2", "r2"],
        returns_bool: true,
    },
];

pub const NAMESPACES: &[&str] = &["math", "physics"];

/// The functions of `math` or `physics`, or `None` for any other name.
pub fn namespace(name: &str) -> Option<&'static [NumericFn]> {
    match name {
        "math" => Some(MATH),
        "physics" => Some(PHYSICS),
        _ => None,
    }
}

/// Names people reach for from other languages, mapped to the function to use.
pub fn aliases(namespace: &str) -> &'static [(&'static str, &'static str)] {
    match namespace {
        "math" => &[
            ("PI", "pi"),
            ("Pi", "pi"),
            ("atan", "atan2"),
            ("mix", "lerp"),
            ("interpolate", "lerp"),
            ("root", "sqrt"),
        ],
        "physics" => &[
            ("collide", "hit"),
            ("collides", "hit"),
            ("collision", "hit"),
            ("overlap", "hit"),
            ("drop", "fall"),
            ("gravity", "fall"),
            ("project", "fall"),
            ("rebound", "bounce"),
            ("restitution", "bounce"),
            ("elastic", "bounce"),
        ],
        _ => &[],
    }
}
