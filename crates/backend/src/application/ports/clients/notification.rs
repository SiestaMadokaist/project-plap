use domain::errors::DomainError;

#[cfg_attr(test, mockall::automock)]
#[allow(async_fn_in_trait)]
pub trait NotificationClient {
    async fn notify(&self, info: &str) -> Result<(), DomainError>;
}

/// nowhere to say it: nothing is said
impl<N: NotificationClient> NotificationClient for Option<N> {
    async fn notify(&self, info: &str) -> Result<(), DomainError> {
        match self {
            Some(client) => client.notify(info).await,
            None => Ok(()),
        }
    }
}
