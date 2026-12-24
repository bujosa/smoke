import SwiftUI

// swift-format-ignore: AlwaysUseLowerCamelCase
@MainActor func OzInput(
  _ value: Binding<String>, _ multi: Bool, _ id: String, _ label: String,
  _ hint: String, _ classes: String, _ submit: @escaping @MainActor () async -> Void,
  _ kind: String = "text"
) -> some View {
  OzField(
    value: value, multi: multi, id: id, label: label, hint: hint, classes: classes, submit: submit,
    kind: kind)
}

private struct OzField: View {
  @Binding var value: String
  let multi: Bool
  let id, label, hint, classes: String
  let submit: @MainActor () async -> Void
  let kind: String
  @FocusState private var focused: Bool
  @ViewBuilder var body: some View {
    let style = Style(classes)
    if !multi
      && (kind == "search" || kind == "password" || style["field"] || style["title-input"]
        || style["embedded"])
    {
      FormEntry(
        text: $value, id: id, label: label, hint: hint, kind: kind, style: style, submit: submit)
    } else {
      standardField
    }
  }

  private var standardField: some View {
    Group {
      if multi && Style(classes)["source"] {
        OzSourceEditor(text: $value, highlight: Style(classes)["smoke"], label: label, id: id)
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

// An app can adapt the controls to its own theme without replacing the
// generated fields or reimplementing focus, submission and accessibility.
struct OzFormStyle: Sendable {
  var compact = false
  var detail: Color = .secondary
  var findHint: String? = nil
}

private struct FormStyleKey: EnvironmentKey {
  static let defaultValue = OzFormStyle()
}

extension EnvironmentValues {
  var ozFormStyle: OzFormStyle {
    get { self[FormStyleKey.self] }
    set { self[FormStyleKey.self] = newValue }
  }
}

private struct FieldFocus: PreferenceKey {
  static let defaultValue = false
  static func reduce(value: inout Bool, nextValue: () -> Bool) {
    value = value || nextValue()
  }
}

struct OzFieldBorder: ViewModifier {
  @State private var focused = false
  @Environment(\.accessibilityReduceMotion) private var reduceMotion
  func body(content: Content) -> some View {
    let outline = RoundedRectangle(cornerRadius: 9)
    content.onPreferenceChange(FieldFocus.self) { focused = $0 }
      .background(.primary.opacity(0.052), in: outline)
      .overlay(
        outline.strokeBorder(
          focused ? OzUI.accent : .primary.opacity(0.19), lineWidth: focused ? 1.5 : 1
        ).allowsHitTesting(false)
      )
      .animation(reduceMotion ? nil : .easeOut(duration: 0.13), value: focused)
  }
}

private struct FormEntry: View {
  @Environment(\.ozFormStyle) private var form
  @FocusState private var focused: Bool
  @Binding var text: String
  let id, label, hint, kind: String
  let style: Style
  let submit: @MainActor () async -> Void

  private var title: Bool { style["title-input"] }
  private var field: some View {
    let prompt = Text(verbatim: hint).foregroundStyle(form.detail.opacity(0.83))
    return Group {
      if kind == "password" {
        SecureField("", text: $text, prompt: prompt)
      } else {
        TextField("", text: $text, prompt: prompt)
      }
    }
    .textFieldStyle(.plain)
    .font(.system(size: title ? (form.compact ? 16 : 18) : 14, weight: title ? .medium : .regular))
    .focused($focused)
    .preference(key: FieldFocus.self, value: focused)
    .accessibilityIdentifier(id).accessibilityLabel(label)
    .onSubmit { Task { await submit() } }
    .onAppear { OzUI.mount(id) }
    .onDisappear { OzUI.unmount(id) }
    .onReceive(NotificationCenter.default.publisher(for: OzUI.focusEvent)) { note in
      if !id.isEmpty && note.object as? String == id { focused = true }
    }
  }

  @ViewBuilder var body: some View {
    if style["embedded"] {
      field
    } else {
      HStack(spacing: 8) {
        if kind == "search" {
          Image(systemName: "magnifyingglass").foregroundStyle(form.detail)
            .accessibilityHidden(true)
        }
        field
        if kind == "search", style["find"], text.isEmpty, let hint = form.findHint {
          Text(verbatim: hint).font(.caption.weight(.medium)).foregroundStyle(form.detail)
            .padding(.horizontal, 5).padding(.vertical, 3)
            .background(.primary.opacity(0.07), in: RoundedRectangle(cornerRadius: 5))
            .accessibilityHidden(true)
        }
      }
      .padding(.horizontal, title ? 15 : 11)
      .frame(height: title ? (form.compact ? 43 : 51) : 38)
      .modifier(OzFieldBorder())
      .contentShape(Rectangle()).onTapGesture { focused = true }
    }
  }
}

// Observe edits at the binding boundary. A parent rendering a new value
// must never fire an action. Commit writable state before invoking the action.
@MainActor func ozChoice<Value: Equatable & Sendable>(
  _ value: Binding<Value>, _ changed: (@MainActor (Value) async -> Void)?
) -> Binding<Value> {
  guard let changed else { return value }
  return Binding(
    get: { value.wrappedValue },
    set: { next in
      guard next != value.wrappedValue else { return }
      value.wrappedValue = next
      Task { @MainActor in await changed(next) }
    })
}

private struct ChoiceFocus: ViewModifier {
  @FocusState private var focused: Bool
  let id: String
  func body(content: Content) -> some View {
    if id.isEmpty {
      content
    } else {
      content.id(id).accessibilityIdentifier(id).focused($focused)
        .onAppear { OzUI.mount(id) }
        .onDisappear { OzUI.unmount(id) }
        .onReceive(NotificationCenter.default.publisher(for: OzUI.focusEvent)) { note in
          if note.object as? String == id { focused = true }
        }
    }
  }
}

// swift-format-ignore: AlwaysUseLowerCamelCase
@MainActor @ViewBuilder func OzCheckbox(
  _ checked: Binding<Bool>, _ label: String, _ classes: String, _ id: String,
  _ changed: (@MainActor (Bool) async -> Void)?
) -> some View {
  let style = Style(classes)
  let toggle = Toggle(isOn: ozChoice(checked, changed)) { Text(verbatim: label) }
    .accessibilityLabel(label).modifier(ChoiceFocus(id: id))
  if style["switch"] {
    if style["label-hidden"] {
      toggle.toggleStyle(.switch).labelsHidden()
    } else {
      toggle.toggleStyle(.switch)
    }
  } else {
    toggle.toggleStyle(.checkbox)
  }
}

// swift-format-ignore: AlwaysUseLowerCamelCase
@MainActor @ViewBuilder func OzSelect(
  _ value: Binding<String>, _ options: [String], _ label: String,
  _ classes: String = "", _ id: String = "",
  _ changed: (@MainActor (String) async -> Void)? = nil,
  _ cancel: (@MainActor () async -> Void)? = nil
) -> some View {
  let picker = Picker(label, selection: ozChoice(value, changed)) {
    ForEach(options, id: \.self) { Text(verbatim: $0).tag($0) }
  }.labelsHidden()
  let control = Group {
    if Style(classes)["embedded"] {
      Menu {
        picker.pickerStyle(.inline)
      } label: {
        HStack {
          Text(verbatim: value.wrappedValue).font(.system(size: 14)).lineLimit(1)
          Spacer(minLength: 0)
          Image(systemName: "chevron.down").font(.system(size: 13, weight: .medium))
            .accessibilityHidden(true)
        }.frame(maxWidth: .infinity, minHeight: 36).contentShape(Rectangle())
      }
      .menuStyle(.button).buttonStyle(.plain).menuIndicator(.hidden)
      .frame(maxWidth: .infinity, alignment: .leading)
    } else {
      picker
    }
  }
  .accessibilityLabel(label).accessibilityValue(value.wrappedValue)
  .modifier(ChoiceFocus(id: id))
  if let cancel {
    control.onExitCommand { Task { await cancel() } }
  } else {
    control
  }
}
