import SwiftUI

// Native layout tokens are opt-in. No stylesheet parser or web resources.
private struct Style {
  let tokens: Set<String>
  init(_ source: String) { tokens = Set(source.split(separator: " ").map(String.init)) }
  subscript(_ token: String) -> Bool { tokens.contains(token) }
  var symbol: String? {
    tokens.first(where: { $0.hasPrefix("symbol:") }).map { String($0.dropFirst(7)) }
  }
  @MainActor var tint: Color {
    if self["danger"] || self["error"] { return .red }
    if self["blue"] { return .blue }
    if self["purple"] { return .purple }
    if self["orange"] { return .orange }
    return OzUI.accent
  }
}

@MainActor func OzEach<T, Content: View>(
  _ values: [T], key: ((T) -> String)? = nil,
  @ViewBuilder content: @escaping (T) -> Content
) -> some View {
  let rows = values.enumerated().map {
    (id: key?($0.element) ?? String($0.offset), value: $0.element)
  }
  return ForEach(rows, id: \.id) { row in content(row.value) }
}

// Dragging a row only reveals an action label. Invoking the action still
// requires a click. Vertical scrolling remains with the enclosing scroll view.
private struct RevealKey: EnvironmentKey { static let defaultValue = false }
extension EnvironmentValues {
  fileprivate var revealed: Bool {
    get { self[RevealKey.self] }
    set { self[RevealKey.self] = newValue }
  }
}

private struct RevealActions: ViewModifier {
  @Environment(\.accessibilityReduceMotion) private var reduceMotion
  @State private var open = false
  @State private var monitor: Any?
  @State private var distance: CGFloat = 0

  private func stop() {
    if let monitor { NSEvent.removeMonitor(monitor) }
    monitor = nil
    distance = 0
  }
  private func move(_ delta: CGFloat) {
    if abs(delta) >= 22 { open = delta < 0 }
  }
  func body(content: Content) -> some View {
    content.environment(\.revealed, open)
      .animation(reduceMotion ? nil : .easeOut(duration: 0.15), value: open)
      .highPriorityGesture(
        DragGesture(minimumDistance: 12).onEnded { drag in
          if abs(drag.translation.width) > abs(drag.translation.height) {
            move(drag.translation.width)
          }
        }
      )
      .onHover { inside in
        stop()
        guard inside else { return }
        monitor = NSEvent.addLocalMonitorForEvents(matching: .scrollWheel) { event in
          if event.phase == .began { distance = 0 }
          guard event.window?.isKeyWindow == true, event.momentumPhase.isEmpty,
            abs(event.scrollingDeltaX) > abs(event.scrollingDeltaY)
          else { return event }
          distance += event.scrollingDeltaX
          move(distance)
          return nil
        }
      }
      .onDisappear { stop() }
  }
}

private struct ActionSymbol: View {
  @Environment(\.revealed) private var revealed
  let label: String
  let symbol: String
  var body: some View {
    if revealed {
      Text(verbatim: label).padding(.horizontal, 6)
    } else {
      Image(systemName: symbol).frame(width: 16)
    }
  }
}

@MainActor @ViewBuilder func OzStack<Content: View>(
  _ kind: String, _ classes: String,
  _ gap: Int, _ align: String, @ViewBuilder content: @escaping () -> Content
) -> some View {
  let s = Style(classes)
  let spacing = CGFloat(gap)
  let alignment: HorizontalAlignment = align == "center" ? .center : .leading
  Group {
    if kind == "Row" {
      if s["swipe"] {
        HStack(spacing: spacing, content: content).modifier(RevealActions())
      } else {
        HStack(spacing: spacing, content: content)
      }
    } else if s["scroll"] {
      ScrollViewReader { reader in
        ScrollView {
          LazyVStack(alignment: alignment, spacing: spacing, content: content)
            .frame(maxWidth: .infinity)
            .padding(2)
        }
        .onReceive(NotificationCenter.default.publisher(for: OzUI.focusEvent)) { note in
          if let id = note.object as? String { reader.scrollTo(id) }
        }
      }
    } else {
      VStack(alignment: alignment, spacing: spacing, content: content)
    }
  }
  .padding(s["card"] ? 12 : s["inset"] ? 6 : 0)
  .frame(
    maxWidth: s["stretch"] || kind == "Page" ? .infinity : nil,
    maxHeight: s["fill"] ? .infinity : nil, alignment: align == "center" ? .center : .topLeading
  )
  .background(
    s["chosen"] ? OzUI.accent.opacity(0.14) : s["card"] ? Color.primary.opacity(0.055) : .clear,
    in: RoundedRectangle(cornerRadius: 11)
  )
  .overlay(alignment: .bottom) { if s["divider"] { Divider() } }
}

@MainActor @ViewBuilder func OzLabel(_ text: String, _ tag: String, _ classes: String) -> some View
{
  let s = Style(classes)
  if let symbol = s.symbol {
    Image(systemName: symbol)
      .font(.system(size: s["tile"] ? 17 : 14, weight: .medium))
      .foregroundStyle(s.tint)
      .frame(width: s["tile"] ? 36 : 20, height: s["tile"] ? 36 : 20)
      .background(s.tint.opacity(s["tile"] ? 0.12 : 0), in: RoundedRectangle(cornerRadius: 9))
      .accessibilityLabel(text)
  } else if !text.isEmpty {
    let secondary = s["caption"] || s["helper"] || s["muted"]
    Text(verbatim: text)
      .font(
        tag == "Heading"
          ? .title2.bold()
          : tag == "Subheading" || s["headline"] ? .headline : secondary ? .callout : .body
      )
      .foregroundStyle(s["error"] || s["accent"] ? s.tint : secondary ? Color.secondary : .primary)
      .lineLimit(s["headline"] || s["caption"] || s["single"] ? 1 : nil)
      .frame(maxWidth: s["stretch"] || tag == "Heading" ? .infinity : nil, alignment: .leading)
      .textSelection(.enabled)
  }
}

private struct NativeButton: ButtonStyle {
  let style: Style
  let active: Bool
  @Environment(\.isEnabled) private var enabled
  @State private var hover = false
  func makeBody(configuration: Configuration) -> some View {
    let primary = style["primary"]
    let tint = style.tint
    let ink =
      primary ? Color.black : active || style["danger"] || style["link"] ? tint : Color.primary
    configuration.label
      .font(.system(size: 13, weight: primary || active ? .semibold : .medium))
      .lineLimit(1)
      .foregroundStyle(ink)
      .padding(.horizontal, style.symbol == nil ? 10 : 6)
      .frame(maxWidth: style["stretch"] || style["tab"] ? .infinity : nil, minHeight: 29)
      .contentShape(Rectangle())
      .background(
        primary
          ? tint
          : active
            ? tint.opacity(0.18)
            : Color.primary.opacity(hover ? 0.12 : style["secondary"] ? 0.065 : 0),
        in: RoundedRectangle(cornerRadius: 8)
      )
      .opacity(!enabled ? 0.38 : configuration.isPressed ? 0.66 : 1)
      .onHover { hover = $0 }
  }
}

@MainActor func OzButton(
  _ title: String, _ classes: String, _ active: Bool, _ id: String,
  _ label: String, _ action: @escaping @MainActor () async -> Void
) -> some View {
  let s = Style(classes)
  return Button {
    Task { await action() }
  } label: {
    if s["summary"] {
      let lines = title.split(separator: "\n", maxSplits: 1, omittingEmptySubsequences: false)
      VStack(alignment: .leading, spacing: 4) {
        Text(verbatim: String(lines[0])).font(.headline).lineLimit(1)
        if lines.count == 2 {
          Text(verbatim: String(lines[1])).font(.callout).foregroundStyle(.secondary).lineLimit(1)
        }
      }
      .frame(maxWidth: .infinity, alignment: .leading)
      .padding(.vertical, 4)
    } else if s["reveal"], let symbol = s.symbol {
      ActionSymbol(label: title, symbol: symbol)
    } else if let symbol = s.symbol {
      Image(systemName: symbol).frame(width: 16)
    } else {
      Text(verbatim: title)
    }
  }
  .buttonStyle(NativeButton(style: s, active: active))
  .help(label.isEmpty ? title : label)
  .accessibilityLabel(label.isEmpty ? title : label)
  .accessibilityIdentifier(id)
  .modifier(NativeCommand(id: id, action: action))
}

private struct NativeCommand: ViewModifier {
  @Environment(\.isEnabled) private var enabled
  let id: String
  let action: @MainActor () async -> Void
  @FocusState private var focused: Bool

  func body(content: Content) -> some View {
    if id.isEmpty {
      content
    } else {
      content.id(id).focused($focused)
        .onReceive(NotificationCenter.default.publisher(for: OzUI.focusEvent)) { note in
          if note.object as? String == id { focused = true }
        }
        .onReceive(NotificationCenter.default.publisher(for: OzUI.commandEvent)) { note in
          if enabled && note.object as? String == id { Task { await action() } }
        }
    }
  }
}

@MainActor func OzInput(
  _ value: Binding<String>, _ multi: Bool, _ id: String, _ label: String,
  _ hint: String, _ classes: String, _ submit: @escaping @MainActor () async -> Void
) -> some View {
  OzField(
    value: value, multi: multi, id: id, label: label, hint: hint, classes: classes, submit: submit)
}

private struct OzField: View {
  @Binding var value: String
  let multi: Bool
  let id, label, hint, classes: String
  let submit: @MainActor () async -> Void
  @FocusState private var focused: Bool
  var body: some View {
    Group {
      if multi && Style(classes)["source"] {
        OzSourceEditor(text: $value, highlight: Style(classes)["onza"], label: label, id: id)
          .frame(minHeight: 170)
          .overlay(alignment: .topLeading) {
            if value.isEmpty {
              Text(hint).foregroundStyle(.secondary).padding(.leading, 45).padding(.top, 4)
                .allowsHitTesting(false)
            }
          }
      } else if multi {
        TextEditor(text: $value)
          .font(.body)
          .scrollContentBackground(.hidden)
          .frame(minHeight: 120)
          .overlay(alignment: .topLeading) {
            if value.isEmpty {
              Text(hint).foregroundStyle(.secondary).padding(.leading, 6).allowsHitTesting(false)
            }
          }
      } else {
        TextField(hint, text: $value)
          .textFieldStyle(.plain)
          .onSubmit { Task { await submit() } }
      }
    }
    .focused($focused)
    .padding(10)
    .background(.primary.opacity(0.05), in: RoundedRectangle(cornerRadius: 9))
    .overlay(
      RoundedRectangle(cornerRadius: 9).stroke(
        focused ? OzUI.accent.opacity(0.7) : Color.primary.opacity(0.13))
    )
    .accessibilityIdentifier(id)
    .accessibilityLabel(label)
    .onAppear { OzUI.mount(id) }
    .onDisappear { OzUI.unmount(id) }
    .onReceive(NotificationCenter.default.publisher(for: OzUI.focusEvent)) { note in
      if note.object as? String == id { focused = true }
    }
  }
}

@MainActor func OzSelect(_ value: Binding<String>, _ options: [String], _ label: String)
  -> some View
{
  Picker(label, selection: value) {
    ForEach(options, id: \.self) { Text($0).tag($0) }
  }.labelsHidden()
}

@MainActor func OzCode(_ code: String, _ classes: String) -> some View {
  Text(verbatim: code).font(.system(.body, design: .monospaced))
    .textSelection(.enabled).frame(maxWidth: .infinity, alignment: .leading)
    .padding(12).background(.black.opacity(0.2), in: RoundedRectangle(cornerRadius: 9))
}

@MainActor func OzPicture(_ source: String, _ alt: String, _ classes: String) -> some View {
  NativeImage(source: source, alt: alt, small: Style(classes)["tile"])
}

private struct NativeImage: View {
  let source, alt: String
  let small: Bool
  @State private var image: NSImage?
  var body: some View {
    Group {
      if let image {
        Image(nsImage: image).resizable().scaledToFit()
      } else {
        Image(systemName: "photo").foregroundStyle(.secondary)
      }
    }
    .frame(width: small ? 36 : nil, height: small ? 36 : 200)
    .clipShape(RoundedRectangle(cornerRadius: 8))
    .accessibilityLabel(alt)
    .task(id: source) {
      image = nil
      let loaded = await OzUI.image(source)
      if !Task.isCancelled { image = loaded }
    }
  }
}
