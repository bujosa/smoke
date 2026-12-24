import AppKit
import SwiftUI

#if SMOKE_TEST
  @main struct OzTests {
    @MainActor static func main() async { await ozRunTests() }
  }
#else
  @main struct OzApplication: App {
    var body: some Scene {
      #if SMOKE_MENUBAR
        MenuBarExtra(
          String(describing: OzRoot.self).dropFirst(3).description, systemImage: "square.stack"
        ) {
          VStack {
            OzRoot()
            Divider()
            Button("Quit") { NSApp.terminate(nil) }.keyboardShortcut("q")
          }
          .frame(width: 420)
          .padding()
        }
        .menuBarExtraStyle(.window)
      #else
        WindowGroup { OzRoot().frame(minWidth: 400, minHeight: 320).padding() }
      #endif
    }
  }
#endif
