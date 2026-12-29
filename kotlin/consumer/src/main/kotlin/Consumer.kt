import kotlinx.coroutines.runBlocking
import org.didchat.core.ChatException
import org.didchat.core.Signature
import org.didchat.core.SignInKind
import java.io.File
import org.didchat.core.ConnectionSettings
import org.didchat.core.DeviceSigner
import org.didchat.core.DeviceSignerException
import org.didchat.core.Messenger
import org.didchat.core.discover

suspend fun sendTagged(chat: Messenger, room: String, body: String, ids: List<String>): String =
    chat.sendTextWithMentions(room, body, ids)

suspend fun openStored(config: ConnectionSettings, signer: DeviceSigner, account: String): Messenger =
    discover(config, signer).resume(account)

private const val ED25519 = """{"kty":"OKP","crv":"Ed25519","x":"11qYAYKxCrfVS_7TyWQHOg7hcvPapiMlrwIaaPcHURo"}"""
private const val P256 = """{"kty":"EC","crv":"P-256","x":"axfR8uEsQkf4vOblY6RA8ncDfYEt6zOg9KE5RdiYwpY","y":"T-NC4v4af5uO5-tKfA-eFivOM1drMV7Oy7ZAaDe_UfU"}"""

private class ProbeSigner(
    val read: () -> String = { ED25519 },
    val signature: () -> Signature = { throw DeviceSignerException.Failed() },
) : DeviceSigner {
    override fun publicJwk() = read()
    var signCalls = 0
        private set
    override suspend fun sign(canonicalMessage: ByteArray): Signature {
        signCalls++
        return signature()
    }
}

fun main() = runBlocking {
    System.getenv("DID_CHAT_CODE_VECTORS")?.let { path ->
        val lines = File(path).readLines()
        check(lines.size == 1002)
        for (line in lines) {
            val (did, expected) = line.split(" ")
            check(org.didchat.core.shortCode(did) == expected)
        }
        println("Kotlin matched both fixed codes and 1,000 random public identifiers")
    }
    val signer = ProbeSigner()
    val config = ConnectionSettings(System.getenv("DID_CHAT_ERROR_FIXTURE"), "org.oma3.chat",
        System.getenv("DID_CHAT_ERROR_STORE"), File(System.getenv("DID_CHAT_ERROR_CA")).readBytes(), null, null)
    for (status in listOf(429, 500, 501, 502, 503, 504, 599, 404)) {
        try {
            discover(config, signer)
            error("accepted a failed discovery")
        } catch (e: ChatException.SignIn) {
            check(e.kind == if (status == 404) SignInKind.MISCONFIGURED else SignInKind.TEMPORARILY_UNAVAILABLE)
            check(e.httpStatus == status.toUShort() && e.retryAfterSeconds == 13uL && e.code == null)
            check(!e.reason.contains("private fixture body"))
        }
    }
    val badDer = ProbeSigner(read = { P256 }, signature = { Signature.P256Der(byteArrayOf(0)) })
    val failures = listOf(
        ProbeSigner(signature = { throw DeviceSignerException.Unavailable() }) to SignInKind.SIGNER_UNAVAILABLE,
        ProbeSigner(read = { throw DeviceSignerException.Cancelled() }) to SignInKind.SIGNER_CANCELLED,
        ProbeSigner(signature = { throw DeviceSignerException.Misconfigured() }) to SignInKind.MISCONFIGURED,
        ProbeSigner(read = { throw DeviceSignerException.Failed() }) to SignInKind.SIGNER_FAILED,
        ProbeSigner(read = { error("private callback detail") }) to SignInKind.SIGNER_FAILED,
        badDer to SignInKind.MISCONFIGURED,
        ProbeSigner(signature = { Signature.Raw(ByteArray(64)) }) to SignInKind.MISCONFIGURED,
    )
    for ((failingSigner, expected) in failures) {
        try {
            discover(config, failingSigner).signUp(null, null, null)
            error("accepted a failed signer")
        } catch (e: ChatException.SignIn) {
            check(e.kind == expected && e.httpStatus == null && e.retryAfterSeconds == null && e.code == null)
            check(!e.reason.contains("private callback detail"))
        }
    }
    check(badDer.signCalls == 1)
    println("Kotlin consumer received structured sign-in errors from Rust")
}
