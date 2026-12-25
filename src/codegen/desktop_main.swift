import AppKit

let app = NSApplication.shared
let desktop = Desktop()
#if SMOKE_MENUBAR
app.setActivationPolicy(.accessory)
#else
app.setActivationPolicy(.regular)
#endif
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
