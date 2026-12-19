import CryptoKit
import Foundation
import LocalAuthentication

/// A sealed copy of a secret's key:
/// two bytes (length of the enclave key's blob), the blob, a one-time public key (65 bytes), the AES-GCM box.
/// The blob works only in this Mac's Secure Enclave, and only with a person present (D38).
enum Enclave {
  static let info = Data("secret-steward/lock/v1".utf8)

  static func access() -> SecAccessControl? {
    SecAccessControlCreateWithFlags(nil, kSecAttrAccessibleWhenUnlockedThisDeviceOnly, [.privateKeyUsage, .userPresence], nil)
  }

  /// For asking only, never for sealing: macOS goes straight to the password. What it approves opens a lock of `access()` too.
  static func passwordOnly() -> SecAccessControl? {
    SecAccessControlCreateWithFlags(nil, kSecAttrAccessibleWhenUnlockedThisDeviceOnly, [.privateKeyUsage, .devicePasscode], nil)
  }

  static func box(_ shared: SharedSecret, _ salt: Data) -> SymmetricKey {
    shared.hkdfDerivedSymmetricKey(using: SHA256.self, salt: salt, sharedInfo: info, outputByteCount: 32)
  }

  static func seal(_ key: Data) -> Data? {
    guard SecureEnclave.isAvailable, let access = access(),
      let lock = try? SecureEnclave.P256.KeyAgreement.PrivateKey(accessControl: access)
    else { return nil }
    let once = P256.KeyAgreement.PrivateKey()
    let blob = lock.dataRepresentation, pub = once.publicKey.x963Representation
    guard blob.count <= Int(UInt16.max), let shared = try? once.sharedSecretFromKeyAgreement(with: lock.publicKey),
      let box = try? AES.GCM.seal(key, using: box(shared, pub)).combined
    else { return nil }
    return Data([UInt8(blob.count >> 8), UInt8(blob.count & 255)]) + blob + pub + box
  }

  static func open(_ sealed: Data, _ context: LAContext) -> Data? {
    let bytes = [UInt8](sealed)
    guard bytes.count > 2 else { return nil }
    let size = Int(bytes[0]) << 8 | Int(bytes[1])
    guard bytes.count > 2 + size + 65 else { return nil }
    let blob = Data(bytes[2..<2 + size]), pub = Data(bytes[2 + size..<2 + size + 65]), box = Data(bytes[(2 + size + 65)...])
    // The context was approved already. It must never open a second prompt of its own.
    context.interactionNotAllowed = true
    guard let lock = try? SecureEnclave.P256.KeyAgreement.PrivateKey(dataRepresentation: blob, authenticationContext: context),
      let once = try? P256.KeyAgreement.PublicKey(x963Representation: pub),
      let shared = try? lock.sharedSecretFromKeyAgreement(with: once), let sealedBox = try? AES.GCM.SealedBox(combined: box)
    else { return nil }
    return try? AES.GCM.open(sealedBox, using: Enclave.box(shared, pub))
  }
}

/// Touches that macOS accepted and no lock has used yet. A number from here is the proof in an answer.
enum Touches {
  private static let guardLock = NSLock()
  private static var waiting: [Int64: LAContext] = [:]

  static func keep(_ context: LAContext) -> Int64 {
    guardLock.lock(); defer { guardLock.unlock() }
    var id: Int64
    repeat { id = Int64.random(in: 1...Int64.max) } while waiting[id] != nil
    waiting[id] = context
    // An approval that opens no lock (a change of rules) leaves its touch here.
    DispatchQueue.global().asyncAfter(deadline: .now() + 30) { Touches.take(id)?.invalidate() }
    return id
  }

  static func take(_ id: Int64) -> LAContext? {
    guardLock.lock(); defer { guardLock.unlock() }
    return waiting.removeValue(forKey: id)
  }
}

@_cdecl("ss_seal")
public func ssSeal(_ key: UnsafePointer<UInt8>, _ count: Int, _ out: UnsafeMutablePointer<UnsafeMutablePointer<UInt8>?>, _ outCount: UnsafeMutablePointer<Int>) -> Int32 {
  guard let sealed = Enclave.seal(Data(bytes: key, count: count)) else { return 0 }
  give(sealed, out, outCount)
  return 1
}

/// Uses the touch up, whether or not the lock opens.
@_cdecl("ss_open")
public func ssOpen(_ sealed: UnsafePointer<UInt8>, _ count: Int, _ touch: Int64, _ out: UnsafeMutablePointer<UnsafeMutablePointer<UInt8>?>, _ outCount: UnsafeMutablePointer<Int>) -> Int32 {
  guard let context = Touches.take(touch) else { return 0 }
  defer { context.invalidate() }
  guard let key = Enclave.open(Data(bytes: sealed, count: count), context) else { return 0 }
  give(key, out, outCount)
  return 1
}
