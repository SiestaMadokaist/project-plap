use std::time::Duration;

use domain::{ctx::Context, errors::DomainError};
use dto::resources::uploads::{
    PresignAttributedPayload, PresignUploadPayload, PresignUploadResponse,
};
use pkg::{
    auth::attribution::Attribution,
    macros::trait_clients,
    types::time::{Timestamp, TimestampMS},
};

use super::presign::presign_for;
use crate::application::ports::{
    clients::{
        attribution::AttributionSigner,
        container::{HasAttributionSigner, HasOutputStorage},
    },
    usecase::UsecaseAPI,
};

/// How long after the api made it a proof is still taken.
const ATTRIBUTION_TTL: Duration = Duration::from_secs(5 * 60);
/// How far ahead of the api's clock a proof may be.
const CLOCK_SKEW: Duration = Duration::from_secs(30);

trait_clients!(
    PresignAttributedClients,
    HasOutputStorage,
    HasAttributionSigner
);

/// `PresignUploadSvc` for a file that was made for someone else: the worker that found it
/// gives the proof from its name, and when the api made it, and the upload goes to the folder
/// of the user that proof names.
pub struct PresignAttributedSvc<'a, C: PresignAttributedClients> {
    clients: &'a C,
    ctx: &'a Context,
    payload: PresignAttributedPayload,
    now: TimestampMS,
}

impl<'a, C: PresignAttributedClients> PresignAttributedSvc<'a, C> {
    pub fn new(
        clients: &'a C,
        ctx: &'a Context,
        payload: PresignAttributedPayload,
        now: TimestampMS,
    ) -> Self {
        Self {
            clients,
            ctx,
            payload,
            now,
        }
    }

    /// Made by the api, and not too old or too new. Both refusals are `ValidationError`s: the
    /// worker sends the file to its own folder when it gets one.
    fn assert_attributed(&self) -> Result<(), DomainError> {
        let attribution = Attribution {
            username: self.payload.username.clone(),
            issued_at: self.payload.issued_at,
            mac: self.payload.signature.clone(),
        };
        if !self.clients.attribution_signer().verify(&attribution) {
            return Err(DomainError::ValidationError(
                "the attribution is not valid".into(),
            ));
        }
        let now = Timestamp(self.now.0 / 1_000);
        let age = now.0 - self.payload.issued_at.0;
        if age > ATTRIBUTION_TTL.as_secs() as i64 {
            return Err(DomainError::ValidationError(
                "the attribution has expired".into(),
            ));
        }
        if age < -(CLOCK_SKEW.as_secs() as i64) {
            return Err(DomainError::ValidationError(
                "the attribution is from the future".into(),
            ));
        }
        Ok(())
    }
}

impl<C: PresignAttributedClients> UsecaseAPI<PresignUploadResponse>
    for PresignAttributedSvc<'_, C>
{
    async fn exec(&self) -> Result<PresignUploadResponse, DomainError> {
        self.ctx
            .auth()
            .ok_or(DomainError::NotAllowed("unauthorized".into()))?;
        self.assert_attributed()?;
        let upload = PresignUploadPayload {
            size: self.payload.size,
            filename: self.payload.filename.clone(),
            prefix: self.payload.prefix.clone(),
        };
        presign_for(self.clients, &self.payload.username, self.now, &upload).await
    }
}

#[cfg(test)]
mod tests {
    use domain::storage::StoragePrefix;
    use pkg::{
        auth::claims::{AuthClaims, Username},
        id::{TraceFlag, TraceId},
    };

    use super::*;
    use crate::{
        application::ports::clients::storage::{MockStorageClient, PresignedPut},
        infras::attribution::HmacAttribution,
    };

    /// 2026-11-30T00:00:00Z
    const NOW: TimestampMS = TimestampMS(1_795_996_800_000);

    struct Clients {
        storage: MockStorageClient,
        signer: HmacAttribution,
    }

    impl HasOutputStorage for Clients {
        type OutputStorage = MockStorageClient;
        fn output_storage(&self) -> &Self::OutputStorage {
            &self.storage
        }
    }

    impl HasAttributionSigner for Clients {
        type Signer = HmacAttribution;
        fn attribution_signer(&self) -> &Self::Signer {
            &self.signer
        }
    }

    fn signer() -> HmacAttribution {
        HmacAttribution::new("a-secret-of-some-length").unwrap()
    }

    fn trace_id() -> TraceId {
        TraceId::new(TraceFlag::ServerGenerated, uuid::Uuid::new_v4())
    }

    /// the worker's own login
    fn worker() -> Context {
        let claims = AuthClaims {
            username: Username("dash-worker".into()),
            sub: "0x0".into(),
            iat: Timestamp(0),
            exp: Timestamp(0),
        };
        Context::new(claims, trace_id())
    }

    fn payload(issued_at: i64, signature: String) -> PresignAttributedPayload {
        PresignAttributedPayload {
            username: Username("alice".into()),
            issued_at: Timestamp(issued_at),
            signature,
            size: 1_000,
            filename: "clip.mp4".to_string().try_into().unwrap(),
            prefix: StoragePrefix("video".into()),
        }
    }

    fn now_secs() -> i64 {
        NOW.0 / 1_000
    }

    /// a proof alice got `ago` seconds before NOW
    fn proof(ago: i64) -> PresignAttributedPayload {
        let issued_at = now_secs() - ago;
        let mac = signer()
            .sign(&Username("alice".into()), Timestamp(issued_at))
            .mac;
        payload(issued_at, mac)
    }

    async fn exec(
        storage: MockStorageClient,
        ctx: &Context,
        payload: PresignAttributedPayload,
    ) -> Result<PresignUploadResponse, DomainError> {
        let clients = Clients {
            storage,
            signer: signer(),
        };
        PresignAttributedSvc::new(&clients, ctx, payload, NOW)
            .exec()
            .await
    }

    fn storage_that_signs() -> MockStorageClient {
        let mut storage = MockStorageClient::new();
        storage
            .expect_presigned_put()
            .withf(|path, size, _| {
                // alice's folder, not the worker's
                path.0.starts_with("alice/2026-11-30/video/")
                    && path.0.ends_with(".mp4")
                    && *size == 1_000
            })
            .once()
            .returning(|_, _, _| {
                Ok(PresignedPut {
                    url: "signed".into(),
                    headers: vec![("x-amz-acl".into(), "public-read".into())],
                })
            });
        storage
            .expect_public_url()
            .returning(|path| format!("https://cdn/{path}"));
        storage
    }

    #[tokio::test]
    async fn a_valid_proof_stores_into_the_folder_of_the_user_it_names() -> Result<(), DomainError>
    {
        let signed = exec(storage_that_signs(), &worker(), proof(10)).await?;
        assert!(signed.path.0.starts_with("alice/2026-11-30/video/"));
        assert_eq!(signed.headers["x-amz-acl"], "public-read");
        Ok(())
    }

    #[tokio::test]
    async fn the_edges_of_the_window_are_inside_it() -> Result<(), DomainError> {
        // exactly as old as allowed, and a little ahead of the clock
        exec(storage_that_signs(), &worker(), proof(300)).await?;
        exec(storage_that_signs(), &worker(), proof(-30)).await?;
        Ok(())
    }

    async fn refused(payload: PresignAttributedPayload) -> bool {
        // a storage without expectations panics if anything gets signed
        let result = exec(MockStorageClient::new(), &worker(), payload).await;
        matches!(result, Err(DomainError::ValidationError(_)))
    }

    #[tokio::test]
    async fn an_expired_or_early_proof_is_refused() {
        assert!(refused(proof(301)).await);
        assert!(refused(proof(3_600)).await);
        assert!(refused(proof(-31)).await);
    }

    #[tokio::test]
    async fn a_proof_that_was_not_made_by_the_api_is_refused() {
        // the right shape, the wrong mac
        assert!(refused(payload(now_secs(), "ab".repeat(32))).await);
        assert!(refused(payload(now_secs(), String::new())).await);
        // someone else's proof, claimed for alice
        let bob = signer().sign(&Username("bob".into()), Timestamp(now_secs()));
        assert!(refused(payload(now_secs(), bob.mac)).await);
        // alice's proof, with another time
        let mut moved = proof(10);
        moved.issued_at = Timestamp(now_secs() - 5);
        assert!(refused(moved).await);
    }

    #[tokio::test]
    async fn a_guest_cannot_use_it() {
        let guest = Context::guest(trace_id());
        let result = exec(MockStorageClient::new(), &guest, proof(10)).await;
        assert!(matches!(result, Err(DomainError::NotAllowed(_))));
    }

    #[tokio::test]
    async fn the_size_limits_still_apply() {
        let mut big = proof(10);
        big.size = 21 * 1024 * 1024;
        let result = exec(MockStorageClient::new(), &worker(), big).await;
        assert!(matches!(result, Err(DomainError::TransferTooLarge { .. })));
    }
}
