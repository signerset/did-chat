use did_chat_integration::MatrixIntegration;
use did_login::integration::DeviceId;
use rand::{RngCore, rngs::OsRng};
use std::time::Duration;
#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let matrix = MatrixIntegration::from_environment()?;
    let name = format!("conformance-{:016x}", OsRng.next_u64());
    integration_conformance::check_with_propagation(
        &matrix,
        &name,
        &DeviceId("CONFDEVICE".into()),
        Duration::from_secs(124),
    )
    .await?;
    println!("Integration conformance passed against MAS and Synapse");
    Ok(())
}
