import Foundation

public typealias OutBytes = UnsafeMutablePointer<UnsafeMutablePointer<UInt8>?>
public typealias OutCount = UnsafeMutablePointer<Int>

/// Hands bytes to Rust, which gives them back to `ss_free`.
func give(_ data: Data, _ out: OutBytes, _ count: OutCount) {
  let p = UnsafeMutablePointer<UInt8>.allocate(capacity: max(data.count, 1))
  data.copyBytes(to: p, count: data.count)
  out.pointee = p
  count.pointee = data.count
}

@_cdecl("ss_free")
public func ssFree(_ p: UnsafeMutablePointer<UInt8>?, _ count: Int) {
  guard let p else { return }
  memset_s(p, count, 0, count)
  p.deallocate()
}
