import SwiftUI

@main struct ChoiceTests {
  @MainActor private final class Model {
    var enabled = false
    var edits: [Bool] = []
    var selection = ""
  }

  @MainActor static func main() async {
    let model = Model()
    let writable = Binding(get: { model.enabled }, set: { model.enabled = $0 })
    let control = ozChoice(writable) { next in
      precondition(model.enabled == next)
      model.edits.append(next)
    }
    control.wrappedValue = true
    precondition(model.enabled)
    control.wrappedValue = true
    let controlled = ozChoice(Binding.constant("All")) { model.selection = $0 }
    controlled.wrappedValue = "Recent"
    precondition(controlled.wrappedValue == "All")
    for _ in 0..<100 {
      if model.selection != "" && !model.edits.isEmpty { break }
      await Task.yield()
    }
    precondition(model.edits == [true] && model.selection == "Recent")
    model.enabled = false
    precondition(!control.wrappedValue)
    ozChoice(writable, nil).wrappedValue = true
    await Task.yield()
    precondition(model.enabled && model.edits == [true])
  }
}
