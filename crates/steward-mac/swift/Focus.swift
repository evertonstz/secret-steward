import AppKit

/// The front place, borrowed for our windows. Hiding the last window is not enough: this app would stay the active one
/// with nothing on screen, and the keyboard would go nowhere until the person clicks.
/// Main thread only.
enum Focus {
  /// The ordinary app the person used last. Never this one, which is `.regular` while the window with the secrets is
  /// open, nor the macOS password box.
  private static var before: NSRunningApplication?
  private static var pending: DispatchWorkItem?

  static func watch() {
    note(NSWorkspace.shared.frontmostApplication)
    NSWorkspace.shared.notificationCenter.addObserver(forName: NSWorkspace.didActivateApplicationNotification, object: nil, queue: .main) {
      note($0.userInfo?[NSWorkspace.applicationUserInfoKey] as? NSRunningApplication)
    }
  }

  private static func note(_ app: NSRunningApplication?) {
    if let app, app.activationPolicy == .regular, app != NSRunningApplication.current { before = app }
  }

  static func take() {
    pending?.cancel()
    NSApp.activate(ignoringOtherApps: true)
  }

  /// Call when a window goes. A person who moved to another app meanwhile stays there.
  /// It waits a moment: a touch can be followed at once by the window for a value, and activation is asynchronous, so
  /// giving back in between could send what is typed there to the other app.
  static func giveBack() {
    pending?.cancel()
    let work = DispatchWorkItem {
      // The window with the secrets is still there: it is where the person came from.
      if Browser.isOpen { return Browser.front() }
      // Out of the Dock once nothing of ours is left. After the window is gone: switching back with it open leaves it
      // behind (developer reports, macOS 14).
      NSApp.setActivationPolicy(.accessory)
      guard NSApp.isActive, let app = before else { return }
      NSApp.yieldActivation(to: app)
      app.activate(from: .current, options: [])
    }
    pending = work
    DispatchQueue.main.asyncAfter(deadline: .now() + 0.2, execute: work)
  }
}
