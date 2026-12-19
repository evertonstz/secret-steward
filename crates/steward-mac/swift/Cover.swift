import AppKit

/// Whether the person can see a part of our window. Another program's window can lie over it and let clicks through: ours
/// stays the one in front, and only what it shows is hidden.
enum Cover {
  /// The opacity below which a window cannot be seen. Compared with the sum of all: many faint ones hide as much as one.
  private static let faint = 0.02

  /// `above`: points over the view that count too. True also when macOS does not say.
  static func isOver(_ view: NSView, above: CGFloat) -> Bool {
    guard let window = view.window, window.windowNumber > 0, let first = NSScreen.screens.first,
      let windows = CGWindowListCopyWindowInfo([.optionOnScreenAboveWindow], CGWindowID(window.windowNumber)) as? [[String: Any]]
    else { return true }
    var part = window.convertToScreen(view.convert(view.bounds, to: nil))
    part.size.height += above
    // The window list counts from the top of the first screen.
    part.origin.y = first.frame.maxY - part.maxY
    return windows.reduce(0) { $0 + opacity($1, over: part) } > faint
  }

  private static func opacity(_ w: [String: Any], over part: NSRect) -> Double {
    guard let pid = w[kCGWindowOwnerPID as String] as? pid_t, let bounds = w[kCGWindowBounds as String] as? NSDictionary,
      let frame = CGRect(dictionaryRepresentation: bounds)
    else { return 1 }
    if pid == getpid() || isSystem(pid) || !frame.intersects(part) { return 0 }
    return w[kCGWindowAlpha as String] as? Double ?? 1
  }

  /// The pointer and the menu bar belong to a system user, whom no program of the person can become.
  private static func isSystem(_ pid: pid_t) -> Bool {
    var i = proc_bsdshortinfo()
    let size = Int32(MemoryLayout<proc_bsdshortinfo>.size)
    return proc_pidinfo(pid, PROC_PIDT_SHORTBSDINFO, 0, &i, size) == size && i.pbsi_uid != getuid()
  }
}
