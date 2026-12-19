import Darwin
import Foundation
import Security

/// Who is on the other side of a socket, and which Claude session started it.
enum Peer {
  /// Claude Code, as Anthropic signs it.
  static let claude = requirement(
    "anchor apple generic and certificate leaf[subject.OU] = \"Q6L2SF6YDW\" and identifier \"com.anthropic.claude-code\"")

  static func requirement(_ text: String) -> SecRequirement? {
    var r: SecRequirement?
    return SecRequirementCreateWithString(text as CFString, [], &r) == errSecSuccess ? r : nil
  }

  static func token(_ fd: Int32) -> audit_token_t? {
    var t = audit_token_t()
    var size = socklen_t(MemoryLayout<audit_token_t>.size)
    // SOL_LOCAL, LOCAL_PEERTOKEN
    return getsockopt(fd, 0, 0x006, &t, &size) == 0 && size == socklen_t(MemoryLayout<audit_token_t>.size) ? t : nil
  }

  static func code(_ attributes: [CFString: Any]) -> SecCode? {
    var c: SecCode?
    return SecCodeCopyGuestWithAttributes(nil, attributes as CFDictionary, [], &c) == errSecSuccess ? c : nil
  }

  static func selfStatic() -> SecStaticCode? {
    var me: SecCode?, still: SecStaticCode?
    guard SecCodeCopySelf([], &me) == errSecSuccess, let me, SecCodeCopyStaticCode(me, [], &still) == errSecSuccess else { return nil }
    return still
  }

  /// What this program itself is signed as: the same identifier and the same certificate.
  static let own: SecRequirement? = {
    var r: SecRequirement?
    guard let still = selfStatic(), SecCodeCopyDesignatedRequirement(still, [], &r) == errSecSuccess else { return nil }
    return r
  }()

  /// The file a running program came from.
  static func path(_ c: SecCode) -> String? {
    var still: SecStaticCode?, url: CFURL?
    guard SecCodeCopyStaticCode(c, [], &still) == errSecSuccess, let still, SecCodeCopyPath(still, [], &url) == errSecSuccess else { return nil }
    return (url as URL?)?.resolvingSymlinksInPath().path
  }

  /// Only an administrator can write where this program is installed, so a copy kept from before an update is somewhere
  /// else. It is signed like this one, and what an update closed is still open in it.
  static let ownPath: String? = {
    var me: SecCode?
    guard SecCodeCopySelf([], &me) == errSecSuccess, let me else { return nil }
    return path(me)
  }()

  static func isSigned() -> Bool {
    var info: CFDictionary?, me: SecCode?
    guard SecCodeCopySelf([], &me) == errSecSuccess, let me, SecCodeCheckValidity(me, [], own) == errSecSuccess,
      let still = selfStatic(), SecCodeCopySigningInformation(still, SecCSFlags(rawValue: kSecCSSigningInformation), &info) == errSecSuccess,
      let info = info as? [CFString: Any], let flags = info[kSecCodeInfoFlags] as? UInt32,
      let certificates = info[kSecCodeInfoCertificates] as? [SecCertificate]
    else { return false }
    // Not ad-hoc (0x2), and with the hardened runtime (0x10000) that keeps other programs out of its memory.
    return flags & 0x2 == 0 && flags & 0x10000 != 0 && !certificates.isEmpty
  }

  static func process(_ pid: pid_t) -> proc_bsdinfo? {
    var i = proc_bsdinfo()
    let size = Int32(MemoryLayout<proc_bsdinfo>.size)
    return proc_pidinfo(pid, PROC_PIDTBSDINFO, 0, &i, size) == size ? i : nil
  }

  static func started(_ i: proc_bsdinfo) -> UInt64 { i.pbi_start_tvsec * 1_000_000 + i.pbi_start_tvusec }

  /// The nearest Claude Code process above `pid`.
  static func session(above pid: pid_t) -> (pid_t, UInt64)? {
    var pid = pid
    for _ in 0..<64 {
      guard pid > 1, let i = process(pid) else { return nil }
      if let claude, let c = code([kSecGuestAttributePid: pid]), SecCodeCheckValidity(c, [], claude) == errSecSuccess {
        // Read again: the id must still belong to the process that was checked.
        guard let again = process(pid), started(again) == started(i) else { return nil }
        return (pid, started(i))
      }
      pid = pid_t(i.pbi_ppid)
    }
    return nil
  }
}

/// 1 when the peer is this same signed program, from the same file. Fills in its process id.
@_cdecl("ss_peer")
public func ssPeer(_ fd: Int32, _ pid: UnsafeMutablePointer<Int32>) -> Int32 {
  guard var t = Peer.token(fd), let own = Peer.own else { return 0 }
  pid.pointee = Int32(bitPattern: t.val.5)
  let data = Data(bytes: &t, count: MemoryLayout<audit_token_t>.size)
  guard let c = Peer.code([kSecGuestAttributeAudit: data]), SecCodeCheckValidity(c, [], own) == errSecSuccess,
    let file = Peer.path(c), file == Peer.ownPath
  else { return 0 }
  return 1
}

@_cdecl("ss_session")
public func ssSession(_ pid: Int32, _ outPid: UnsafeMutablePointer<Int32>, _ outStarted: UnsafeMutablePointer<UInt64>) -> Int32 {
  guard let (p, s) = Peer.session(above: pid) else { return 0 }
  outPid.pointee = p
  outStarted.pointee = s
  return 1
}

@_cdecl("ss_alive")
public func ssAlive(_ pid: Int32, _ started: UInt64) -> Int32 {
  Peer.process(pid).map { Peer.started($0) == started } == true ? 1 : 0
}

@_cdecl("ss_signed")
public func ssSigned() -> Int32 { Peer.isSigned() ? 1 : 0 }

/// The home folder the system's user database names. `HOME` is the caller's to set.
@_cdecl("ss_home")
public func ssHome(_ out: OutBytes, _ outCount: OutCount) -> Int32 {
  guard let user = getpwuid(getuid()), let home = user.pointee.pw_dir else { return 0 }
  give(Data(bytes: home, count: strlen(home)), out, outCount)
  return 1
}
