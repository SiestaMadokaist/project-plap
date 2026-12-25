use pkg::types::{
    time::{Second, Timestamp},
    unit::Generation,
};
use serde::{Deserialize, Serialize};

use super::{ActiveWorker, Platform, ReapReason, Worker, WorkerId, WorkerStatus};

/// Why a slot's status is changed by the reaper.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum HealReason {
    /// `Starting`, and its machine is there: the spawn died before it said so
    Confirmed,
    /// `Starting`, and no machine came: the launch failed, or the spawn died
    LaunchFailed,
    /// `Active`, and its machine is gone: a spot interruption, a kill by hand, a crash
    MachineGone,
}

/// One change to make to one slot, only if it is still at `generation` and `from` when it is made.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Heal {
    pub worker: WorkerId,
    pub generation: Generation,
    pub from: WorkerStatus,
    pub to: WorkerStatus,
    pub why: HealReason,
}

/// A machine to end, and whose it is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Termination {
    pub machine: ActiveWorker,
    pub worker: WorkerId,
    pub reason: ReapReason,
}

/// What one run is to do, decided from what the table says and what the platform lists.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ReapPlan {
    pub terminate: Vec<Termination>,
    pub heals: Vec<Heal>,
    /// active, and no slot of this platform is theirs: told, never ended
    pub orphans: Vec<ActiveWorker>,
}

/// The whole decision of a run, and nothing else decides: no I/O, so it is tested with no mocks.
/// `workers` is every slot of `platform` (and may hold others, which are ignored), and `active`
/// is the platform's *complete* list of what bills. The caller must not call it with a list that
/// failed or was cut short: a machine missing from it is a slot released.
///
/// For each machine, by the slot its tag names:
///
/// | slot | machine | plan |
/// |---|---|---|
/// | none, or no tag | active | orphan |
/// | `Terminated` | active | terminate (`Unclaimed`: a machine that should not be there) |
/// | `Starting` | active | heal to `Active` (`Confirmed`), and the verdict below |
/// | `Active` | active | the verdict (`Worker::reap_verdict`, with whether the machine is paused): terminate, or leave |
///
/// And for each slot of the platform that has no machine, (`Local` never, it has no platform):
///
/// | slot | status for longer than `grace` | plan |
/// |---|---|---|
/// | `Starting` | yes | heal to `Terminated` (`LaunchFailed`) |
/// | `Active` | yes | heal to `Terminated` (`MachineGone`) |
/// | any | no | leave: a launch takes a moment to be listed |
///
/// A machine that is ended is still active until the platform says it is terminated, so its slot
/// is not healed in the same run: the next one does it.
pub fn plan(
    platform: Platform,
    workers: &[Worker],
    active: &[ActiveWorker],
    now: Timestamp,
    grace: Second,
) -> ReapPlan {
    let mut plan = ReapPlan::default();
    // `Local` has no platform to list from, and is never touched by a run
    let ours = |w: &&Worker| w.platform() == platform && w.platform() != Platform::Local;
    let slot_of = |m: &ActiveWorker| {
        let id = m.worker.as_ref()?;
        workers.iter().filter(ours).find(|w| &w.id == id)
    };

    for machine in active {
        let Some(slot) = slot_of(machine) else {
            plan.orphans.push(machine.clone());
            continue;
        };
        let terminate = |reason| Termination {
            machine: machine.clone(),
            worker: slot.id.clone(),
            reason,
        };
        match slot.status {
            WorkerStatus::Terminated => plan.terminate.push(terminate(ReapReason::Unclaimed)),
            WorkerStatus::Starting | WorkerStatus::Active => {
                if let Some(reason) = slot.reap_verdict(now, machine.paused) {
                    plan.terminate.push(terminate(reason));
                } else if slot.status == WorkerStatus::Starting {
                    plan.heals.push(Heal {
                        worker: slot.id.clone(),
                        generation: slot.generation,
                        from: WorkerStatus::Starting,
                        to: WorkerStatus::Active,
                        why: HealReason::Confirmed,
                    });
                }
            }
        }
    }

    for slot in workers.iter().filter(ours) {
        let has_machine = active.iter().any(|m| m.worker.as_ref() == Some(&slot.id));
        if has_machine || now.0 - slot.status_since.0 <= grace.0 {
            continue;
        }
        let why = match slot.status {
            WorkerStatus::Terminated => continue,
            WorkerStatus::Starting => HealReason::LaunchFailed,
            WorkerStatus::Active => HealReason::MachineGone,
        };
        plan.heals.push(Heal {
            worker: slot.id.clone(),
            generation: slot.generation,
            from: slot.status,
            to: WorkerStatus::Terminated,
            why,
        });
    }
    plan
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::worker::{Worker, WorkerInstanceId};
    use crate::{
        commands::ssh::SshProvider,
        worker::{Engine, DASH_VENDOR},
    };

    const NOW: Timestamp = Timestamp(2_000_000);
    const GRACE: Second = Second(300);
    const HOUR: i64 = 3_600;

    fn slot(id: &str, status: WorkerStatus, since_ago: i64) -> Worker {
        Worker {
            id: WorkerId(id.into()),
            engine: Engine::Ec2,
            vendor: None,
            status,
            generation: Generation(7),
            status_since: Timestamp(NOW.0 - since_ago),
            // claimed when it entered its status, in these cases
            spawned_at: Timestamp(NOW.0 - since_ago),
            attribution_ttl: None,
            maximum_lifetime: None,
            inactivity_tolerance: None,
            // seen a minute ago: never idle
            last_activity: Some(Timestamp(NOW.0 - 60)),
            instance_id: None,
        }
    }

    /// a machine of the slot `owner` (an orphan if `None`); its age is its slot's `spawned_at`
    fn machine(instance: &str, owner: Option<&str>) -> ActiveWorker {
        ActiveWorker {
            platform: Platform::Ec2,
            instance: WorkerInstanceId(instance.into()),
            paused: false,
            worker: owner.map(|o| WorkerId(o.into())),
        }
    }

    fn paused(machine: ActiveWorker) -> ActiveWorker {
        ActiveWorker {
            paused: true,
            ..machine
        }
    }

    fn run(workers: &[Worker], active: &[ActiveWorker]) -> ReapPlan {
        plan(Platform::Ec2, workers, active, NOW, GRACE)
    }

    fn heal(worker: &str, from: WorkerStatus, to: WorkerStatus, why: HealReason) -> Heal {
        Heal {
            worker: WorkerId(worker.into()),
            generation: Generation(7),
            from,
            to,
            why,
        }
    }

    // ---- machines ----

    #[test]
    fn a_healthy_machine_in_an_active_slot_is_left_alone() {
        let p = run(
            &[slot("w1", WorkerStatus::Active, HOUR)],
            &[machine("i-1", Some("w1"))],
        );
        assert_eq!(p, ReapPlan::default());
    }

    #[test]
    fn a_machine_past_its_lifetime_is_ended() {
        let p = run(
            &[slot("w1", WorkerStatus::Active, 5 * HOUR)],
            &[machine("i-1", Some("w1"))],
        );
        assert_eq!(p.terminate.len(), 1);
        assert_eq!(p.terminate[0].machine.instance.0, "i-1");
        assert_eq!(p.terminate[0].worker, WorkerId("w1".into()));
        assert_eq!(p.terminate[0].reason, ReapReason::LifetimeExceeded);
    }

    #[test]
    fn a_machine_that_went_quiet_is_ended() {
        let mut quiet = slot("w1", WorkerStatus::Active, HOUR);
        quiet.last_activity = Some(Timestamp(NOW.0 - 40 * 60));
        let p = run(&[quiet], &[machine("i-1", Some("w1"))]);
        assert_eq!(p.terminate[0].reason, ReapReason::Inactive);
    }

    #[test]
    fn a_paused_machine_that_went_quiet_is_left_alone() {
        let mut quiet = slot("w1", WorkerStatus::Active, HOUR);
        quiet.last_activity = Some(Timestamp(NOW.0 - 40 * 60));
        let p = run(&[quiet], &[paused(machine("i-1", Some("w1")))]);
        assert_eq!(p, ReapPlan::default());
    }

    #[test]
    fn a_paused_machine_past_its_lifetime_is_ended() {
        let p = run(
            &[slot("w1", WorkerStatus::Active, 5 * HOUR)],
            &[paused(machine("i-1", Some("w1")))],
        );
        assert_eq!(p.terminate.len(), 1);
        assert_eq!(p.terminate[0].reason, ReapReason::LifetimeExceeded);
    }

    #[test]
    fn a_paused_machine_in_a_terminated_slot_is_ended_all_the_same() {
        let p = run(
            &[slot("w1", WorkerStatus::Terminated, HOUR)],
            &[paused(machine("i-1", Some("w1")))],
        );
        assert_eq!(p.terminate[0].reason, ReapReason::Unclaimed);
    }

    #[test]
    fn a_machine_in_a_terminated_slot_is_ended_as_a_misconfiguration() {
        // the slot is free, so nobody claimed this machine: it should not be there
        let p = run(
            &[slot("w1", WorkerStatus::Terminated, HOUR)],
            &[machine("i-1", Some("w1"))],
        );
        assert_eq!(p.terminate.len(), 1);
        assert_eq!(p.terminate[0].reason, ReapReason::Unclaimed);
    }

    #[test]
    fn a_machine_with_no_tag_is_an_orphan_and_not_ended() {
        let p = run(&[], &[machine("i-9", None)]);
        assert_eq!(p.orphans.len(), 1);
        assert!(p.terminate.is_empty());
    }

    #[test]
    fn a_machine_whose_slot_is_not_in_the_table_is_an_orphan_too() {
        let p = run(&[], &[machine("i-9", Some("ghost"))]);
        assert_eq!(p.orphans.len(), 1);
        assert!(p.terminate.is_empty());
    }

    #[test]
    fn a_machine_of_a_slot_of_another_platform_is_an_orphan_here() {
        let mut dash = slot("w1", WorkerStatus::Active, HOUR);
        dash.engine = Engine::Rtx4090;
        dash.vendor = Some(SshProvider(DASH_VENDOR.into()));
        let p = run(&[dash], &[machine("i-1", Some("w1"))]);
        assert_eq!(p.orphans.len(), 1);
        assert!(p.heals.is_empty() && p.terminate.is_empty());
    }

    // ---- slots with a machine ----

    #[test]
    fn a_starting_slot_whose_machine_is_there_becomes_active() {
        let p = run(
            &[slot("w1", WorkerStatus::Starting, 60)],
            &[machine("i-1", Some("w1"))],
        );
        assert_eq!(
            p.heals,
            [heal(
                "w1",
                WorkerStatus::Starting,
                WorkerStatus::Active,
                HealReason::Confirmed
            )]
        );
        assert!(p.terminate.is_empty());
    }

    // ---- slots with no machine ----

    #[test]
    fn a_starting_slot_that_got_no_machine_is_freed_after_the_grace() {
        let p = run(&[slot("w1", WorkerStatus::Starting, 301)], &[]);
        assert_eq!(
            p.heals,
            [heal(
                "w1",
                WorkerStatus::Starting,
                WorkerStatus::Terminated,
                HealReason::LaunchFailed
            )]
        );
    }

    #[test]
    fn an_active_slot_whose_machine_is_gone_is_freed_after_the_grace() {
        let p = run(&[slot("w1", WorkerStatus::Active, 2 * HOUR)], &[]);
        assert_eq!(
            p.heals,
            [heal(
                "w1",
                WorkerStatus::Active,
                WorkerStatus::Terminated,
                HealReason::MachineGone
            )]
        );
    }

    #[test]
    fn a_slot_is_given_the_grace_to_show_up_on_the_list() {
        for status in [WorkerStatus::Starting, WorkerStatus::Active] {
            // exactly the grace is still within it
            assert!(run(&[slot("w1", status, 300)], &[]).heals.is_empty());
            assert!(run(&[slot("w1", status, 10)], &[]).heals.is_empty());
        }
    }

    #[test]
    fn a_free_slot_with_no_machine_is_nothing_to_do() {
        assert_eq!(
            run(&[slot("w1", WorkerStatus::Terminated, 5 * HOUR)], &[]),
            ReapPlan::default()
        );
    }

    #[test]
    fn the_heal_is_for_the_generation_that_was_read() {
        let mut s = slot("w1", WorkerStatus::Active, 2 * HOUR);
        s.generation = Generation(41);
        let p = run(&[s], &[]);
        assert_eq!(p.heals[0].generation, Generation(41));
    }

    // ---- what is not ours to touch ----

    #[test]
    fn a_slot_of_another_platform_is_not_healed() {
        let mut dash = slot("w1", WorkerStatus::Active, 2 * HOUR);
        dash.engine = Engine::Rtx4090;
        dash.vendor = Some(SshProvider(DASH_VENDOR.into()));
        assert_eq!(run(&[dash], &[]), ReapPlan::default());
    }

    #[test]
    fn the_local_worker_is_never_healed_nor_ended() {
        let mut local = slot("pc", WorkerStatus::Active, 2 * HOUR);
        local.engine = Engine::Local;
        assert_eq!(run(&[local.clone()], &[]), ReapPlan::default());
        // even if some machine of a platform says it is the local one's
        let p = plan(
            Platform::Local,
            &[local],
            &[machine("i-1", Some("pc"))],
            NOW,
            GRACE,
        );
        assert!(p.terminate.is_empty() && p.heals.is_empty());
    }

    // ---- both at once ----

    /// a machine that is being ended is still active until the platform says it is gone, so its
    /// slot is let go of by the next run, not this one
    #[test]
    fn the_slot_of_a_machine_being_ended_is_not_freed_in_the_same_run() {
        let p = run(
            &[slot("w1", WorkerStatus::Active, 5 * HOUR)],
            &[machine("i-1", Some("w1"))],
        );
        assert_eq!(p.terminate.len(), 1);
        assert!(p.heals.is_empty());
    }

    #[test]
    fn each_slot_and_machine_is_decided_on_its_own() {
        let p = run(
            &[
                slot("ok", WorkerStatus::Active, HOUR),
                slot("old", WorkerStatus::Active, 5 * HOUR),
                slot("dead", WorkerStatus::Active, 2 * HOUR),
                slot("free", WorkerStatus::Terminated, HOUR),
            ],
            &[
                machine("i-ok", Some("ok")),
                machine("i-old", Some("old")),
                machine("i-x", None),
            ],
        );
        assert_eq!(p.terminate.len(), 1);
        assert_eq!(p.terminate[0].machine.instance.0, "i-old");
        assert_eq!(p.heals.len(), 1);
        assert_eq!(p.heals[0].worker, WorkerId("dead".into()));
        assert_eq!(p.orphans.len(), 1);
    }
}
