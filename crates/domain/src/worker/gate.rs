//! Why a worker's token is not let in: the pure part of the worker gate
//! (`usecases::agent::worker_auth`), so the usecase only does the I/O and the reporting.

use pkg::{auth::claims::WorkerClaims, types::time::Timestamp};

use crate::worker::Worker;

/// Why a token that **is ours** (its signature is good) does not open its slot. Said to the owner
/// (Discord), never to the caller: the caller gets one `NotAllowed` for all of them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WorkerRefusal {
    /// `exp` has passed: the machine's time is up, and it is still calling
    Expired,
    /// the slot is `Terminated`: the reaper or the owner ended it, and the machine is still calling
    SlotEnded,
    /// the slot was claimed again (`generation` moved): a machine of an earlier life is still calling
    Replaced,
}

/// `None` when the token opens the slot. Checked in this order, so each token gets one reason:
/// 1. `claims.exp <= now`: `Expired`
/// 2. the slot's `generation` is not the token's: `Replaced` (before the status: a slot that was
///    ended and claimed again is `Replaced`, not "ended", for the one asking with the old token)
/// 3. the slot is `Terminated` (and not `Local`, see `Worker::accepts`): `SlotEnded`
///
/// It must agree with `Worker::accepts` on everything but `exp`: a token is let in exactly when
/// this says `None` and `exp` is in the future.
pub fn worker_refusal(
    claims: &WorkerClaims,
    slot: &Worker,
    now: Timestamp,
) -> Option<WorkerRefusal> {
    if claims.exp.0 <= now.0 {
        Some(WorkerRefusal::Expired)
    } else if claims.generation != slot.generation {
        Some(WorkerRefusal::Replaced)
    } else if !slot.accepts(claims) {
        Some(WorkerRefusal::SlotEnded)
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use pkg::{
        auth::claims::WorkerId,
        types::{time::Second, unit::Generation},
    };

    use super::*;
    use crate::worker::{Platform, WorkerStatus};

    const NOW: Timestamp = Timestamp(100_000);
    const NOT_BUILT: &str =
        "worker gate: not implemented yet (todo!), see todos/feats/workers-are-slots.md";

    fn claims(generation: u64, exp: i64) -> WorkerClaims {
        WorkerClaims {
            worker: WorkerId("dash1".into()),
            generation: Generation(generation),
            iat: Timestamp(exp - 10_800),
            exp: Timestamp(exp),
        }
    }

    fn slot(platform: Platform, status: WorkerStatus, generation: u64) -> Worker {
        Worker {
            id: WorkerId("dash1".into()),
            platform,
            status,
            generation: Generation(generation),
            status_since: NOW,
            spawned_at: NOW,
            attribution_ttl: None,
            maximum_lifetime: Some(Second(10_800)),
            inactivity_tolerance: None,
            last_activity: None,
            instance_id: None,
        }
    }

    #[test]
    #[ignore = "worker gate: not implemented yet (todo!), see todos/feats/workers-are-slots.md"]
    fn a_live_token_for_the_current_generation_of_a_held_slot_opens_it() {
        for status in [WorkerStatus::Starting, WorkerStatus::Active] {
            let slot = slot(Platform::Dash, status, 3);
            assert_eq!(
                worker_refusal(&claims(3, NOW.0 + 60), &slot, NOW),
                None,
                "{NOT_BUILT}"
            );
        }
    }

    #[test]
    #[ignore = "worker gate: not implemented yet (todo!), see todos/feats/workers-are-slots.md"]
    fn a_token_past_its_exp_is_expired_even_when_the_slot_is_fine() {
        let slot = slot(Platform::Dash, WorkerStatus::Active, 3);
        assert_eq!(
            worker_refusal(&claims(3, NOW.0), &slot, NOW),
            Some(WorkerRefusal::Expired)
        );
        assert_eq!(
            worker_refusal(&claims(3, NOW.0 - 1), &slot, NOW),
            Some(WorkerRefusal::Expired)
        );
    }

    #[test]
    #[ignore = "worker gate: not implemented yet (todo!), see todos/feats/workers-are-slots.md"]
    fn a_token_of_an_earlier_generation_is_replaced_whatever_the_status() {
        for status in [
            WorkerStatus::Terminated,
            WorkerStatus::Starting,
            WorkerStatus::Active,
        ] {
            let slot = slot(Platform::Dash, status, 4);
            assert_eq!(
                worker_refusal(&claims(3, NOW.0 + 60), &slot, NOW),
                Some(WorkerRefusal::Replaced)
            );
        }
    }

    #[test]
    #[ignore = "worker gate: not implemented yet (todo!), see todos/feats/workers-are-slots.md"]
    fn a_terminated_slot_ends_its_token_but_a_local_one_has_no_such_end() {
        let ended = slot(Platform::Dash, WorkerStatus::Terminated, 3);
        assert_eq!(
            worker_refusal(&claims(3, NOW.0 + 60), &ended, NOW),
            Some(WorkerRefusal::SlotEnded)
        );
        let local = slot(Platform::Local, WorkerStatus::Terminated, 3);
        assert_eq!(worker_refusal(&claims(3, NOW.0 + 60), &local, NOW), None);
    }

    #[test]
    #[ignore = "worker gate: not implemented yet (todo!), see todos/feats/workers-are-slots.md"]
    fn it_agrees_with_the_slots_own_accepts() {
        for platform in [Platform::Local, Platform::Ec2, Platform::Dash] {
            for status in [
                WorkerStatus::Terminated,
                WorkerStatus::Starting,
                WorkerStatus::Active,
            ] {
                for generation in [2, 3] {
                    let slot = slot(platform, status, 3);
                    let c = claims(generation, NOW.0 + 60);
                    assert_eq!(
                        worker_refusal(&c, &slot, NOW).is_none(),
                        slot.accepts(&c),
                        "{platform:?} {status:?} {generation}"
                    );
                }
            }
        }
    }
}
