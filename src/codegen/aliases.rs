//! Two names for one list.
//!
//! `let copy = items` gives a second name to the same list, so a `push` on one shows in
//! the other. C and Rust copy the value instead. Their backends ask [`Owners`] for the
//! first change that would be seen under another name, and refuse the function.
//!
//! The analysis follows places, not types: `a.items[]` is any item of `a.items`. A change
//! to a list is seen elsewhere when a name still alive holds that list or something that
//! contains it. A name that holds only an item of the list does not see a `push`.

use std::cell::RefCell;
use std::collections::{BTreeSet, HashMap, HashSet};

use crate::ast::{
    BinaryOp, Block, CallArg, Expr, ExprKind, FnDecl, Item, Pattern, Program, Stmt, TemplatePart,
};
use crate::span::Span;

/// The first change of a function that another name would see.
#[derive(Debug, Clone, PartialEq)]
struct Seen {
    span: Span,
    changed: String,
    other: String,
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
enum Step {
    Item,
    Field(String),
    /// A field the analysis cannot name, as every other field after `with`.
    SomeField,
    /// Anything from here on.
    Any,
}

type Path = Vec<Step>;

/// The name of a list while a loop reads it.
const LOOP: &str = "the loop";

/// A name and where it was declared, so an inner `x` is not the outer `x`.
type Name = (String, usize);

/// "The object at `at` of this value is the object at `place` of `name`."
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
struct Part {
    at: Path,
    name: Name,
    place: Path,
}

/// Longer places are cut and end in `Any`, so the analysis of a loop always ends.
const DEEPEST: usize = 4;

fn matches(a: &Step, b: &Step) -> bool {
    match (a, b) {
        (Step::Any, _) | (_, Step::Any) => true,
        (Step::SomeField, Step::Field(_) | Step::SomeField) | (Step::Field(_), Step::SomeField) => {
            true
        }
        _ => a == b,
    }
}

/// What is left of `inner` after `outer`, when `outer` is `inner` or contains it.
fn inside(outer: &[Step], inner: &[Step]) -> Option<Path> {
    for (i, step) in outer.iter().enumerate() {
        if *step == Step::Any {
            return Some(vec![Step::Any]);
        }
        match inner.get(i) {
            Some(Step::Any) => return Some(vec![Step::Any]),
            Some(other) if matches(step, other) => {}
            _ => return None,
        }
    }
    Some(inner[outer.len()..].to_vec())
}

fn join(a: &[Step], b: &[Step]) -> Path {
    let mut out = a.to_vec();
    for step in b {
        if out.last() == Some(&Step::Any) {
            return out;
        }
        if out.len() == DEEPEST {
            out.push(Step::Any);
            return out;
        }
        out.push(step.clone());
    }
    out
}

/// The parts of `value.step`.
fn take(parts: &[Part], step: &Step) -> Vec<Part> {
    parts
        .iter()
        .filter_map(|part| match part.at.first() {
            None => Some(Part {
                place: join(&part.place, std::slice::from_ref(step)),
                ..part.clone()
            }),
            Some(Step::Any) => Some(part.clone()),
            Some(first) if matches(first, step) => Some(Part {
                at: part.at[1..].to_vec(),
                ..part.clone()
            }),
            Some(_) => None,
        })
        .collect()
}

/// The parts of a new value that holds this one at `step`.
fn put(parts: Vec<Part>, step: &Step) -> Vec<Part> {
    parts
        .into_iter()
        .map(|part| Part {
            at: join(std::slice::from_ref(step), &part.at),
            ..part
        })
        .collect()
}

/// The parts of a value nobody describes: it may hold any part of these.
fn anything(parts: Vec<Part>) -> Vec<Part> {
    parts
        .into_iter()
        .map(|part| Part {
            at: vec![Step::Any],
            place: join(&part.place, &[Step::Any]),
            ..part
        })
        .collect()
}

/// One value made of several. A list that is in two of them is written with two parts of
/// one more name, because equal parts would be read as one.
fn together(values: Vec<Vec<Part>>, span: Span) -> Vec<Part> {
    let mut twice = Vec::new();
    for (i, value) in values.iter().enumerate() {
        for part in value {
            if values[i + 1..].iter().any(|other| other.contains(part)) {
                twice.push(part.at.clone());
            }
        }
    }
    let mut out = values.concat();
    for (i, at) in twice.into_iter().enumerate() {
        let name = (format!("twice {i}"), span.start);
        for place in [vec![], vec![Step::Any]] {
            out.push(Part {
                at: at.clone(),
                name: name.clone(),
                place,
            });
        }
    }
    out
}

/// Which places are the same object. Every pair is written both ways.
#[derive(Debug, Clone, Default, PartialEq)]
struct State {
    pairs: BTreeSet<(Name, Path, Name, Path)>,
    /// Nothing after `return`, `break` or `continue` runs.
    ended: bool,
}

impl State {
    fn join(&mut self, other: State) {
        if other.ended {
            return;
        }
        if self.ended {
            *self = other;
        } else {
            self.pairs.extend(other.pairs);
        }
    }

    fn add(&mut self, a: Name, p: Path, b: Name, q: Path) {
        self.pairs
            .insert((b.clone(), q.clone(), a.clone(), p.clone()));
        self.pairs.insert((a, p, b, q));
    }

    fn forget(&mut self, name: &Name) {
        self.pairs.retain(|(a, _, b, _)| a != name && b != name);
    }

    /// The same parts, also under every other name they have.
    fn under_all_names(&self, parts: &[Part]) -> Vec<Part> {
        let mut out: BTreeSet<Part> = parts.iter().cloned().collect();
        for part in parts {
            for (name, place, other, other_place) in &self.pairs {
                if *name != part.name {
                    continue;
                }
                if let Some(rest) = inside(place, &part.place) {
                    out.insert(Part {
                        at: part.at.clone(),
                        name: other.clone(),
                        place: join(other_place, &rest),
                    });
                } else if let Some(rest) = inside(&part.place, place) {
                    out.insert(Part {
                        at: join(&part.at, &rest),
                        name: other.clone(),
                        place: other_place.clone(),
                    });
                }
            }
        }
        out.into_iter().collect()
    }
}

/// What a function returns: the place in the result, and what it is.
type Summary = BTreeSet<(Path, Source, Path)>;

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
enum Source {
    Param(usize),
    /// A list of the function itself that the result holds in two places.
    Local(String),
}

pub struct Owners<'a> {
    program: &'a Program,
    functions: HashMap<String, &'a FnDecl>,
    summaries: RefCell<HashMap<String, Summary>>,
    /// Without any change in place there is nothing to see.
    changes: bool,
    /// The summaries say all there is to say.
    settled: bool,
}

impl<'a> Owners<'a> {
    pub fn new(program: &'a Program) -> Self {
        let mut functions: HashMap<String, &FnDecl> = HashMap::new();
        for item in &program.items {
            match item {
                Item::Fn(f) => {
                    functions.insert(f.name.clone(), f);
                }
                Item::Service(s) => {
                    for m in &s.methods {
                        functions.insert(format!("{}.{}", s.name, m.name), m);
                    }
                }
                _ => {}
            }
        }
        let changes = functions.values().any(|f| changes_in_place(&f.body));
        let mut owners = Owners {
            program,
            functions,
            summaries: RefCell::default(),
            changes,
            settled: true,
        };
        if changes {
            owners.settled = owners.summarize();
        }
        owners
    }

    /// Starts with functions that return nothing they were given and adds what each
    /// round finds, until a round finds nothing new.
    fn summarize(&self) -> bool {
        for _ in 0..8 {
            let mut settled = true;
            for (name, f) in &self.functions {
                let found = self.walk(f).1;
                let mut known = self.summaries.borrow_mut();
                if known.get(name) != Some(&found) {
                    settled = false;
                    known.insert(name.clone(), found);
                }
            }
            if settled {
                return true;
            }
        }
        false
    }

    /// Refuses a function where a change to one name shows under another.
    pub fn one_name_each(&self, f: &FnDecl) -> Result<(), ()> {
        let Some(seen) = self.seen_change(f) else {
            return Ok(());
        };
        let Seen {
            span,
            changed,
            other,
        } = seen;
        let why = if other == LOOP {
            format!("'{changed}' changes here while a loop reads it")
        } else if other == changed {
            format!("'{changed}' holds one value in two places, and this changes both. This target copies lists, maps and records")
        } else {
            format!("'{changed}' and '{other}' share a value, and this changes both. This target copies lists, maps and records")
        };
        super::refused::because(span, why);
        Err(())
    }

    fn seen_change(&self, f: &FnDecl) -> Option<Seen> {
        if !self.changes || !changes_in_place(&f.body) {
            return None;
        }
        self.walk(f).0
    }

    fn walk(&self, f: &FnDecl) -> (Option<Seen>, Summary) {
        let params: Vec<Name> = f
            .params
            .iter()
            .enumerate()
            .map(|(i, p)| (p.name.clone(), i))
            .collect();
        let mut walk = Walk {
            owners: self,
            scopes: vec![params.iter().map(|n| (n.0.clone(), n.clone())).collect()],
            live: params.iter().cloned().collect(),
            lambdas: HashMap::new(),
            state: State::default(),
            loops: Vec::new(),
            returns: vec![Vec::new()],
            seen: None,
        };
        let last = walk.block(&f.body);
        let mut parts = walk.returns.pop().unwrap_or_default();
        parts.extend(last);
        let parts: BTreeSet<Part> = parts.into_iter().collect();
        let summary = parts
            .iter()
            .filter_map(|part| {
                let source = match params.iter().position(|p| *p == part.name) {
                    Some(i) => Source::Param(i),
                    None if parts.iter().any(|p| p != part && p.name == part.name) => {
                        Source::Local(part.name.0.clone())
                    }
                    None => return None,
                };
                Some((part.at.clone(), source, part.place.clone()))
            })
            .collect();
        (walk.seen, summary)
    }
}

/// One of the ways a program can go, and the value it gives.
type Body<'b, W> = Box<dyn FnOnce(&mut W) -> Vec<Part> + 'b>;

/// Where control goes when a loop stops or starts its next round early.
#[derive(Default)]
struct LoopExits {
    next: Vec<State>,
    out: Vec<State>,
}

type Scope = HashMap<String, Name>;
/// Parameters, body and the names it could see.
type Closure = (Vec<String>, Expr, Vec<Scope>);

struct Walk<'w, 'a> {
    owners: &'w Owners<'a>,
    scopes: Vec<Scope>,
    live: HashSet<Name>,
    /// `let f = (x) => ...`
    lambdas: HashMap<Name, Closure>,
    state: State,
    loops: Vec<LoopExits>,
    /// What each `return` gives, for the function and every lambda around this point.
    returns: Vec<Vec<Part>>,
    seen: Option<Seen>,
}

impl Walk<'_, '_> {
    fn resolve(&self, name: &str) -> Name {
        self.scopes
            .iter()
            .rev()
            .find_map(|scope| scope.get(name))
            .cloned()
            .unwrap_or_else(|| (name.to_string(), usize::MAX))
    }

    fn is_local(&self, name: &str) -> bool {
        self.scopes.iter().any(|scope| scope.contains_key(name))
    }

    fn alive(&self, name: &Name) -> bool {
        name.1 == usize::MAX || self.live.contains(name)
    }

    fn declare(&mut self, name: &str, at: usize, value: &[Part]) -> Name {
        let id = (name.to_string(), at);
        self.scopes
            .last_mut()
            .expect("a scope")
            .insert(name.to_string(), id.clone());
        self.live.insert(id.clone());
        self.bind(&id, value);
        id
    }

    /// The name now holds only this value.
    fn bind(&mut self, name: &Name, value: &[Part]) {
        let mut pairs = self.pairs_of(name, &[], value);
        pairs.retain(|(_, _, other, _, itself)| *itself || other != name);
        self.state.forget(name);
        for (a, p, b, q, _) in pairs {
            self.state.add(a, p, b, q);
        }
    }

    /// The object at `place` of `name` now also holds this value.
    fn store(&mut self, name: &Name, place: &[Step], value: &[Part]) {
        for (a, p, b, q, _) in self.pairs_of(name, place, value) {
            self.state.add(a, p, b, q);
        }
    }

    /// The last field says that both sides are places of the new value.
    fn pairs_of(
        &self,
        name: &Name,
        place: &[Step],
        value: &[Part],
    ) -> Vec<(Name, Path, Name, Path, bool)> {
        let parts = self.state.under_all_names(value);
        let mut out = Vec::new();
        for (i, part) in parts.iter().enumerate() {
            let at = join(place, &part.at);
            if self.alive(&part.name) {
                out.push((
                    name.clone(),
                    at.clone(),
                    part.name.clone(),
                    part.place.clone(),
                    false,
                ));
            }
            for other in &parts[i + 1..] {
                if other.name != part.name {
                    continue;
                }
                let other_at = join(place, &other.at);
                let pair = if let Some(rest) = inside(&part.place, &other.place) {
                    (join(&at, &rest), other_at)
                } else if let Some(rest) = inside(&other.place, &part.place) {
                    (at.clone(), join(&other_at, &rest))
                } else {
                    continue;
                };
                out.push((name.clone(), pair.0, name.clone(), pair.1, true));
            }
        }
        out
    }

    /// The object at `place` of `name` changes where it is.
    fn change(&mut self, name: &Name, place: &[Step], span: Span) {
        if self.seen.is_some() || self.state.ended {
            return;
        }
        let other = self
            .state
            .pairs
            .iter()
            .find(|(a, p, b, _)| a == name && inside(p, place).is_some() && self.alive(b));
        if let Some((_, _, other, _)) = other {
            self.seen = Some(Seen {
                span,
                changed: name.0.clone(),
                other: other.0.clone(),
            });
        }
    }

    /// The name and the place inside it that an expression stands for.
    fn place(&mut self, e: &Expr) -> Option<(Name, Path)> {
        match &e.kind {
            ExprKind::Ident(name) => Some((self.resolve(name), Vec::new())),
            ExprKind::Field { object, field } => {
                let (name, path) = self.place(object)?;
                Some((name, join(&path, &[Step::Field(field.clone())])))
            }
            ExprKind::Index { object, index } => {
                let (name, path) = self.place(object)?;
                self.expr(index);
                Some((name, join(&path, &[Step::Item])))
            }
            _ => None,
        }
    }

    fn block(&mut self, body: &Block) -> Vec<Part> {
        self.scopes.push(Scope::new());
        let mut last = Vec::new();
        for stmt in &body.stmts {
            last = self.stmt(stmt);
        }
        self.leave(last)
    }

    /// Ends a scope. What its result holds is told with the names that stay.
    fn leave(&mut self, result: Vec<Part>) -> Vec<Part> {
        let result = self.state.under_all_names(&result);
        let scope = self.scopes.pop().unwrap_or_default();
        let gone: HashSet<&Name> = scope.values().collect();
        self.live.retain(|name| !gone.contains(name));
        self.state
            .pairs
            .retain(|(a, _, b, _)| !gone.contains(a) && !gone.contains(b));
        result
    }

    fn stmt(&mut self, stmt: &Stmt) -> Vec<Part> {
        match stmt {
            Stmt::Let {
                name,
                name_span,
                value,
                ..
            } => {
                if let ExprKind::Lambda { params, body } = &value.kind {
                    let id = self.declare(name, name_span.start, &[]);
                    let lambda = (params.clone(), (**body).clone(), self.scopes.clone());
                    self.lambdas.insert(id, lambda);
                } else {
                    let parts = self.expr(value);
                    let id = self.declare(name, name_span.start, &parts);
                    self.lambdas.remove(&id);
                }
            }
            Stmt::Assign {
                target,
                value,
                span,
            } => self.assign(target, value, *span),
            Stmt::Return { value, .. } => {
                let parts = value.as_ref().map(|v| self.expr(v)).unwrap_or_default();
                if !self.state.ended {
                    let parts = self.state.under_all_names(&parts);
                    self.returns.last_mut().expect("a function").extend(parts);
                }
                self.state.ended = true;
            }
            Stmt::Assert { cond, message, .. } => {
                self.expr(cond);
                if let Some(message) = message {
                    self.expr(message);
                }
            }
            Stmt::For {
                var, iter, body, ..
            } => {
                let list = self.expr(iter);
                // The loop reads the list until it ends, as one more name.
                self.scopes.push(Scope::new());
                self.declare(LOOP, iter.span.start, &list);
                self.repeat(|walk| {
                    walk.scopes.push(Scope::new());
                    let items = take(&list, &Step::Item);
                    walk.declare(var, body.span.start, &items);
                    walk.block(body);
                    walk.leave(Vec::new());
                });
                self.leave(Vec::new());
            }
            Stmt::While { cond, body, .. } => self.repeat(|walk| {
                walk.expr(cond);
                walk.block(body);
            }),
            Stmt::Break(_) => {
                let state = self.state.clone();
                if let Some(exits) = self.loops.last_mut() {
                    exits.out.push(state);
                }
                self.state.ended = true;
            }
            Stmt::Continue(_) => {
                let state = self.state.clone();
                if let Some(exits) = self.loops.last_mut() {
                    exits.next.push(state);
                }
                self.state.ended = true;
            }
            Stmt::Expr(e) => return self.expr(e),
        }
        Vec::new()
    }

    fn assign(&mut self, target: &Expr, value: &Expr, span: Span) {
        let (object, step) = match &target.kind {
            ExprKind::Ident(name) => {
                let parts = self.expr(value);
                let id = self.resolve(name);
                self.bind(&id, &parts);
                return;
            }
            ExprKind::Field { object, field } => (object, Step::Field(field.clone())),
            ExprKind::Index { object, index } => {
                self.expr(index);
                (object, Step::Item)
            }
            _ => {
                self.expr(value);
                return;
            }
        };
        let place = self.place(object);
        let parts = self.expr(value);
        let Some((name, path)) = place else { return };
        self.change(&name, &path, span);
        let full = join(&path, std::slice::from_ref(&step));
        // `p.items = []` leaves the old list. `g[i] = []` may leave another item with it.
        if full.iter().all(|s| matches!(s, Step::Field(_))) {
            let old = |a: &Name, p: &Path| *a == name && p.starts_with(&full);
            let parts = self.state.under_all_names(&parts);
            self.state
                .pairs
                .retain(|(a, p, b, q)| !old(a, p) && !old(b, q));
            self.store(&name, &full, &parts);
        } else {
            self.store(&name, &full, &parts);
        }
    }

    /// Runs a body zero or more times, until another round teaches nothing.
    fn repeat(&mut self, mut round: impl FnMut(&mut Self)) {
        let mut start = self.state.clone();
        loop {
            self.state = start.clone();
            self.loops.push(LoopExits::default());
            round(self);
            let exits = self.loops.pop().unwrap_or_default();
            let mut next = start.clone();
            next.join(std::mem::take(&mut self.state));
            exits.next.into_iter().for_each(|state| next.join(state));
            if next == start || self.seen.is_some() {
                exits.out.into_iter().for_each(|state| next.join(state));
                self.state = next;
                return;
            }
            start = next;
        }
    }

    /// Runs one of several bodies.
    fn either(&mut self, bodies: Vec<Body<'_, Self>>) -> Vec<Part> {
        let before = self.state.clone();
        let mut after = State {
            ended: true,
            ..State::default()
        };
        let mut parts = Vec::new();
        for body in bodies {
            self.state = before.clone();
            let value = body(self);
            if !self.state.ended {
                parts.extend(value);
            }
            after.join(std::mem::take(&mut self.state));
        }
        self.state = after;
        parts
    }

    fn expr(&mut self, e: &Expr) -> Vec<Part> {
        match &e.kind {
            ExprKind::Ident(name) => {
                if let Some(closure) = self.closure(e) {
                    return self.lambda(&closure, &[], true);
                }
                vec![Part {
                    at: Vec::new(),
                    name: self.resolve(name),
                    place: Vec::new(),
                }]
            }
            ExprKind::Field { object, field } => {
                take(&self.expr(object), &Step::Field(field.clone()))
            }
            ExprKind::Index { object, index } => {
                let parts = self.expr(object);
                self.expr(index);
                take(&parts, &Step::Item)
            }
            ExprKind::List(items) => {
                let items = items.iter().map(|item| self.expr(item)).collect();
                put(together(items, e.span), &Step::Item)
            }
            ExprKind::Map(entries) => {
                let mut parts = Vec::new();
                for (key, value) in entries {
                    self.expr(key);
                    parts.push(self.expr(value));
                }
                put(together(parts, e.span), &Step::Item)
            }
            ExprKind::Template(parts) => {
                for part in parts {
                    if let TemplatePart::Expr(value) = part {
                        self.expr(value);
                    }
                }
                Vec::new()
            }
            ExprKind::Unary { expr, .. } => {
                self.expr(expr);
                Vec::new()
            }
            ExprKind::Binary { left, op, right } => {
                self.expr(left);
                if matches!(op, BinaryOp::And | BinaryOp::Or) {
                    self.either(vec![
                        Box::new(|walk| walk.expr(right)),
                        Box::new(|_| Vec::new()),
                    ]);
                } else {
                    self.expr(right);
                }
                Vec::new()
            }
            ExprKind::Try(inner) => self.expr(inner),
            ExprKind::Block(body) | ExprKind::Optimistic(body) => self.block(body),
            ExprKind::If {
                cond,
                then_block,
                else_block,
            } => {
                self.expr(cond);
                self.either(vec![
                    Box::new(|walk| walk.block(then_block)),
                    Box::new(|walk| match else_block {
                        Some(body) => walk.block(body),
                        None => Vec::new(),
                    }),
                ])
            }
            ExprKind::Match { subject, arms } => {
                let subject = &self.expr(subject);
                self.either(
                    arms.iter()
                        .map(|arm| {
                            Box::new(move |walk: &mut Self| {
                                walk.scopes.push(Scope::new());
                                if let Some(name) = bound_name(&arm.pattern) {
                                    walk.declare(name, arm.body.span.start, subject);
                                }
                                let value = walk.expr(&arm.body);
                                walk.leave(value)
                            }) as Body<Self>
                        })
                        .collect(),
                )
            }
            ExprKind::Call { callee, args } => self.call(e.span, callee, args),
            ExprKind::Lambda { .. } => {
                let closure = self.closure(e).expect("a lambda");
                self.lambda(&closure, &[], true)
            }
            ExprKind::Int(_)
            | ExprKind::Float(_)
            | ExprKind::Bool(_)
            | ExprKind::Str(_)
            | ExprKind::Bind(_) => Vec::new(),
        }
    }

    /// The lambda an argument is, written there or kept in a `let`.
    fn closure(&self, e: &Expr) -> Option<Closure> {
        match &e.kind {
            ExprKind::Lambda { params, body } => {
                Some((params.clone(), (**body).clone(), self.scopes.clone()))
            }
            ExprKind::Ident(name) => self.lambdas.get(&self.resolve(name)).cloned(),
            _ => None,
        }
    }

    /// Runs a lambda whose parameters all hold `given`. Gives what it returns.
    fn lambda(&mut self, closure: &Closure, given: &[Part], many: bool) -> Vec<Part> {
        let (params, body, scopes) = closure;
        let mut found: BTreeSet<Part> = BTreeSet::new();
        let here = std::mem::replace(&mut self.scopes, scopes.clone());
        let mut once = |walk: &mut Self| {
            walk.returns.push(Vec::new());
            let loops = std::mem::take(&mut walk.loops);
            walk.scopes.push(Scope::new());
            for (i, param) in params.iter().enumerate() {
                // Told apart from the names of the body, which start later.
                walk.declare(param, body.span.start + i, given);
            }
            let value = walk.expr(body);
            let value = walk.leave(value);
            walk.loops = loops;
            let returned = walk.returns.pop().unwrap_or_default();
            if !walk.state.ended {
                found.extend(value);
            }
            found.extend(returned);
            walk.state.ended = false;
        };
        if many {
            self.repeat(once);
        } else {
            once(self);
        }
        self.scopes = here;
        found.into_iter().collect()
    }

    fn call(&mut self, span: Span, callee: &Expr, args: &[CallArg]) -> Vec<Part> {
        if let ExprKind::Ident(name) = &callee.kind {
            if self.is_local(name) {
                let given = self.arguments(args);
                return match self.closure(callee) {
                    Some(closure) => self.lambda(&closure, &given.concat(), false),
                    None => anything(given.concat()),
                };
            }
            if let Some(model) = self.model(name) {
                let fields: Vec<String> = model.fields.iter().map(|f| f.name.clone()).collect();
                let mut parts = Vec::new();
                for (i, arg) in args.iter().enumerate() {
                    let value = self.expr(&arg.value);
                    let field = arg.name.as_ref().or(fields.get(i));
                    let step = field.map_or(Step::Any, |f| Step::Field(f.clone()));
                    parts.push(put(value, &step));
                }
                return together(parts, span);
            }
            if self.owners.functions.contains_key(name) || self.mangled(callee).is_some() {
                let given = self.arguments(args);
                let name = self.mangled(callee).unwrap_or(name.clone());
                return self.result_of(&name, given, span);
            }
            let given = self.arguments(args).concat();
            return match name.as_str() {
                "Some" | "Ok" | "Err" => given,
                "print" | "assert" | "panic" | "min" | "max" | "len" | "range" => Vec::new(),
                _ => anything(given),
            };
        }
        let ExprKind::Field { object, field } = &callee.kind else {
            self.expr(callee);
            let given = self.arguments(args).concat();
            return anything(given);
        };
        if let Some(name) = self.mangled(callee) {
            let mut given = Vec::new();
            let has_self = self.owners.program.impl_calls[&callee.span].1;
            if has_self {
                given.push(self.expr(object));
            }
            given.extend(self.arguments(args));
            return self.result_of(&name, given, span);
        }
        if let ExprKind::Ident(module) = &object.kind {
            if !self.is_local(module) {
                let full = format!("{module}.{field}");
                let given = self.arguments(args);
                if self.owners.functions.contains_key(&full) {
                    return self.result_of(&full, given, span);
                }
                let is_enum = |item: &Item| matches!(item, Item::Enum(e) if e.name == *module);
                if self.owners.program.items.iter().any(is_enum) {
                    return given.concat();
                }
                if !self.is_constant(module) {
                    // Services of the platform answer with new values.
                    return Vec::new();
                }
            }
        }
        self.method(object, field, args, span)
    }

    fn method(&mut self, object: &Expr, field: &str, args: &[CallArg], span: Span) -> Vec<Part> {
        if matches!(field, "push" | "set" | "remove") {
            let place = self.place(object);
            let value = self.arguments(args).pop().unwrap_or_default();
            if let Some((name, path)) = place {
                self.change(&name, &path, span);
                if field != "remove" {
                    self.store(&name, &join(&path, &[Step::Item]), &value);
                }
            }
            return Vec::new();
        }
        let from = self.expr(object);
        let items = || take(&from, &Step::Item);
        if matches!(field, "reduce" | "fold") {
            return self.reduce(&items(), args);
        }
        let mut given = Vec::new();
        for arg in args {
            let named = match &arg.value.kind {
                ExprKind::Ident(name) if !self.is_local(name) => Some(name),
                _ => None,
            };
            if let Some(closure) = self.closure(&arg.value) {
                given.extend(self.lambda(&closure, &items(), true));
            } else if let Some(f) = named.filter(|n| self.owners.functions.contains_key(*n)) {
                given.extend(self.result_of(f, vec![items()], arg.value.span));
            } else if field != "with" {
                given.extend(self.expr(&arg.value));
            }
        }
        match field {
            "take" | "skip" | "slice" | "reverse" | "filter" | "sorted" | "unique" | "values" => {
                put(items(), &Step::Item)
            }
            "concat" => {
                let mut parts = items();
                parts.extend(take(&given, &Step::Item));
                put(parts, &Step::Item)
            }
            "appended" => {
                let mut parts = items();
                parts.extend(given);
                put(parts, &Step::Item)
            }
            "map" => {
                // A list from outside is the same one in every item.
                let items = items();
                let outside = |part: &&Part| {
                    let is_item =
                        |i: &Part| i.name == part.name && inside(&i.place, &part.place).is_some();
                    !items.iter().any(is_item)
                };
                let again: Vec<Part> = given.iter().filter(outside).cloned().collect();
                put(together(vec![given, again], span), &Step::Item)
            }
            "flat_map" | "flatMap" => put(take(&given, &Step::Item), &Step::Item),
            "first" | "last" | "find" => items(),
            "get" => [items(), given].concat(),
            "unwrap" => from,
            "unwrap_or" | "ok_or" => [from, given].concat(),
            "with" => {
                let mut parts = Vec::new();
                for part in &from {
                    if part.at.is_empty() {
                        parts.push(Part {
                            at: vec![Step::SomeField],
                            place: join(&part.place, &[Step::SomeField]),
                            ..part.clone()
                        });
                    } else {
                        parts.push(part.clone());
                    }
                }
                let new: HashSet<&String> = args.iter().filter_map(|a| a.name.as_ref()).collect();
                parts.retain(
                    |part| !matches!(part.at.first(), Some(Step::Field(f)) if new.contains(f)),
                );
                for arg in args {
                    let step = arg.name.clone().map_or(Step::Any, Step::Field);
                    let value = self.expr(&arg.value);
                    parts.extend(put(value, &step));
                }
                parts
            }
            "len" | "is_empty" | "any" | "all" | "some" | "every" | "contains" | "includes"
            | "join" | "index_of" | "indexOf" | "find_index" | "findIndex" | "sum" | "has"
            | "keys" | "for_each" | "forEach" | "is_some" | "is_none" | "is_ok" | "is_err"
            | "trim" | "to_upper" | "to_lower" | "to_string" | "toString" | "to_fixed"
            | "toFixed" | "replace" | "split" | "starts_with" | "ends_with" | "chars"
            | "parse_int" | "parse_float" | "repeat" => Vec::new(),
            _ => anything([from, given].concat()),
        }
    }

    /// `items.reduce(start, (sum, item) => ...)`: each round gets what the last one gave.
    fn reduce(&mut self, items: &[Part], args: &[CallArg]) -> Vec<Part> {
        let mut sum: BTreeSet<Part> = BTreeSet::new();
        let mut step = None;
        for arg in args {
            match &arg.value.kind {
                ExprKind::Lambda { .. } => step = self.closure(&arg.value),
                _ => sum.extend(self.expr(&arg.value)),
            }
        }
        let Some(closure) = step else {
            return anything(sum.into_iter().chain(items.iter().cloned()).collect());
        };
        loop {
            let given: Vec<Part> = sum.iter().chain(items).cloned().collect();
            let before = sum.len();
            sum.extend(self.lambda(&closure, &given, true));
            if sum.len() == before {
                return sum.into_iter().collect();
            }
        }
    }

    fn arguments(&mut self, args: &[CallArg]) -> Vec<Vec<Part>> {
        args.iter().map(|arg| self.expr(&arg.value)).collect()
    }

    fn result_of(&mut self, name: &str, given: Vec<Vec<Part>>, span: Span) -> Vec<Part> {
        if !self.owners.settled {
            return anything(given.concat());
        }
        // Nothing is known in the first round, see `summarize`.
        let summary = self.owners.summaries.borrow().get(name).cloned();
        let mut out = Vec::new();
        for (at, source, place) in summary.unwrap_or_default() {
            let i = match source {
                Source::Param(i) => i,
                Source::Local(local) => {
                    out.push(Part {
                        at,
                        name: (local, span.start),
                        place,
                    });
                    continue;
                }
            };
            for part in given.get(i).into_iter().flatten() {
                if let Some(rest) = inside(&part.at, &place) {
                    out.push(Part {
                        at: at.clone(),
                        name: part.name.clone(),
                        place: join(&part.place, &rest),
                    });
                } else if let Some(rest) = inside(&place, &part.at) {
                    out.push(Part {
                        at: join(&at, &rest),
                        ..part.clone()
                    });
                }
            }
        }
        out
    }

    fn mangled(&self, callee: &Expr) -> Option<String> {
        let (name, _) = self.owners.program.impl_calls.get(&callee.span)?;
        Some(name.clone())
    }

    fn model(&self, name: &str) -> Option<&crate::ast::ModelDecl> {
        self.owners
            .program
            .items
            .iter()
            .find_map(|item| match item {
                Item::Model(m) if m.name == name => Some(m),
                _ => None,
            })
    }

    fn is_constant(&self, name: &str) -> bool {
        let is_it = |item: &Item| matches!(item, Item::Const(c) if c.name == name);
        self.owners.program.items.iter().any(is_it)
    }
}

fn bound_name(pattern: &Pattern) -> Option<&str> {
    match pattern {
        Pattern::Ident(name, _) => Some(name),
        Pattern::Variant { binding, .. } | Pattern::EnumVariant { binding, .. } => {
            binding.as_deref()
        }
        _ => None,
    }
}

/// Whether the body changes some list, map or record where it is.
fn changes_in_place(body: &Block) -> bool {
    body.stmts.iter().any(|stmt| match stmt {
        Stmt::Let { value, .. } | Stmt::Expr(value) => changes(value),
        Stmt::Assign { target, value, .. } => {
            !matches!(target.kind, ExprKind::Ident(_)) || changes(value)
        }
        Stmt::Return { value, .. } => value.as_ref().is_some_and(changes),
        Stmt::Assert { cond, .. } => changes(cond),
        Stmt::For { iter, body, .. } => changes(iter) || changes_in_place(body),
        Stmt::While { cond, body, .. } => changes(cond) || changes_in_place(body),
        Stmt::Break(_) | Stmt::Continue(_) => false,
    })
}

fn changes(e: &Expr) -> bool {
    match &e.kind {
        ExprKind::Call { callee, args } => {
            let itself = matches!(&callee.kind, ExprKind::Field { field, .. }
                if matches!(field.as_str(), "push" | "set" | "remove"));
            itself || changes(callee) || args.iter().any(|arg| changes(&arg.value))
        }
        ExprKind::Unary { expr: inner, .. }
        | ExprKind::Try(inner)
        | ExprKind::Lambda { body: inner, .. }
        | ExprKind::Field { object: inner, .. } => changes(inner),
        ExprKind::Binary { left, right, .. } => changes(left) || changes(right),
        ExprKind::Index { object, index } => changes(object) || changes(index),
        ExprKind::List(items) => items.iter().any(changes),
        ExprKind::Map(entries) => entries.iter().any(|(k, v)| changes(k) || changes(v)),
        ExprKind::Template(parts) => parts
            .iter()
            .any(|part| matches!(part, TemplatePart::Expr(value) if changes(value))),
        ExprKind::Block(body) | ExprKind::Optimistic(body) => changes_in_place(body),
        ExprKind::If {
            cond,
            then_block,
            else_block,
        } => {
            changes(cond)
                || changes_in_place(then_block)
                || else_block.as_ref().is_some_and(changes_in_place)
        }
        ExprKind::Match { subject, arms } => {
            changes(subject) || arms.iter().any(|arm| changes(&arm.body))
        }
        _ => false,
    }
}
