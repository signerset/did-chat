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

// Compare the public Swift binding against the shared Rust and independent bit-stream vectors.
// The app always uses shortCode(did:) from the shared library.
private func checkSetupCodes() {
    let fixture = "did:jwk:eyJjcnYiOiJQLTI1NiIsImt0eSI6IkVDIiwieCI6Il9jaXRlWVViMW5lQUE5eU5wNm85RmVkS1Q5WW9XZnUxLXZzM0xGWHg0WEkiLCJ5IjoiU3JoSGNYM3FBV29OQTcyMHVoSm9jOC00Wl9jZkp2T2piS2lSX1VFeXVkMCJ9"
    precondition(shortCode(did: fixture) == "JR4R-4J2H-CQVW")
    guard let path = ProcessInfo.processInfo.environment["DID_CHAT_CODE_VECTORS"] else { return }
    let lines = try! String(contentsOfFile: path, encoding: .utf8).split(separator: "\n")
    precondition(lines.count == 1002)
    for line in lines {
        let parts = line.split(separator: " ")
        precondition(shortCode(did: String(parts[0])) == parts[1])
    }
    print("Swift matched both fixed codes and 1,000 random public identifiers")
}

func sendTagged(_ chat: Messenger, room: String, body: String, ids: [String]) async throws -> String {
    try await chat.sendTextWithMentions(room: room, body: body, userIds: ids)
}

@main struct Consumer {
    static func main() async throws {
        checkSetupCodes()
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
                    _ = try await handle.signUp(username: nil, label: nil, issuerToken: nil)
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
