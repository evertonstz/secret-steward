import AppKit
import LocalAuthentication
import LocalAuthenticationEmbeddedUI

/// A question as Rust wrote it, with what this window says beside its sensor.
struct Sheet: Codable {
  let title: String
  let secret: String
  let level: String
  let askedBy: String
  let facts: [Fact]
  let findings: [Finding]
  /// The command, whole.
  let body: String?
  let detail: String
  let parts: [Part]
  let note: String
  let no: String
  let yes: String
  let needs: String
  let act: String
  let colors: [Paint]
  let hint: String
  /// How many questions wait behind this one.
  let more: Int

  /// The end of macOS's own sentence in its password box, "secret-steward is trying to …", in the language of that box.
  var reason: String {
    let isPortuguese = Bundle.preferredLocalizations(from: ["en", "pt"]).first == "pt"
    switch (act, isPortuguese) {
    case ("session", false): return "use \(secret) in this Claude session"
    case ("session", true): return "usar \(secret) nesta sessão do Claude"
    case ("change", false): return "change \(secret)"
    case ("change", true): return "alterar \(secret)"
    case ("other", false): return "do what its window says"
    case ("other", true): return "fazer o que a janela diz"
    case (_, false): return "run one command with \(secret)"
    case (_, true): return "executar um comando com \(secret)"
    }
  }
}

/// What a piece of the command is, as Rust read it. `[start, length, kind]`.
struct Paint: Codable {
  let range: NSRange, kind: String
  init(from decoder: Decoder) throws {
    var a = try decoder.unkeyedContainer()
    range = NSRange(location: try a.decode(Int.self), length: try a.decode(Int.self))
    kind = try a.decode(String.self)
  }
  func encode(to encoder: Encoder) throws {
    var a = encoder.unkeyedContainer()
    try a.encode(range.location)
    try a.encode(range.length)
    try a.encode(kind)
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

/// Shows one question and waits for a click, a finger or the Mac password (D38, D46, D80).
final class AskPanel: Panel {
  /// What ended it: a touch's number, or one of these.
  enum End { static let no: Int64 = 0, late: Int64 = -1, hidden: Int64 = -2, click: Int64 = -3 }

  private let sheet: Sheet, finish: (Int64, Filled) -> Void
  private let fields = Fields()
  private let sensor = NSView(), status: NSTextField
  private var box: CommandBox?, password: NSButton!, yes: YesButton!, no: NSButton!
  /// Writing to Claude instead of answering: the bottom row is the field, and nothing can allow the command (D103).
  private var isWriting = false
  private var write: NSButton?, send: NSButton?, answers: NSView!, writing: NSView?
  private var context: LAContext?
  private var isPassword = false
  /// A finger is needed: the question says so, or the click was not the person's.
  private var isTouch: Bool
  /// Since when the whole card can be seen and has the keyboard.
  private var seen: Date?
  private var page: NSView!, place: Place!
  private var steady: [NSKeyValueObservation] = []
  private let more = symbol("arrow.down.circle", 40, .light, "There is more below")

  init(_ sheet: Sheet, _ finish: @escaping (Int64, Filled) -> Void) {
    self.sheet = sheet
    self.finish = finish
    isTouch = sheet.needs != "click"
    status = text(sheet.hint, 13, .semibold)
  }

  /// False: there is no screen to show it on, or it does not fit: nothing may be allowed while a part is out of sight.
  func start(idle: Double, most: Double) -> Bool {
    guard let place = Place.now() else { return false }
    let wanted = sheet.body.map { CommandBox.width(of: $0) + 40 } ?? 0
    // The third button needs room beside the sensor and the password.
    let least: CGFloat = fields.hasWordsPart(sheet.parts) ? 760 : 620
    let width = min(max(least, wanted), 800, place.screen.width - 80)
    let inner = width - 40

    var rows = [head(inner)]
    if !sheet.findings.isEmpty { rows.append(findingsBox(sheet.findings, inner)) }
    if let body = sheet.body {
      let box = CommandBox(body, sheet.colors, width: inner)
      self.box = box
      let detail = text(sheet.detail, 11, .regular, .secondaryLabelColor, width: inner - 90)
      let over = row([text("Command", 11, .semibold, .secondaryLabelColor), NSView(), detail], 6, .firstBaseline)
      over.widthAnchor.constraint(equalToConstant: inner).isActive = true
      rows.append(column([over, box], 5))
    }
    if !sheet.facts.isEmpty { rows.append(column(sheet.facts.map { factRow($0, inner) }, 6)) }
    rows += fields.draw(sheet.parts, inner)
    rows += [line(inner), foot(inner)]

    // What is hidden takes no room: before anything is measured.
    for v in [password, sensor] as [NSView] { v.isHidden = !isTouch }
    yes.isHidden = isTouch
    let page = self.page(rows, width)
    self.page = page
    self.place = place
    if let box {
      // The box takes what the rest leaves of three quarters of the screen.
      let room = place.screen.height * 0.75 - place.strip - (page.fittingSize.height - box.fittingSize.height)
      box.limit(to: max(room.rounded(.down), 120))
    }
    page.layoutSubtreeIfNeeded()
    guard page.fittingSize.height + place.strip <= place.screen.height else { return false }
    fields.changed = { [weak self] in self?.update() }
    if isUnread, isTouch { center(more) }
    let waits = sheet.more == 0 ? sheet.level : "\(sheet.level)  \u{b7}  \(sheet.more) more after this"
    show(page, right: waits, bar: bar(), width: width, place: place, idle: idle, most: most) { self.end(End.late) }
    // Over other programs that live in the notch.
    window.level = .screenSaver
    if let first = fields.first { window.makeFirstResponder(first) }
    NotificationCenter.default.addObserver(self, selector: #selector(screenChanged), name: NSApplication.didChangeScreenParametersNotification, object: nil)
    update()
    // After the first layout, which is not the person scrolling.
    DispatchQueue.main.async { [self] in
      box?.watch { [weak self] in
        guard let self else { return }
        self.more.removeFromSuperview()
        self.update()
      }
      watch()
    }
    return true
  }

  // MARK: Parts

  private func head(_ inner: CGFloat) -> NSView {
    let title = text("", 15, .semibold, width: inner - 46)
    let words = NSMutableAttributedString(string: sheet.title, attributes: [.font: NSFont.systemFont(ofSize: 15, weight: .semibold), .foregroundColor: NSColor.labelColor])
    words.addAttributes(leftToRight, range: NSRange(location: 0, length: words.length))
    if !sheet.secret.isEmpty {
      let at = (sheet.title as NSString).range(of: sheet.secret)
      if at.location != NSNotFound { words.addAttribute(.foregroundColor, value: NSColor.systemYellow, range: at) }
    }
    title.attributedStringValue = words
    let key = symbol("key.fill", 20, .medium, nil)
    key.contentTintColor = .controlAccentColor
    key.widthAnchor.constraint(equalToConstant: 34).isActive = true
    let under = sheet.askedBy.isEmpty ? [] : [text("asked by \(sheet.askedBy)", 12, .regular, .secondaryLabelColor, width: inner - 46)]
    return row([key, column([title] + under, 3)], 10)
  }

  private func foot(_ inner: CGFloat) -> NSView {
    no = button(sheet.no, #selector(refuse))
    no.keyEquivalent = "\u{1b}"
    password = button("Use Password…", #selector(usePassword))
    yes = YesButton(title: sheet.yes, target: nil, action: nil)
    yes.controlSize = .large
    yes.bezelColor = .controlAccentColor
    yes.clicked = { [weak self] isHand in self?.click(isHand) }
    // The size Apple's `.regular` control has.
    sensor.widthAnchor.constraint(equalToConstant: 64).isActive = true
    sensor.heightAnchor.constraint(equalToConstant: 64).isActive = true
    let note = text(sheet.note, 11, .regular, .secondaryLabelColor, width: 200)
    for l in [status, note] {
      l.alignment = .right
      l.preferredMaxLayoutWidth = 200
      l.setContentCompressionResistancePriority(.required, for: .horizontal)
    }
    for b in [no, password] as [NSView] { b.setContentCompressionResistancePriority(.required, for: .horizontal) }
    var left: [NSView] = [no]
    if fields.wordsField != nil {
      // Beside the sensor and the password there is room for the long title only on a card of full width.
      let w = button(inner >= 720 ? "Tell Claude what to do instead…" : "Tell Claude instead…", #selector(startWriting))
      w.setContentCompressionResistancePriority(.required, for: .horizontal)
      write = w
      left.append(w)
    }
    let a = row(left + [password, NSView(), column(sheet.note.isEmpty ? [status] : [status, note], 2, .trailing), sensor, yes], 10)
    a.widthAnchor.constraint(equalToConstant: inner).isActive = true
    answers = a
    guard let field = fields.wordsField else { return a }
    // Both rows in one place of the same height: the card never changes size, and so never moves under the pointer.
    let back = button("Back", #selector(stopWriting))
    let s = button("Send to Claude", #selector(sendWords))
    s.bezelColor = .controlAccentColor
    send = s
    let over = text("The command will not run. Claude reads this instead.", 11, .regular, .secondaryLabelColor, width: inner - 260)
    let middle = column([over, field], 4)
    field.widthAnchor.constraint(equalToConstant: inner - 260).isActive = true
    let w = row([back, middle, NSView(), s], 10, .bottom)
    w.widthAnchor.constraint(equalToConstant: inner).isActive = true
    w.isHidden = true
    writing = w
    fields.sent = { [weak self] in self?.sendWords() }
    fields.back = { [weak self] in self?.stopWriting() }
    let both = NSStackView()
    both.orientation = .vertical
    both.setViews([a, w], in: .center)
    // The sensor sets the height when there is one; else the field with its line above.
    both.heightAnchor.constraint(equalToConstant: max(isTouch ? 64 : 0, w.fittingSize.height)).isActive = true
    return both
  }

  @objc private func startWriting() {
    guard !done, let field = fields.wordsField else { return }
    isWriting = true
    // Escape belongs to the field now: it goes back, it does not refuse.
    no.keyEquivalent = ""
    disarmSensor()
    answers.isHidden = true
    writing?.isHidden = false
    window.makeFirstResponder(field)
    update()
  }

  /// The words stay, for a second try.
  @objc private func stopWriting() {
    guard !done else { return }
    isWriting = false
    // The row under the pointer changed: a click or a finger meant for "Send to Claude" must not answer the yes there now.
    seen = nil
    no.keyEquivalent = "\u{1b}"
    writing?.isHidden = true
    answers.isHidden = false
    window.makeFirstResponder(nil)
    update()
  }

  @objc private func sendWords() {
    guard !done, isWriting, fields.hasWords else { return }
    end(End.no)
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
    var filled = result == End.late || result == End.hidden ? Filled() : fields.filled()
    if !isWriting { filled.words = "" }
    fields.wipe()
    hide(answered: result != End.late && result != End.hidden)
    if result <= 0 { ctx?.invalidate() }
    finish(result, filled)
  }
  private func accepted(_ ctx: LAContext) { end(Touches.keep(ctx)) }
  /// The card was made for the screen it was shown on: on another size a part of it could be out of sight.
  /// macOS also tells of changes that move nothing, such as brighter colours.
  @objc private func screenChanged() {
    if window.screen.map(Place.of) != place { end(End.hidden) }
  }

  /// How long the card must have been in plain sight before a yes counts: a finger that still rests on the sensor, or a
  /// click that was meant for what was there before, must not answer. Longer than the card takes to unfold.
  private static let settle = 1.0

  private var isUnread: Bool { box?.isUnread ?? false }
  private var isSettled: Bool { seen.map { Date().timeIntervalSince($0) >= AskPanel.settle } ?? false }
  /// The strip holds the level.
  private var isCovered: Bool { Cover.isOver(page, above: place.strip) }
  /// Everything a yes needs but the yes itself.
  private var isReady: Bool { isSettled && !isUnread && fields.hasAllItNeeds && !isWriting }

  /// Why there is no yes yet.
  private var waiting: String {
    isUnread ? "Scroll to the end first" : !fields.hasAllItNeeds ? "Type the value first" : "One moment…"
  }

  /// Looks again until the card closes, at random intervals: another window could flash between looks of an even beat.
  private func watch() {
    guard !done else { return }
    if !isPassword { check() }
    DispatchQueue.main.asyncAfter(deadline: .now() + Double.random(in: 0.05...0.2)) { [weak self] in self?.watch() }
  }

  /// Shows what can be answered now.
  private func update() {
    guard !done else { return }
    send?.isEnabled = fields.hasWords
    yes.isHidden = isTouch
    sensor.isHidden = !isTouch
    password.isHidden = !isTouch
    yes.isEnabled = isReady
    password.isEnabled = isReady
    if !isReady { disarmSensor() }
    if context == nil, !isPassword { status.stringValue = isReady ? (isTouch ? sheet.hint : "") : waiting }
  }

  /// The only place that turns Touch ID, the password and the click on.
  private func check() {
    guard window.isKeyWindow, NSApp.isActive else { return disarm(isTouch ? "Click here to turn Touch ID back on" : "Click here first") }
    guard !isCovered else { return disarm("Another window covers this one") }
    if seen == nil { seen = Date() }
    update()
    if isReady, isTouch { arm() }
  }
  @objc private func refuse() { end(End.no) }

  private func click(_ isHand: Bool) {
    guard !done, !isTouch, isReady, window.isKeyWindow, !isCovered else { return }
    if isHand { return end(End.click) }
    // Another program pressed, or a tool that changes the mouse. A finger tells them apart.
    isTouch = true
    update()
    status.stringValue = "Another program made that click. Use your finger."
  }

  private func arm() {
    // Nothing allows what was not read to its end.
    guard !done, !isPassword, isReady, context == nil, let access = Enclave.access() else { return }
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

  private func disarmSensor() {
    let c = context
    context = nil
    steady = []
    c?.invalidate()
  }
  /// A finger resting on the sensor while another window is in front must not approve anything.
  private func disarm(_ why: String) {
    guard !done else { return }
    seen = nil
    disarmSensor()
    password.isEnabled = false
    yes.isEnabled = false
    if !isPassword { status.stringValue = isUnread ? waiting : why }
  }

  @objc private func usePassword() {
    guard !done, !isPassword, isTouch, isReady, !isCovered, let access = Enclave.passwordOnly() else { return }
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

  func windowDidResignKey(_ n: Notification) { if !isPassword { disarm("Click here to go on") } }
}
