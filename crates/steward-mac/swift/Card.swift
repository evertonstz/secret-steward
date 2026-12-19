import AppKit
import LocalAuthentication
import LocalAuthenticationEmbeddedUI

/// What the approval window shows. Rust fills it from the request text, with hidden characters already made visible.
struct Sheet: Decodable {
  /// "Claude wants to use"; the secret's name follows it.
  let lead: String
  let secret: String
  let level: String
  let place: String
  let kind: String
  let detail: String
  /// The command or the change, whole.
  let body: String
  /// The helper's own, and the plugin's, which nobody checked.
  let warnings: [String]
  let pluginWarnings: [String]
  let colors: [Paint]
  let hint: String
  let note: String
  let no: String
  let act: String

  /// The end of macOS's own sentence in its password box, "secret-steward is trying to …", in the language of that box.
  var reason: String {
    let isPortuguese = Bundle.preferredLocalizations(from: ["en", "pt"]).first == "pt"
    switch (act, isPortuguese) {
    case ("session", false): return "use \(secret) in this Claude session"
    case ("session", true): return "usar \(secret) nesta sessão do Claude"
    case ("change", false): return "change \(secret)"
    case ("change", true): return "alterar \(secret)"
    case (_, false): return "run one command with \(secret)"
    case (_, true): return "executar um comando com \(secret)"
    }
  }
}

/// What a piece of the command is, as Rust read it. `[start, length, kind]`.
struct Paint: Decodable {
  let range: NSRange, kind: String
  init(from decoder: Decoder) throws {
    var a = try decoder.unkeyedContainer()
    range = NSRange(location: try a.decode(Int.self), length: try a.decode(Int.self))
    kind = try a.decode(String.self)
  }

  /// All of them bright on the box's dark ground, a comment too: what looks unimportant could be what matters.
  private static let colors: [String: NSColor] = [
    "program": NSColor(red: 0.47, green: 0.75, blue: 1, alpha: 1), "flag": NSColor(red: 0.80, green: 0.68, blue: 1, alpha: 1),
    "text": NSColor(red: 0.62, green: 0.86, blue: 0.56, alpha: 1), "variable": NSColor(red: 0.55, green: 0.86, blue: 0.86, alpha: 1),
    "operator": NSColor(red: 1, green: 0.55, blue: 0.52, alpha: 1), "comment": NSColor(white: 0.78, alpha: 1),
    "secret": NSColor(red: 1, green: 0.80, blue: 0.30, alpha: 1),
  ]

  /// Changes how the text looks and never the text. A range outside it is left out.
  static func on(_ text: NSMutableAttributedString, _ paints: [Paint]) {
    for p in paints where p.range.location >= 0 && p.range.length > 0 && NSMaxRange(p.range) <= text.length {
      guard let color = colors[p.kind] else { continue }
      text.addAttribute(.foregroundColor, value: color, range: p.range)
      if p.kind == "program" || p.kind == "secret" { text.addAttribute(.font, value: CommandBox.bold, range: p.range) }
    }
  }
}

/// The whole command in a box. What does not fit scrolls: it is never cut.
final class CommandBox: NSBox {
  private let text = NSTextView(), scroll = NSScrollView(), fade = Fade()
  private var height: NSLayoutConstraint!
  /// Height of the whole text.
  let whole: CGFloat
  private(set) var isUnread = false
  private var onRead: () -> Void = {}

  static let font = NSFont.monospacedSystemFont(ofSize: 12, weight: .regular), bold = NSFont.monospacedSystemFont(ofSize: 12, weight: .bold)
  private static let side: CGFloat = 12, frame: CGFloat = 2

  /// The width at which no line breaks.
  static func width(of body: String) -> CGFloat {
    let longest = body.split(separator: "\n").map { ($0 as NSString).size(withAttributes: [.font: font]).width }.max() ?? 0
    return longest.rounded(.up) + 2 * (side + frame) + 2 * 5 + 8
  }

  init(_ body: String, _ paints: [Paint], width: CGFloat) {
    let inner = width - 2 * CommandBox.frame
    text.frame = NSRect(x: 0, y: 0, width: inner, height: 10)
    text.baseWritingDirection = .leftToRight
    let drawn = NSMutableAttributedString(string: body, attributes: leftToRight.merging([.font: CommandBox.font, .foregroundColor: NSColor.labelColor]) { $1 })
    Paint.on(drawn, paints)
    text.textStorage!.setAttributedString(drawn)
    text.isEditable = false
    text.isRichText = false
    text.drawsBackground = false
    text.textContainerInset = NSSize(width: CommandBox.side, height: 9)
    text.isVerticallyResizable = true
    text.autoresizingMask = [.width]
    let container = text.textContainer!, layout = text.layoutManager!
    container.widthTracksTextView = true
    layout.ensureLayout(for: container)
    whole = layout.usedRect(for: container).height.rounded(.up) + 18
    super.init(frame: .zero)
    boxType = .custom
    titlePosition = .noTitle
    cornerRadius = 8
    borderWidth = 1
    borderColor = .separatorColor
    fillColor = NSColor(white: 0.07, alpha: 1)
    contentViewMargins = .zero
    scroll.documentView = text
    scroll.drawsBackground = false
    scroll.borderType = .noBorder
    scroll.hasVerticalScroller = true
    scroll.scrollerStyle = .overlay
    for v in [scroll, fade] { v.translatesAutoresizingMaskIntoConstraints = false; addSubview(v) }
    height = heightAnchor.constraint(equalToConstant: whole + 2 * CommandBox.frame)
    let f = CommandBox.frame
    NSLayoutConstraint.activate([
      widthAnchor.constraint(equalToConstant: width), height,
      scroll.topAnchor.constraint(equalTo: topAnchor, constant: f), scroll.bottomAnchor.constraint(equalTo: bottomAnchor, constant: -f),
      scroll.leadingAnchor.constraint(equalTo: leadingAnchor, constant: f), scroll.trailingAnchor.constraint(equalTo: trailingAnchor, constant: -f),
      fade.leadingAnchor.constraint(equalTo: leadingAnchor, constant: 1), fade.trailingAnchor.constraint(equalTo: trailingAnchor, constant: -1),
      fade.bottomAnchor.constraint(equalTo: bottomAnchor, constant: -1), fade.heightAnchor.constraint(equalToConstant: 54),
    ])
    fade.isHidden = true
  }
  required init?(coder: NSCoder) { nil }

  /// Gives the box less than its text needs. From then on the end is unread.
  func limit(to most: CGFloat) {
    guard whole + 2 * CommandBox.frame > most else { return }
    height.constant = most
    isUnread = true
    fade.isHidden = false
  }

  /// `then` is called once, when the person reached the end. Call it once the window is up: laying out moves the text
  /// too, and only the person's own scrolling counts as reading.
  func watch(_ then: @escaping () -> Void) {
    guard isUnread else { return }
    onRead = then
    text.frame.size.height = whole
    text.scroll(.zero)
    window?.makeFirstResponder(text)
    scroll.contentView.postsBoundsChangedNotifications = true
    NotificationCenter.default.addObserver(self, selector: #selector(moved), name: NSView.boundsDidChangeNotification, object: scroll.contentView)
  }
  @objc private func moved() {
    guard isUnread, scroll.contentView.bounds.maxY >= whole - 12 else { return }
    isUnread = false
    fade.isHidden = true
    onRead()
  }

  /// The last lines melt away: there is more below. Clicks and scrolling go through.
  private final class Fade: NSView {
    override func hitTest(_ p: NSPoint) -> NSView? { nil }
    override func draw(_ r: NSRect) {
      NSBezierPath(roundedRect: bounds, xRadius: 7, yRadius: 7).addClip()
      let c = NSColor(white: 0.07, alpha: 1)
      NSGradient(colors: [c, c.withAlphaComponent(0.85), c.withAlphaComponent(0)], atLocations: [0, 0.35, 1], colorSpace: .deviceRGB)?.draw(in: bounds, angle: 90)
    }
  }
}

/// Shows one request and waits for a finger or the Mac password (D38, D46).
final class AskPanel: Panel {
  private let sheet: Sheet, finish: (Int64) -> Void
  private let sensor = NSView(), status: NSTextField
  private var box: CommandBox!, password: NSButton!
  private var context: LAContext?
  private var isPassword = false
  /// Since when the whole card can be seen and has the keyboard.
  private var seen: Date?
  private var page: NSView!, place: Place!
  private var steady: [NSKeyValueObservation] = []
  private let more = symbol("arrow.down.circle", 40, .light, "There is more below")

  init(_ sheet: Sheet, _ finish: @escaping (Int64) -> Void) {
    self.sheet = sheet
    self.finish = finish
    status = text(sheet.hint, 13, .semibold)
  }

  /// False: there is no screen to show it on, or it does not fit: nothing may be allowed while a part is out of sight.
  func start(_ seconds: Double) -> Bool {
    guard let place = Place.now() else { return false }
    let width = min(max(548, CommandBox.width(of: sheet.body) + 40), 800, place.screen.width - 80)
    let inner = width - 40

    let title = text("", 15, .regular, width: inner - 46)
    let name = NSMutableAttributedString(string: sheet.lead + " ", attributes: [.font: NSFont.systemFont(ofSize: 15), .foregroundColor: NSColor.labelColor])
    name.append(NSAttributedString(string: sheet.secret, attributes: [.font: NSFont.systemFont(ofSize: 15, weight: .bold), .foregroundColor: NSColor.labelColor]))
    name.addAttributes(leftToRight, range: NSRange(location: 0, length: name.length))
    title.attributedStringValue = name
    let key = symbol("key.fill", 20, .medium, nil)
    key.contentTintColor = .controlAccentColor
    key.widthAnchor.constraint(equalToConstant: 34).isActive = true
    var rows: [NSView] = [row([key, column([title, text(sheet.place, 12, .regular, .secondaryLabelColor, width: inner - 46)], 3)], 10)]
    if !sheet.warnings.isEmpty || !sheet.pluginWarnings.isEmpty { rows.append(warning(inner)) }

    box = CommandBox(sheet.body, sheet.colors, width: inner)
    let kind = text(sheet.kind, 11, .semibold, .secondaryLabelColor)
    let detail = text(sheet.detail, 11, .regular, .secondaryLabelColor, width: inner - 90)
    detail.alignment = .right
    let over = row([kind, NSView(), detail], 6, .firstBaseline)
    over.widthAnchor.constraint(equalToConstant: inner).isActive = true
    rows.append(column([over, box], 5))
    rows += [line(inner), foot(inner)]

    let page = self.page(rows, width)
    self.page = page
    self.place = place
    // The box takes what the rest leaves of three quarters of the screen.
    let room = place.screen.height * 0.75 - place.strip - (page.fittingSize.height - box.fittingSize.height)
    box.limit(to: max(room.rounded(.down), 120))
    page.layoutSubtreeIfNeeded()
    guard page.fittingSize.height + place.strip <= place.screen.height else { return false }
    password.isEnabled = false
    if box.isUnread { center(more) }
    status.stringValue = waiting
    show(page, right: sheet.level, bar: bar(), width: width, place: place, seconds) { self.end(-1) }
    // Over other programs that live in the notch.
    window.level = .screenSaver
    NotificationCenter.default.addObserver(self, selector: #selector(screenChanged), name: NSApplication.didChangeScreenParametersNotification, object: nil)
    // After the first layout, which is not the person scrolling.
    DispatchQueue.main.async { [self] in
      box.watch { [weak self] in
        guard let self else { return }
        self.more.removeFromSuperview()
        self.status.stringValue = self.waiting
      }
      watch()
    }
    return true
  }

  // MARK: Parts

  private func warning(_ inner: CGFloat) -> NSView {
    let sign = symbol("exclamationmark.triangle.fill", 13, .regular, "Warning")
    sign.contentTintColor = .systemOrange
    func lines(_ v: [String]) -> [NSView] { v.map { text($0, 13, .medium, width: inner - 56) } }
    var all = lines(sheet.warnings)
    if !sheet.pluginWarnings.isEmpty {
      // Whose words these are stands before them.
      all.append(text("From the plugin's checks, not checked by the helper. They can be wrong.", 11, .regular, .secondaryLabelColor, width: inner - 56))
      all += lines(sheet.pluginWarnings)
    }
    let content = row([sign, column(all, 3)], 8, .top)
    let b = NSBox()
    b.boxType = .custom
    b.titlePosition = .noTitle
    b.cornerRadius = 8
    b.borderWidth = 1
    b.fillColor = .systemOrange.withAlphaComponent(0.12)
    b.borderColor = .systemOrange.withAlphaComponent(0.45)
    b.contentViewMargins = .zero
    content.translatesAutoresizingMaskIntoConstraints = false
    b.addSubview(content)
    NSLayoutConstraint.activate([
      b.widthAnchor.constraint(equalToConstant: inner),
      content.topAnchor.constraint(equalTo: b.topAnchor, constant: 10), content.bottomAnchor.constraint(equalTo: b.bottomAnchor, constant: -10),
      content.leadingAnchor.constraint(equalTo: b.leadingAnchor, constant: 10), content.trailingAnchor.constraint(lessThanOrEqualTo: b.trailingAnchor, constant: -10),
    ])
    return b
  }

  private func foot(_ inner: CGFloat) -> NSView {
    let no = button(sheet.no, #selector(refuse))
    no.keyEquivalent = "\u{1b}"
    password = button("Use Password…", #selector(usePassword))
    // The size Apple's `.regular` control has.
    sensor.widthAnchor.constraint(equalToConstant: 64).isActive = true
    sensor.heightAnchor.constraint(equalToConstant: 64).isActive = true
    let note = text(sheet.note, 11, .regular, .secondaryLabelColor, width: 200)
    for l in [status, note] { l.alignment = .right; l.preferredMaxLayoutWidth = 200 }
    let f = row([no, password, NSView(), column(sheet.note.isEmpty ? [status] : [status, note], 2, .trailing), sensor], 10)
    f.widthAnchor.constraint(equalToConstant: inner).isActive = true
    return f
  }

  /// What stays under the notch while macOS asks for the password. A click brings the card back, to read it again.
  private func bar() -> NSView {
    let lock = symbol("lock.fill", 12, .semibold, nil)
    lock.contentTintColor = .controlAccentColor
    let b = Bar(views: [lock, text(sheet.secret, 12, .bold), text("Type your Mac password", 12, .regular, .secondaryLabelColor)])
    b.spacing = 8
    b.click = { [weak self] in self?.island?.setSlim(false) }
    return b
  }
  private final class Bar: NSStackView {
    var click: () -> Void = {}
    override func mouseDown(with event: NSEvent) { click() }
    override func hitTest(_ p: NSPoint) -> NSView? { super.hitTest(p) == nil ? nil : self }
  }

  private func center(_ v: NSView) {
    v.translatesAutoresizingMaskIntoConstraints = false
    sensor.addSubview(v)
    NSLayoutConstraint.activate([v.centerXAnchor.constraint(equalTo: sensor.centerXAnchor), v.centerYAnchor.constraint(equalTo: sensor.centerYAnchor)])
  }

  // MARK: The answer

  private func end(_ result: Int64) {
    guard !done else { return }
    // Taken before hide(): hiding makes the window resign key, and disarm() would invalidate an accepted touch.
    let ctx = context
    context = nil
    steady = []
    hide(answered: result >= 0)
    if result <= 0 { ctx?.invalidate() }
    finish(result)
  }
  private func accepted(_ ctx: LAContext) { end(Touches.keep(ctx)) }
  /// The card was made for the screen it was shown on: on another size a part of it could be out of sight.
  /// macOS also tells of changes that move nothing, such as brighter colours.
  @objc private func screenChanged() {
    if window.screen.map(Place.of) != place { end(-2) }
  }

  /// How long the card must have been in plain sight before a finger counts: one that still rests on the sensor from
  /// another question must not answer this one. Longer than the card takes to unfold.
  private static let settle = 1.0
  private var waiting: String { box.isUnread ? "Scroll to the end first" : "One moment…" }

  private var isSettled: Bool { seen.map { Date().timeIntervalSince($0) >= AskPanel.settle } ?? false }
  /// The strip holds the level.
  private var isCovered: Bool { Cover.isOver(page, above: place.strip) }

  /// Looks again until the card closes, at random intervals: another window could flash between looks of an even beat.
  private func watch() {
    guard !done else { return }
    if !isPassword { check() }
    DispatchQueue.main.asyncAfter(deadline: .now() + Double.random(in: 0.05...0.2)) { [weak self] in self?.watch() }
  }

  /// The only place that turns Touch ID and the password on.
  private func check() {
    guard window.isKeyWindow, NSApp.isActive else { return disarm("Click here to turn Touch ID back on") }
    guard !isCovered else { return disarm("Another window covers this one") }
    if seen == nil {
      seen = Date()
      status.stringValue = waiting
    }
    password.isEnabled = isSettled && !box.isUnread
    if isSettled { arm() }
  }
  @objc private func refuse() { end(0) }

  private func arm() {
    // Nothing allows what was not read to its end.
    guard !done, !isPassword, !box.isUnread, context == nil, let access = Enclave.access() else { return }
    let ctx = LAContext()
    context = ctx
    let view = LAAuthenticationView(context: ctx, controlSize: .regular)
    sensor.subviews.forEach { $0.removeFromSuperview() }
    center(view)
    status.stringValue = sheet.hint
    ctx.evaluateAccessControl(access, operation: .useKeyKeyExchange, localizedReason: sheet.reason) { ok, _ in
      DispatchQueue.main.async {
        guard self.context === ctx, !self.done else { return }
        if ok {
          guard !self.isCovered else { return self.disarm("Another window covers this one") }
          return self.accepted(ctx)
        }
        self.steady = []
        self.status.stringValue = "Touch ID is not available here. Use your password."
      }
    }
    // It adds its inner views a moment later.
    DispatchQueue.main.asyncAfter(deadline: .now() + 0.2) { if self.context === ctx { self.keepSteady(view, ctx) } }
  }

  /// Apple's control dims itself to half for one frame every second, as if it were off (macOS 27.0). It stays lit while our
  /// own question is open; when that ends, the dimming shows again and means what it says.
  private func keepSteady(_ view: NSView, _ ctx: LAContext) {
    func below(_ v: NSView) -> [NSView] { v.subviews + v.subviews.flatMap(below) }
    steady = below(view).map {
      $0.observe(\.alphaValue, options: [.new]) { [weak self] v, change in
        if let a = change.newValue, a < 1, let self, self.context === ctx { v.alphaValue = 1 }
      }
    }
  }

  /// A finger resting on the sensor while another window is in front must not approve anything.
  private func disarm(_ why: String) {
    guard !done else { return }
    let c = context
    context = nil
    seen = nil
    steady = []
    password.isEnabled = false
    c?.invalidate()
    if !isPassword, !box.isUnread { status.stringValue = why }
  }

  @objc private func usePassword() {
    guard !done, !isPassword, !box.isUnread, isSettled, !isCovered, let access = Enclave.passwordOnly() else { return }
    isPassword = true
    disarm("")
    // Under macOS's own box.
    window.level = .statusBar
    status.stringValue = "Type your Mac password"
    island?.setSlim(true)
    let ctx = LAContext()
    context = ctx
    ctx.evaluateAccessControl(access, operation: .useKeyKeyExchange, localizedReason: sheet.reason) { ok, _ in
      DispatchQueue.main.async {
        guard self.context === ctx, !self.done else { return }
        if ok { return self.accepted(ctx) }
        self.isPassword = false
        self.context = nil
        self.island?.setSlim(false)
        self.window.level = .screenSaver
        Focus.take()
        self.window.makeKeyAndOrderFront(nil)
      }
    }
  }

  func windowDidResignKey(_ n: Notification) { if !isPassword { disarm("Click here to turn Touch ID back on") } }
}
