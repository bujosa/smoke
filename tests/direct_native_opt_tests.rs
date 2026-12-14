use aether::analyze;
use aether::codegen::direct_native::{build_bin, emit_executable, NativeArch};
use std::process::Command;

#[test]
fn direct_native_optimized_arm64_and_x86_all_edge_cases() {
    let src = r#"
fn fib(n: Int) -> Int {
  if n <= 1 {
    return n
  }
  return fib(n - 1) + fib(n - 2)
}

fn is_prime(n: Int) -> Bool {
  if n < 2 { return false }
  if n == 2 { return true }
  if n % 2 == 0 { return false }
  let mut d = 3
  while d * d <= n {
    if n % d == 0 { return false }
    d = d + 2
  }
  return true
}

fn count_primes(limit: Int) -> Int {
  let mut count = 0
  let mut n = 2
  while n <= limit {
    if is_prime(n) {
      count = count + 1
    }
    n = n + 1
  }
  return count
}

fn neg_mod_check(x: Int) -> Int {
  let mut score = 0
  if x % 2 == 0 {
    score = score + 10
  }
  if x % 4 == 0 {
    score = score + 20
  }
  if x % 8 != 0 {
    score = score + 1
  }
  return score
}

fn many_locals(a: Int, b: Int) -> Int {
  let v1 = a + 1
  let v2 = b + 2
  let v3 = v1 + v2
  let v4 = v3 * 2
  let v5 = v4 - a
  let v6 = v5 + b
  let v7 = v6 + 3
  let v8 = v7 + 4
  let v9 = v8 + 5
  let v10 = v9 + 6
  let v11 = v10 + 7
  let v12 = v11 + 8
  return v12 + fib(5)
}

fn branch_early_return(x: Int) -> Int {
  if x > 10 {
    return x * 3
  } else {
    let y = x + 1
    return y * 2
  }
}

fn nested_calls(n: Int) -> Int {
  return (fib(n) + fib(n - 1)) + (fib(n - 2) + fib(n - 3))
}

fn float_mix(a: Int, b: Float) -> Float {
  let c = a + b
  if c > 5.0 {
    return math.sqrt(c * c)
  }
  return c
}

fn main() {
  print(fib(20))
  print(count_primes(1000))
  print(neg_mod_check(-4))
  print(neg_mod_check(-3))
  print(neg_mod_check(-8))
  print(many_locals(2, 3))
  print(branch_early_return(12))
  print(branch_early_return(4))
  print(nested_calls(8))
  print(float_mix(4, 2.5))
}
"#;
    let res = analyze("direct_opt.oki", src);
    assert!(!res.has_errors(), "Diagnostics: {:#?}", res.diagnostics);

    // Cross-compile to all 4 direct native targets (zero external toolchain!)
    for arch in [
        NativeArch::MacOsArm64,
        NativeArch::LinuxArm64,
        NativeArch::LinuxX86_64,
        NativeArch::WindowsX86_64,
    ] {
        let bytes = emit_executable(&res.program, arch)
            .unwrap_or_else(|e| panic!("emit_executable failed for {:?}: {}", arch, e));
        assert!(
            bytes.len() >= 512,
            "binary for {:?} unexpectedly small: {} bytes",
            arch,
            bytes.len()
        );
    }

    // Execute natively on the host machine and verify exact outputs!
    let out_dir = std::env::temp_dir().join(format!("ork_dn_opt_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&out_dir);
    let bin = build_bin(&res.program, &out_dir).expect("build_bin failed");
    let run = Command::new(&bin).output().expect("failed to execute bin");
    let _ = std::fs::remove_dir_all(&out_dir);

    assert!(
        run.status.success(),
        "binary exited with {:?}: stderr={}",
        run.status,
        String::from_utf8_lossy(&run.stderr)
    );
    let stdout = String::from_utf8_lossy(&run.stdout);
    let lines: Vec<&str> = stdout.lines().collect();
    // fib(20) = 6765
    // count_primes(1000) = 168
    // neg_mod_check(-4): %2==0 (+10), %4==0 (+20), %8!=0 (+1) => 31
    // neg_mod_check(-3): %8!=0 (+1) => 1
    // neg_mod_check(-8): %2==0 (+10), %4==0 (+20) => 30
    // many_locals(2, 3): v1=3, v2=5, v3=8, v4=16, v5=14, v6=17, v7..v12=17+3+4+5+6+7+8=50, +fib(5)=5 => 55
    // branch_early_return(12) = 36, branch_early_return(4) = 10
    // nested_calls(8): fib(8)=21, fib(7)=13, fib(6)=8, fib(5)=5 => 47
    // int(float_mix(4, 2.5)) = int(6.5) = 6
    assert_eq!(
        lines,
        vec!["6765", "168", "31", "1", "30", "55", "36", "10", "47", "6.5"],
        "unexpected direct native output:\n{}",
        stdout
    );
}
