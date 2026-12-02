import Foundation
import DidChat

final class ProbeSigner: DeviceSigner {
    func publicJwk() throws -> String { throw ChatError.Signer }
    func sign(canonicalMessage: Data) async throws -> Signature { throw ChatError.Signer }
}

@main struct Consumer {
    static func main() async throws {
        let config = ConnectionSettings(trustedHomeserver: "http://invalid.local", discoveryNamespace: "org.oma3.chat",
            storeDirectory: FileManager.default.temporaryDirectory.path, trustedCaPem: nil,
            crossSignedSenders: nil, crossSignedRecipients: nil)
        do {
            _ = try await discover(settings: config, signer: ProbeSigner())
            fatalError("accepted insecure discovery")
        } catch ChatError.Matrix { print("Swift consumer reached Rust discovery and received its typed error") }
    }
}
