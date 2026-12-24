import AppKit
import WebKit

@MainActor
final class Desktop: NSObject, NSApplicationDelegate, WKNavigationDelegate, WKURLSchemeHandler {
    let name = ProcessInfo.processInfo.processName
    static let home = URL(string: "onza://local/index.html")!
    private static let resources = [
        "/index.html": "text/html",
        "/styles.css": "text/css",
        "/app.js": "text/javascript",
        // __MODULES__
    ]
    #if SMOKE_MENUBAR
    private let item = NSStatusBar.system.statusItem(withLength: NSStatusItem.variableLength)
    private let panel = NSPopover()
    #else
    private let window = NSWindow(contentRect: NSRect(x: 0, y: 0, width: 860, height: 780),
                                  styleMask: [.titled, .closable, .miniaturizable, .resizable],
                                  backing: .buffered, defer: false)
    #endif
    private lazy var page: WKWebView = {
        let config = WKWebViewConfiguration()
        config.setURLSchemeHandler(self, forURLScheme: "onza")
        #if SMOKE_CLIPBOARD_READ || SMOKE_CLIPBOARD_WRITE
        ClipboardHandler(board: .general).install(in: config.userContentController)
        #endif
        let view = WKWebView(frame: .zero, configuration: config)
        view.navigationDelegate = self
        view.load(URLRequest(url: Self.home))
        return view
    }()

    func applicationDidFinishLaunching(_ notification: Notification) {
        #if SMOKE_MENUBAR
        item.button?.title = name
        item.button?.target = self
        item.button?.action = #selector(togglePanel)
        item.button?.sendAction(on: [.leftMouseUp, .rightMouseUp])
        panel.behavior = .transient
        #else
        window.title = name
        window.minSize = NSSize(width: 340, height: 440)
        window.contentView = page
        window.isReleasedWhenClosed = false
        window.center()
        window.makeKeyAndOrderFront(nil)
        NSApp.activate(ignoringOtherApps: true)
        #endif
    }

    #if SMOKE_MENUBAR
    @objc private func togglePanel() {
        guard let button = item.button else { return }
        if NSApp.currentEvent?.type == .rightMouseUp {
            let menu = NSMenu()
            menu.addItem(withTitle: "Quit " + name, action: #selector(NSApplication.terminate(_:)), keyEquivalent: "q")
            menu.popUp(positioning: nil, at: NSPoint(x: 0, y: button.bounds.minY), in: button)
        } else if panel.isShown {
            panel.performClose(nil)
        } else {
            if panel.contentViewController == nil {
                let controller = NSViewController()
                controller.view = page
                panel.contentViewController = controller
                panel.contentSize = NSSize(width: 400, height: 500)
            }
            panel.show(relativeTo: button.bounds, of: button, preferredEdge: .minY)
            panel.contentViewController?.view.window?.makeKey()
        }
    }
    #else
    func applicationShouldTerminateAfterLastWindowClosed(_ sender: NSApplication) -> Bool { true }

    func webView(_ webView: WKWebView, didFinish navigation: WKNavigation!) {
        if let title = webView.title, !title.isEmpty { window.title = title }
    }
    #endif

    func webView(_ webView: WKWebView, decidePolicyFor action: WKNavigationAction,
                 decisionHandler: @escaping @MainActor @Sendable (WKNavigationActionPolicy) -> Void) {
        decisionHandler(action.request.url == Self.home ? .allow : .cancel)
    }

    // Resolve only bundled files listed by the compiler. There is no file server.
    func webView(_ webView: WKWebView, start task: WKURLSchemeTask) {
        guard let url = task.request.url, url.host == Self.home.host,
              let mime = Self.resources[url.path], let root = Bundle.main.resourceURL else {
            task.didFailWithError(URLError(.resourceUnavailable))
            return
        }
        do {
            let bytes = try Data(contentsOf: root.appendingPathComponent(url.path))
            task.didReceive(URLResponse(url: url, mimeType: mime, expectedContentLength: bytes.count,
                                        textEncodingName: "utf-8"))
            task.didReceive(bytes)
            task.didFinish()
        } catch {
            task.didFailWithError(error)
        }
    }
    func webView(_ webView: WKWebView, stop task: WKURLSchemeTask) {}
}
