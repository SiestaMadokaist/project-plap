use crate::infras::aws_error::aws_error;
use aws_config::SdkConfig;
use aws_sdk_apigatewaymanagement::{primitives::Blob, Client};
use domain::{errors::DomainError, ws::ConnectionId};
use pkg::types::strings::URL;

use crate::application::ports::clients::push::{Delivery, PushClient};

/// API Gateway's connection management api. Who may call it is decided by IAM
/// (`execute-api:ManageConnections`), so no client of the websocket can send through it.
#[derive(Debug)]
pub struct ApiGatewayPush {
    client: Option<Client>,
}

impl ApiGatewayPush {
    /// `endpoint`: `https://<api id>.execute-api.<region>.amazonaws.com/<stage>`, if there is one
    pub fn new(config: &SdkConfig, endpoint: Option<&URL>) -> Self {
        let client = endpoint.map(|url| {
            let config = aws_sdk_apigatewaymanagement::config::Builder::from(config)
                .endpoint_url(url.0.clone())
                .build();
            Client::from_conf(config)
        });
        Self { client }
    }
}

impl PushClient for ApiGatewayPush {
    fn enabled(&self) -> bool {
        self.client.is_some()
    }

    async fn post(&self, id: &ConnectionId, data: &[u8]) -> Result<Delivery, DomainError> {
        let Some(client) = &self.client else {
            return Err(DomainError::Prerequisite("no websocket endpoint".into()));
        };
        let sent = client
            .post_to_connection()
            .connection_id(&id.0)
            .data(Blob::new(data.to_vec()))
            .send()
            .await;
        match sent {
            Ok(_) => Ok(Delivery::Sent),
            Err(e) if e.as_service_error().is_some_and(|s| s.is_gone_exception()) => {
                Ok(Delivery::Gone)
            }
            Err(e) => Err(DomainError::Disconnected(aws_error(e))),
        }
    }
}
