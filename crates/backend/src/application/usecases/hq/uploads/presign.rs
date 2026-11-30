use std::time::Duration;

use domain::{ctx::Context, errors::DomainError, storage::StoragePath};
use dto::resources::uploads::{PresignUploadPayload, PresignUploadResponse};
use pkg::{macros::trait_clients, types::time::TimestampMS};

use crate::application::ports::{
    clients::{container::HasOutputStorage, storage::StorageClient},
    usecase::UsecaseAPI,
};

const MAX_UPLOAD_SIZE: u64 = 20 * 1024 * 1024;
/// only has to cover the start of the upload, not its whole duration
const URL_TTL: Duration = Duration::from_secs(5 * 60);

trait_clients!(PresignClients, HasOutputStorage);

pub struct PresignUploadSvc<'a, C: PresignClients> {
    clients: &'a C,
    ctx: &'a Context,
    payload: PresignUploadPayload,
    now: TimestampMS,
}

impl<'a, C: PresignClients> PresignUploadSvc<'a, C> {
    pub fn new(
        clients: &'a C,
        ctx: &'a Context,
        payload: PresignUploadPayload,
        now: TimestampMS,
    ) -> Self {
        Self {
            clients,
            ctx,
            payload,
            now,
        }
    }

    fn assert_size(&self) -> Result<(), DomainError> {
        let size = self.payload.size;
        if size == 0 {
            return Err(DomainError::ValidationError(
                "size must be greater than zero".into(),
            ));
        }
        if size > MAX_UPLOAD_SIZE {
            return Err(DomainError::TransferTooLarge {
                size,
                limit: MAX_UPLOAD_SIZE,
            });
        }
        Ok(())
    }

    /// `<username>/<date>/<filename>`, laid out like the generated outputs (`SaveOutput`).
    fn store_path(&self) -> Result<StoragePath, DomainError> {
        let auth = self
            .ctx
            .auth()
            .ok_or(DomainError::NotAllowed("unauthorized".into()))?;
        let date_string = self.now.to_datestring().unwrap_or("UNKNOWN-DATE".into());
        let prefix = &self.payload.prefix;
        let path = prefix.file(&self.payload.filename);
        let s = format!("{}/{}/{}", auth.username, date_string, path);
        Ok(StoragePath(s))
    }
}

impl<C: PresignClients> UsecaseAPI<PresignUploadResponse> for PresignUploadSvc<'_, C> {
    async fn exec(&self) -> Result<PresignUploadResponse, DomainError> {
        self.assert_size()?;
        let path = self.store_path()?;
        let url = self
            .clients
            .output_storage()
            .presigned_put(&path, self.payload.size, URL_TTL)
            .await?;
        Ok(PresignUploadResponse { url, path })
    }
}

#[cfg(test)]
mod tests {
    use domain::storage::StoragePrefix;
    use pkg::{
        auth::claims::{AuthClaims, Username},
        id::{TraceFlag, TraceId},
        types::time::Timestamp,
    };

    use crate::application::ports::clients::storage::MockStorageClient;

    use super::*;

    /// 2026-11-30T00:00:00Z
    const NOW: TimestampMS = TimestampMS(1_795_996_800_000);

    struct Clients(MockStorageClient);

    impl HasOutputStorage for Clients {
        type OutputStorage = MockStorageClient;
        fn output_storage(&self) -> &Self::OutputStorage {
            &self.0
        }
    }

    fn trace_id() -> TraceId {
        TraceId::new(TraceFlag::ServerGenerated, uuid::Uuid::new_v4())
    }

    fn authorized() -> Context {
        let claims = AuthClaims {
            username: Username("alice".into()),
            sub: "0x0".into(),
            iat: Timestamp(0),
            exp: Timestamp(0),
        };
        Context::new(claims, trace_id())
    }

    async fn exec(
        clients: &Clients,
        ctx: &Context,
        size: u64,
    ) -> Result<PresignUploadResponse, DomainError> {
        let payload = PresignUploadPayload {
            size,
            prefix: StoragePrefix("output".into()),
            filename: "photo.jpg".to_string().try_into().expect("valid filename"),
        };
        PresignUploadSvc::new(clients, ctx, payload, NOW)
            .exec()
            .await
    }

    #[tokio::test]
    async fn size_at_the_limit_is_signed() -> Result<(), DomainError> {
        let mut storage = MockStorageClient::new();
        storage
            .expect_presigned_put()
            .withf(|path, size, _| {
                path.0 == "alice/2026-11-30/photo.jpg" && *size == MAX_UPLOAD_SIZE
            })
            .once()
            .returning(|_, _, _| Ok("signed".into()));

        let response = exec(&Clients(storage), &authorized(), MAX_UPLOAD_SIZE).await?;
        assert_eq!(response.url, "signed");
        assert_eq!(response.path.0, "alice/2026-11-30/photo.jpg");
        Ok(())
    }

    #[tokio::test]
    async fn size_above_the_limit_is_rejected() {
        // a mock without expectations panics if anything gets signed
        let clients = Clients(MockStorageClient::new());
        let result = exec(&clients, &authorized(), MAX_UPLOAD_SIZE + 1).await;
        assert!(matches!(result, Err(DomainError::TransferTooLarge { .. })));
    }

    #[tokio::test]
    async fn empty_file_is_rejected() {
        let clients = Clients(MockStorageClient::new());
        let result = exec(&clients, &authorized(), 0).await;
        assert!(matches!(result, Err(DomainError::ValidationError(_))));
    }

    #[tokio::test]
    async fn guest_is_rejected() {
        let clients = Clients(MockStorageClient::new());
        let result = exec(&clients, &Context::guest(trace_id()), 1).await;
        assert!(matches!(result, Err(DomainError::NotAllowed(_))));
    }
}
