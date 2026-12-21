import Foundation

/// What this half read of a text from Rust, written again. Only the test of the boundary calls it: a field that one side
/// renamed or added makes the two texts differ. It opens no window.
/// `kind`: 0 a question, 1 the window with the secrets, 2 what the person filled in.
@_cdecl("ss_echo")
public func ssEcho(_ kind: Int32, _ json: UnsafePointer<UInt8>, _ count: Int, _ out: OutBytes, _ outCount: OutCount) -> Int32 {
  func again<T: Codable>(_: T.Type) -> Data? {
    let read: T? = sheet(json, count)
    return read.flatMap { try? JSONEncoder().encode($0) }
  }
  guard let data = kind == 0 ? again(Sheet.self) : kind == 1 ? again(Shown.self) : again(Filled.self) else { return 0 }
  give(data, out, outCount)
  return 1
}
