use chrono::NaiveDate;
use domain::{ctx::Context, errors::DomainError, storage::StoragePrefix};
use dto::resources::uploads::UploadDatesResponse;
use pkg::macros::trait_clients;

use crate::application::ports::{
    clients::{container::HasOutputStorage, storage::StorageClient},
    usecase::UsecaseAPI,
};

trait_clients!(DatesClients, HasOutputStorage);

/// The days the logged-in user has uploads on: the folders `<username>/<date>/` that
/// `PresignUploadSvc` stores into.
pub struct ListUploadDatesSvc<'a, C: DatesClients> {
    clients: &'a C,
    ctx: &'a Context,
}

impl<'a, C: DatesClients> ListUploadDatesSvc<'a, C> {
    pub fn new(clients: &'a C, ctx: &'a Context) -> Self {
        Self { clients, ctx }
    }
}

/// `alice/2026-11-30/` is the day 2026-11-30 of `alice/`. Anything else under the user's
/// folder (like the `UNKNOWN-DATE` an upload gets if the clock fails) is not a day.
fn day_of(folder: &str, user_folder: &str) -> Option<NaiveDate> {
    let name = folder.strip_prefix(user_folder)?.strip_suffix('/')?;
    NaiveDate::parse_from_str(name, "%Y-%m-%d").ok()
}

impl<C: DatesClients> UsecaseAPI<UploadDatesResponse> for ListUploadDatesSvc<'_, C> {
    async fn exec(&self) -> Result<UploadDatesResponse, DomainError> {
        let auth = self
            .ctx
            .auth()
            .ok_or(DomainError::NotAllowed("unauthorized".into()))?;
        let user_folder = format!("{}/", auth.username);
        // with a separator, so that each folder under the user's comes back once
        let tree = self
            .clients
            .output_storage()
            .ls(&StoragePrefix(user_folder.clone()), false)
            .await?;
        let mut dates: Vec<NaiveDate> = tree
            .prefixes
            .iter()
            .filter_map(|folder| day_of(&folder.0, &user_folder))
            .collect();
        dates.sort_unstable_by(|a, b| b.cmp(a));
        dates.dedup();
        Ok(UploadDatesResponse { dates })
    }
}

#[cfg(test)]
mod tests {
    use domain::storage::DirTree;
    use pkg::{
        auth::claims::{AuthClaims, Username},
        id::{TraceFlag, TraceId},
        types::time::Timestamp,
    };

    use crate::application::ports::clients::storage::MockStorageClient;

    use super::*;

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

    fn user(name: &str) -> Context {
        let claims = AuthClaims {
            username: Username(name.into()),
            sub: "0x0".into(),
            iat: Timestamp(0),
            exp: Timestamp(0),
        };
        Context::new(claims, trace_id())
    }

    fn folders(folders: &[&str]) -> DirTree {
        DirTree {
            paths: vec![],
            prefixes: folders
                .iter()
                .map(|folder| StoragePrefix(folder.to_string()))
                .collect(),
        }
    }

    async fn exec(
        storage: MockStorageClient,
        ctx: &Context,
    ) -> Result<UploadDatesResponse, DomainError> {
        let clients = Clients(storage);
        ListUploadDatesSvc::new(&clients, ctx).exec().await
    }

    fn day(y: i32, m: u32, d: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(y, m, d).unwrap()
    }

    #[tokio::test]
    async fn lists_the_days_newest_first_and_skips_what_is_not_a_day() -> Result<(), DomainError> {
        let mut storage = MockStorageClient::new();
        storage
            // not recursive: one entry per folder, however many files it has
            .expect_ls()
            .withf(|prefix, recursive| prefix.0 == "alice/" && !*recursive)
            .once()
            .returning(|_, _| {
                Ok(folders(&[
                    "alice/2026-11-30/",
                    "alice/2026-12-03/",
                    "alice/UNKNOWN-DATE/",
                    "alice/2026-13-01/",
                    "alice/notes/",
                    "alice/2026-12-01/",
                ]))
            });
        let dates = exec(storage, &user("alice")).await?.dates;
        assert_eq!(
            dates,
            vec![day(2026, 12, 3), day(2026, 12, 1), day(2026, 11, 30)]
        );
        Ok(())
    }

    #[tokio::test]
    async fn no_uploads_is_no_days() -> Result<(), DomainError> {
        let mut storage = MockStorageClient::new();
        storage.expect_ls().returning(|_, _| Ok(folders(&[])));
        assert!(exec(storage, &user("alice")).await?.dates.is_empty());
        Ok(())
    }

    #[tokio::test]
    async fn only_the_callers_folder_is_looked_at() -> Result<(), DomainError> {
        let mut storage = MockStorageClient::new();
        storage
            .expect_ls()
            .withf(|prefix, _| prefix.0 == "bob/")
            .once()
            // a folder of someone else can't come back for bob, and isn't taken for a day
            .returning(|_, _| Ok(folders(&["bob/2026-12-03/", "alice/2026-12-04/"])));
        let dates = exec(storage, &user("bob")).await?.dates;
        assert_eq!(dates, vec![day(2026, 12, 3)]);
        Ok(())
    }

    #[tokio::test]
    async fn a_guest_has_no_days() {
        let guest = Context::guest(trace_id());
        let result = exec(MockStorageClient::new(), &guest).await;
        assert!(matches!(result, Err(DomainError::NotAllowed(_))));
    }
}
