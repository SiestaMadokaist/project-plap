use pkg::{
    auth::claims::WorkerClaims,
    macros::displayable,
    types::{
        time::{Second, Timestamp},
        unit::Generation,
    },
};
use serde::{Deserialize, Serialize};

use crate::{commands::ssh::SshProvider, user::DEFAULT_ATTRIBUTION_TTL};

pub mod gate;
pub mod plan;
pub mod startup;

/// how long a worker's machine may run, counted from the slot's `spawned_at` (not from the
/// platform's launch time), when the worker has no `maximum_lifetime`
pub const DEFAULT_MAXIMUM_LIFETIME: Second = Second(10_800);
/// how long a worker's machine may go without an upload, when the worker has no `inactivity_tolerance`
pub const DEFAULT_INACTIVITY_TOLERANCE: Second = Second(1_800);
/// how long a claim, or a machine, is given to show up on its platform's list before a row that
/// has no machine is taken to be dead. A little over one call's timeout.
pub const DEFAULT_SLOT_GRACE: Second = Second(300);

/// The one vendor whose api gives a login and can list and end machines. Any other is a name.
pub const DASH_VENDOR: &str = "dash";

/// What a slot is a quota of: how many rows an engine has is how many of it can run at once.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Engine {
    /// a machine of ours that we don't spawn (the one on a PC): never claimed, never reaped
    Local,
    /// what the api spawns on EC2
    Ec2,
    Rtx4090,
    B6000,
    H200,
}

/// Who runs a worker's machine, for the reaper: it follows from the engine and the vendor
/// (`Worker::platform`) and is stored nowhere.
///
///
/// `Local` is a machine of ours that we don't spawn (the one on a PC): its row is made by hand,
/// no spawn ever claims it, and no reaper run looks at it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Platform {
    Local,
    Ec2,
    Dash,
    /// A machine rented by hand anywhere, set up over ssh with a login the owner gives
    /// (`InitWorkerSvc`). Its rows are made by hand, like dash's. **Nothing here can stop it**: no
    /// platform client lists or terminates it, so the reaper only ends its slot and says so
    /// (Discord), and the owner destroys the machine where it was rented.
    Ssh,
}
displayable!(Platform);

// Who a worker is: the name in its token (`pkg::auth::claims::WorkerClaims`), and the key of its row.
pub use pkg::auth::claims::WorkerId;

pub use pkg::auth::claims::WorkerInstanceId;

/// Where a worker's slot is. The rows are made by hand, once: how many there are is how many
/// machines can run at once.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum WorkerStatus {
    /// no machine, and free to be claimed
    Terminated,
    /// claimed by a spawn that has not yet said its machine was launched
    Starting,
    /// its machine was launched, and has not been seen gone
    Active,
}
displayable!(WorkerStatus);

/// A worker's own record, in its own table: one slot, the rules its machine is held to, and the
/// last time it was seen at work. It holds no key and no wallet: its machine comes in with the
/// token it was spawned with.
///
/// The row is a reservation. What exists is what the platform lists as active, and the reaper
/// brings the two together (`plan`). The reuse of a slot is why a token carries the `generation`
/// it was made for: the one of a machine that is gone must not open the next one.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Worker {
    pub id: WorkerId,
    pub engine: Engine,
    pub status: WorkerStatus,
    /// Bumped by every claim. A token is good for one generation of one slot, and a change of the
    /// status that is not from the generation it was read at is refused (a late write can't free,
    /// or kill, what has since been claimed again).
    pub generation: Generation,
    /// when `status` last changed
    pub status_since: Timestamp,
    /// When the slot was last claimed, and never changed by a status change: the machine's age is
    /// counted from here, by our own clock and not by what the platform says (a start resets
    /// EC2's launch time, and a token is made at the same moment). So the lifetime of a machine and
    /// of its token are the same one, give or take the time a launch takes.
    pub spawned_at: Timestamp,
    pub attribution_ttl: Option<Second>,
    pub maximum_lifetime: Option<Second>,
    pub inactivity_tolerance: Option<Second>,
    /// set at the claim, then by every upload, and by a start or a reboot
    pub last_activity: Option<Timestamp>,
    /// who a rented machine was rented from, set at the claim; it also names the ssh key.
    /// `None` for `Local` and `Ec2`.
    pub vendor: Option<SshProvider>,
    /// The machine this slot was claimed for, when it was set up for one over ssh. With `vendor`
    /// it is how a held slot is found. Kept after the slot is freed, as a record.
    pub instance_id: Option<WorkerInstanceId>,
}

impl Worker {
    pub fn attribution_ttl(&self) -> Second {
        self.attribution_ttl.unwrap_or(DEFAULT_ATTRIBUTION_TTL)
    }

    pub fn maximum_lifetime(&self) -> Second {
        self.maximum_lifetime.unwrap_or(DEFAULT_MAXIMUM_LIFETIME)
    }

    pub fn inactivity_tolerance(&self) -> Second {
        self.inactivity_tolerance
            .unwrap_or(DEFAULT_INACTIVITY_TOLERANCE)
    }

    /// `Local` and `Ec2` by the engine; a rented one is dash's or ssh's by its vendor (a slot
    /// nobody has claimed yet counts as ssh).
    pub fn platform(&self) -> Platform {
        match self.engine {
            Engine::Local => Platform::Local,
            Engine::Ec2 => Platform::Ec2,
            Engine::Rtx4090 | Engine::B6000 | Engine::H200 => {
                if self.vendor.as_ref().is_some_and(|v| v.0 == DASH_VENDOR) {
                    Platform::Dash
                } else {
                    Platform::Ssh
                }
            }
        }
    }

    /// Whether a spawn may claim it: `Terminated`, and not `Local`.
    pub fn is_free(&self) -> bool {
        self.status == WorkerStatus::Terminated && self.engine != Engine::Local
    }

    /// Whether this token opens this worker. For the machines we spawn: the generation is the
    /// one in the row, and the slot is `Starting` or `Active` (a `Terminated` slot refuses, which
    /// is how the end of a machine takes its token away). For `Local`: the generation only, so it
    /// is revoked by changing the generation, by hand.
    pub fn accepts(&self, claims: &WorkerClaims) -> bool {
        if claims.worker != self.id || claims.generation != self.generation {
            return false;
        }
        self.engine == Engine::Local || self.status != WorkerStatus::Terminated
    }

    /// Whether its machine has to go at `now`, and why. Pure: the reaper decides with this and
    /// does nothing else to decide.
    /// - **Lifetime:** `now - spawned_at` over `maximum_lifetime`, whatever the machine is doing,
    ///   paused or not.
    /// - **Inactivity:** `now - last_activity` over `inactivity_tolerance`, no `last_activity` being
    ///   counted from `spawned_at`. Only for a machine that is up: a `paused` one (stopped) is
    ///   taking a break, and only its lifetime ends it.
    ///
    /// When both reasons hold, the lifetime is the one given. Strictly over a limit, so exactly on
    /// it is still allowed.
    pub fn reap_verdict(&self, now: Timestamp, paused: bool) -> Option<ReapReason> {
        if now.0 - self.spawned_at.0 > self.maximum_lifetime().0 {
            return Some(ReapReason::LifetimeExceeded);
        }
        let last_seen = self.last_activity.unwrap_or(self.spawned_at);
        if !paused && now.0 - last_seen.0 > self.inactivity_tolerance().0 {
            return Some(ReapReason::Inactive);
        }
        None
    }
}

/// A machine a platform says is active: the platform's word, in the reaper's terms. It says
/// nothing of when it started: that is the slot's `spawned_at`, ours.
///
/// Active is what bills, as the platform decides it (`WorkerPlatform::active`): a stopped machine
/// is active, spot or not, and one that is shutting down still is until it is terminated.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ActiveWorker {
    pub platform: Platform,
    pub instance: WorkerInstanceId,
    /// Stopped, or on its way to it: the machine is taking a break, and does not go for being
    /// quiet (`Worker::reap_verdict`), only for being old. A platform that can't pause says `false`.
    pub paused: bool,
    /// whose it is, from the tag set at spawn; `None` for a machine that wasn't spawned through us
    pub worker: Option<WorkerId>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ReapReason {
    LifetimeExceeded,
    Inactive,
    /// its worker's slot is `Terminated`: a machine that should not be there, a misconfiguration
    Unclaimed,
}
displayable!(ReapReason);

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReapOutcome {
    pub worker: WorkerId,
    pub instance: WorkerInstanceId,
    pub reason: ReapReason,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReapFailure {
    /// what it was about: an instance id, or the id of a slot
    pub target: String,
    pub message: String,
}

/// What one run did, as what goes to Discord.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReapReport {
    pub platform: Platform,
    pub reaped: Vec<ReapOutcome>,
    /// slots the run set right
    pub healed: Vec<plan::Heal>,
    /// active, and nobody's: only told, never killed
    pub orphans: Vec<ActiveWorker>,
    pub failures: Vec<ReapFailure>,
}

impl ReapReport {
    /// Nothing to say: no Discord message is sent for it.
    pub fn is_quiet(&self) -> bool {
        self.reaped.is_empty()
            && self.healed.is_empty()
            && self.orphans.is_empty()
            && self.failures.is_empty()
    }

    /// The message for Discord.
    pub fn message(&self) -> String {
        let mut lines = vec![format!("reaper [{}]", self.platform)];
        for r in &self.reaped {
            lines.push(format!(
                "reaped {} (worker {}): {:?}",
                r.instance.0, r.worker.0, r.reason
            ));
        }
        for h in &self.healed {
            lines.push(format!(
                "healed slot {}: {} -> {} ({:?})",
                h.worker.0, h.from, h.to, h.why
            ));
        }
        for o in &self.orphans {
            lines.push(format!("orphan {} (not ours to end)", o.instance.0));
        }
        for f in &self.failures {
            lines.push(format!("failed {}: {}", f.target, f.message));
        }
        lines.join("\n")
    }
}

#[cfg(test)]
mod tests {
    use pkg::auth::claims::WorkerClaims;

    use super::*;

    const START: Timestamp = Timestamp(1_000_000);

    pub(crate) fn worker() -> Worker {
        Worker {
            id: WorkerId("dash-1".into()),
            engine: Engine::Rtx4090,
            status: WorkerStatus::Active,
            generation: Generation(4),
            status_since: START,
            spawned_at: START,
            attribution_ttl: None,
            maximum_lifetime: None,
            inactivity_tolerance: None,
            last_activity: None,
            vendor: Some(SshProvider(DASH_VENDOR.into())),
            instance_id: None,
        }
    }

    fn at(secs_after_start: i64) -> Timestamp {
        Timestamp(START.0 + secs_after_start)
    }

    fn claims(worker: &str, generation: Generation) -> WorkerClaims {
        WorkerClaims {
            worker: WorkerId(worker.into()),
            generation,
            iat: START,
            exp: at(3_600),
        }
    }

    #[test]
    fn a_worker_with_no_rules_of_its_own_gets_the_defaults() {
        let w = worker();
        assert_eq!(w.maximum_lifetime(), DEFAULT_MAXIMUM_LIFETIME);
        assert_eq!(w.inactivity_tolerance(), DEFAULT_INACTIVITY_TOLERANCE);
        assert_eq!(DEFAULT_MAXIMUM_LIFETIME, Second(10_800));
        assert_eq!(DEFAULT_INACTIVITY_TOLERANCE, Second(1_800));
        assert_eq!(DEFAULT_SLOT_GRACE, Second(300));
    }

    #[test]
    fn its_own_rules_win_over_the_defaults() {
        let w = Worker {
            maximum_lifetime: Some(Second(60)),
            inactivity_tolerance: Some(Second(10)),
            ..worker()
        };
        assert_eq!(w.maximum_lifetime(), Second(60));
        assert_eq!(w.inactivity_tolerance(), Second(10));
    }

    // ---- the slot ----

    #[test]
    fn the_platform_follows_the_engine_and_the_vendor() {
        let of = |engine, vendor: Option<&str>| {
            Worker {
                engine,
                vendor: vendor.map(|v| SshProvider(v.into())),
                ..worker()
            }
            .platform()
        };
        assert_eq!(of(Engine::Local, None), Platform::Local);
        assert_eq!(of(Engine::Ec2, None), Platform::Ec2);
        assert_eq!(of(Engine::B6000, Some(DASH_VENDOR)), Platform::Dash);
        assert_eq!(of(Engine::B6000, Some("rackloom")), Platform::Ssh);
        assert_eq!(of(Engine::B6000, None), Platform::Ssh);
    }

    #[test]
    fn only_a_terminated_slot_of_ours_is_free() {
        let free = Worker {
            status: WorkerStatus::Terminated,
            ..worker()
        };
        assert!(free.is_free());
        for status in [WorkerStatus::Starting, WorkerStatus::Active] {
            assert!(!Worker {
                status,
                ..free.clone()
            }
            .is_free());
        }
    }

    #[test]
    fn the_local_worker_is_never_free_to_claim() {
        let local = Worker {
            engine: Engine::Local,
            status: WorkerStatus::Terminated,
            ..worker()
        };
        assert!(!local.is_free());
    }

    #[test]
    fn a_token_opens_its_own_slot_while_it_is_starting_or_active() {
        for status in [WorkerStatus::Starting, WorkerStatus::Active] {
            let w = Worker { status, ..worker() };
            assert!(w.accepts(&claims("dash-1", Generation(4))));
        }
    }

    #[test]
    fn a_terminated_slot_takes_its_token_away() {
        let w = Worker {
            status: WorkerStatus::Terminated,
            ..worker()
        };
        assert!(!w.accepts(&claims("dash-1", Generation(4))));
    }

    #[test]
    fn the_token_of_a_machine_that_is_gone_does_not_open_the_next_one() {
        // the slot was claimed again: generation 5, the old token says 4
        let w = Worker {
            generation: Generation(5),
            ..worker()
        };
        assert!(!w.accepts(&claims("dash-1", Generation(4))));
        assert!(w.accepts(&claims("dash-1", Generation(5))));
    }

    #[test]
    fn a_token_for_another_worker_is_refused() {
        assert!(!worker().accepts(&claims("dash-2", Generation(4))));
    }

    #[test]
    fn the_local_worker_is_let_in_by_its_generation_whatever_its_status() {
        let local = Worker {
            engine: Engine::Local,
            status: WorkerStatus::Terminated,
            ..worker()
        };
        assert!(local.accepts(&claims("dash-1", Generation(4))));
        // revoked by hand, by changing the generation
        let revoked = Worker {
            generation: Generation(5),
            ..local
        };
        assert!(!revoked.accepts(&claims("dash-1", Generation(4))));
    }

    // ---- the verdict ----

    #[test]
    fn a_fresh_busy_worker_is_left_alone() {
        let w = Worker {
            last_activity: Some(at(590)),
            ..worker()
        };
        assert_eq!(w.reap_verdict(at(600), false), None);
    }

    #[test]
    fn it_goes_when_it_outlives_its_lifetime() {
        // busy to the last second, but 3h and one second is too long
        let w = Worker {
            last_activity: Some(at(10_800)),
            ..worker()
        };
        assert_eq!(
            w.reap_verdict(at(10_801), false),
            Some(ReapReason::LifetimeExceeded)
        );
    }

    #[test]
    fn exactly_the_lifetime_is_still_allowed() {
        let w = Worker {
            last_activity: Some(at(10_800)),
            ..worker()
        };
        assert_eq!(w.reap_verdict(at(10_800), false), None);
    }

    #[test]
    fn it_goes_when_it_has_been_quiet_longer_than_it_tolerates() {
        let w = Worker {
            last_activity: Some(at(100)),
            ..worker()
        };
        assert_eq!(
            w.reap_verdict(at(100 + 1_801), false),
            Some(ReapReason::Inactive)
        );
        // exactly the tolerance is still allowed
        assert_eq!(w.reap_verdict(at(100 + 1_800), false), None);
    }

    #[test]
    fn a_worker_never_seen_is_counted_quiet_from_its_spawn() {
        let w = worker();
        assert_eq!(w.reap_verdict(at(1_800), false), None);
        assert_eq!(w.reap_verdict(at(1_801), false), Some(ReapReason::Inactive));
    }

    #[test]
    fn when_both_hold_the_lifetime_is_the_reason_given() {
        let w = Worker {
            last_activity: Some(at(0)),
            ..worker()
        };
        assert_eq!(
            w.reap_verdict(at(20_000), false),
            Some(ReapReason::LifetimeExceeded)
        );
    }

    #[test]
    fn its_own_tolerance_is_the_one_used() {
        let w = Worker {
            inactivity_tolerance: Some(Second(10)),
            last_activity: Some(at(0)),
            ..worker()
        };
        assert_eq!(w.reap_verdict(at(10), false), None);
        assert_eq!(w.reap_verdict(at(11), false), Some(ReapReason::Inactive));
    }

    /// the age is ours: the slot's `spawned_at`, not a time a platform reports
    #[test]
    fn the_lifetime_is_counted_from_the_spawn_and_from_nothing_else() {
        let w = Worker {
            spawned_at: at(5_000),
            last_activity: Some(at(14_000)),
            ..worker()
        };
        // 10_800 after 5_000 is 15_800
        assert_eq!(w.reap_verdict(at(15_800), false), None);
        assert_eq!(
            w.reap_verdict(at(15_801), false),
            Some(ReapReason::LifetimeExceeded)
        );
    }

    #[test]
    fn a_paused_machine_is_not_ended_for_being_quiet() {
        let w = Worker {
            last_activity: Some(at(0)),
            ..worker()
        };
        // quiet for an hour: a break
        assert_eq!(w.reap_verdict(at(3_600), true), None);
        assert_eq!(w.reap_verdict(at(3_600), false), Some(ReapReason::Inactive));
    }

    #[test]
    fn a_paused_machine_is_still_ended_for_its_age() {
        let w = Worker {
            last_activity: Some(at(0)),
            ..worker()
        };
        assert_eq!(
            w.reap_verdict(at(10_801), true),
            Some(ReapReason::LifetimeExceeded)
        );
        assert_eq!(w.reap_verdict(at(10_800), true), None);
    }

    #[test]
    fn a_clock_a_little_behind_never_condemns() {
        // last_activity in the future of `now` (skew between the api and the platform)
        let w = Worker {
            last_activity: Some(at(500)),
            ..worker()
        };
        assert_eq!(w.reap_verdict(at(400), false), None);
    }

    // ---- the report ----

    fn machine(instance: &str, worker: Option<&str>) -> ActiveWorker {
        ActiveWorker {
            platform: Platform::Ec2,
            instance: WorkerInstanceId(instance.into()),
            paused: false,
            worker: worker.map(|w| WorkerId(w.into())),
        }
    }

    fn report() -> ReapReport {
        ReapReport {
            platform: Platform::Ec2,
            reaped: vec![],
            healed: vec![],
            orphans: vec![],
            failures: vec![],
        }
    }

    fn heal() -> plan::Heal {
        plan::Heal {
            worker: WorkerId("w1".into()),
            generation: Generation(2),
            from: WorkerStatus::Active,
            to: WorkerStatus::Terminated,
            why: plan::HealReason::MachineGone,
        }
    }

    #[test]
    fn a_run_that_did_nothing_has_nothing_to_say() {
        assert!(report().is_quiet());
    }

    #[test]
    fn a_kill_a_heal_an_orphan_or_a_failure_each_is_worth_saying() {
        let reaped = ReapReport {
            reaped: vec![ReapOutcome {
                worker: WorkerId("w".into()),
                instance: WorkerInstanceId("i-1".into()),
                reason: ReapReason::Inactive,
            }],
            ..report()
        };
        let healed = ReapReport {
            healed: vec![heal()],
            ..report()
        };
        let orphans = ReapReport {
            orphans: vec![machine("i-2", None)],
            ..report()
        };
        let failures = ReapReport {
            failures: vec![ReapFailure {
                target: "i-3".into(),
                message: "boom".into(),
            }],
            ..report()
        };
        for r in [reaped, healed, orphans, failures] {
            assert!(!r.is_quiet());
        }
    }

    #[test]
    fn the_message_names_each_machine_slot_and_why() {
        let r = ReapReport {
            reaped: vec![ReapOutcome {
                worker: WorkerId("dash-1".into()),
                instance: WorkerInstanceId("i-1".into()),
                reason: ReapReason::LifetimeExceeded,
            }],
            healed: vec![heal()],
            orphans: vec![machine("i-2", None)],
            failures: vec![ReapFailure {
                target: "i-3".into(),
                message: "timed out".into(),
            }],
            ..report()
        };
        let message = r.message().to_lowercase();
        for needle in [
            "dash-1",
            "i-1",
            "lifetimeexceeded",
            "w1",
            "machinegone",
            "i-2",
            "i-3",
            "timed out",
        ] {
            assert!(
                message.contains(needle),
                "{needle:?} missing from {message:?}"
            );
        }
    }
}
