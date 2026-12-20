import SwiftUI

// A plain-text AppKit editor. Drawing line numbers in the ruler and using
// temporary colors keeps the source, selection, pasteboard and undo stack plain.
private final class SourceText: NSTextView {
  var markKeywords = false
  private static let tokens = try? NSRegularExpression(
    pattern:
      #"(//[^\r\n]*)|("(?:[^"\\]|\\.)*")|\b(fn|let|mut|return|if|else|for|in|while|enum|model|view|render|uses|state|derived|match|true|false|import|test|assert)\b|\b(Int|Float|String|Bool|List|Result|Option|Action)\b"#
  )
  private(set) var starts: [Int] = []

  func updateMarkup() {
    guard let layoutManager else { return }
    let source = string as NSString
    let full = NSRange(location: 0, length: source.length)
    layoutManager.removeTemporaryAttribute(.foregroundColor, forCharacterRange: full)
    enclosingScrollView?.verticalRulerView?.needsDisplay = true
    starts = []
    guard source.length < 32000 else { return }
    starts.append(0)
    var i = 0
    while i < source.length {
      i = NSMaxRange(source.lineRange(for: NSRange(location: i, length: 0)))
      if i < source.length || source.character(at: i - 1) == 10 { starts.append(i) }
    }
    needsDisplay = true
    guard markKeywords else { return }
    let colors: [NSColor] = [.secondaryLabelColor, .systemGreen, .systemPink, .systemTeal]
    Self.tokens?.enumerateMatches(in: string, range: full) { result, _, _ in
      guard let result else { return }
      for n in 1..<result.numberOfRanges where result.range(at: n).location != NSNotFound {
        layoutManager.addTemporaryAttribute(
          .foregroundColor, value: colors[n - 1], forCharacterRange: result.range)
      }
    }
  }

}

private final class LineNumbers: NSRulerView {
  override var isFlipped: Bool { true }
  override func draw(_ dirtyRect: NSRect) {
    guard let editor = clientView as? SourceText, let layoutManager = editor.layoutManager,
      !editor.starts.isEmpty, !editor.hasMarkedText()
    else { return }
    let attributes: [NSAttributedString.Key: Any] = [
      .font: NSFont.monospacedDigitSystemFont(ofSize: 11, weight: .regular),
      .foregroundColor: NSColor.secondaryLabelColor,
    ]
    let origin = convert(editor.textContainerOrigin, from: editor)
    let length = (editor.string as NSString).length
    for (index, offset) in editor.starts.enumerated() where offset <= length {
      let line: NSRect
      if offset == length {
        line = layoutManager.extraLineFragmentRect
      } else {
        let glyph = layoutManager.glyphIndexForCharacter(at: offset)
        line = layoutManager.lineFragmentRect(forGlyphAt: glyph, effectiveRange: nil)
      }
      let y = origin.y + line.minY
      if y > dirtyRect.maxY { break }
      if y + line.height < dirtyRect.minY { continue }
      let number = String(index + 1) as NSString
      number.draw(
        at: NSPoint(x: bounds.width - number.size(withAttributes: attributes).width - 4, y: y + 1),
        withAttributes: attributes)
    }
  }
}

struct OzSourceEditor: NSViewRepresentable {
  @Binding var text: String
  let highlight: Bool
  let label: String
  let id: String

  @MainActor final class Coordinator: NSObject, NSTextViewDelegate {
    var value: Binding<String>
    init(_ value: Binding<String>) { self.value = value }
    func textDidChange(_ notification: Notification) {
      guard let editor = notification.object as? SourceText else { return }
      value.wrappedValue = editor.string
      if !editor.hasMarkedText() { editor.updateMarkup() }
    }
  }

  func makeCoordinator() -> Coordinator { Coordinator($text) }

  func makeNSView(context: Context) -> NSScrollView {
    let scroll = NSScrollView()
    scroll.hasVerticalScroller = true
    scroll.drawsBackground = false
    let editor = SourceText(frame: NSRect(origin: .zero, size: scroll.contentSize))
    editor.isRichText = false
    editor.allowsUndo = true
    editor.isAutomaticQuoteSubstitutionEnabled = false
    editor.isAutomaticDashSubstitutionEnabled = false
    editor.isAutomaticTextReplacementEnabled = false
    editor.isContinuousSpellCheckingEnabled = false
    editor.isAutomaticSpellingCorrectionEnabled = false
    editor.drawsBackground = false
    editor.font = NSFont.monospacedSystemFont(ofSize: 13, weight: .regular)
    editor.textColor = .labelColor
    editor.isVerticallyResizable = true
    editor.isHorizontallyResizable = false
    editor.autoresizingMask = [.width]
    editor.textContainer?.widthTracksTextView = true
    editor.textContainerInset = NSSize(width: 2, height: 4)
    editor.setAccessibilityIdentifier(id)
    editor.setAccessibilityLabel(label)
    editor.delegate = context.coordinator
    scroll.documentView = editor
    let ruler = LineNumbers(scrollView: scroll, orientation: .verticalRuler)
    ruler.clientView = editor
    ruler.ruleThickness = 38
    scroll.verticalRulerView = ruler
    scroll.hasHorizontalRuler = false
    scroll.hasVerticalRuler = true
    scroll.rulersVisible = true
    return scroll
  }

  func updateNSView(_ scroll: NSScrollView, context: Context) {
    context.coordinator.value = $text
    guard let editor = scroll.documentView as? SourceText, !editor.hasMarkedText() else { return }
    if editor.string != text || editor.markKeywords != highlight {
      if editor.string != text { editor.string = text }
      editor.markKeywords = highlight
      editor.updateMarkup()
    }
  }
}
