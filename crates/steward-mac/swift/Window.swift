import AppKit

// MARK: Small parts

/// Text from a command, a folder or a plugin reads from left to right, whatever letters are in it: Hebrew or Arabic ones
/// would turn the order around, so that what runs looks like a comment.
let leftToRight: [NSAttributedString.Key: Any] = [.writingDirection: [NSWritingDirection.leftToRight.rawValue | NSWritingDirectionFormatType.override.rawValue]]

func text(_ t: String, _ size: CGFloat = 13, _ weight: NSFont.Weight = .regular, _ color: NSColor = .labelColor, width: CGFloat? = nil) -> NSTextField {
  let font = NSFont.systemFont(ofSize: size, weight: weight)
  let l = NSTextField(wrappingLabelWithString: "")
  l.font = font
  l.textColor = color
  l.baseWritingDirection = .leftToRight
  l.attributedStringValue = NSAttributedString(string: t, attributes: leftToRight.merging([.font: font, .foregroundColor: color]) { $1 })
  l.isSelectable = false
  if let width {
    l.preferredMaxLayoutWidth = width
    l.widthAnchor.constraint(lessThanOrEqualToConstant: width).isActive = true
  }
  return l
}
func symbol(_ name: String, _ size: CGFloat, _ weight: NSFont.Weight, _ says: String?) -> NSImageView {
  let v = NSImageView()
  v.image = NSImage(systemSymbolName: name, accessibilityDescription: says)?.withSymbolConfiguration(.init(pointSize: size, weight: weight))
  v.contentTintColor = .secondaryLabelColor
  return v
}
func row(_ v: [NSView], _ gap: CGFloat, _ align: NSLayoutConstraint.Attribute = .centerY) -> NSStackView {
  let s = NSStackView(views: v)
  s.orientation = .horizontal
  s.spacing = gap
  s.alignment = align
  return s
}
func column(_ v: [NSView], _ gap: CGFloat, _ align: NSLayoutConstraint.Attribute = .leading) -> NSStackView {
  let s = NSStackView(views: v)
  s.orientation = .vertical
  s.spacing = gap
  s.alignment = align
  return s
}
func line(_ width: CGFloat) -> NSView {
  let l = NSBox()
  l.boxType = .separator
  l.widthAnchor.constraint(equalToConstant: width).isActive = true
  return l
}

// MARK: The frame

/// A window without a frame can have the keyboard only if it says so.
private final class FreeWindow: NSWindow {
  override var canBecomeKey: Bool { true }
  override var canBecomeMain: Bool { true }
  /// macOS would push it out of the menu bar, where the notch is.
  override func constrainFrameRect(_ r: NSRect, to screen: NSScreen?) -> NSRect { r }
}

/// What both windows share: they grow out of the notch, above everything, close with Escape and give up after a time.
class Panel: NSObject, NSWindowDelegate {
  let window: NSWindow = FreeWindow(contentRect: NSRect(x: 0, y: 0, width: 100, height: 100), styleMask: [.borderless], backing: .buffered, defer: false)
  private(set) var island: Island?
  private(set) var done = false
  /// Keeps open panels alive: a window's delegate is a weak reference.
  private static var open: Set<Panel> = []

  func button(_ title: String, _ action: Selector) -> NSButton {
    let b = NSButton(title: title, target: self, action: action)
    b.controlSize = .large
    return b
  }

  /// The rows with their margins. Not shown yet, so that it can be measured.
  func page(_ rows: [NSView], _ width: CGFloat) -> NSStackView {
    let all = column(rows, 12)
    all.edgeInsets = NSEdgeInsets(top: 12, left: 20, bottom: 18, right: 20)
    all.translatesAutoresizingMaskIntoConstraints = false
    all.widthAnchor.constraint(equalToConstant: width).isActive = true
    // The screen's edge is black, whatever the person's colours are.
    all.appearance = NSAppearance(named: .darkAqua)
    return all
  }

  func show(_ page: NSView, right: String, bar: NSView, width: CGFloat, place: Place, _ seconds: Double, _ late: @escaping () -> Void) {
    window.appearance = NSAppearance(named: .darkAqua)
    page.layoutSubtreeIfNeeded()
    let body = NSSize(width: width, height: (page.fittingSize.height + place.strip).rounded(.up))
    let name = row([symbol("lock.shield.fill", 11, .semibold, nil), text("secret-steward", 11, .semibold, .secondaryLabelColor)], 5)
    let island = Island(page, body: body, left: name, right: text(right, 11, .semibold, .secondaryLabelColor), bar: bar, place: place)
    self.island = island
    let size = island.frame.size
    window.title = "secret-steward"
    window.isOpaque = false
    window.backgroundColor = .clear
    window.hasShadow = false
    window.level = .statusBar
    window.collectionBehavior = [.canJoinAllSpaces, .fullScreenAuxiliary]
    window.isReleasedWhenClosed = false
    window.delegate = self
    // Before its content: a window gives its content view its own size.
    window.setFrame(NSRect(x: place.screen.midX - size.width / 2, y: place.screen.maxY - size.height, width: size.width, height: size.height), display: false)
    window.contentView = island
    Panel.open.insert(self)
    Focus.take()
    window.makeKeyAndOrderFront(nil)
    island.open()
    DispatchQueue.main.asyncAfter(deadline: .now() + seconds) { if !self.done { late() } }
  }

  /// `answered`: the person closed it. When time ran out they may be between two keys of a value or of the Mac password,
  /// and the rest must not land in the app behind: the focus is not given back.
  func hide(answered: Bool) {
    done = true
    Panel.open.remove(self)
    window.ignoresMouseEvents = true
    // The answer does not wait for the movement, and neither does the keyboard.
    island?.close { self.window.orderOut(nil) }
    if answered, Panel.open.isEmpty { Focus.giveBack() }
  }
}

// MARK: A value

struct ValueSheet: Decodable {
  let title: String
  let subtitle: String
}

/// Asks for a value with hidden typing (D40).
final class TypePanel: Panel, NSTextFieldDelegate {
  private let sheet: ValueSheet, finish: (Int32, Data) -> Void
  private let field = NSSecureTextField()
  private let count = text("", 12, .medium)

  init(_ sheet: ValueSheet, _ finish: @escaping (Int32, Data) -> Void) {
    self.sheet = sheet
    self.finish = finish
  }

  /// False: there is no screen to show it on.
  func start(_ seconds: Double) -> Bool {
    guard let place = Place.now() else { return false }
    let width: CGFloat = 548, inner = width - 40
    field.widthAnchor.constraint(equalToConstant: inner).isActive = true
    field.controlSize = .large
    field.font = .systemFont(ofSize: 14)
    field.target = self
    field.action = #selector(store)
    field.delegate = self
    controlTextDidChange(Notification(name: NSControl.textDidChangeNotification))
    let no = button("Cancel", #selector(cancel))
    no.keyEquivalent = "\u{1b}"
    let yes = button("Store", #selector(store))
    yes.bezelColor = .controlAccentColor
    let key = symbol("key.fill", 20, .medium, nil)
    key.contentTintColor = .controlAccentColor
    key.widthAnchor.constraint(equalToConstant: 34).isActive = true
    let head = row([key, column([text(sheet.title, 15, .bold, width: inner - 46), text(sheet.subtitle, 12, .regular, .secondaryLabelColor, width: inner - 46)], 3)], 10)
    let foot = row([count, NSView(), no, yes], 10)
    foot.widthAnchor.constraint(equalToConstant: inner).isActive = true
    show(page([head, field, foot], width), right: "New value", bar: NSView(), width: width, place: place, seconds) { self.end(-1) }
    window.makeFirstResponder(field)
    return true
  }

  /// Whether a paste went in whole, which dots do not tell.
  func controlTextDidChange(_ n: Notification) {
    let c = field.stringValue.count
    count.stringValue = c == 0 ? "Nothing typed yet" : c == 1 ? "1 character" : "\(c) characters"
    count.textColor = c == 0 ? .secondaryLabelColor : .systemGreen
  }

  private func end(_ result: Int32) {
    guard !done else { return }
    let value = result == 1 ? Data(field.stringValue.utf8) : Data()
    field.stringValue = ""
    hide(answered: result >= 0)
    finish(result, value)
  }

  @objc private func cancel() { end(0) }
  @objc private func store() { if !field.stringValue.isEmpty { end(1) } }
}

// MARK: Called from Rust

enum Screen {
  /// Why a window cannot be seen now, if it cannot.
  static func problem() -> Bool {
    guard let s = CGSessionCopyCurrentDictionary() as? [String: Any] else { return true }
    return s["CGSSessionScreenIsLocked"] as? Bool == true || s[kCGSessionOnConsoleKey as String] as? Bool == false
  }
}

func sheet<T: Decodable>(_ json: UnsafePointer<UInt8>, _ count: Int) -> T? {
  try? JSONDecoder().decode(T.self, from: Data(bytes: json, count: count))
}

/// Positive: the number of an accepted touch. 0: no. -1: nobody answered. -2: no window can be shown.
/// Called from any thread but the main one, which runs the windows.
@_cdecl("ss_ask")
public func ssAsk(_ json: UnsafePointer<UInt8>, _ count: Int, _ seconds: Double) -> Int64 {
  guard let sheet: Sheet = sheet(json, count), !Thread.isMainThread, !Screen.problem() else { return -2 }
  let answered = DispatchSemaphore(value: 0)
  var result: Int64 = -2
  DispatchQueue.main.async {
    let isShown = AskPanel(sheet) { r in
      result = r
      answered.signal()
    }.start(seconds)
    if !isShown { answered.signal() }
  }
  // The window gives up first; this is for a main thread that hangs.
  if answered.wait(timeout: .now() + seconds + 5) == .timedOut { return -2 }
  return result
}

/// 1: the value is in `out`. 0: cancelled. -1: nobody answered. -2: no window can be shown.
@_cdecl("ss_type_value")
public func ssTypeValue(_ json: UnsafePointer<UInt8>, _ count: Int, _ seconds: Double, _ out: OutBytes, _ outCount: OutCount) -> Int32 {
  guard let sheet: ValueSheet = sheet(json, count), !Thread.isMainThread, !Screen.problem() else { return -2 }
  let answered = DispatchSemaphore(value: 0)
  var result: Int32 = -2
  var value = Data()
  DispatchQueue.main.async {
    let isShown = TypePanel(sheet) { r, v in
      result = r
      value = v
      answered.signal()
    }.start(seconds)
    if !isShown { answered.signal() }
  }
  if answered.wait(timeout: .now() + seconds + 5) == .timedOut { return -2 }
  if result == 1 { give(value, out, outCount) }
  value.resetBytes(in: 0..<value.count)
  return result
}

/// Runs the windows. Never returns. `locked` is called each time the screen locks, sleeps or the user switches away.
@_cdecl("ss_app_run")
public func ssAppRun(_ locked: @escaping @convention(c) () -> Void) {
  let app = NSApplication.shared
  app.setActivationPolicy(.accessory)
  Focus.watch()
  // Without an Edit menu a field has no Command-V.
  let edit = NSMenu(title: "Edit")
  edit.addItem(withTitle: "Paste", action: #selector(NSText.paste(_:)), keyEquivalent: "v")
  edit.addItem(withTitle: "Select All", action: #selector(NSText.selectAll(_:)), keyEquivalent: "a")
  let item = NSMenuItem()
  item.submenu = edit
  let menu = NSMenu()
  menu.addItem(item)
  app.mainMenu = menu
  DistributedNotificationCenter.default().addObserver(forName: Notification.Name("com.apple.screenIsLocked"), object: nil, queue: .main) { _ in locked() }
  for name in [NSWorkspace.screensDidSleepNotification, NSWorkspace.willSleepNotification, NSWorkspace.sessionDidResignActiveNotification] {
    NSWorkspace.shared.notificationCenter.addObserver(forName: name, object: nil, queue: .main) { _ in locked() }
  }
  app.run()
}
