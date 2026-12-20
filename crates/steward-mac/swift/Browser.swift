import AppKit
import SwiftUI

// The window with the secrets (D87). It shows what the helper hands it and sends one request for each press: it decides
// nothing and holds no value. Every change is asked about in a window of its own, like one that came from Claude.

struct Rule: Decodable, Identifiable { let id: Int; let kind, text, by: String }
struct Stored: Decodable, Identifiable {
  let name, description, home, describedBy, level: String
  let rules: [Rule]
  let programs: [String]
  var id: String { name }
}
struct Grant: Decodable, Hashable { let name, key, kind: String }
struct Outside: Decodable, Identifiable {
  let name, path: String
  let isTrusted: Bool
  var id: String { name }
}
struct Checkers: Decodable { let jev: Bool; let programs: [Outside] }
struct Shown: Decodable {
  var secrets: [Stored] = []
  var grants: [Grant] = []
  var checkers = Checkers(jev: false, programs: [])
  /// Why the last change was not made.
  var message: String? = nil
}

typealias Act = @convention(c) (UnsafePointer<UInt8>, Int) -> Void

// A row is known by its id and never by `.tag`: that needs a part of Apple's compiler library which Rust does not link.
private let kinds = [("block", "Refuses"), ("ask", "Asks")]
private let levels = [("open", "No prompt"), ("session", "Once per session"), ("always", "Always ask")]
private let means = [
  "open": "Commands run with no touch", "session": "One touch, then it stays open for the session",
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
    Focus.take()
    Browser.front()
  }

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
              Text(verbatim: s.name).font(.system(.body, design: .monospaced)).lineLimit(1).truncationMode(.middle)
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
          Text(verbatim: m).foregroundStyle(.orange).frame(maxWidth: .infinity, alignment: .leading).padding([.horizontal, .top], 20)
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
  @State private var description = ""
  @State private var programs = ""
  @State private var rule = ""
  @State private var kind = "block"

  private var grants: [Grant] { model.shown.grants.filter { $0.name == secret.name } }
  private var typedPrograms: [String] { programs.split(whereSeparator: \.isWhitespace).map(String.init) }

  var body: some View {
    Form {
      Section {
        LabeledContent("Name") { Text(verbatim: secret.name).font(.system(.body, design: .monospaced)).textSelection(.enabled) }
        HStack {
          TextField("What it is for", text: $description)
          Button("Change") { model.change("edit", secret.name, ["description": description]) }
            .disabled(description == secret.description || description.isEmpty)
        }
        if secret.describedBy == "agent" { Text("These are Claude's words.").font(.caption).foregroundStyle(.secondary) }
        HStack {
          Text("Value")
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
        HStack {
          TextField("Programs", text: $programs, prompt: Text("any program")).font(.system(.body, design: .monospaced))
          Button("Change") { model.change("edit", secret.name, ["programs": typedPrograms]) }.disabled(typedPrograms == secret.programs)
        }
      }
      Section("Rules") {
        ForEach(secret.rules) { r in
          HStack(alignment: .firstTextBaseline) {
            Text(verbatim: r.by == "agent" ? "\(r.text)  (Claude's words)" : r.text)
            Spacer()
            Picker("Kind", selection: Binding(get: { r.kind }, set: { if $0 != r.kind { model.change("rule_kind", secret.name, ["id": r.id, "kind": $0]) } })) {
              ForEach(kinds, id: \.0) { Text($0.1) }
            }.labelsHidden().fixedSize()
            Button("Delete…") { model.change("rule_remove", secret.name, ["id": r.id]) }
          }
        }
        HStack {
          TextField("New rule", text: $rule, prompt: Text("what must not happen"))
          Picker("Kind", selection: $kind) {
            ForEach(kinds, id: \.0) { Text($0.1) }
          }.labelsHidden().fixedSize()
          Button("Add") { model.change("rule_add", secret.name, ["kind": kind, "text": rule]) }.disabled(rule.isEmpty)
        }
      }
      Section("Where it works") {
        LabeledContent("Added in") { Text(verbatim: secret.home) }
        ForEach(grants, id: \.self) { g in
          HStack {
            Text(verbatim: g.kind == "repo" ? "\(g.key), all worktrees" : g.key)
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
    .onAppear(perform: reset)
    .onChange(of: model.isWaiting) { _, waits in if !waits { reset() } }
  }

  private func reset() {
    description = secret.description
    programs = secret.programs.joined(separator: " ")
    rule = ""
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
              Text(verbatim: p.name)
              Text(verbatim: "\(p.path)\n\(p.isTrusted ? "Trusted: it can stop and clear a command" : "It can only stop a command")")
                .font(.caption).foregroundStyle(.secondary)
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
            Text(verbatim: folder.isEmpty ? "no folder yet" : folder).lineLimit(1).truncationMode(.middle)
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
