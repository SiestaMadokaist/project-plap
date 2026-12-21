use std::{
    future::{poll_fn, Future},
    pin::Pin,
    task::Poll,
    time::{Duration, Instant},
};

use domain::{
    ctx::Context,
    errors::DomainError,
    worker::{plan::plan, Platform, ReapFailure, ReapOutcome, ReapReport},
};
use dto::resources::reaper::{HealedWorker, ReapPayload, ReapResponse, ReapedWorker};
use pkg::{
    macros::{trait_clients, trait_repos},
    types::time::{Second, Timestamp},
};

use crate::application::ports::{
    clients::{
        container::HasNotification, notification::NotificationClient,
        worker_platform::WorkerPlatform,
    },
    repository::{container::HasWorker, worker::WorkerRepository},
    usecase::UsecaseAPI,
};

trait_repos!(ReapRepos, HasWorker);
trait_clients!(ReapClients, HasNotification);

/// How long a call may take. There is no total of its own: the run ends when the lambda does, and
/// the lambda's timeout (terraform) is the only one. What is left of it is the `deadline` the
/// handler reads from the lambda context (`LambdaEvent::context::deadline`) and gives the usecase.
#[derive(Debug, Clone, Copy)]
pub struct ReapBudget {
    /// one call to a platform, the database or Discord
    pub per_call: Duration,
    /// held back from the deadline so the report still has time to be sent (and sentry to flush)
    pub notify_reserve: Duration,
}

impl ReapBudget {
    /// `min(per_call, deadline - now - notify_reserve)`; zero when there is none left, and the
    /// caller then leaves the rest to the next run.
    pub fn next_call(&self, deadline: Instant) -> Duration {
        let left = deadline
            .saturating_duration_since(Instant::now())
            .saturating_sub(self.notify_reserve);
        self.per_call.min(left)
    }

    /// what is left until `deadline`, for the report; zero once it has passed
    pub fn notify_call(&self, deadline: Instant) -> Duration {
        deadline.saturating_duration_since(Instant::now())
    }
}

/// One run for one platform (`Ec2` or `Dash`; `Local` is refused, and so is a payload whose
/// platform is not the one `platform` is for). Steps, in order:
///
/// 1. `platform.active()`, the platform's complete list of what bills. If it fails, the run
///    fails here: **nothing is changed**, because a machine missing from a partial list would
///    have its slot freed while it lives.
/// 2. `worker().list_by_platform(..)`: every slot. If it fails, the run fails, nothing ended.
/// 3. `domain::worker::plan::plan(..)` decides, with no I/O: what to end, which slots to set
///    right, which machines are nobody's (the two tables are on `plan`).
/// 4. Ends the machines in parallel (`platform.terminate`), then applies the heals in parallel
///    (`worker().transition`, each with the generation it was read at; one that returns `false`
///    lost a race and is left alone). One that fails goes in the report and doesn't stop the rest.
/// 5. Sends the report if it isn't quiet. A failed notification is logged and doesn't fail the
///    run. A failure of 1 or 2, or of the heals, is an error for sentry.
///
/// A machine that is ended is still active until the platform says it is terminated, so its slot
/// is freed by a later run (step 3, `MachineGone`), never by this one.
///
/// Nothing is kept between runs, and nothing is retried inside one or by the schedule:
/// `terminate` and `transition` are safe to repeat, so a run that failed or was cut short only
/// leaves its work to the next one, ten minutes later.
pub struct ReapSvc<'a, R: ReapRepos, C: ReapClients, P: WorkerPlatform> {
    repos: &'a R,
    clients: &'a C,
    platform: &'a P,
    ctx: &'a Context,
    payload: ReapPayload,
    now: Timestamp,
    /// when the lambda is killed: the end of everything
    deadline: Instant,
    budget: ReapBudget,
    /// how long a slot with no machine, or a machine not yet listed, is given
    grace: Second,
}

impl<'a, R: ReapRepos, C: ReapClients, P: WorkerPlatform> ReapSvc<'a, R, C, P> {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        repos: &'a R,
        clients: &'a C,
        platform: &'a P,
        ctx: &'a Context,
        payload: ReapPayload,
        now: Timestamp,
        deadline: Instant,
        budget: ReapBudget,
        grace: Second,
    ) -> Self {
        Self {
            repos,
            clients,
            platform,
            ctx,
            payload,
            now,
            deadline,
            budget,
            grace,
        }
    }

    /// what the run did, as what is sent: it starts empty, and `exec` fills in the outcomes of
    /// step 4
    fn report(&self) -> ReapReport {
        ReapReport {
            platform: self.payload.platform,
            reaped: vec![],
            healed: vec![],
            orphans: vec![],
            failures: vec![],
        }
    }

    /// one call, held to the budget; none is made when no time is left
    async fn within<T>(
        &self,
        call: impl Future<Output = Result<T, DomainError>>,
    ) -> Result<T, DomainError> {
        let limit = self.budget.next_call(self.deadline);
        if limit.is_zero() {
            return Err(DomainError::Disconnected(
                "no time left in this run, the next one will do it".into(),
            ));
        }
        tokio::time::timeout(limit, call)
            .await
            .unwrap_or_else(|_| Err(DomainError::Disconnected("timed out".into())))
    }
}

/// runs all of them at once, and gives their outputs in the order they came in
async fn join_all<F: Future>(futures: impl IntoIterator<Item = F>) -> Vec<F::Output> {
    let mut futures: Vec<Pin<Box<F>>> = futures.into_iter().map(Box::pin).collect();
    let mut outputs: Vec<Option<F::Output>> = futures.iter().map(|_| None).collect();
    poll_fn(|cx| {
        let mut pending = false;
        for (future, output) in futures.iter_mut().zip(outputs.iter_mut()) {
            if output.is_none() {
                match future.as_mut().poll(cx) {
                    Poll::Ready(out) => *output = Some(out),
                    Poll::Pending => pending = true,
                }
            }
        }
        if pending {
            Poll::Pending
        } else {
            Poll::Ready(())
        }
    })
    .await;
    outputs.into_iter().flatten().collect()
}

impl<R: ReapRepos, C: ReapClients, P: WorkerPlatform> UsecaseAPI<ReapResponse>
    for ReapSvc<'_, R, C, P>
{
    async fn exec(&self) -> Result<ReapResponse, DomainError> {
        let target = self.payload.platform;
        if target == Platform::Local {
            return Err(DomainError::ValidationError(
                "the local worker is not reaped".into(),
            ));
        }
        if self.platform.platform() != target {
            return Err(DomainError::ValidationError(format!(
                "a run for {target} was given the adapter of {}",
                self.platform.platform()
            )));
        }

        // 1 and 2: a failure of either ends the run with nothing changed
        let active = self.within(self.platform.active()).await?;
        let slots = self
            .within(async {
                self.repos
                    .worker()
                    .list_by_platform(target)
                    .await
                    .map_err(DomainError::from)
            })
            .await?;

        // 3: the decision
        let plan = plan(target, &slots, &active, self.now, self.grace);
        tracing::info!(
            trace_id = %self.ctx.trace_id(),
            "reaper {target}: {} to end, {} to heal, {} orphans",
            plan.terminate.len(),
            plan.heals.len(),
            plan.orphans.len()
        );

        let mut report = self.report();
        report.orphans = plan.orphans;

        // 4: end the machines, then set the slots right, each in parallel
        let ended = join_all(
            plan.terminate
                .iter()
                .map(|t| self.within(self.platform.terminate(&t.machine.instance))),
        )
        .await;
        for (t, result) in plan.terminate.iter().zip(ended) {
            match result {
                Ok(()) => report.reaped.push(ReapOutcome {
                    worker: t.worker.clone(),
                    instance: t.machine.instance.clone(),
                    reason: t.reason,
                }),
                Err(e) => report.failures.push(ReapFailure {
                    target: t.machine.instance.0.clone(),
                    message: e.to_string(),
                }),
            }
        }

        let healed = join_all(plan.heals.iter().map(|h| {
            self.within(async {
                self.repos
                    .worker()
                    .transition(&h.worker, h.generation, h.from, h.to, self.now)
                    .await
                    .map_err(DomainError::from)
            })
        }))
        .await;
        for (h, result) in plan.heals.into_iter().zip(healed) {
            match result {
                Ok(true) => report.healed.push(h),
                // somebody got there first: left alone
                Ok(false) => {}
                Err(e) => report.failures.push(ReapFailure {
                    target: h.worker.0,
                    message: e.to_string(),
                }),
            }
        }

        // 5: tell, if there is something to tell; a failure to tell is only logged
        if !report.is_quiet() {
            let limit = self.budget.notify_call(self.deadline);
            let sent =
                tokio::time::timeout(limit, self.clients.notification().notify(&report.message()))
                    .await;
            match sent {
                Ok(Ok(())) => {}
                Ok(Err(e)) => tracing::warn!("reaper: the report was not sent: {e}"),
                Err(_) => tracing::warn!("reaper: the report was not sent: timed out"),
            }
        }

        Ok(ReapResponse {
            reaped: report
                .reaped
                .into_iter()
                .map(|r| ReapedWorker {
                    worker: r.worker,
                    instance: r.instance,
                    reason: r.reason,
                })
                .collect(),
            healed: report
                .healed
                .into_iter()
                .map(|h| HealedWorker {
                    worker: h.worker,
                    why: h.why,
                })
                .collect(),
            orphans: report.orphans.into_iter().map(|o| o.instance).collect(),
            failures: report.failures.into_iter().map(|f| f.target).collect(),
        })
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use domain::worker::{
        plan::HealReason, ActiveWorker, Platform, ReapReason, Worker, WorkerId, WorkerInstanceId,
        WorkerStatus,
    };
    use pkg::{
        id::{TraceFlag, TraceId},
        types::unit::Generation,
    };

    use super::*;
    use crate::application::ports::{
        clients::{notification::MockNotificationClient, worker_platform::MockWorkerPlatform},
        repository::{error::RepositoryError, worker::MockWorkerRepository},
    };

    const NOW: Timestamp = Timestamp(1_800_000_000);
    const HOUR: i64 = 3_600;

    fn budget() -> ReapBudget {
        ReapBudget {
            per_call: Duration::from_secs(10),
            notify_reserve: Duration::from_secs(3),
        }
    }

    // ---- the budget ----

    /// the lambda is killed `secs` from now
    fn dies_in(secs: u64) -> Instant {
        Instant::now() + Duration::from_secs(secs)
    }

    fn passed(secs: u64) -> Instant {
        Instant::now() - Duration::from_secs(secs)
    }

    #[test]
    fn a_call_gets_its_own_limit_while_there_is_time_to_spare() {
        assert_eq!(budget().next_call(dies_in(20)), Duration::from_secs(10));
    }

    #[test]
    fn a_call_is_cut_to_what_is_left_without_the_reserve() {
        // 8 left - 3 reserved = 5, less than the 10 a call may take
        let next = budget().next_call(dies_in(8));
        assert!(next <= Duration::from_secs(5), "{next:?}");
        assert!(next > Duration::from_secs(4), "{next:?}");
    }

    #[test]
    fn no_call_is_made_once_only_the_reserve_is_left() {
        assert_eq!(budget().next_call(dies_in(2)), Duration::ZERO);
        assert_eq!(budget().next_call(passed(5)), Duration::ZERO);
    }

    #[test]
    fn the_report_may_use_the_reserve_but_not_more() {
        let notify = budget().notify_call(dies_in(2));
        assert!(notify <= Duration::from_secs(2), "{notify:?}");
        assert!(notify > Duration::from_secs(1), "{notify:?}");
        assert_eq!(budget().notify_call(passed(5)), Duration::ZERO);
    }

    // ---- the run ----
    //
    // What is decided (which machine, which slot) is `plan`'s, and is tested there. These are the
    // run's own: what it reads, in what order, what it does with the answer, and what it does when
    // something fails.

    struct Repos(MockWorkerRepository);
    impl HasWorker for Repos {
        type Worker = MockWorkerRepository;
        fn worker(&self) -> &Self::Worker {
            &self.0
        }
    }

    /// `HasNotification` hands the client out by value; this gives its one mock, once.
    struct Clients(Mutex<Option<MockNotificationClient>>);
    impl HasNotification for Clients {
        type Notification = MockNotificationClient;
        fn notification(&self) -> Self::Notification {
            self.0
                .lock()
                .unwrap()
                .take()
                .expect("the notification client was asked for twice")
        }
    }

    fn ctx() -> Context {
        Context::guest(TraceId::new(
            TraceFlag::ServerGenerated,
            uuid::Uuid::new_v4(),
        ))
    }

    /// a machine of the slot `owner`; its age is its slot's `spawned_at`
    fn machine(instance: &str, owner: Option<&str>) -> ActiveWorker {
        ActiveWorker {
            platform: Platform::Ec2,
            instance: WorkerInstanceId(instance.into()),
            paused: false,
            worker: owner.map(|o| WorkerId(o.into())),
        }
    }

    /// a slot of EC2 with the default rules, seen a minute ago
    fn slot(id: &str, status: WorkerStatus, since_ago: i64) -> Worker {
        Worker {
            id: WorkerId(id.into()),
            platform: Platform::Ec2,
            status,
            generation: Generation(7),
            status_since: Timestamp(NOW.0 - since_ago),
            spawned_at: Timestamp(NOW.0 - since_ago),
            attribution_ttl: None,
            maximum_lifetime: None,
            inactivity_tolerance: None,
            last_activity: Some(Timestamp(NOW.0 - 60)),
            instance_id: None,
        }
    }

    fn platform(machines: Vec<ActiveWorker>) -> MockWorkerPlatform {
        let mut platform = MockWorkerPlatform::new();
        platform.expect_platform().return_const(Platform::Ec2);
        platform
            .expect_active()
            .returning(move || Ok(machines.clone()));
        platform
    }

    fn slots(found: Vec<Worker>) -> MockWorkerRepository {
        let mut repo = MockWorkerRepository::new();
        repo.expect_list_by_platform()
            .withf(|p| *p == Platform::Ec2)
            .returning(move |_| Ok(found.clone()));
        repo
    }

    /// a platform that expects to end exactly these, and nothing else
    fn ends(platform: &mut MockWorkerPlatform, instances: &[&str]) {
        for id in instances {
            let id = id.to_string();
            platform
                .expect_terminate()
                .withf(move |i| i.0 == id)
                .times(1)
                .returning(|_| Ok(()));
        }
    }

    /// no client call is expected: one would panic
    fn says_nothing() -> Clients {
        Clients(Mutex::new(Some(MockNotificationClient::new())))
    }

    fn says_once(containing: &'static [&'static str]) -> Clients {
        let mut notify = MockNotificationClient::new();
        notify
            .expect_notify()
            .times(1)
            .withf(move |msg| containing.iter().all(|c| msg.contains(c)))
            .returning(|_| Ok(()));
        Clients(Mutex::new(Some(notify)))
    }

    async fn run_for(
        platform_of_payload: Platform,
        repo: MockWorkerRepository,
        platform: MockWorkerPlatform,
        clients: Clients,
    ) -> Result<ReapResponse, DomainError> {
        let ctx = ctx();
        let payload = ReapPayload {
            platform: platform_of_payload,
        };
        ReapSvc::new(
            &Repos(repo),
            &clients,
            &platform,
            &ctx,
            payload,
            NOW,
            dies_in(20),
            budget(),
            Second(300),
        )
        .exec()
        .await
    }

    async fn run(
        repo: MockWorkerRepository,
        platform: MockWorkerPlatform,
        clients: Clients,
    ) -> Result<ReapResponse, DomainError> {
        run_for(Platform::Ec2, repo, platform, clients).await
    }

    #[tokio::test]
    async fn a_machine_the_plan_condemns_is_ended_and_said() {
        // 4h old: past its lifetime
        let mut p = platform(vec![machine("i-1", Some("w1"))]);
        ends(&mut p, &["i-1"]);
        let out = run(
            slots(vec![slot("w1", WorkerStatus::Active, 5 * HOUR)]),
            p,
            says_once(&["i-1", "w1"]),
        )
        .await
        .unwrap();
        assert_eq!(out.reaped.len(), 1);
        assert_eq!(out.reaped[0].reason, ReapReason::LifetimeExceeded);
    }

    #[tokio::test]
    async fn a_healthy_run_ends_nothing_changes_nothing_and_says_nothing() {
        // no terminate, no transition, no notification expected: any of them would panic
        let p = platform(vec![machine("i-1", Some("w1"))]);
        let out = run(
            slots(vec![slot("w1", WorkerStatus::Active, HOUR)]),
            p,
            says_nothing(),
        )
        .await
        .unwrap();
        assert!(out.reaped.is_empty() && out.healed.is_empty() && out.orphans.is_empty());
    }

    #[tokio::test]
    async fn the_slots_are_read_in_one_call_and_not_one_by_one() {
        let mut repo = MockWorkerRepository::new();
        repo.expect_list_by_platform()
            .times(1)
            .returning(|_| Ok(vec![slot("w1", WorkerStatus::Active, HOUR)]));
        repo.expect_get().never();
        let p = platform(vec![machine("i-1", Some("w1"))]);
        run(repo, p, says_nothing()).await.unwrap();
    }

    #[tokio::test]
    async fn a_machine_nobody_spawned_is_told_and_never_ended() {
        // no terminate is expected
        let p = platform(vec![machine("i-9", None)]);
        let out = run(slots(vec![]), p, says_once(&["i-9"])).await.unwrap();
        assert_eq!(out.orphans, [WorkerInstanceId("i-9".into())]);
        assert!(out.reaped.is_empty());
    }

    // ---- setting the slots right ----

    #[tokio::test]
    async fn a_slot_whose_machine_is_gone_is_freed_at_the_generation_it_was_read() {
        let mut repo = slots(vec![slot("w1", WorkerStatus::Active, 2 * HOUR)]);
        repo.expect_transition()
            .times(1)
            .withf(|id, generation, from, to, at| {
                id.0 == "w1"
                    && *generation == Generation(7)
                    && *from == WorkerStatus::Active
                    && *to == WorkerStatus::Terminated
                    && at.0 == NOW.0
            })
            .returning(|_, _, _, _, _| Ok(true));
        let out = run(repo, platform(vec![]), says_once(&["w1"]))
            .await
            .unwrap();
        assert_eq!(out.healed.len(), 1);
        assert_eq!(out.healed[0].why, HealReason::MachineGone);
    }

    #[tokio::test]
    async fn a_slot_claimed_again_meanwhile_is_left_alone_and_is_not_an_error() {
        // the write found another generation, and says so with false
        let mut repo = slots(vec![slot("w1", WorkerStatus::Active, 2 * HOUR)]);
        repo.expect_transition()
            .times(1)
            .returning(|_, _, _, _, _| Ok(false));
        let out = run(repo, platform(vec![]), says_nothing()).await.unwrap();
        assert!(out.healed.is_empty() && out.failures.is_empty());
    }

    #[tokio::test]
    async fn a_slot_is_not_freed_in_the_run_that_ends_its_machine() {
        // the machine is still active until the platform says it is gone: no transition expected
        let mut p = platform(vec![machine("i-1", Some("w1"))]);
        ends(&mut p, &["i-1"]);
        let repo = slots(vec![slot("w1", WorkerStatus::Active, 5 * HOUR)]);
        let out = run(repo, p, says_once(&["i-1"])).await.unwrap();
        assert!(out.healed.is_empty());
    }

    #[tokio::test]
    async fn a_slot_that_cannot_be_written_is_a_failure_and_the_others_still_are() {
        let mut repo = slots(vec![
            slot("w1", WorkerStatus::Active, 2 * HOUR),
            slot("w2", WorkerStatus::Active, 2 * HOUR),
        ]);
        repo.expect_transition()
            .withf(|id, _, _, _, _| id.0 == "w1")
            .times(1)
            .returning(|_, _, _, _, _| Err(RepositoryError::Database("throttled".into())));
        repo.expect_transition()
            .withf(|id, _, _, _, _| id.0 == "w2")
            .times(1)
            .returning(|_, _, _, _, _| Ok(true));
        let out = run(repo, platform(vec![]), says_once(&["w1", "w2"]))
            .await
            .unwrap();
        assert_eq!(out.healed.len(), 1);
        assert_eq!(out.failures, ["w1"]);
    }

    // ---- when something fails ----

    #[tokio::test]
    async fn one_that_will_not_end_is_a_failure_and_the_others_still_go() {
        let mut p = platform(vec![machine("i-1", Some("w1")), machine("i-2", Some("w2"))]);
        p.expect_terminate()
            .withf(|i| i.0 == "i-1")
            .times(1)
            .returning(|_| Err(DomainError::Disconnected("timed out".into())));
        ends(&mut p, &["i-2"]);
        let repo = slots(vec![
            slot("w1", WorkerStatus::Active, 5 * HOUR),
            slot("w2", WorkerStatus::Active, 5 * HOUR),
        ]);
        let out = run(repo, p, says_once(&["i-1", "i-2"])).await.unwrap();
        assert_eq!(out.failures, ["i-1"]);
        assert_eq!(out.reaped.len(), 1);
        assert_eq!(out.reaped[0].instance.0, "i-2");
    }

    #[tokio::test]
    async fn a_failed_notification_does_not_fail_the_run() {
        let mut p = platform(vec![machine("i-1", Some("w1"))]);
        ends(&mut p, &["i-1"]);
        let mut notify = MockNotificationClient::new();
        notify
            .expect_notify()
            .times(1)
            .returning(|_| Err(DomainError::Disconnected("discord is down".into())));
        let out = run(
            slots(vec![slot("w1", WorkerStatus::Active, 5 * HOUR)]),
            p,
            Clients(Mutex::new(Some(notify))),
        )
        .await
        .unwrap();
        // the machine was ended: that is what the run is for
        assert_eq!(out.reaped.len(), 1);
    }

    /// the one that matters most: a list that failed must free nothing
    #[tokio::test]
    async fn a_platform_that_cannot_list_fails_the_run_and_changes_nothing() {
        let mut p = MockWorkerPlatform::new();
        p.expect_platform().return_const(Platform::Ec2);
        p.expect_active()
            .returning(|| Err(DomainError::Disconnected("plap-ec2 is down".into())));
        // no list_by_platform, no transition: either would panic
        let result = run(MockWorkerRepository::new(), p, says_nothing()).await;
        assert!(matches!(result, Err(DomainError::Disconnected(_))));
    }

    #[tokio::test]
    async fn slots_that_cannot_be_read_fail_the_run_and_end_nothing() {
        let p = platform(vec![machine("i-1", Some("w1"))]);
        let mut repo = MockWorkerRepository::new();
        repo.expect_list_by_platform()
            .returning(|_| Err(RepositoryError::Database("throttled".into())));
        // no terminate expected: not knowing the rules, the machine is left for the next run
        let result = run(repo, p, says_nothing()).await;
        assert!(result.is_err());
    }

    // ---- what it refuses to run for ----

    #[tokio::test]
    async fn the_local_worker_is_not_reaped() {
        // nothing is called: not the platform, not the table
        let result = run_for(
            Platform::Local,
            MockWorkerRepository::new(),
            MockWorkerPlatform::new(),
            says_nothing(),
        )
        .await;
        assert!(matches!(result, Err(DomainError::ValidationError(_))));
    }

    #[tokio::test]
    async fn a_run_for_one_platform_will_not_look_at_another() {
        // the payload says dash, the adapter is EC2's
        let mut p = MockWorkerPlatform::new();
        p.expect_platform().return_const(Platform::Ec2);
        let result = run_for(
            Platform::Dash,
            MockWorkerRepository::new(),
            p,
            says_nothing(),
        )
        .await;
        assert!(matches!(result, Err(DomainError::ValidationError(_))));
    }
}
