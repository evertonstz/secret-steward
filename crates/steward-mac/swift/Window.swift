import AppKit
import SwiftUI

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
/// The same for the window with the secrets, whose texts are SwiftUI's: it takes no writing direction, so the text carries the
/// marks for one. A mark inside the text cannot end that: Rust made it visible, and a folder picked in this
/// window goes through Rust before anything is asked about it.
func drawn(_ t: String) -> Text { Text(verbatim: t.allSatisfy(\.isASCII) ? t : "\u{202d}\(t)\u{202c}") }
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

/// The window of a question, whatever is in it: it grows out of the notch, above everything, and gives up after a time.
class Panel: NSObject, NSWindowDelegate {
  let window: NSWindow = FreeWindow(contentRect: NSRect(x: 0, y: 0, width: 100, height: 100), styleMask: [.borderless], backing: .buffered, defer: false)
  private(set) var island: Island?
  private(set) var done = false
  /// Keeps open panels alive: a window's delegate is a weak reference.
  private static var open: Set<Panel> = []
  static var isAnyOpen: Bool { !open.isEmpty }
  /// When the person last did something here (D86).
  private var active = Date()
  private var monitor: Any?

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

  func show(_ page: NSView, right: String, bar: NSView, width: CGFloat, place: Place, idle: Double, most: Double, _ late: @escaping () -> Void) {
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
    active = Date()
    let opened = active
    monitor = NSEvent.addLocalMonitorForEvents(matching: [.keyDown, .leftMouseDown, .scrollWheel]) { [weak self] e in
      self?.active = Date()
      return e
    }
    giveUp(opened, idle: idle, most: most, late)
  }

  /// Closes it once nobody did anything in it for `idle` seconds, and after `most` in any case.
  private func giveUp(_ opened: Date, idle: Double, most: Double, _ late: @escaping () -> Void) {
    let left = min(active.timeIntervalSinceNow + idle, opened.timeIntervalSinceNow + most)
    DispatchQueue.main.asyncAfter(deadline: .now() + max(left, 0)) { [self] in
      guard !done else { return }
      if active.timeIntervalSinceNow + idle <= 0.05 || opened.timeIntervalSinceNow + most <= 0.05 { return late() }
      giveUp(opened, idle: idle, most: most, late)
    }
  }

  /// `answered`: the person closed it. When time ran out they may be between two keys of a value or of the Mac password,
  /// and the rest must not land in the app behind: the focus is not given back.
  func hide(answered: Bool) {
    done = true
    Panel.open.remove(self)
    if let monitor { NSEvent.removeMonitor(monitor) }
    monitor = nil
    window.ignoresMouseEvents = true
    // The answer does not wait for the movement, and neither does the keyboard.
    island?.close { self.window.orderOut(nil) }
    if answered, Panel.open.isEmpty { Focus.giveBack() }
  }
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

/// Positive: the number of an accepted touch. 0: no. -1: nobody answered. -2: no window can be shown. -3: a click.
/// `out` gets what was filled in, as JSON. Called from any thread but the main one, which runs the windows.
@_cdecl("ss_ask")
public func ssAsk(_ json: UnsafePointer<UInt8>, _ count: Int, _ idle: Double, _ most: Double, _ out: OutBytes, _ outCount: OutCount) -> Int64 {
  guard let sheet: Sheet = sheet(json, count), !Thread.isMainThread, !Screen.problem() else { return AskPanel.End.hidden }
  let answered = DispatchSemaphore(value: 0)
  var result = AskPanel.End.hidden
  var filled = Filled()
  DispatchQueue.main.async {
    let isShown = AskPanel(sheet) { r, f in
      result = r
      filled = f
      answered.signal()
    }.start(idle: idle, most: most)
    if !isShown { answered.signal() }
  }
  // The window gives up first; this is for a main thread that hangs.
  if answered.wait(timeout: .now() + most + 5) == .timedOut { return AskPanel.End.hidden }
  if var data = try? JSONEncoder().encode(filled) {
    give(data, out, outCount)
    data.resetBytes(in: 0..<data.count)
  }
  return result
}

/// While the window with the secrets is in the Dock, the Dock offers Quit. It closes that window: the helper holds the
/// open secrets. At any other time a quit, at logout too, ends the helper as before.
private final class Stays: NSObject, NSApplicationDelegate {
  static let one = Stays()
  func applicationShouldTerminate(_: NSApplication) -> NSApplication.TerminateReply {
    guard Browser.isOpen else { return .terminateNow }
    Browser.close()
    return .terminateCancel
  }
}

/// Runs the windows. Never returns. `locked` is called each time the screen locks, sleeps or the user switches away.
@_cdecl("ss_app_run")
public func ssAppRun(_ locked: @escaping @convention(c) () -> Void) {
  let app = NSApplication.shared
  app.setActivationPolicy(.accessory)
  app.delegate = Stays.one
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
