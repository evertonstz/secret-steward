import AppKit

// What a question is made of. Rust fills it from the request text, with hidden characters already made visible.

struct Fact: Codable {
  let label: String, text: String, claude: Bool
}
struct Finding: Codable {
  let tone: String, label: String, text: String
}
struct Choice: Codable {
  let value: String, label: String, note: String
}

/// Something to fill in. One that is not known here makes the whole question unreadable, and then nobody is asked.
enum Part: Codable {
  case pick(id: String, label: String, choices: [Choice], chosen: String)
  case ticks(id: String, label: String, choices: [Choice], claude: Bool)
  case words(label: String)
  case value(label: String)

  private enum Key: String, CodingKey { case part, id, label, choices, chosen, claude }

  init(from decoder: Decoder) throws {
    let c = try decoder.container(keyedBy: Key.self)
    let label = try c.decode(String.self, forKey: .label)
    switch try c.decode(String.self, forKey: .part) {
    case "pick":
      self = .pick(id: try c.decode(String.self, forKey: .id), label: label, choices: try c.decode([Choice].self, forKey: .choices), chosen: try c.decode(String.self, forKey: .chosen))
    case "ticks":
      self = .ticks(id: try c.decode(String.self, forKey: .id), label: label, choices: try c.decode([Choice].self, forKey: .choices), claude: try c.decode(Bool.self, forKey: .claude))
    case "words": self = .words(label: label)
    case "value": self = .value(label: label)
    case let other: throw DecodingError.dataCorruptedError(forKey: .part, in: c, debugDescription: "no part \(other)")
    }
  }

  func encode(to encoder: Encoder) throws {
    var c = encoder.container(keyedBy: Key.self)
    switch self {
    case .pick(let id, let label, let choices, let chosen):
      try c.encode("pick", forKey: .part)
      try c.encode(id, forKey: .id)
      try c.encode(label, forKey: .label)
      try c.encode(choices, forKey: .choices)
      try c.encode(chosen, forKey: .chosen)
    case .ticks(let id, let label, let choices, let claude):
      try c.encode("ticks", forKey: .part)
      try c.encode(id, forKey: .id)
      try c.encode(label, forKey: .label)
      try c.encode(choices, forKey: .choices)
      try c.encode(claude, forKey: .claude)
    case .words(let label):
      try c.encode("words", forKey: .part)
      try c.encode(label, forKey: .label)
    case .value(let label):
      try c.encode("value", forKey: .part)
      try c.encode(label, forKey: .label)
    }
  }
}

/// What the person filled in, as Rust reads it.
struct Filled: Codable {
  var picks: [String: String] = [:]
  var ticks: [String: [String]] = [:]
  var words = ""
  var value = ""
}

// MARK: Rows

private let labelWidth: CGFloat = 104

/// A label in a column of its own, so that a long text wraps under its own start.
func labelled(_ label: String, _ content: NSView, _ width: CGFloat, color: NSColor = .secondaryLabelColor) -> NSView {
  let l = text(label, 12, .medium, color, width: labelWidth)
  l.widthAnchor.constraint(equalToConstant: labelWidth).isActive = true
  let r = row([l, content], 8, .firstBaseline)
  r.widthAnchor.constraint(equalToConstant: width).isActive = true
  return r
}

func factRow(_ f: Fact, _ width: CGFloat) -> NSView {
  labelled(f.label, text(f.claude ? "\u{201c}\(f.text)\u{201d}  (from Claude)" : f.text, 13, width: width - labelWidth - 8), width)
}

/// What the checks found, apart from what is simply so.
func findingsBox(_ findings: [Finding], _ width: CGFloat) -> NSView {
  let sign = symbol("exclamationmark.triangle.fill", 13, .regular, "Warning")
  sign.contentTintColor = .systemOrange
  let inner = width - 56
  let rows = findings.map { f -> NSView in
    let color: NSColor = f.tone == "bad" ? .systemRed : f.tone == "unsure" ? .systemOrange : .secondaryLabelColor
    return f.text.isEmpty ? text(f.label, 13, .semibold, color, width: inner) : labelled(f.label, text(f.text, 13, width: inner - labelWidth - 8), inner, color: color)
  }
  return tinted(row([sign, column(rows, 7)], 8, .top), width, .systemOrange)
}

func tinted(_ content: NSView, _ width: CGFloat, _ color: NSColor) -> NSView {
  let b = NSBox()
  b.boxType = .custom
  b.titlePosition = .noTitle
  b.cornerRadius = 8
  b.borderWidth = 1
  b.fillColor = color.withAlphaComponent(0.12)
  b.borderColor = color.withAlphaComponent(0.45)
  b.contentViewMargins = .zero
  content.translatesAutoresizingMaskIntoConstraints = false
  b.addSubview(content)
  NSLayoutConstraint.activate([
    b.widthAnchor.constraint(equalToConstant: width),
    content.topAnchor.constraint(equalTo: b.topAnchor, constant: 10), content.bottomAnchor.constraint(equalTo: b.bottomAnchor, constant: -10),
    content.leadingAnchor.constraint(equalTo: b.leadingAnchor, constant: 10), content.trailingAnchor.constraint(lessThanOrEqualTo: b.trailingAnchor, constant: -10),
  ])
  return b
}

// MARK: A click that only a person can make

/// Says yes to a click of the mouse and to nothing else: not to a key that was meant for another app, not to a press
/// that another program makes through the accessibility interface, not to an event that another program posted (D84).
final class YesButton: NSButton {
  /// `true`: the person clicked. `false`: macOS says that another program did.
  var clicked: (Bool) -> Void = { _ in }

  override var acceptsFirstResponder: Bool { false }
  override func performClick(_ sender: Any?) {}
  override func performKeyEquivalent(with event: NSEvent) -> Bool { false }
  override func accessibilityPerformPress() -> Bool { false }

  override func mouseDown(with event: NSEvent) {
    guard isEnabled else { return }
    let isHand = YesButton.isByHand(event)
    highlight(true)
    var isInside = true
    // Follows the pointer until the button of the mouse comes up, as any button does.
    while let next = window?.nextEvent(matching: [.leftMouseUp, .leftMouseDragged]) {
      isInside = bounds.contains(convert(next.locationInWindow, from: nil))
      highlight(isInside)
      if next.type == .leftMouseUp {
        highlight(false)
        if isInside { clicked(isHand && YesButton.isByHand(next)) }
        return
      }
    }
  }

  /// A click of the hardware names no process. One that a program posted names that program, and so does one that a
  /// mouse tool took and sent on.
  static func isByHand(_ event: NSEvent) -> Bool {
    guard let e = event.cgEvent else { return false }
    return e.getIntegerValueField(.eventSourceUnixProcessID) == 0 && e.getIntegerValueField(.eventSourceStateID) == Int64(CGEventSourceStateID.hidSystemState.rawValue)
  }
}

// MARK: Parts to fill in

/// Draws the parts of a question and reads them back.
final class Fields: NSObject, NSTextFieldDelegate {
  private var radios: [String: [(NSButton, String)]] = [:]
  private var boxes: [String: [(NSButton, String)]] = [:]
  private var value: NSSecureTextField?, words: NSTextField?
  private let count = text("", 12, .medium)
  /// Something changed: an answer may be possible now, or not any more.
  var changed: () -> Void = {}

  /// The field that the keyboard belongs to first.
  var first: NSView? { value }
  var hasAllItNeeds: Bool { value.map { !$0.stringValue.isEmpty } ?? true }
  var hasWords: Bool { !(words?.stringValue.trimmingCharacters(in: .whitespacesAndNewlines) ?? "").isEmpty }

  func hasWordsPart(_ parts: [Part]) -> Bool {
    parts.contains { if case .words = $0 { return true } else { return false } }
  }
  /// The field for words to Claude, when the question has one.
  var wordsField: NSTextField? { words }
  /// Return and Escape in that field.
  var sent: () -> Void = {}, back: () -> Void = {}

  func draw(_ parts: [Part], _ width: CGFloat) -> [NSView] {
    parts.compactMap { part -> NSView? in
      switch part {
      case .pick(let id, let label, let choices, let chosen): return pick(id, label, choices, chosen, width)
      case .ticks(let id, let label, let choices, let claude): return ticks(id, label, choices, claude, width)
      case .words(let label):
        // Not among the rows: it takes the place of the buttons, when the person chooses to write (D103).
        let f = NSTextField()
        f.placeholderString = label
        f.delegate = self
        f.controlSize = .large
        f.font = .systemFont(ofSize: 13)
        words = f
        return nil
      case .value(let label):
        let f = NSSecureTextField()
        f.controlSize = .large
        f.font = .systemFont(ofSize: 14)
        f.delegate = self
        f.widthAnchor.constraint(equalToConstant: width).isActive = true
        value = f
        tell()
        let over = row([text(label, 12, .semibold), NSView(), count], 6, .firstBaseline)
        over.widthAnchor.constraint(equalToConstant: width).isActive = true
        return column([over, f], 5)
      }
    }
  }

  private func pick(_ id: String, _ label: String, _ choices: [Choice], _ chosen: String, _ width: CGFloat) -> NSView {
    let all = choices.map { c -> (NSButton, String) in
      let b = NSButton(radioButtonWithTitle: "", target: self, action: #selector(chose))
      b.state = c.value == chosen ? .on : .off
      return (b, c.value)
    }
    radios[id] = all
    let rows = zip(all, choices).map { b, c in option(b.0, c, width) }
    return column([text(label, 12, .semibold)] + rows, 6)
  }

  private func ticks(_ id: String, _ label: String, _ choices: [Choice], _ claude: Bool, _ width: CGFloat) -> NSView {
    let all = choices.map { c -> (NSButton, String) in
      let b = NSButton(checkboxWithTitle: "", target: self, action: #selector(ticked))
      b.state = .on
      return (b, c.value)
    }
    boxes[id] = all
    let rows = zip(all, choices).map { b, c -> NSView in
      let kind = text(c.label, 12, .bold, c.label == "block" ? .systemRed : .systemOrange)
      kind.widthAnchor.constraint(equalToConstant: 40).isActive = true
      return row([b.0, kind, text(c.note, 13, width: width - 80)], 8, .firstBaseline)
    }
    return column([text(claude ? "\(label)  (Claude's words)" : label, 12, .semibold)] + rows, 8)
  }

  private func option(_ b: NSButton, _ c: Choice, _ width: CGFloat) -> NSView {
    let label = text(c.label, 13, .medium)
    let note = text(c.note, 12, .regular, .secondaryLabelColor, width: width - 250)
    label.widthAnchor.constraint(equalToConstant: 210).isActive = true
    return row([b, label, note], 6, .firstBaseline)
  }

  @objc private func chose(_ sender: NSButton) {
    // Each button has a row of its own, so AppKit does not group them.
    for all in radios.values where all.contains(where: { $0.0 === sender }) { for (b, _) in all { b.state = b === sender ? .on : .off } }
    changed()
  }
  @objc private func ticked() { changed() }

  func control(_ c: NSControl, textView _: NSTextView, doCommandBy s: Selector) -> Bool {
    guard c === words else { return false }
    if s == #selector(NSResponder.insertNewline(_:)) { sent(); return true }
    if s == #selector(NSResponder.cancelOperation(_:)) { back(); return true }
    return false
  }

  func controlTextDidChange(_ n: Notification) {
    tell()
    changed()
  }
  /// Whether a paste went in whole, which dots do not tell.
  private func tell() {
    guard let value else { return }
    let c = value.stringValue.count
    count.stringValue = c == 0 ? "Nothing typed yet" : c == 1 ? "1 character" : "\(c) characters"
    count.textColor = c == 0 ? .secondaryLabelColor : .systemGreen
  }

  func filled() -> Filled {
    var out = Filled()
    for (id, all) in radios { out.picks[id] = all.first { $0.0.state == .on }?.1 ?? "" }
    for (id, all) in boxes { out.ticks[id] = all.filter { $0.0.state == .on }.map(\.1) }
    out.words = words?.stringValue ?? ""
    out.value = Data((value?.stringValue ?? "").utf8).base64EncodedString()
    return out
  }
  func wipe() { value?.stringValue = "" }
}
