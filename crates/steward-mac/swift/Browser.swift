import AppKit
import SwiftUI

// The window with the secrets (D87). It shows what the helper hands it and sends one request for each press: it decides
// nothing and holds no value. Every change is asked about in a window of its own, like one that came from Claude.

struct Rule: Codable, Identifiable { let id: Int; let kind, text, by: String }
/// `shown`: the same texts as they may be drawn. The others are for editing.
struct Stored: Codable, Identifiable {
  struct Texts: Codable { let description, programs, home: String }
  let name, level, description, describedBy: String
  let programs: [String]
  let rules: [Rule]
  let shown: Texts
  var id: String { name }
}
/// `key` goes back in a request, `shown` is drawn.
struct Grant: Codable, Hashable { let name, key, kind, shown: String }
struct Outside: Codable, Identifiable {
  let name, path: String
  let isTrusted: Bool
  var id: String { name }
}
struct Checkers: Codable { let jev: Bool; let programs: [Outside] }
struct Shown: Codable {
  var secrets: [Stored] = []
  var grants: [Grant] = []
  var checkers = Checkers(jev: false, programs: [])
  /// Why the last change was not made.
  var message: String? = nil
}

typealias Act = @convention(c) (UnsafePointer<UInt8>, Int) -> Void

// A row is known by its id and never by `.tag`: that needs a part of Apple's compiler library which Rust does not link.
private let kinds = [("block", "Block rule"), ("ask", "Ask rule")]
private let levels = [("open", "No prompt"), ("session", "Once per session"), ("always", "Always ask")]
private let means = [
  "open": "Commands run with no touch", "session": "One touch, then the secret stays open for the session",
  "always": "Every command waits for your touch",
]

final class Browser: NSObject, ObservableObject, NSWindowDelegate {
  static let one = Browser()
  @Published var shown = Shown()
  /// A request is with the helper: its question may be open now.
  @Published var isWaiting = false
  private var window: NSWindow?
  private var act: Act?

  static var isOpen: Bool { one.window?.isVisible == true }

  static func close() { one.window?.close() }

  static func front() {
    one.window?.makeKeyAndOrderFront(nil)
  }

  /// Shows the window, or what changed in the one that is open. Main thread only.
  func show(_ next: Shown, _ act: @escaping Act, opens: Bool) {
    shown = next
    isWaiting = false
    self.act = act
    guard opens else { return }
    if window == nil {
      let w = NSWindow(
        contentRect: NSRect(x: 0, y: 0, width: 820, height: 560), styleMask: [.titled, .closable, .resizable, .miniaturizable],
        backing: .buffered, defer: false)
      w.title = "secret-steward"
      w.isReleasedWhenClosed = false
      w.contentMinSize = NSSize(width: 680, height: 420)
      w.contentView = NSHostingView(rootView: BrowserView(model: self))
      w.delegate = self
      w.center()
      window = w
    }
    // In the Dock while it is open, so it can be found behind other windows. Only this window: a question must not
    // stay behind in the Dock once it is answered.
    NSApp.setActivationPolicy(.regular)
    NSApp.applicationIconImage = Browser.icon
    Focus.take()
    Browser.front()
  }

  /// Drawn here: the program is a bare file, with no bundle to hold an icon.
  static let icon: NSImage = {
    let size = NSSize(width: 512, height: 512)
    return NSImage(size: size, flipped: false) { r in
      let card = NSBezierPath(roundedRect: r.insetBy(dx: 50, dy: 50), xRadius: 92, yRadius: 92)
      NSGradient(starting: NSColor(calibratedRed: 0.20, green: 0.42, blue: 0.95, alpha: 1), ending: NSColor(calibratedRed: 0.10, green: 0.20, blue: 0.62, alpha: 1))?
        .draw(in: card, angle: -90)
      let config = NSImage.SymbolConfiguration(pointSize: 220, weight: .semibold).applying(.init(paletteColors: [.white]))
      if let key = NSImage(systemSymbolName: "key.fill", accessibilityDescription: nil)?.withSymbolConfiguration(config) {
        let k = key.size
        key.draw(in: NSRect(x: (r.width - k.width) / 2, y: (r.height - k.height) / 2, width: k.width, height: k.height))
      }
      return true
    }
  }()

  func send(_ request: [String: Any]) {
    guard !isWaiting, let act, let data = try? JSONSerialization.data(withJSONObject: request) else { return }
    isWaiting = true
    data.withUnsafeBytes { b in
      if let p = b.bindMemory(to: UInt8.self).baseAddress { act(p, b.count) }
    }
  }

  func change(_ op: String, _ name: String, _ more: [String: Any] = [:]) {
    send(["op": op, "name": name, "by": "person"].merging(more) { $1 })
  }

  func windowWillClose(_: Notification) {
    // A question on screen keeps the keyboard and the Dock: it gives both back when it is answered. Another program can
    // close this window with a quit message while a value is being typed into a question.
    guard !Panel.isAnyOpen else { return }
    DispatchQueue.main.async { Focus.giveBack() }
  }
}

private func chooseFolder(_ prompt: String) -> String? {
  let p = NSOpenPanel()
  p.canChooseDirectories = true
  p.canChooseFiles = false
  p.prompt = prompt
  return p.runModal() == .OK ? p.url?.path : nil
}

private func chooseFile(_ prompt: String) -> String? {
  let p = NSOpenPanel()
  p.prompt = prompt
  return p.runModal() == .OK ? p.url?.path : nil
}

private struct BrowserView: View {
  @ObservedObject var model: Browser
  @State private var picked: String?
  @State private var isAdding = false
  private static let checks = "/checks"

  var body: some View {
    HSplitView {
      List(selection: $picked) {
        Section("Secrets") {
          ForEach(model.shown.secrets) { s in
            VStack(alignment: .leading, spacing: 2) {
              drawn(s.name).font(.system(.body, design: .monospaced)).lineLimit(1).truncationMode(.middle)
              Text(levels.first { $0.0 == s.level }?.1 ?? s.level).font(.caption).foregroundStyle(.secondary)
            }
          }
          if model.shown.secrets.isEmpty { Text("None yet").foregroundStyle(.secondary) }
        }
        Section("Checks") { ForEach([Self.checks], id: \.self) { _ in Text("What checks a command") } }
      }
      .listStyle(.sidebar)
      .safeAreaInset(edge: .bottom) {
        Button("Add a secret…") { isAdding = true }.buttonStyle(.borderless).padding(10).frame(maxWidth: .infinity, alignment: .leading)
      }
      .frame(minWidth: 220, idealWidth: 250, maxWidth: 270)
      VStack(spacing: 0) {
        if let m = model.shown.message {
          drawn(m).foregroundStyle(.orange).frame(maxWidth: .infinity, alignment: .leading).padding([.horizontal, .top], 20)
        }
        if picked == Self.checks {
          ChecksView(model: model)
        } else if let s = model.shown.secrets.first(where: { $0.name == picked }) {
          SecretView(model: model, secret: s).id(s.name)
        } else {
          Text("Pick a secret to see what limits it.").foregroundStyle(.secondary).frame(maxWidth: .infinity, maxHeight: .infinity)
        }
      }
      .disabled(model.isWaiting)
      .frame(minWidth: 440, maxWidth: .infinity, maxHeight: .infinity)
    }
    .sheet(isPresented: $isAdding) { AddView(model: model, isOpen: $isAdding) }
    .onAppear { picked = picked ?? model.shown.secrets.first?.name }
  }
}

private struct SecretView: View {
  @ObservedObject var model: Browser
  let secret: Stored
  @State private var editing: Editing?

  /// One change per sheet, as one question per change.
  enum Editing: String, Identifiable { case description, programs, rule; var id: String { rawValue } }

  private var grants: [Grant] { model.shown.grants.filter { $0.name == secret.name } }

  var body: some View {
    Form {
      Section {
        HStack(alignment: .center, spacing: 14) {
          Image(systemName: "key.fill").font(.system(size: 20, weight: .medium)).foregroundStyle(.white)
            .frame(width: 42, height: 42).background(RoundedRectangle(cornerRadius: 10).fill(Color.accentColor.gradient))
          VStack(alignment: .leading, spacing: 3) {
            drawn(secret.name).font(.system(.title3, design: .monospaced).weight(.semibold)).textSelection(.enabled)
            Text(levels.first { $0.0 == secret.level }?.1 ?? secret.level).foregroundStyle(.secondary)
          }
        }
        .padding(.vertical, 4)
      }
      Section("What it is for") {
        HStack(alignment: .firstTextBaseline) {
          VStack(alignment: .leading, spacing: 4) {
            drawn(secret.shown.description).fixedSize(horizontal: false, vertical: true)
            if secret.describedBy == "agent" { Text("Claude's words").font(.caption).foregroundStyle(.secondary) }
          }
          Spacer()
          Button("Edit…") { editing = .description }
        }
      }
      Section("Value") {
        HStack {
          Text("Hidden. It is never shown, here or to Claude.").foregroundStyle(.secondary)
          Spacer()
          Button("Type a new one…") { model.change("edit", secret.name, ["newValue": true]) }
        }
      }
      Section("When it asks for your touch") {
        // What is set changes only when the answer comes back: the picker shows what is, not what was pressed.
        Picker("Level", selection: Binding(get: { secret.level }, set: { if $0 != secret.level { model.change("edit", secret.name, ["level": $0]) } })) {
          ForEach(levels, id: \.0) { Text($0.1) }
        }
        Text(means[secret.level] ?? "").font(.caption).foregroundStyle(.secondary)
      }
      Section("Programs that may use it") {
        HStack(alignment: .firstTextBaseline) {
          if secret.programs.isEmpty {
            Text("Any program")
          } else {
            drawn(secret.shown.programs).font(.system(.body, design: .monospaced))
          }
          Spacer()
          Button("Edit…") { editing = .programs }
        }
      }
      Section("Rules") {
        ForEach(secret.rules) { r in
          HStack(alignment: .firstTextBaseline, spacing: 10) {
            Menu {
              ForEach(kinds, id: \.0) { k in
                Button(k.1) { if k.0 != r.kind { model.change("rule_kind", secret.name, ["id": r.id, "kind": k.0]) } }
              }
            } label: {
              Text(kinds.first { $0.0 == r.kind }?.1 ?? r.kind).font(.caption.weight(.semibold))
            }
            .menuStyle(.button).buttonStyle(.bordered).tint(r.kind == "block" ? .red : .orange).fixedSize()
            VStack(alignment: .leading, spacing: 3) {
              drawn(r.text).fixedSize(horizontal: false, vertical: true)
              if r.by == "agent" { Text("Claude's words").font(.caption).foregroundStyle(.secondary) }
            }
            Spacer()
            Button("Delete…") { model.change("rule_remove", secret.name, ["id": r.id]) }
          }
        }
        if secret.rules.isEmpty { Text("No rules yet.").foregroundStyle(.secondary) }
        Button("Add a rule…") { editing = .rule }
      }
      Section("Where it works") {
        LabeledContent("Added in") { drawn(secret.shown.home) }
        ForEach(grants, id: \.self) { g in
          HStack {
            drawn(g.kind == "repo" ? "\(g.shown), all worktrees" : g.shown)
            Spacer()
            Button("Stop allowing…") {
              model.change("stop_allowing", secret.name, ["workspace": ["root": g.key, "mainRoot": g.kind == "repo" ? g.key : nil]])
            }
          }
        }
        Button("Allow in a folder…") {
          if let f = chooseFolder("Choose") { model.change("allow", secret.name, ["workspace": ["root": f]]) }
        }
      }
      Section { Button("Delete this secret…", role: .destructive) { model.change("remove", secret.name) } }
    }
    .formStyle(.grouped)
    .sheet(item: $editing) { e in
      switch e {
      case .description:
        EditSheet(title: "What \(secret.name) is for", hint: "Claude reads this to know when to use it. How it may be used goes in a rule.",
                  start: secret.description, isLong: true) { model.change("edit", secret.name, ["description": $0]) }
      case .programs:
        EditSheet(title: "Programs that may use \(secret.name)", hint: "Names or full paths, with spaces between them. Leave it empty for any program. More programs need your touch.",
                  start: secret.programs.joined(separator: " "), isLong: false, mayBeEmpty: true) {
          model.change("edit", secret.name, ["programs": $0.split(whereSeparator: \.isWhitespace).map(String.init)])
        }
      case .rule:
        RuleSheet(secret: secret.name) { text, kind in model.change("rule_add", secret.name, ["kind": kind, "text": text]) }
      }
    }
  }
}

/// A real field, with its own Save: a row of plain text and a grey button did not look like something to change.
private struct EditSheet: View {
  let title, hint, start: String
  let isLong: Bool
  var mayBeEmpty = false
  let save: (String) -> Void
  @State private var text = ""
  @Environment(\.dismiss) private var dismiss

  private var trimmed: String { text.trimmingCharacters(in: .whitespacesAndNewlines) }

  var body: some View {
    VStack(alignment: .leading, spacing: 12) {
      drawn(title).font(.headline)
      TextField("", text: $text, axis: .vertical).lineLimit(isLong ? 3...6 : 1...3).textFieldStyle(.roundedBorder)
        .font(isLong ? .body : .system(.body, design: .monospaced))
      Text(hint).font(.caption).foregroundStyle(.secondary).fixedSize(horizontal: false, vertical: true)
      HStack {
        Spacer()
        Button("Cancel") { dismiss() }.keyboardShortcut(.cancelAction)
        Button("Save") {
          dismiss()
          save(trimmed)
        }
        .keyboardShortcut(.defaultAction)
        .disabled(trimmed == start.trimmingCharacters(in: .whitespacesAndNewlines) || (!mayBeEmpty && trimmed.isEmpty))
      }
    }
    .padding(20)
    .frame(width: 480)
    .onAppear { text = start }
  }
}

private struct RuleSheet: View {
  let secret: String
  let add: (String, String) -> Void
  @State private var text = ""
  @State private var kind = "block"
  @Environment(\.dismiss) private var dismiss

  var body: some View {
    VStack(alignment: .leading, spacing: 12) {
      drawn("A new rule for \(secret)").font(.headline)
      TextField("", text: $text, prompt: Text("what must not happen, and what is fine"), axis: .vertical).lineLimit(2...5).textFieldStyle(.roundedBorder)
      Picker("What it is", selection: $kind) {
        ForEach(kinds, id: \.0) { Text($0.1) }
      }
      .pickerStyle(.segmented).fixedSize()
      Text(kind == "block" ? "A command that breaks it is refused." : "A command that breaks it waits for your yes.").font(.caption).foregroundStyle(.secondary)
      HStack {
        Spacer()
        Button("Cancel") { dismiss() }.keyboardShortcut(.cancelAction)
        Button("Add the rule") {
          dismiss()
          add(text.trimmingCharacters(in: .whitespacesAndNewlines), kind)
        }
        .keyboardShortcut(.defaultAction)
        .disabled(text.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty)
      }
    }
    .padding(20)
    .frame(width: 480)
  }
}

private struct ChecksView: View {
  @ObservedObject var model: Browser
  @State private var name = ""

  var body: some View {
    Form {
      Section("Built in") {
        HStack {
          VStack(alignment: .leading) {
            Text("Jev")
            Text(model.shown.checkers.jev ? "Settles the clear cases" : "Off: it needs a key").font(.caption).foregroundStyle(.secondary)
          }
          Spacer()
          if model.shown.checkers.jev { Button("Remove the key…") { model.change("checker_remove", "jev") } }
          Button(model.shown.checkers.jev ? "New key…" : "Type a key…") { model.send(["op": "jev_key"]) }
        }
        VStack(alignment: .leading) {
          Text("Claude")
          Text("Judges the rest and the rules, through your own Claude Code").font(.caption).foregroundStyle(.secondary)
        }
      }
      Section("Programs of yours") {
        ForEach(model.shown.checkers.programs) { p in
          HStack {
            VStack(alignment: .leading) {
              drawn(p.name)
              drawn(p.path).font(.caption).foregroundStyle(.secondary)
              Text(p.isTrusted ? "Trusted: it can stop and clear a command" : "It can only stop a command").font(.caption).foregroundStyle(.secondary)
            }
            Spacer()
            if !p.isTrusted { Button("Trust…") { model.change("checker_trust", p.name) } }
            Button("Remove…") { model.change("checker_remove", p.name) }
          }
        }
        HStack {
          TextField("Name", text: $name, prompt: Text("a short name"))
          Button("Choose its program…") {
            if let f = chooseFile("Choose") { model.change("checker_add", name, ["path": f]) }
          }.disabled(name.isEmpty)
        }
      }
    }
    .formStyle(.grouped)
  }
}

private struct AddView: View {
  @ObservedObject var model: Browser
  @Binding var isOpen: Bool
  @State private var name = ""
  @State private var description = ""
  @State private var folder = ""

  var body: some View {
    VStack(alignment: .leading, spacing: 14) {
      Text("Add a secret").font(.headline)
      Form {
        TextField("Name", text: $name, prompt: Text("GITHUB_TOKEN"))
        TextField("What it is for", text: $description)
        LabeledContent("Works in") {
          HStack {
            drawn(folder.isEmpty ? "no folder yet" : folder).lineLimit(1).truncationMode(.middle)
            Button("Choose…") { if let f = chooseFolder("Choose") { folder = f } }
          }
        }
      }
      Text("The next window asks for the value and when it needs your touch.").font(.caption).foregroundStyle(.secondary)
      HStack {
        Spacer()
        Button("Cancel") { isOpen = false }.keyboardShortcut(.cancelAction)
        Button("Continue") {
          isOpen = false
          model.send(["op": "add", "base": name, "description": description, "home": folder, "by": "person"])
        }.disabled(name.isEmpty || description.isEmpty || folder.isEmpty)
      }
    }
    .padding(20)
    .frame(width: 460)
  }
}

/// `opens`: bring the window up. Without it, only an open window changes.
@_cdecl("ss_browse")
func browse(_ json: UnsafePointer<UInt8>, _ count: Int, _ opens: Int32, _ act: @escaping Act) -> Int32 {
  guard let next: Shown = sheet(json, count) else { return 0 }
  DispatchQueue.main.async { Browser.one.show(next, act, opens: opens == 1) }
  return 1
}

@_cdecl("ss_browsing")
func browsing() -> Int32 {
  DispatchQueue.main.sync { Browser.isOpen ? 1 : 0 }
}
