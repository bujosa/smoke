// Run pure Smoke tests without launching the application or mounting any views.
// Reports go to a separate file so print() cannot corrupt the CLI's JSON.
private struct OzAssertion: Error, CustomStringConvertible {
  let description: String
}

private func ozCheck(_ condition: Bool, _ message: @autoclosure () -> String) throws {
  if !condition { throw OzAssertion(description: message()) }
}

@MainActor private final class OzTestSuite {
  private struct Entry: Encodable {
    let name: String
    let ok: Bool
    let error: String?
    let duration_ms: Int
  }
  private struct Report: Encodable {
    let ok: Bool
    let total, passed, failed: Int
    let results: [Entry]
  }
  private var results: [Entry] = []

  func run(_ name: String, _ test: @MainActor () async throws -> Void) async {
    let start = ContinuousClock.now
    var failure: String?
    do { try await test() } catch { failure = String(describing: error) }
    let elapsed = start.duration(to: .now).components
    let ms = Int(elapsed.seconds * 1000 + elapsed.attoseconds / 1_000_000_000_000_000)
    results.append(Entry(name: name, ok: failure == nil, error: failure, duration_ms: ms))
    if let failure {
      print("FAIL \(name)\n  \(failure)")
    } else {
      print("PASS \(name)")
    }
  }

  func finish() {
    let failed = results.filter { !$0.ok }.count
    if CommandLine.arguments.dropFirst().first == "--report" {
      let report = Report(
        ok: failed == 0, total: results.count, passed: results.count - failed,
        failed: failed, results: results)
      do {
        try JSONEncoder().encode(report).write(
          to: URL(fileURLWithPath: "report.json"),
          options: .withoutOverwriting)
      } catch {
        print("Could not write the test report. \(error)")
        exit(1)
      }
    }
    if failed > 0 { exit(1) }
  }
}
