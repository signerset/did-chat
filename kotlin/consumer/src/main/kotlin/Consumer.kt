import org.didchat.core.ConnectionSettings
import org.didchat.core.DeviceSigner
import org.didchat.core.Messenger
import org.didchat.core.discover

suspend fun openStored(config: ConnectionSettings, signer: DeviceSigner, account: String): Messenger =
    discover(config, signer).resume(account)
