use chrono::Datelike;
use domain::{
    billing::{bill_of, CostSnapshot},
    ctx::Context,
    errors::DomainError,
};
use dto::resources::billing::BillResponse;
use pkg::{
    macros::{trait_clients, trait_repos},
    types::{time::Timestamp, unit::Percent},
};

use crate::application::ports::{
    clients::{
        billing::{CostClient, RateClient},
        container::{HasCostClient, HasRateClient},
    },
    repository::{
        billing::BillingCache,
        container::{HasBillingCache, HasUser},
        user::UserRepository,
    },
    usecase::UsecaseAPI,
};

trait_repos!(BillRepos, HasUser, HasBillingCache);
trait_clients!(BillClients, HasCostClient, HasRateClient);

/// The month's AWS bill, for the owner (`User::is_owner`) and nobody else.
///
/// 1. **Who:** the token's user is loaded; not the owner is `NotAllowed` (and nothing below is
///    touched: not the cache, not Cost Explorer). A guest is `NotAllowed` too.
/// 2. **Read the cache** (`BillingCache::read`). A file that is there and **fresh**
///    (`CostSnapshot::is_fresh`: under a day old and of this month) is the answer: **Cost Explorer
///    is not called**. This is the point of the usecase: every call to it is charged, and the
///    dashboard is opened often. A cache that can't be read is an error, and not "absent": it
///    would be paid for again on every open.
/// 3. **Otherwise ask again**, in this order: `CostClient::month_to_date`, then
///    `RateClient::usd_idr`, and write the new snapshot. The rate is **best effort**: if it fails,
///    the snapshot is written without it (rupiah figures absent), and the refresh still counts.
///    The cost is **not** best effort.
/// 4. **If the cost failed:** with an old file, answer with it marked `stale` and say why
///    (`Bill::stale`), so the page shows the data and says it is old. With no file at all (or one of
///    last month: it would show the wrong month), the failure is the answer.
/// 5. **If the write failed**, the figures are still answered (just obtained and paid for), and the
///    failure is logged: the next open pays again, which is the cost of a bucket that is down.
///
/// Nothing is locked: a lambda has nothing to lock with, so two opens at once may both ask
/// Cost Explorer. That is one more request now and then, and both write the same file.
///
/// What is answered is derived from one snapshot (`bill_of`), so its figures are never from two
/// different fetches.
pub struct BillSvc<'a, R: BillRepos, C: BillClients> {
    repos: &'a R,
    clients: &'a C,
    ctx: &'a Context,
    /// the moment of the request (one reading, so the age of the file and the month agree)
    now: Timestamp,
    /// `BILLING_TAX_PERCENT`: `Percent(12.0)` is 12%
    tax: Percent,
}

impl<'a, R: BillRepos, C: BillClients> BillSvc<'a, R, C> {
    pub fn new(
        repos: &'a R,
        clients: &'a C,
        ctx: &'a Context,
        now: Timestamp,
        tax: Percent,
    ) -> Self {
        Self {
            repos,
            clients,
            ctx,
            now,
            tax,
        }
    }

    /// Asks Cost Explorer and Indodax and writes the result: step 3.
    async fn refreshed(&self) -> Result<CostSnapshot, DomainError> {
        let days = self.clients.cost_client().month_to_date(self.now).await?;
        let rate = match self.clients.rate_client().usd_idr(self.now).await {
            Ok(rate) => Some(rate),
            Err(e) => {
                // best effort: the bill goes on in dollars. Say why, since a renamed pair would
                // otherwise be rupiah quietly gone
                tracing::error!("no rupiah rate (look at Indodax's /api/pairs): {e}");
                None
            }
        };
        let snapshot = CostSnapshot {
            fetched_at: self.now,
            days,
            rate,
        };
        if let Err(e) = self.repos.billing_cache().write(&snapshot).await {
            // just paid for: answered all the same, and the next open pays again
            tracing::error!("the cost snapshot was not kept: {e}");
        }
        Ok(snapshot)
    }
}

impl<R: BillRepos, C: BillClients> UsecaseAPI<BillResponse> for BillSvc<'_, R, C> {
    async fn exec(&self) -> Result<BillResponse, DomainError> {
        let auth = self
            .ctx
            .auth()
            .ok_or(DomainError::NotAllowed("unauthorized".into()))?;
        if !self.repos.user().get(&auth.username).await?.is_owner {
            return Err(DomainError::NotAllowed(
                "only the owner can see the bill".into(),
            ));
        }
        let cached = self.repos.billing_cache().read().await?;
        if let Some(snapshot) = cached.as_ref().filter(|s| s.is_fresh(self.now)) {
            return Ok(BillResponse(bill_of(snapshot, self.tax, None)));
        }
        match self.refreshed().await {
            Ok(snapshot) => Ok(BillResponse(bill_of(&snapshot, self.tax, None))),
            Err(e) => match cached.filter(|s| self.is_this_month(s)) {
                Some(old) => {
                    let why = format!("Cost Explorer could not be asked: {e}");
                    Ok(BillResponse(bill_of(&old, self.tax, Some(why))))
                }
                None => Err(e),
            },
        }
    }
}

impl<R: BillRepos, C: BillClients> BillSvc<'_, R, C> {
    /// whether `snapshot` is of the month `now` is in: an old one of another month would show the
    /// wrong month, so it is not worth serving as stale
    fn is_this_month(&self, snapshot: &CostSnapshot) -> bool {
        match (snapshot.days.first(), self.now.utc()) {
            (Some(first), Some(now)) => {
                (first.date.year(), first.date.month()) == (now.year(), now.month())
            }
            _ => false,
        }
    }
}

#[cfg(test)]
mod tests {
    use chrono::NaiveDate;
    use domain::{
        billing::{DailyCost, IdrRate},
        user::{Role, User},
    };
    use pkg::{
        auth::claims::{AuthClaims, Username},
        id::{TraceFlag, TraceId},
        types::{
            crypto::Eth0x,
            money::{Amount, Rate, Usd},
        },
    };

    use super::*;
    use crate::application::ports::{
        clients::billing::{MockCostClient, MockRateClient},
        repository::{billing::MockBillingCache, user::MockUserRepository},
    };

    /// 2026-12-20 12:00 UTC
    const NOW: Timestamp = Timestamp(1_797_768_000);
    const HOUR: i64 = 3_600;

    struct Repos {
        user: MockUserRepository,
        cache: MockBillingCache,
    }
    impl HasUser for Repos {
        type User = MockUserRepository;
        fn user(&self) -> &Self::User {
            &self.user
        }
    }
    impl HasBillingCache for Repos {
        type BillingCache = MockBillingCache;
        fn billing_cache(&self) -> &Self::BillingCache {
            &self.cache
        }
    }

    struct Clients {
        cost: MockCostClient,
        rate: MockRateClient,
    }
    impl HasCostClient for Clients {
        type Cost = MockCostClient;
        fn cost_client(&self) -> &Self::Cost {
            &self.cost
        }
    }
    impl HasRateClient for Clients {
        type Rate = MockRateClient;
        fn rate_client(&self) -> &Self::Rate {
            &self.rate
        }
    }

    fn trace_id() -> TraceId {
        TraceId::new(TraceFlag::ServerGenerated, uuid::Uuid::new_v4())
    }

    fn alice() -> Context {
        let claims = AuthClaims {
            username: Username("alice".into()),
            sub: "0x0".into(),
            iat: Timestamp(0),
            exp: Timestamp(0),
        };
        Context::new(claims, trace_id())
    }

    fn user(is_owner: bool) -> User {
        User {
            username: Username("alice".into()),
            activated_at: None,
            address: Eth0x::eth("0xf39fd6e51aad88f6f4ce6ab8827279cfffb92266").unwrap(),
            created_at: Timestamp(1),
            last_login: None,
            role: Role::default(),
            models: vec![],
            attribution_ttl: None,
            is_owner,
        }
    }

    fn days() -> Vec<DailyCost> {
        ["2026-12-19", "2026-12-20"]
            .iter()
            .enumerate()
            .map(|(i, d)| DailyCost {
                date: NaiveDate::parse_from_str(d, "%Y-%m-%d").unwrap(),
                usd: Amount::<Usd>::new(10.0).unwrap(),
                estimated: i == 1,
            })
            .collect()
    }

    fn snapshot(fetched_at: Timestamp) -> CostSnapshot {
        CostSnapshot {
            fetched_at,
            days: days(),
            rate: None,
        }
    }

    fn rate() -> IdrRate {
        IdrRate {
            rate: Rate::new(16_000.0).unwrap(),
            fetched_at: NOW,
        }
    }

    /// the owner, a cache that holds `cached`, and clients that expect nothing
    fn setup(owner: bool, cached: Option<CostSnapshot>) -> (Repos, Clients) {
        let mut user_repo = MockUserRepository::new();
        user_repo.expect_get().returning(move |_| Ok(user(owner)));
        let mut cache = MockBillingCache::new();
        cache.expect_read().returning(move || Ok(cached.clone()));
        (
            Repos {
                user: user_repo,
                cache,
            },
            Clients {
                cost: MockCostClient::new(),
                rate: MockRateClient::new(),
            },
        )
    }

    async fn bill(repos: &Repos, clients: &Clients) -> Result<BillResponse, DomainError> {
        BillSvc::new(repos, clients, &alice(), NOW, Percent(12.0))
            .exec()
            .await
    }

    #[tokio::test]
    async fn someone_who_is_not_the_owner_is_refused_before_anything_is_read() {
        // no cache read, no Cost Explorer call: either would panic
        let mut user_repo = MockUserRepository::new();
        user_repo.expect_get().returning(|_| Ok(user(false)));
        let repos = Repos {
            user: user_repo,
            cache: MockBillingCache::new(),
        };
        let clients = Clients {
            cost: MockCostClient::new(),
            rate: MockRateClient::new(),
        };
        let result = bill(&repos, &clients).await;
        assert!(matches!(result, Err(DomainError::NotAllowed(_))));
    }

    #[tokio::test]
    async fn a_fresh_file_is_answered_without_asking_cost_explorer() {
        // a call to either client would panic
        let (repos, clients) = setup(true, Some(snapshot(Timestamp(NOW.0 - HOUR))));
        let answered = bill(&repos, &clients).await.unwrap().0;
        assert_eq!(answered.fetched_at, Timestamp(NOW.0 - HOUR));
        assert_eq!(answered.stale, None);
    }

    #[tokio::test]
    async fn an_old_file_is_asked_again_and_the_new_snapshot_is_written() {
        let (mut repos, mut clients) = setup(true, Some(snapshot(Timestamp(NOW.0 - 25 * HOUR))));
        clients
            .cost
            .expect_month_to_date()
            .once()
            .returning(|_| Ok(days()));
        clients
            .rate
            .expect_usd_idr()
            .once()
            .returning(|_| Ok(rate()));
        repos
            .cache
            .expect_write()
            .once()
            .withf(|s| s.fetched_at == NOW && s.rate.is_some())
            .returning(|_| Ok(()));
        let answered = bill(&repos, &clients).await.unwrap().0;
        assert_eq!(answered.fetched_at, NOW);
        assert_eq!(answered.stale, None);
        assert!(answered.current.idr.is_some());
    }

    #[tokio::test]
    async fn without_a_file_cost_explorer_is_asked_and_the_file_is_made() {
        let (mut repos, mut clients) = setup(true, None);
        clients
            .cost
            .expect_month_to_date()
            .once()
            .returning(|_| Ok(days()));
        clients
            .rate
            .expect_usd_idr()
            .once()
            .returning(|_| Ok(rate()));
        repos.cache.expect_write().once().returning(|_| Ok(()));
        assert!(bill(&repos, &clients).await.is_ok());
    }

    #[tokio::test]
    async fn a_rate_that_failed_is_a_snapshot_without_rupiah_and_not_a_failure() {
        let (mut repos, mut clients) = setup(true, None);
        clients
            .cost
            .expect_month_to_date()
            .once()
            .returning(|_| Ok(days()));
        clients
            .rate
            .expect_usd_idr()
            .once()
            .returning(|_| Err(DomainError::Disconnected("indodax is down".into())));
        repos
            .cache
            .expect_write()
            .once()
            .withf(|s| s.rate.is_none())
            .returning(|_| Ok(()));
        let answered = bill(&repos, &clients).await.unwrap().0;
        assert_eq!(answered.current.idr, None);
        assert_eq!(answered.stale, None);
    }

    #[tokio::test]
    async fn cost_explorer_down_with_an_old_file_answers_it_marked_stale() {
        let old = Timestamp(NOW.0 - 25 * HOUR);
        let (repos, mut clients) = setup(true, Some(snapshot(old)));
        clients
            .cost
            .expect_month_to_date()
            .once()
            .returning(|_| Err(DomainError::Disconnected("timed out".into())));
        // nothing is written: a write would panic
        let answered = bill(&repos, &clients).await.unwrap().0;
        assert_eq!(answered.fetched_at, old);
        assert!(answered.stale.is_some());
    }

    #[tokio::test]
    async fn cost_explorer_down_with_no_file_is_the_failure() {
        let (repos, mut clients) = setup(true, None);
        clients
            .cost
            .expect_month_to_date()
            .once()
            .returning(|_| Err(DomainError::Disconnected("timed out".into())));
        assert!(matches!(
            bill(&repos, &clients).await,
            Err(DomainError::Disconnected(_))
        ));
    }

    #[tokio::test]
    async fn a_snapshot_that_could_not_be_written_is_still_answered() {
        let (mut repos, mut clients) = setup(true, None);
        clients
            .cost
            .expect_month_to_date()
            .once()
            .returning(|_| Ok(days()));
        clients
            .rate
            .expect_usd_idr()
            .once()
            .returning(|_| Ok(rate()));
        repos
            .cache
            .expect_write()
            .once()
            .returning(|_| Err(DomainError::Disconnected("bucket is down".into())));
        assert!(bill(&repos, &clients).await.is_ok());
    }

    #[tokio::test]
    async fn a_file_that_cannot_be_read_is_an_error_and_is_not_paid_for_again() {
        let mut user_repo = MockUserRepository::new();
        user_repo.expect_get().returning(|_| Ok(user(true)));
        let mut cache = MockBillingCache::new();
        cache
            .expect_read()
            .returning(|| Err(DomainError::Serialize("not a snapshot".into())));
        let repos = Repos {
            user: user_repo,
            cache,
        };
        // Cost Explorer is not called: a call would panic
        let clients = Clients {
            cost: MockCostClient::new(),
            rate: MockRateClient::new(),
        };
        assert!(bill(&repos, &clients).await.is_err());
    }
}
