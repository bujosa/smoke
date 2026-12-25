use aether::{analyze, analyze_file_with_mode, symbols::SymbolIndex};
use std::{
    fs,
    path::PathBuf,
    process::Command,
    sync::atomic::{AtomicUsize, Ordering},
};

struct Workspace(PathBuf);
impl Workspace {
    fn new() -> Self {
        static ID: AtomicUsize = AtomicUsize::new(0);
        let path = std::env::temp_dir().join(format!(
            "orkalio-groups-{}-{}",
            std::process::id(),
            ID.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&path).unwrap();
        Self(path)
    }
    fn source(&self, text: &str) {
        fs::write(self.0.join("app.oki"), text).unwrap();
    }
    fn run(&self, args: &[&str]) -> String {
        let result = Command::new(env!("CARGO_BIN_EXE_orkalio"))
            .args(args)
            .current_dir(&self.0)
            .output()
            .unwrap();
        assert!(result.status.success(), "{args:?} {result:?}");
        String::from_utf8(result.stdout).unwrap()
    }
    fn rejects(&self, text: &str, code: &str) {
        self.source(text);
        for strict in [false, true] {
            let out = analyze_file_with_mode(self.0.join("app.oki"), strict).unwrap();
            assert!(
                out.diagnostics.iter().any(|d| d.code == code),
                "{code}, strict={strict} for {text}: {:?}",
                out.diagnostics
            );
        }
    }
}
impl Drop for Workspace {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn strict_examples_build_and_execute_after_minification() {
    let w = Workspace::new();
    for (source, target) in [
        (include_str!("../examples/canales.smoke"), "console"),
        (include_str!("../examples/guion.smoke"), "console"),
        (include_str!("../examples/rutinas.smoke"), "console"),
        (include_str!("../examples/lotes.smoke"), "server"),
        (include_str!("../examples/paralelo.smoke"), "console"),
    ] {
        w.source(source);
        w.run(&["verify", "--target", target, "--strict", "--minify"]);
        let runtime = std::env::var("AETHER_TEST_RUNTIME").unwrap_or_else(|_| "node".into());
        if target == "console" {
            let run = Command::new(runtime)
                .arg("dist/console/main.mjs")
                .current_dir(&w.0)
                .output()
                .unwrap();
            assert!(run.status.success(), "{run:?}");
            assert_eq!(
                String::from_utf8(run.stdout).unwrap(),
                w.run(&["run", "--strict"])
            );
        } else {
            let result = Command::new(env!("CARGO_BIN_EXE_orkalio"))
                .args(["build", "--target", "edge"])
                .current_dir(&w.0)
                .output()
                .unwrap();
            assert!(!result.status.success());
            assert!(String::from_utf8_lossy(&result.stderr).contains("server.tasks"));
            assert!(!w.0.join("dist/edge/worker.mjs").exists());
        }
    }
}

#[test]
fn groups_reject_invalid_shapes_results_and_bounds_in_both_modes() {
    let w = Workspace::new();
    for (code, expr) in [
        ("E0102", "parallel.map([1],1,50)"),
        ("E0102", "parallel.settle([1],1,50,() => ok(2))"),
        ("E0102", "parallel.all([(n) => ok(n)],50)"),
        ("E0102", "parallel.race([ok(1)],timeout:50)"),
        ("E0111", "parallel.map(1,2,50,(x) => ok(x))"),
        ("E0111", "parallel.settle([1],2,50,(x) => err(404))"),
        (
            "E0111",
            "parallel.map([1],2,50,(n) => { if n == 1 { return ok(1) } ok(false) })",
        ),
        (
            "E0111",
            "parallel.map([1],2,50,(n) => { let x = err(1)? ok(n) })",
        ),
        (
            "E0403",
            "parallel.map([1],2,50,(n) => { let x = some(n)? ok(x) })",
        ),
        (
            "E0111",
            "parallel.map([1],2,50,(n) => { if n > 0 { ok(n) } })",
        ),
        ("E0111", "parallel.all([],100)"),
        ("E0111", "parallel.any([ok(true),ok(4)],100)"),
        ("E0111", "parallel.race([ok(1),() => ok(false)],100)"),
        ("E0111", "parallel.race([3],100)"),
        ("E0111", "parallel.any([ok(1)],1.5)"),
        ("E0145", "parallel.map([1],0,10,(x) => ok(x))"),
        ("E0145", "parallel.settle([1],33,10,(x) => ok(x))"),
        ("E0145", "parallel.any([ok(1)],-1)"),
        ("E0145", "parallel.all([ok(1)],2147483648)"),
    ] {
        w.rejects(
            &format!("fn main() uses [server.tasks] {{ print({expr}) }}"),
            code,
        );
    }
    let many = vec!["ok(1)"; 33].join(",");
    w.rejects(
        &format!("fn main() uses [server.tasks] {{ print(parallel.all([{many}],100)) }}"),
        "E0111",
    );
}

#[test]
fn task_effects_follow_the_callback_and_stop_at_sync_boundaries() {
    let w = Workspace::new();
    let worker = "fn lookup(n:Int) -> Result<Int,String> uses [time] { time.wait(1) ok(n) }";
    for (code, body) in [
        ("E0201","fn work() uses [server.tasks] { parallel.map([1],1,100,lookup) }"),
        ("E0201","fn work() uses [server.tasks] { let f = lookup parallel.settle([1],1,100,f) }"),
        ("E0201","fn work() { let f = lookup print(f(1)) }"),
        ("E0201","fn work() uses [time] { parallel.race([lookup(1)],10) }"),
        ("E0305","fn main() uses [time,server.tasks] { [1].map((i) => parallel.any([lookup(i)],10)) }"),
        ("E0305","fn main() uses [time,server.tasks] { parallel.map([1],1,10,(i) => ok([i].map(lookup))) }"),
        ("E0305","fn main() uses [time] { let f = lookup let ys = [1].map((i) => f(i)) }"),
        ("E0306","fn main() uses [db.write,server.tasks,time] { db.transaction(() => parallel.map([1],1,100,lookup)) }"),
        ("E0111","fn main() uses [time,server.tasks] { let f = lookup parallel.map([true],1,100,f) }"),
        ("E0111","fn main() uses [time] { let f = lookup let n: Int = f(2) }"),
    ] {
        w.rejects(&format!("{worker}\n{body}"),code);
    }
}

#[test]
fn lambdas_infer_arguments_capture_the_lexical_scope_and_keep_aliases() {
    let w = Workspace::new();
    w.source(
        r#"
fn pair(a: Int, b: Int) -> Result<Int, String> uses [time] { time.wait(1) ok(a * 10 + b) }
fn job<T>(x:T) -> Result<T,String> { ok(x) }
test "direct and stored lambdas" {
  let inc = (x) => x + 1
  let alias = inc
  let transform = (a) => { return alias(a) }
  let f = (x) => x
  let n: Int = f(42)
  let label: String = f("hola")
  assert n == 42
  assert label == "hola"
  assert ((x, y) => x + y)(3, 4) == 7
  assert [1,2].map(transform) == [2,3]
  let twice = (n) => ok(n * 2)
  let values: List<Int> = parallel.map([5,7],2,500,twice).unwrap()
  assert values == [10,14]
  let generic = job
  let words: List<String> = parallel.map(["a","b"],2,500,generic).unwrap()
  assert words == ["a","b"]
  let op = pair
  let via = op
  let r: Result<Int,String> = via(b: 3,a: 2)
  assert r == ok(23)
  let parallel = [3,4]
  assert parallel.map(inc) == [4,5]
}
"#,
    );
    w.run(&["test", "--strict"]);
    for (code, body) in [
        ("E0102", "let f = (n) => n print(f())"),
        ("E0102", "print(((x) => x)(2,3))"),
        ("E0111", "let f = (n) => n let x: Int = f(false)"),
        ("E0111", "let x: Int = ((z) => z)(true)"),
        ("E0114", "let f = (n) => n.trim() print(f(3))"),
    ] {
        w.rejects(&format!("fn main() {{ {body} }}"), code);
    }
}

#[test]
fn task_methods_are_discoverable_from_the_editor() {
    let out = analyze("app.oki", "print(1)");
    let index = SymbolIndex::build(&out.program, &out.files);
    let entries = index.completions(Some("parallel"));
    assert_eq!(entries.len(), 6);
    for name in ["map", "settle", "any", "all", "race", "select"] {
        assert!(entries.iter().any(|(label, kind, sig)| label == name
            && *kind == "method"
            && sig.contains("timeout_ms")
            && sig.contains("Result")));
    }
    assert!(index
        .completions(None)
        .iter()
        .any(|(name, kind, _)| name == "parallel" && *kind == "module"));
}

#[test]
fn workers_overlap_are_bounded_and_drain_in_flight_effects() {
    let w = Workspace::new();
    fs::write(
        w.0.join("probe.mjs"),
        r#"
let active = 0, peak = 0, entered = [], finished = false;
let open;
const barrier = new Promise(resolve => { open = resolve; });
export async function observe(n) {
  entered.push(n);
  peak = Math.max(peak, ++active);
  if (active === 3) open();
  let timer;
  try {
    await Promise.race([barrier,new Promise((_,reject) => {
      timer = setTimeout(() => reject(new Error("workers serialized")),1500);
    })]);
    await new Promise(resolve => setTimeout(resolve,n === 1 ? 10 : 1));
    return n;
  } finally { clearTimeout(timer); active--; }
}
export function stats() { return [peak,active,entered.length,new Set(entered).size]; }
export async function side_effect() {
  await new Promise(resolve => setTimeout(resolve,15));
  finished = true;
  return 42;
}
export function drained() { return finished; }
"#,
    )
    .unwrap();
    w.source(
        r#"
extern fn observe(n: Int) -> Result<Int,String> from "./probe.mjs" uses [server.probe]
extern fn stats() -> List<Int> from "./probe.mjs" uses [server.probe]
extern fn side_effect() -> Result<Int,String> from "./probe.mjs" uses [server.probe]
extern fn drained() -> Bool from "./probe.mjs" uses [server.probe]
test "three in flight, each input once" {
  let ids = [1,2,3,4,5,6,7,8,9,10]
  assert parallel.map(ids,3,3000,observe) == ok(ids)
  assert stats() == [3,0,10,10]
  let bad = 0
  assert parallel.map(ids,bad,100,observe) == err("Invalid task limit")
  assert parallel.map(ids,2,bad,observe) == err("Invalid task timeout")
  let stopped = parallel.map([0,1,2],1,2000,(x) => {
    if x == 0 { return err("stop") }
    observe(x)
  })
  assert stopped == err("stop")
  assert stats() == [3,0,10,10]
}
test "already started work drains before publishing a winner" {
  assert parallel.race([side_effect(),ok(9)],1000) == ok(9)
  assert drained()
}
"#,
    );
    w.run(&["test", "--strict"]);
}

#[test]
fn nested_groups_cancel_and_failure_does_not_escape_a_child_lambda() {
    let w = Workspace::new();
    w.source(
        r#"
fn slow(n:Int) -> Result<Int,String> uses [time] {
  time.wait(500)
  ok(n)
}
fn as_number(n:Int) -> Result<Int,String> {
  if n < 0 { return err("negative") }
  ok(n)
}
test "task boundaries" {
  let outer = parallel.all([() => {
    let n = as_number(2)?
    let x = parallel.map([n,3],1,3000,slow)?
    ok(x.len())
  }],5)
  assert outer == err("Task timed out")
  assert parallel.all([() => {let n = as_number(-4)? ok(n)}], 300) == err("negative")
  let xs = parallel.settle([2,-4,3],2,1000,(n) => {
    if n == 2 { return ok(7) }
    let value = as_number(n)?
    ok(value)
  })
  assert xs == ok([ok(7),err("negative"),ok(3)])
  assert parallel.any([() => {time.wait(5) err("a")},err("b")],200) == err("a")
  assert parallel.all([ok(1),() => { let mut y = 2 y = y + 1 ok(y) }],200) == ok([1,3])
}
"#,
    );
    w.run(&["test", "--strict"]);
    w.rejects("fn main() uses [server.tasks] { let mut i = 0 parallel.map([1],1,50,(n) => { i = n ok(i) }) }","E0112");
}

#[test]
fn local_async_calls_await_transitive_aliases_and_stay_out_of_sync_callbacks() {
    let w = Workspace::new();
    w.source(
        r#"
fn ejemplo() -> Result<List<Int>,String> uses [time,server.tasks] {
  let factor = 2
  let tarea = (n) => {
    time.wait(5)
    ok(n * factor)
  }
  let alias = tarea
  let primero = alias(3)?
  let segundo = ((n) => { time.wait(1) n + 1 })(4)
  parallel.map([primero,segundo],2,1000,tarea)
}
test "async lambdas" {
  assert ejemplo() == ok([12,10])
  let inner = (x) => { time.wait(1) x * 2 }
  let outer = (x) => inner(x) + 1
  assert outer(3) == 7
}
"#,
    );
    w.run(&["test", "--strict"]);
    for (code, body) in [
        (
            "E0305",
            "let f = (n) => { time.wait(1) n } let alias = f let items = [1].map(alias)",
        ),
        (
            "E0306",
            "let f = (n) => { time.wait(1) n } db.transaction(() => f(1))",
        ),
        (
            "E0112",
            "let mut i = 0 let inc = (x) => { i = x ok(x) } parallel.map([1],1,50,(x) => inc(x))",
        ),
    ] {
        w.rejects(
            &format!("fn main() uses [time,server.tasks,db.write] {{ {body} }}"),
            code,
        );
    }
}

#[test]
fn stored_tasks_propagate_locally_and_fixed_groups_accept_function_references() {
    let w = Workspace::new();
    w.source(
        r#"
fn ready() -> Result<Int,String> uses [time] { time.wait(2) ok(7) }
fn positive(n: Int) -> Result<Int,String> {
  if n < 0 { return err("negative") }
  ok(n)
}
test "stored routines and failure boundaries" {
  let plus = (n) => {
    time.wait(1)
    let value = positive(n)?
    ok(value + 1)
  }
  assert plus(-1) == err("negative")
  assert plus(2) == ok(3)
  assert parallel.settle([1,-2,3],2,1000,plus) == ok([ok(2),err("negative"),ok(4)])
  let local = () => plus(8)
  let first = ready
  assert parallel.all([first,local,ready,plus(1)],1000) == ok([7,9,7,2])
  let optional = (v) => some(v? + 1)
  assert optional(some(2)) == some(3)
  assert optional(None) == None
  assert ((v) => ok(v?))(err("bad")) == err("bad")
}
"#,
    );
    w.run(&["test", "--strict"]);
    for (code, body) in [
        (
            "E0112",
            "let mut i = 0 let inc = (x) => { i = x ok(x) } parallel.all([inc(1),inc(2)],1000)",
        ),
        (
            "E0111",
            "let bad = (r) => { let v = r? v } print(bad(ok(2)))",
        ),
        (
            "E0111",
            "let bad = (r) => { let v = r? print(v) } bad(ok(2))",
        ),
        ("E0111", "let bad = (r) => ok(r?) print(bad(some(2)))"),
        (
            "E0111",
            "let bad = (r) => { if r == 1 { return } ok(1) } parallel.map([1],1,100,bad)",
        ),
        ("E0102", "let f = (x) => ok(x) parallel.any([f],100)"),
        ("E0201", "parallel.all([ready],100)"),
    ] {
        w.rejects(&format!("fn ready() -> Result<Int,String> uses [time] {{ time.wait(1) ok(1) }} fn work() uses [server.tasks] {{ {body} }}"),code);
    }
}

#[test]
fn channels_apply_backpressure_unsubscribe_and_drain_after_close() {
    let w = Workspace::new();
    w.source(
        r#"
test "a full buffer blocks writers in FIFO order" {
  let c = channel<Int>(2)
  assert c.send(1) == ok(true)
  assert c.send(2) == ok(true)
  let third = spawn { c.send(3,500) }
  let fourth = spawn { c.send(4,500) }
  assert c.receive() == ok(1)
  assert third.join() == ok(true)
  assert c.receive() == ok(2)
  assert fourth.join() == ok(true)
  assert c.close()
  assert !c.close()
  assert c.send(5) == err("Channel closed")
  assert c.receive() == ok(3)
  assert c.receive() == ok(4)
  assert c.receive() == err("Channel closed")
}
test "a timeout removes the waiter on both sides" {
  let c = channel<Int>(0)
  assert c.send(1,3) == err("Channel timed out")
  assert c.receive(3) == err("Channel timed out")
  let pending = spawn { c.receive(500) }
  assert c.send(2,500) == ok(true)
  assert pending.join() == ok(2)
  assert pending.join() == ok(2)
  assert !pending.cancel()
}
test "select registers only once and does not lose the next value" {
  let a = channel<Int>(1)
  let b = channel<Int>(1)
  let channels = [a,b,a]
  let pending = spawn { parallel.select(channels,500) }
  assert b.send(8) == ok(true)
  assert a.send(9) == ok(true)
  assert pending.join() == ok(8)
  assert a.receive(50) == ok(9)
  assert parallel.select(channels,3) == err("Channel timed out")
  let pending2 = spawn { parallel.select(channels,500) }
  assert a.close()
  assert b.send(10) == ok(true)
  assert pending2.join() == ok(10)
  let pending3 = spawn { parallel.select([a,b],500) }
  assert b.close()
  assert pending3.join() == err("Channel closed")
}
test "cancellation propagates through nested waits" {
  let a = channel<Int>(0)
  let b = channel<Int>(0)
  let pending = spawn {
    let child = spawn { parallel.select([a,b],500) }
    child.join()
  }
  assert pending.cancel()
  assert pending.join() == err("Task cancelled")
  assert a.send(8,3) == err("Channel timed out")
  assert b.send(9,3) == err("Channel timed out")
  assert parallel.race([a.receive(400),ok(1)],100) == ok(1)
  assert a.send(2,3) == err("Channel timed out")
}
test "blocked senders are released when closed" {
  let a = channel<Int>(0)
  let first = spawn { a.send(1) }
  let second = spawn { a.send(2) }
  assert a.close()
  assert first.join() == err("Channel closed")
  assert second.join() == err("Channel closed")
}
test "dynamic bounds fail without consuming" {
  let negative = -1
  let invalid = channel<Int>(negative)
  assert invalid.send(1) == err("Invalid channel capacity")
  let normal = channel<Int>(1)
  assert normal.send(5) == ok(true)
  assert normal.receive(negative) == err("Invalid channel timeout")
  assert parallel.select([normal,invalid],100) == err("Invalid channel capacity")
  assert normal.receive() == ok(5)
}
"#,
    );
    w.run(&["test", "--strict"]);
}

#[test]
fn spawn_drains_on_scope_exit_and_early_return() {
    let w = Workspace::new();
    w.source(
        r#"
fn fail() -> Result<Int,String> { err("early") }
test "an early exit does not leave readers that can consume future sends" {
  let items = channel<Int>(0)
  let read = () => {
    spawn { items.receive(500) }
    let value = fail()?
    ok(value)
  }
  assert read() == err("early")
  assert items.send(1,5) == err("Channel timed out")
  let task = spawn {
    let item = items.receive(500)?
    ok(item * 2)
  }
  assert items.send(21,500) == ok(true)
  assert task.join() == ok(42)
}
test "nested blocks own their children" {
  let items = channel<Int>(0)
  if true {
    spawn { items.send(1,500) }
  }
  assert items.receive(5) == err("Channel timed out")
}
test "typed messages" {
  let a = channel<List<String>>(1)
  assert a.send(["a","b"]) == ok(true)
  assert a.receive().unwrap() == ["a","b"]
}
"#,
    );
    w.run(&["test", "--strict"]);
}

#[test]
fn channels_and_routines_check_types_limits_and_effects() {
    let w = Workspace::new();
    for (code, body) in [
        ("E0145", "let x = channel<Int>(-1)"),
        ("E0145", "let x = channel<Int>(65537)"),
        ("E0111", "let x = channel<Int>(1.5)"),
        ("E0101", "let x = channel<Missing>(1)"),
        ("E0101", "let x = channel<Int,Bool>(1)"),
        ("E0111", "let x = channel<Int>(1) x.send(false)"),
        (
            "E0111",
            "let x = channel<Int>(1) let s: String = x.receive().unwrap()",
        ),
        ("E0145", "let x = channel<Int>(1) x.receive(0)"),
        ("E0102", "let x = channel<Int>(1) x.send()"),
        ("E0102", "let x = channel<Int>(1) x.close(1)"),
        ("E0102", "let x = channel<Int>(1) x.receive(timeout:10)"),
        ("E0114", "let x = channel<Int>(1) x.recv()"),
        (
            "E0111",
            "let x = channel<Int>(1) let y = channel<Bool>(0) parallel.select([x,y],10)",
        ),
        ("E0111", "parallel.select([1,2],10)"),
        ("E0145", "parallel.select([],10)"),
        ("E0111", "let f = spawn { err(1) }"),
        (
            "E0111",
            "let f = spawn { ok(1) } let b: Bool = f.join().unwrap()",
        ),
        ("E0112", "let mut i = 0 spawn { i = 1 ok(i) }"),
        (
            "E0305",
            "let x = channel<Int>(1) let ys = [1].map((n) => x.send(n))",
        ),
    ] {
        w.rejects(&format!("fn main() uses [server.tasks] {{ {body} }}"), code);
    }
    w.rejects("fn work() { let c = channel<Int>(1) }", "E0201");
    w.rejects("fn work() { spawn { ok(1) } }", "E0201");
    w.rejects(
        "fn work() uses [server.tasks] { spawn { time.wait(5) ok(1) } }",
        "E0201",
    );
    w.rejects("fn main() uses [db.write,server.tasks] { let c = channel<Int>(0) db.transaction(() => c.receive(1)) }","E0306");
}

#[test]
fn bounded_spawns_free_slots_and_preserve_user_names() {
    let w = Workspace::new();
    use std::fmt::Write;
    let mut blocked = String::new();
    for i in 0..32 {
        writeln!(blocked, "  let h{i} = spawn {{ c.receive(3000) }}").unwrap();
    }
    w.source(&format!(
        r#"
test "the 33rd child does not run and a joined one releases a slot" {{
  let Set = 4
  let __ae_children = 8
  let __ae_spawn = 11
  let c = channel<Int>(0)
  {blocked}
  let overflow = spawn {{ c.send(1) }}
  assert overflow.join() == err("Task limit exceeded")
  assert h0.cancel()
  assert h0.join() == err("Task cancelled")
  let fresh = spawn {{ ok(Set + __ae_children + __ae_spawn) }}
  assert fresh.join() == ok(23)
}}
"#
    ));
    w.run(&["test", "--strict"]);
}

#[test]
fn hot_channel_yields_to_timers_and_transfers_every_value() {
    let w = Workspace::new();
    w.source(
        r#"
test "other timers have a turn even during sustained traffic" {
  let c = channel<Int>(1)
  let producer = spawn {
    for i in 0..4096 {
      c.send(i,1000)?
    }
    ok(true)
  }
  let timer = spawn { time.wait(1) ok(true) }
  let mut total = 0
  for i in 0..4096 {
    total = total + c.receive(1000).unwrap()
  }
  assert total == 8386560
  assert producer.join() == ok(true)
  assert !timer.cancel()
}
"#,
    );
    w.run(&["test", "--strict"]);
}

#[test]
fn mutable_aliases_do_not_erase_async_or_let_a_child_mutate_the_parent() {
    let w = Workspace::new();
    for body in [
        "let mut op = work print(op(2))",
        "let first = work let mut op = first print(op(3))",
        "let mut op = sync op = work print(op(4))",
    ] {
        w.rejects(&format!("fn work(x:Int) -> Int uses [time] {{ time.wait(1) x }} fn sync(x:Int) -> Int {{ x }} fn main() uses [time] {{ {body} }}"),"E0305");
    }
    for body in [
        "let mut local = items local.push(1)",
        "let other = items let mut local = other local.push(2)",
        "let mut local: List<Int> = [] local = items local.push(3)",
    ] {
        w.rejects(&format!("fn main() uses [server.tasks] {{ let mut items = [1,2] spawn {{ {body} ok(1) }} }}"),"E0112");
    }
    w.source(
        r#"
test "private collections are writable" {
  let items = [1,2]
  let h = spawn {
    let mut local = items.map((i) => i)
    local.push(3)
    ok(local)
  }
  assert h.join() == ok([1,2,3])
  assert items == [1,2]
}
"#,
    );
    w.run(&["test", "--strict"]);
}

#[test]
fn indirect_async_values_are_rejected_but_lexical_lambdas_win_over_module_functions() {
    let w = Workspace::new();
    w.rejects("fn http() -> Int { 1 }", "E0036");
    let worker = "fn slow(n:Int) -> Int uses [time] { time.wait(1) n }";
    for body in [
        "let steps = [slow] print(steps[0](1))",
        "let original = slow let steps = [original] print(steps[0](1))",
        "let f = if flag { slow } else { slow } print(f(3))",
        "let f = match flag { true => slow false => slow } print(f(4))",
        "accept(slow)",
    ] {
        w.rejects(&format!("{worker} fn accept(op: Action<Int>) {{ op(2) }} fn demo(flag:Bool) uses [time] {{ {body} }}"),"E0305");
    }
    w.rejects(
        &format!("{worker} fn demo() {{ let steps = [slow] steps[0](4) }}"),
        "E0201",
    );
    w.source(
        r#"
fn slow(n:Int) -> Int uses [time] { time.wait(1) n }
fn compute() -> Int {
  let slow = (x) => x + 1
  slow(1)
}
test "lexical scope" {
  assert [1,2].map((x) => x + compute()) == [3,4]
  let alias = slow
  assert alias(8) == 8
}
"#,
    );
    w.run(&["test", "--strict"]);
}

#[test]
fn direct_tasks_check_argument_captures_and_own_the_try_boundary() {
    let w = Workspace::new();
    let helper = "fn double(n:Int) -> Result<Int,String> { ok(n*2) }";
    for (code, expr) in [
        ("E0403", "double(some(2)?)"),
        ("E0111", "double(err(17)?)"),
        ("E0112", "double(if true { n = 2 n } else { 0 })"),
    ] {
        w.rejects(&format!("{helper} fn demo() -> Option<Int> uses [server.tasks] {{ let mut n = 0 let r = parallel.all([{expr}],500) some(n) }}"),code);
    }
    w.source(
        r#"
fn fail() -> Result<Int,String> { err("origin") }
fn double(n:Int) -> Result<Int,String> { ok(n * 2) }
fn plain() -> Int uses [server.tasks] {
  parallel.any([double(fail()?), double(21)],500).unwrap()
}
test "question mark exits the child only" {
  assert plain() == 42
  assert parallel.all([double(fail()?)],500) == err("origin")
  assert parallel.any([() => double(fail()?), double(21)],500) == ok(42)
}
"#,
    );
    w.run(&["test", "--strict"]);
}

#[test]
fn nested_collection_mutations_respect_the_root_binding() {
    let w = Workspace::new();
    for body in [
        "let rows = [[1],[2]] rows[0].push(3)",
        "let rows = [[1]] parallel.map([1],1,100,(i) => { rows[0].push(i) ok(i) })",
        "let mut rows = [[1]] spawn { rows[0].push(2) ok(1) }",
        "let h = Holder(items:[1]) h.items.push(2)",
        "let a = [1] let mut b = a b.push(2)",
        "let maps: List<Map<Int>> = [] maps[0].set(\"a\",2)",
        "let maps: List<Map<Int>> = [] maps[0].remove(\"a\")",
    ] {
        w.rejects(
            &format!("model Holder {{ items: List<Int> }} test \"bad\" {{ {body} }}"),
            "E0112",
        );
    }
    w.source("test \"owned\" { let mut rows = [[1]] rows[0].push(2) assert rows[0] == [1,2] }");
    w.run(&["test", "--strict"]);
}

#[test]
fn panics_remain_test_failures_even_when_a_sibling_wins_or_a_child_is_not_joined() {
    let w = Workspace::new();
    w.source(r#"
fn empty() -> Option<Int> { none }
test "assertion fails" { let _ = parallel.settle([1],1,500,(n) => { assert n == 99 ok(n) }) }
test "unwrap fails" { let _ = parallel.any([() => ok(empty().unwrap()),ok(7)],500) }
test "child fails" { spawn { assert false ok(2) } time.wait(1) }
test "joined child fails" { let t = spawn { assert false ok(1) } let _ = t.join() }
test "explicit err remains recoverable" { assert parallel.any([err("expected"),ok(42)],500) == ok(42) }
"#);
    w.run(&["check", "--strict"]);
    let report = Command::new(env!("CARGO_BIN_EXE_orkalio"))
        .args(["test", "--strict", "--json"])
        .current_dir(&w.0)
        .output()
        .unwrap();
    assert!(!report.status.success());
    let text = String::from_utf8(report.stdout).unwrap();
    let json = aether::json_parse::parse_json(&text).unwrap();
    assert_eq!(json.get("failed").unwrap().as_i64(), Some(4), "{text}");
    assert!(
        text.contains("Assertion failed") && text.contains("unwrap failed"),
        "{text}"
    );
}
