import AppKit

/// The black shape our windows live in. It grows out of the notch, or out of the screen's top edge where there is none:
/// flat against the edge, curving out into it, round below. The view is larger than the shape, for its shadow and bounce.
final class Island: NSView {
  /// Room around the shape.
  static let air: CGFloat = 46

  private let strip: CGFloat, gap: CGFloat, hasNotch: Bool
  private let body: NSSize
  private let black = CAShapeLayer(), cut = CAShapeLayer()
  private let page = NSView()
  private let bar: NSView
  private(set) var isSlim = false

  /// `strip`: the height beside the notch, where `left` and `right` go. `bar`: what stays visible when it is slim.
  init(_ content: NSView, body: NSSize, left: NSView, right: NSView, bar: NSView, place: Place) {
    self.body = body
    self.bar = bar
    (strip, gap, hasNotch) = (place.strip, place.gap, place.hasNotch)
    super.init(frame: NSRect(x: 0, y: 0, width: body.width + 2 * Island.air, height: body.height + Island.air))
    wantsLayer = true
    black.fillColor = NSColor.black.cgColor
    black.shadowColor = NSColor.black.cgColor
    black.shadowOpacity = 0.45
    black.shadowRadius = 16
    black.shadowOffset = CGSize(width: 0, height: -5)
    layer!.addSublayer(black)
    page.frame = bounds
    page.autoresizingMask = [.width, .height]
    page.wantsLayer = true
    page.layerUsesCoreImageFilters = true
    page.layer!.mask = cut
    addSubview(page)
    for v in [content, left, right] { page.addSubview(v); v.translatesAutoresizingMaskIntoConstraints = false }
    bar.translatesAutoresizingMaskIntoConstraints = false
    bar.isHidden = true
    addSubview(bar)
    let middle = strip / 2 + 1
    NSLayoutConstraint.activate([
      content.topAnchor.constraint(equalTo: page.topAnchor, constant: strip), content.centerXAnchor.constraint(equalTo: page.centerXAnchor),
      left.centerYAnchor.constraint(equalTo: page.topAnchor, constant: middle), left.leadingAnchor.constraint(equalTo: page.leadingAnchor, constant: Island.air + 20),
      right.centerYAnchor.constraint(equalTo: page.topAnchor, constant: middle), right.trailingAnchor.constraint(equalTo: page.trailingAnchor, constant: -Island.air - 20),
      bar.topAnchor.constraint(equalTo: topAnchor, constant: strip), bar.centerXAnchor.constraint(equalTo: centerXAnchor),
      bar.heightAnchor.constraint(equalToConstant: 44),
    ])
  }
  required init?(coder: NSCoder) { nil }

  // MARK: Shapes. All have the same number of points, so that one can turn into another.

  private func shape(_ w: CGFloat, _ h: CGFloat, flare t: CGFloat, round b: CGFloat) -> CGPath {
    let x0 = bounds.midX - w / 2, x1 = bounds.midX + w / 2, top = bounds.maxY, y = bounds.maxY - h
    let k: CGFloat = 0.6, p = CGMutablePath()
    // Above the edge too, so that a bounce never shows a gap there.
    p.move(to: CGPoint(x: x0 - t, y: top + 40))
    p.addLine(to: CGPoint(x: x0 - t, y: top))
    p.addCurve(to: CGPoint(x: x0, y: top - t), control1: CGPoint(x: x0 - t + t * k, y: top), control2: CGPoint(x: x0, y: top - t + t * k))
    p.addLine(to: CGPoint(x: x0, y: y + b))
    p.addCurve(to: CGPoint(x: x0 + b, y: y), control1: CGPoint(x: x0, y: y + b - b * k), control2: CGPoint(x: x0 + b - b * k, y: y))
    p.addLine(to: CGPoint(x: x1 - b, y: y))
    p.addCurve(to: CGPoint(x: x1, y: y + b), control1: CGPoint(x: x1 - b + b * k, y: y), control2: CGPoint(x: x1, y: y + b - b * k))
    p.addLine(to: CGPoint(x: x1, y: top - t))
    p.addCurve(to: CGPoint(x: x1 + t, y: top), control1: CGPoint(x: x1, y: top - t + t * k), control2: CGPoint(x: x1 + t - t * k, y: top))
    p.addLine(to: CGPoint(x: x1 + t, y: top + 40))
    p.closeSubpath()
    return p
  }
  private var full: CGPath { shape(body.width, body.height, flare: 18, round: 30) }
  private var slim: CGPath { shape(max(gap + 60, bar.fittingSize.width + 48), strip + 46, flare: 12, round: 20) }
  private var closed: CGPath { hasNotch ? shape(gap, strip, flare: 6, round: 10) : shape(gap, 0.5, flare: 0.1, round: 0.1) }

  // MARK: Movement

  private var isStill: Bool { NSWorkspace.shared.accessibilityDisplayShouldReduceMotion }

  /// A spring as designers give it: how long it takes, and how much it overshoots.
  private func move(from: CGPath, to: CGPath, _ response: Double, bounce: Double) {
    for l in [black, cut] {
      l.removeAllAnimations()
      l.path = to
      if isStill { continue }
      let a = CASpringAnimation(keyPath: "path")
      a.mass = 1
      a.stiffness = pow(2 * .pi / response, 2)
      a.damping = 4 * .pi * (1 - bounce) / response
      a.duration = a.settlingDuration
      a.fromValue = from
      a.toValue = to
      l.add(a, forKey: "shape")
    }
  }
  private var now: CGPath { black.presentation()?.path ?? black.path ?? closed }

  /// The page comes out of a blur while the shape grows, and goes back into it.
  private func show(_ isIn: Bool, _ time: Double, after: Double = 0) {
    let l = page.layer!
    page.isHidden = false
    l.removeAnimation(forKey: "show")
    if isStill { page.isHidden = !isIn; return }
    let small = CATransform3DTranslate(CATransform3DScale(CATransform3DMakeTranslation(bounds.midX, bounds.maxY, 0), 0.92, 0.82, 1), -bounds.midX, -bounds.maxY, 0)
    if let blur = CIFilter(name: "CIGaussianBlur", parameters: ["inputRadius": isIn ? 0 : 12]) {
      blur.name = "blur"
      l.filters = [blur]
    }
    func step(_ key: String, _ out: Any, _ full: Any) -> CABasicAnimation {
      let a = CABasicAnimation(keyPath: key)
      (a.fromValue, a.toValue) = isIn ? (out, full) : (full, out)
      return a
    }
    let g = CAAnimationGroup()
    g.animations = [step("opacity", 0, 1), step("transform", small, CATransform3DIdentity), step("filters.blur.inputRadius", 12, 0)]
    g.duration = time
    g.beginTime = CACurrentMediaTime() + after
    g.fillMode = .both
    g.isRemovedOnCompletion = isIn
    g.timingFunction = CAMediaTimingFunction(controlPoints: 0.16, 1, 0.3, 1)
    l.add(g, forKey: "show")
    shown += 1
    let mine = shown
    DispatchQueue.main.asyncAfter(deadline: .now() + time + after + 0.05) {
      guard mine == self.shown else { return }
      l.filters = nil
      // Buttons that cannot be seen must not be clicked.
      if !isIn { self.page.isHidden = true }
    }
  }
  private var shown = 0

  func open() {
    move(from: closed, to: full, 0.42, bounce: 0.28)
    show(true, 0.45, after: 0.08)
  }

  /// Down to one line under the notch, or back.
  func setSlim(_ slim: Bool) {
    guard slim != isSlim else { return }
    isSlim = slim
    let from = now
    if slim {
      show(false, 0.16)
      move(from: from, to: self.slim, 0.38, bounce: 0.15)
      bar.isHidden = false
      bar.alphaValue = 0
      NSAnimationContext.runAnimationGroup { $0.duration = isStill ? 0 : 0.35; bar.animator().alphaValue = 1 }
    } else {
      bar.isHidden = true
      move(from: from, to: full, 0.42, bounce: 0.2)
      show(true, 0.4, after: 0.06)
    }
  }

  func close(_ then: @escaping () -> Void) {
    if isStill { return then() }
    let from = now
    bar.isHidden = true
    if !isSlim { show(false, 0.16) }
    move(from: from, to: closed, 0.34, bounce: 0)
    DispatchQueue.main.asyncAfter(deadline: .now() + 0.36, execute: then)
  }
}

/// Where a screen lets a window come out.
struct Place: Equatable {
  let screen: NSRect, strip: CGFloat, gap: CGFloat, hasNotch: Bool

  /// The screen the person works on: the one with the active window.
  static func now() -> Place? {
    (NSScreen.main ?? NSScreen.screens.first).map(of)
  }

  static func of(_ s: NSScreen) -> Place {
    if let l = s.auxiliaryTopLeftArea, let r = s.auxiliaryTopRightArea, r.minX > l.maxX {
      return Place(screen: s.frame, strip: s.safeAreaInsets.top, gap: r.minX - l.maxX, hasNotch: true)
    }
    return Place(screen: s.frame, strip: max(s.frame.maxY - s.visibleFrame.maxY, 24), gap: 160, hasNotch: false)
  }
}
