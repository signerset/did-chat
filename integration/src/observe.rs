use super::*;
use integration_conformance::Observe;

#[async_trait]
impl Observe for MatrixIntegration {
    async fn accepts(&self, token: &str) -> Result<bool, Failure> {
        let url = self
            .config
            .synapse_admin
            .join("/_matrix/client/v3/account/whoami")
            .map_err(|_| Failure::Unavailable)?;
        let res = self
            .http
            .get(url)
            .bearer_auth(token)
            .send()
            .await
            .map_err(|_| Failure::Unavailable)?;
        match res.status().as_u16() {
            200 => Ok(true),
            401 | 403 => Ok(false),
            _ => Err(Failure::Unavailable),
        }
    }
    async fn device_exists(&self, user: &ServiceUser, device: &DeviceId) -> Result<bool, Failure> {
        match self
            .synapse(
                Method::GET,
                &["v2", "users", &user.0, "devices", &device.0],
                None,
            )
            .await
        {
            Ok(_) => Ok(true),
            Err(Failure::Missing) => Ok(false),
            Err(e) => Err(e),
        }
    }
}
