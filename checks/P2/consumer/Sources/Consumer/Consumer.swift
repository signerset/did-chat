import Foundation
import DidChat

private let publicKey = #"{"kty":"OKP","crv":"Ed25519","x":"11qYAYKxCrfVS_7TyWQHOg7hcvPapiMlrwIaaPcHURo"}"#

final class ProbeSigner: DeviceSigner {
    let read: @Sendable () throws -> String
    let signature: @Sendable () throws -> Signature

    init(read: @escaping @Sendable () throws -> String = { publicKey },
         signature: @escaping @Sendable () throws -> Signature = { throw DeviceSignerError.Failed }) {
        self.read = read
        self.signature = signature
    }
    func publicJwk() throws -> String { try read() }
    func sign(canonicalMessage: Data) async throws -> Signature { try signature() }
}

@main struct Consumer {
    static func main() async throws {
        let config = ConnectionSettings(trustedHomeserver: "http://invalid.local", discoveryNamespace: "org.oma3.chat",
            storeDirectory: FileManager.default.temporaryDirectory.path, trustedCaPem: nil,
            crossSignedSenders: nil, crossSignedRecipients: nil)
        do {
            _ = try await discover(settings: config, signer: ProbeSigner())
            fatalError("accepted insecure discovery")
        } catch ChatError.SignIn(let kind, let status, let delay, let code, _) {
            precondition(kind == .misconfigured && status == nil && delay == nil && code == nil)
        }
        if let base = ProcessInfo.processInfo.environment["DID_CHAT_ERROR_FIXTURE"],
           let ca = ProcessInfo.processInfo.environment["DID_CHAT_ERROR_CA"],
           let store = ProcessInfo.processInfo.environment["DID_CHAT_ERROR_STORE"] {
            let settings = ConnectionSettings(trustedHomeserver: base, discoveryNamespace: "org.oma3.chat",
                storeDirectory: store, trustedCaPem: try Data(contentsOf: URL(fileURLWithPath: ca)),
                crossSignedSenders: nil, crossSignedRecipients: nil)
            let untrusted = ConnectionSettings(trustedHomeserver: base, discoveryNamespace: settings.discoveryNamespace,
                storeDirectory: config.storeDirectory, trustedCaPem: nil,
                crossSignedSenders: nil, crossSignedRecipients: nil)
            do {
                _ = try await discover(settings: untrusted, signer: ProbeSigner())
                fatalError("accepted an untrusted TLS certificate")
            } catch ChatError.SignIn(let kind, let status, _, _, _) {
                precondition(kind == .misconfigured && status == nil)
            }
            for expected: UInt16 in [429, 500, 501, 502, 503, 504, 599, 404] {
                do {
                    _ = try await discover(settings: settings, signer: ProbeSigner())
                    fatalError("accepted a failed discovery")
                } catch ChatError.SignIn(let kind, let status, let delay, let code, let reason) {
                    precondition(status == expected && delay == 13 && code == nil, "expected HTTP \(expected), got \(kind), \(String(describing: status)), \(String(describing: delay)) (\(reason))")
                    precondition(kind == (expected == 404 ? .misconfigured : .temporarilyUnavailable))
                    precondition(!reason.contains("private fixture body"))
                }
            }
            let failures: [(ProbeSigner, SignInKind)] = [
                (ProbeSigner(read: { throw DeviceSignerError.Unavailable }), .signerUnavailable),
                (ProbeSigner(signature: { throw DeviceSignerError.Cancelled }), .signerCancelled),
                (ProbeSigner(read: { throw DeviceSignerError.Misconfigured }), .misconfigured),
                (ProbeSigner(signature: { throw DeviceSignerError.Failed }), .signerFailed),
                (ProbeSigner(signature: { throw NSError(domain: "private callback detail", code: 1) }), .signerFailed),
                (ProbeSigner(read: { "{" }), .misconfigured),
                (ProbeSigner(read: { "{}" }), .misconfigured),
                (ProbeSigner(signature: { .raw(bytes: Data(count: 5)) }), .misconfigured),
                (ProbeSigner(signature: { .raw(bytes: Data(count: 64)) }), .misconfigured),
                (ProbeSigner(signature: { .p256Der(bytes: Data()) }), .misconfigured),
            ]
            for (signer, expected) in failures {
                do {
                    let handle = try await discover(settings: settings, signer: signer)
                    _ = try await handle.signUpWhenAdmitted(username: nil, label: nil)
                    fatalError("accepted a failed signer")
                } catch ChatError.SignIn(let kind, let status, let delay, let code, let reason) {
                    precondition(kind == expected && status == nil && delay == nil && code == nil, "expected \(expected), got \(kind) (\(reason)), HTTP \(String(describing: status))")
                    precondition(!reason.contains("private callback detail"))
                }
            }
        }
        print("Swift consumer received structured sign-in errors from Rust")
    }
}
