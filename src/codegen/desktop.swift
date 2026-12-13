import AppKit
import WebKit

// Keep the local app isolated. It needs no server, network or native script bridge.
final class Desktop: NSObject, NSApplicationDelegate, WKNavigationDelegate {
    let window = NSWindow(contentRect: NSRect(x: 0, y: 0, width: 860, height: 780),
                          styleMask: [.titled, .closable, .miniaturizable, .resizable],
                          backing: .buffered, defer: false)
    let page = WKWebView()
    let name = ProcessInfo.processInfo.processName

    func applicationDidFinishLaunching(_ notification: Notification) {
        do {
            let folder = Bundle.main.resourceURL!
            var html = try String(contentsOf: folder.appendingPathComponent("index.html"), encoding: .utf8)
            let js = try Data(contentsOf: folder.appendingPathComponent("app.js")).base64EncodedString()
            let css = try Data(contentsOf: folder.appendingPathComponent("styles.css")).base64EncodedString()
            html = html.replacingOccurrences(of: "src=\"./app.js\"", with: "src=\"data:text/javascript;base64,\(js)\"")
                .replacingOccurrences(of: "href=\"./styles.css\"", with: "href=\"data:text/css;base64,\(css)\"")
            page.navigationDelegate = self
            page.loadHTMLString(html, baseURL: nil)
            window.title = name
            window.minSize = NSSize(width: 340, height: 440)
            window.contentView = page
            window.isReleasedWhenClosed = false
            window.center()
            window.makeKeyAndOrderFront(nil)
            NSApp.activate(ignoringOtherApps: true)
        } catch {
            NSAlert(error: error).runModal()
            NSApp.terminate(nil)
        }
    }

    func webView(_ webView: WKWebView, didFinish navigation: WKNavigation!) {
        if let title = webView.title, !title.isEmpty { window.title = title }
    }

    func webView(_ webView: WKWebView, decidePolicyFor action: WKNavigationAction,
                 decisionHandler: @escaping (WKNavigationActionPolicy) -> Void) {
        decisionHandler(action.request.url?.scheme == "about" ? .allow : .cancel)
    }

    func applicationShouldTerminateAfterLastWindowClosed(_ sender: NSApplication) -> Bool { true }
}

let app = NSApplication.shared
let desktop = Desktop()
app.setActivationPolicy(.regular)
app.delegate = desktop
let menu = NSMenu()
let applicationMenu = NSMenu()
applicationMenu.addItem(withTitle: "Quit " + desktop.name, action: #selector(NSApplication.terminate(_:)), keyEquivalent: "q")
let appItem = NSMenuItem()
menu.addItem(appItem)
appItem.submenu = applicationMenu
let edit = NSMenu(title: "Edit")
for (label, action, key) in [("Undo", "undo:", "z"), ("Cut", "cut:", "x"), ("Copy", "copy:", "c"),
                              ("Paste", "paste:", "v"), ("Select All", "selectAll:", "a")] {
    edit.addItem(withTitle: label, action: Selector(action), keyEquivalent: key)
}
let editItem = NSMenuItem()
menu.addItem(editItem)
editItem.submenu = edit
app.mainMenu = menu
app.run()
