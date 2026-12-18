import AppKit
import LocalAuthentication
import LocalAuthenticationEmbeddedUI

/// What a window shows. Rust fills it from the request text, with hidden characters already made visible.
struct Sheet: Decodable {
  let title: String
  let subtitle: String
  /// The command or the change, whole.
  let body: String
  let facts: [String]
  let warnings: [String]
  let hint: String
  let reason: String
  let no: String
}

let width: CGFloat = 540, inner: CGFloat = 500

func text(_ t: String, _ f: NSFont = .systemFont(ofSize: 13), _ c: NSColor = .labelColor) -> NSTextField {
  let l = NSTextField(wrappingLabelWithString: t)
  l.font = f
  l.textColor = c
  l.isSelectable = false
  l.preferredMaxLayoutWidth = inner
  return l
}

/// The whole command. A long one scrolls: it is never cut.
func commandBox(_ command: String) -> NSView {
  let view = NSTextView(frame: NSRect(x: 0, y: 0, width: inner - 24, height: 10))
  view.string = command
  view.font = .monospacedSystemFont(ofSize: 12, weight: .regular)
  view.isEditable = false
  view.isRichText = false
  view.drawsBackground = false
  view.textContainerInset = NSSize(width: 6, height: 8)
  view.isVerticallyResizable = true
  view.textContainer?.widthTracksTextView = true
  view.layoutManager?.ensureLayout(for: view.textContainer!)
  let height = (view.layoutManager?.usedRect(for: view.textContainer!).height ?? 60) + 18
  let scroll = NSScrollView()
  scroll.documentView = view
  scroll.hasVerticalScroller = height > 320
  scroll.autohidesScrollers = false
  scroll.borderType = .lineBorder
  scroll.backgroundColor = .textBackgroundColor
  scroll.translatesAutoresizingMaskIntoConstraints = false
  scroll.widthAnchor.constraint(equalToConstant: inner).isActive = true
  scroll.heightAnchor.constraint(equalToConstant: min(height, 320)).isActive = true
  return scroll
}

func row(_ views: [NSView]) -> NSStackView {
  let s = NSStackView(views: views)
  s.orientation = .horizontal
  s.widthAnchor.constraint(equalToConstant: inner).isActive = true
  return s
}

/// The frame both windows share: above everything, closes with Escape, gives up after a time.
class Panel: NSObject, NSWindowDelegate {
  let window = NSWindow(contentRect: NSRect(x: 0, y: 0, width: width, height: 300), styleMask: [.titled], backing: .buffered, defer: false)
  var done = false
  /// Keeps open panels alive: a window's delegate is a weak reference.
  static var open: Set<Panel> = []

  func show(_ views: [NSView], _ seconds: Double, _ late: @escaping () -> Void) {
    let all = NSStackView(views: views)
    all.orientation = .vertical
    all.alignment = .leading
    all.spacing = 12
    all.edgeInsets = NSEdgeInsets(top: 18, left: 20, bottom: 18, right: 20)
    all.translatesAutoresizingMaskIntoConstraints = false
    let root = NSView()
    root.addSubview(all)
    window.contentView = root
    NSLayoutConstraint.activate([
      all.topAnchor.constraint(equalTo: root.topAnchor), all.bottomAnchor.constraint(equalTo: root.bottomAnchor),
      all.leadingAnchor.constraint(equalTo: root.leadingAnchor), all.trailingAnchor.constraint(equalTo: root.trailingAnchor),
      all.widthAnchor.constraint(equalToConstant: width),
    ])
    window.title = "secret-steward"
    window.level = .floating
    window.collectionBehavior = [.canJoinAllSpaces, .fullScreenAuxiliary]
    window.isReleasedWhenClosed = false
    window.delegate = self
    window.setContentSize(all.fittingSize)
    window.center()
    Panel.open.insert(self)
    Focus.take()
    window.makeKeyAndOrderFront(nil)
    DispatchQueue.main.asyncAfter(deadline: .now() + seconds) { if !self.done { late() } }
  }

  /// `answered`: the person closed it. When time ran out they may be between two keys of a value or of the Mac password,
  /// and the rest must not land in the app behind: the focus is not given back.
  func hide(answered: Bool) {
    done = true
    window.orderOut(nil)
    Panel.open.remove(self)
    if answered, Panel.open.isEmpty { Focus.giveBack() }
  }
}

/// Shows one request and waits for a finger or the Mac password (D38, D46).
final class AskPanel: Panel {
  let sheet: Sheet, finish: (Int64) -> Void
  let sensor = NSView()
  let status: NSTextField
  var context: LAContext?
  var isPassword = false

  init(_ sheet: Sheet, _ finish: @escaping (Int64) -> Void) {
    self.sheet = sheet
    self.finish = finish
    status = text(sheet.hint, .systemFont(ofSize: 12), .secondaryLabelColor)
  }

  func start(_ seconds: Double) {
    let no = NSButton(title: sheet.no, target: self, action: #selector(refuse))
    no.keyEquivalent = "\u{1b}"
    let password = NSButton(title: "Use password…", target: self, action: #selector(usePassword))
    let middle = NSStackView(views: [sensor, status])
    middle.orientation = .vertical
    middle.spacing = 6
    middle.widthAnchor.constraint(equalToConstant: inner).isActive = true
    sensor.heightAnchor.constraint(equalToConstant: 64).isActive = true
    sensor.widthAnchor.constraint(equalToConstant: 64).isActive = true
    var views: [NSView] = [text(sheet.title, .boldSystemFont(ofSize: 16)), text(sheet.subtitle, .systemFont(ofSize: 12), .secondaryLabelColor), commandBox(sheet.body)]
    views += sheet.facts.map { text($0, .systemFont(ofSize: 12)) }
    views += sheet.warnings.map { text("⚠ " + $0, .systemFont(ofSize: 13, weight: .medium), .systemRed) }
    views += [middle, row([password, NSView(), no])]
    show(views, seconds) { self.end(-1) }
  }

  func end(_ result: Int64) {
    guard !done else { return }
    // Taken before hide(): hiding makes the window resign key, and disarm() would invalidate an accepted touch.
    let ctx = context
    context = nil
    hide(answered: result >= 0)
    if result <= 0 { ctx?.invalidate() }
    finish(result)
  }

  func accepted(_ ctx: LAContext) { end(Touches.keep(ctx)) }

  func arm() {
    guard !done, !isPassword, context == nil, let access = Enclave.access() else { return }
    let ctx = LAContext()
    context = ctx
    let view = LAAuthenticationView(context: ctx, controlSize: .large)
    sensor.subviews.forEach { $0.removeFromSuperview() }
    view.translatesAutoresizingMaskIntoConstraints = false
    sensor.addSubview(view)
    NSLayoutConstraint.activate([view.centerXAnchor.constraint(equalTo: sensor.centerXAnchor), view.centerYAnchor.constraint(equalTo: sensor.centerYAnchor)])
    status.stringValue = sheet.hint
    ctx.evaluateAccessControl(access, operation: .useKeyKeyExchange, localizedReason: sheet.reason) { ok, _ in
      DispatchQueue.main.async {
        guard self.context === ctx, !self.done else { return }
        if ok { self.accepted(ctx) } else { self.status.stringValue = "Touch ID is not available here. Use your password." }
      }
    }
  }

  /// A finger resting on the sensor while another window is in front must not approve anything.
  func disarm() {
    guard !done else { return }
    let c = context
    context = nil
    c?.invalidate()
    if !isPassword { status.stringValue = "Click this window to turn Touch ID back on" }
  }

  @objc func refuse() { end(0) }

  @objc func usePassword() {
    guard !done, !isPassword, let access = Enclave.access() else { return }
    isPassword = true
    disarm()
    status.stringValue = "Waiting for the macOS box"
    let ctx = LAContext()
    context = ctx
    ctx.evaluateAccessControl(access, operation: .useKeyKeyExchange, localizedReason: sheet.reason) { ok, _ in
      DispatchQueue.main.async {
        guard self.context === ctx, !self.done else { return }
        if ok { return self.accepted(ctx) }
        self.isPassword = false
        self.context = nil
        self.arm()
      }
    }
  }

  func windowDidBecomeKey(_ n: Notification) { arm() }
  func windowDidResignKey(_ n: Notification) { if !isPassword { disarm() } }
}

/// Asks for a value with hidden typing (D40).
final class TypePanel: Panel {
  let sheet: Sheet, finish: (Int32, Data) -> Void
  let field = NSSecureTextField()

  init(_ sheet: Sheet, _ finish: @escaping (Int32, Data) -> Void) {
    self.sheet = sheet
    self.finish = finish
  }

  func start(_ seconds: Double) {
    field.widthAnchor.constraint(equalToConstant: inner).isActive = true
    field.target = self
    field.action = #selector(store)
    let no = NSButton(title: sheet.no, target: self, action: #selector(cancel))
    no.keyEquivalent = "\u{1b}"
    let yes = NSButton(title: "Store", target: self, action: #selector(store))
    show([text(sheet.title, .boldSystemFont(ofSize: 16)), text(sheet.subtitle, .systemFont(ofSize: 12), .secondaryLabelColor), field, row([NSView(), no, yes])], seconds) { self.end(-1) }
    window.makeFirstResponder(field)
  }

  func end(_ result: Int32) {
    guard !done else { return }
    let value = result == 1 ? Data(field.stringValue.utf8) : Data()
    field.stringValue = ""
    hide(answered: result >= 0)
    finish(result, value)
  }

  @objc func cancel() { end(0) }
  @objc func store() { if !field.stringValue.isEmpty { end(1) } }
}

enum Screen {
  /// Why a window cannot be seen now, if it cannot.
  static func problem() -> Bool {
    guard let s = CGSessionCopyCurrentDictionary() as? [String: Any] else { return true }
    return s["CGSSessionScreenIsLocked"] as? Bool == true || s[kCGSessionOnConsoleKey as String] as? Bool == false
  }
}

func sheet(_ json: UnsafePointer<UInt8>, _ count: Int) -> Sheet? {
  try? JSONDecoder().decode(Sheet.self, from: Data(bytes: json, count: count))
}

/// Positive: the number of an accepted touch. 0: no. -1: nobody answered. -2: no window can be shown.
/// Called from any thread but the main one, which runs the windows.
@_cdecl("ss_ask")
public func ssAsk(_ json: UnsafePointer<UInt8>, _ count: Int, _ seconds: Double) -> Int64 {
  guard let sheet = sheet(json, count), !Thread.isMainThread, !Screen.problem() else { return -2 }
  let answered = DispatchSemaphore(value: 0)
  var result: Int64 = -2
  DispatchQueue.main.async {
    AskPanel(sheet) { r in
      result = r
      answered.signal()
    }.start(seconds)
  }
  // The window gives up first; this is for a main thread that hangs.
  if answered.wait(timeout: .now() + seconds + 5) == .timedOut { return -2 }
  return result
}

/// 1: the value is in `out`. 0: cancelled. -1: nobody answered. -2: no window can be shown.
@_cdecl("ss_type_value")
public func ssTypeValue(_ json: UnsafePointer<UInt8>, _ count: Int, _ seconds: Double, _ out: UnsafeMutablePointer<UnsafeMutablePointer<UInt8>?>, _ outCount: UnsafeMutablePointer<Int>) -> Int32 {
  guard let sheet = sheet(json, count), !Thread.isMainThread, !Screen.problem() else { return -2 }
  let answered = DispatchSemaphore(value: 0)
  var result: Int32 = -2
  var value = Data()
  DispatchQueue.main.async {
    TypePanel(sheet) { r, v in
      result = r
      value = v
      answered.signal()
    }.start(seconds)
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
