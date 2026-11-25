use did_chat_integration::MatrixIntegration;
use std::sync::Arc;

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let integration = MatrixIntegration::from_environment()?;
    match std::env::args().nth(1).as_deref() {
        None => did_login::provider::serve(Some(Arc::new(integration))).await,
        Some("bootstrap-local-operator") => integration
            .bootstrap_operator()
            .await
            .map_err(|_| "local operator bootstrap failed".into()),
        _ => Err("unknown provider command".into()),
    }
}
