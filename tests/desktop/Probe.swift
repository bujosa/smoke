import AppKit
import WebKit

// Exercise the generated WebKit host offscreen. Never read the system clipboard.
@main @MainActor
final class Probe: NSObject, WKScriptMessageHandler {
    let board = NSPasteboard.withUniqueName()
    let desktop = Desktop()
    var page: WKWebView!

    func start() {
        let handler = ClipboardHandler(board: board)
        board.clearContents()
        precondition(board.setString("hidden", forType: .string))
        precondition(board.setData(Data(), forType: .init("org.nspasteboard.ConcealedType")))
        handler.handle("read_text", body: NSNull()) { value, error in
            precondition(value == nil && error != nil)
        }
        handler.handle("write_text", body: String(repeating: "X", count: 262145)) { value, error in
            precondition(value == nil && error != nil)
        }
        precondition(board.string(forType: .string) == "hidden")
        handler.handle("next_text", body: NSNull()) { value, error in
            precondition(value as? String == "first" && error == nil)
            self.load(handler)
        }
        handler.handle("next_text", body: NSNull()) { value, error in
            precondition(value == nil && error != nil)
        }
        handler.handle("write_text", body: "own write") { value, error in
            precondition(value as? Bool == true && error == nil)
        }
        DispatchQueue.main.asyncAfter(deadline: .now() + 0.5) {
            self.board.clearContents()
            precondition(self.board.setString("first", forType: .string))
        }
        DispatchQueue.main.asyncAfter(deadline: .now() + 15) {
            self.board.releaseGlobally()
            fatalError("The desktop probe never received its reply.")
        }
    }

    func load(_ handler: ClipboardHandler) {
        let config = WKWebViewConfiguration()
        config.websiteDataStore = .nonPersistent()
        config.setURLSchemeHandler(desktop, forURLScheme: "onza")
        handler.install(in: config.userContentController)
        config.userContentController.add(self, name: "report")
        page = WKWebView(frame: NSRect(x: 0, y: 0, width: 400, height: 500), configuration: config)
        page.navigationDelegate = desktop
        page.load(URLRequest(url: Desktop.home))
    }

    func userContentController(_ controller: WKUserContentController, didReceive message: WKScriptMessage) {
        board.releaseGlobally()
        precondition(message.body as? [String] == ["first/true/second/stored", "stored"])
        exit(0)
    }

    static func main() {
        let app = NSApplication.shared
        app.setActivationPolicy(.prohibited)
        let probe = Probe()
        DispatchQueue.main.async { probe.start() }
        withExtendedLifetime(probe) { app.run() }
    }
}
