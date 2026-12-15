# Plan: reaper for idle GPU instances (not started)

Goal: an instance that has stopped producing output is terminated, even when the code on the instance is stuck, dead or lying. Today nothing does this, so a forgotten or hung spot instance bills until someone notices.

Status: brainstormed only. Build after the plap-ec2 control plane (`nodes/ec2`) is deployed and the Rust signing client exists.

## Principle

The reaper runs outside the instance. Anything that runs on the instance can only report "I am fine", and a stuck or compromised instance reports that forever or not at all.

## Triggers (independent, each is enough on its own)

1. **Idle.** The worker's last heartbeat is older than `X` minutes.
2. **Maximum age.** `launchedAt` is older than a hard cap (8 to 12 hours), whatever the heartbeat says. It covers an instance that keeps sending heartbeats, and one that never started. It needs no heartbeat at all.
3. **Backstop.** An AWS Budgets alarm, for the day the reaper itself has stopped running.

## Heartbeat

- Signal: the worker asks for a presign (`/hq/upload/presign` or `/presign/attributed`). It only does that once an output is finished, which is what "active" should mean here.
- Not `lastLogin`: it changes only when a token expires, not per request.
- Store `lastActiveAt` on the worker's user row (or a small heartbeat item), written by the presign usecases when the caller's role is `worker`. Skip the write if the stored value is under a minute old.
- One worker wallet cannot tell instances apart. Fine while `ec2_max_instances = 1`. With more, the worker also sends its instance id (from the instance metadata), and the reaper only trusts ids it lists itself.

## What a run does

1. `/compute/list`: keep the instances that are `running`.
2. Skip any younger than the grace period, from `launchedAt`: a new instance boots and loads models before its first output.
3. Terminate (`/compute/terminate`) if the heartbeat is older than `X`, or the age is over the cap.
4. Then `/compute/dns/clear` with the instance's public IP: a reaped instance can't clear the record itself.

Idempotent, logs every decision. Start in dry-run mode (log only) for a few days before it terminates anything.

## Where it runs

The Rust cron Lambda (EventBridge), calling plap-ec2 as the `api` user. The policy sits where the heartbeat is, and plap-ec2 stays a thin control plane. The other option, a scheduled run of plap-ec2 itself, would duplicate the policy in node and need read access to the users table.

## Open decisions

- `X`: longer than the longest job that produces no output (a long i2v). A job running that long looks idle to this signal, and would be reaped by mistake.
- Cadence: a 30 minute cron leaves an idle instance up to `X` + 30 minutes. 5 to 10 minutes costs almost nothing and tightens it.
- Maximum age cap and grace period values.

## Needs first

- The Rust client that signs requests to plap-ec2 (needed by plap-api anyway).
- Deploy `nodes/ec2` and confirm `/compute/list` and `/compute/terminate` work against `us-east-1`.
