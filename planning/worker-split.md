# Plan: workers are not users

Status: designed as a compiling skeleton (every body `todo!`); nothing live uses it yet.
Written by the designer role (`agents/designer.md`).

## The shape

- A worker is a **slot**: a row in its own table (`{stage}-workers`, key `id`), made by hand. How
  many rows there are is how many machines can run at once. `platform` is `local | ec2 | dash`.
- `status` is `terminated` (free), `starting` (claimed, launch not confirmed) or `active`. It is a
  reservation, not the truth: the truth is what the platform lists as **active**, i.e. billing,
  and each platform's adapter decides that in its own words. The rule is the same everywhere and
  has no special case: anything but terminated, a stopped machine included (it still bills its
  disk, spot or not), so the reaper ends it when its lifetime is up.
- **Age is ours.** A machine's lifetime is counted from the slot's `spawned_at` (set by the claim),
  not from the launch time a platform reports, so it is the same clock as the token's `exp`. A
  *paused* (stopped) machine is not ended for being quiet, only for being old: a break is allowed,
  spot or on demand. A start or a reboot refreshes `last_activity`, and extends nothing else.
- A spawn **claims** a free slot atomically (`generation + 1`, `starting`), mints a token for that
  slot and generation, launches, then says `active`. The machine never logs in: it comes up with the
  token. A token opens a slot only while it is `starting`/`active` and at the same generation, so the
  end of a machine takes its token away, and a slot's next machine is not opened by the old token.
- Workers have their own claims type (`WorkerClaims`), so neither kind of token decodes as the
  other, and `Context::auth()` is `None` for a worker: every existing usecase that wants a user
  already refuses a worker, unchanged.
- **The reaper** (`crates/reaper`, one lambda, two schedules five minutes apart) asks a platform for
  its complete list of active machines, reads every slot of that platform, and `plan` decides, with
  no I/O: machines to end (over lifetime, idle, or in a `terminated` slot), slots to set right
  (`starting` with its machine = `active`; `starting`/`active` with no machine past the grace =
  `terminated`), and orphans (told, never ended). A run whose list failed changes nothing.
- `local` (the PC worker) is a row too, made by hand, never claimed, never reaped. Its token is
  minted by hand for about a day and renewed when its process is restarted; it is revoked by
  changing its `generation`.

## What is additive and safe (done)

`Worker`, `WorkerStatus`, `Platform::Local`, `plan`, `WorkerClaims`, `Context::for_worker/worker`,
`WorkerRepository` + `DDBWorkerRepository`, `WorkerTokenIssuer/Validator` + `WorkerJwt`, the
workers table (with a `platform` index) and its IAM, the reaper and its schedules.

## Migration, in this order (each step keeps the system working)

1. Implement `plan`, `Worker`'s methods, `Context::worker`, `WorkerJwt`, `DDBWorkerRepository`, the
   platform adapters, `ReapSvc`. Make the tests pass.
2. Apply terraform (the table first, before anything reads it). The reaper signs its calls to
   plap-ec2 with its **own wallet**: **make a user row by hand for its address with the role
   `api`** (plap-ec2 lets in any user with the role `api` or `worker`; `Role::Worker` is going away
   on the Rust side) and put the key in `.env.reaper` (`REAPER_PRIVKEY`, `REAPER_ADDRESS`). Then
   **make the slot rows by hand**: one per machine you want to be able to run, `status = terminated`, `generation = 0`,
   `platform` = `ec2` or `dash`; and one for the PC worker (`platform = local`).
3. Wire the api: `ApiRepos` gets `HasWorker` (a real `DDBWorkerRepository`), `ApiClients` gets the
   worker token issuer and validator. Nothing calls them yet.
4. The auth middleware (`bin/api/http/middleware.rs`): a worker route accepts a `WorkerClaims` token,
   loads the row, checks `Worker::accepts`, and builds `Context::for_worker`; user routes still take
   `AuthClaims`. Decide per route (`AuthorizedRoute`), so a token of the wrong kind is a 403.
5. Move `presign_attributed` to the worker: `ctx.worker()` -> `repos.worker().get(..)`, take
   `attribution_ttl` from the `Worker`, drop its `Role::Worker` check, then `touch_activity` before
   it presigns. Its tests move from `MockUserRepository` to `MockWorkerRepository`.
6. The spawn usecase, per the spec on `SpawnSvc` (claim, token, launch, confirm, and the `Market`
   with its `NoCapacity` fallback), and plap-ec2 takes the token, the owner tag and the market,
   builds the user-data (see "EC2 bootstrap"), reports capacity errors as `NoCapacity`, lists
   without the managed-tag filter (`/compute/list-all`), and cancels a spot request before it
   terminates (a persistent request would otherwise launch a replacement). `nodes/ec2` also returns
   `owner` in every instance, next to `state`.
   Dash gets its own spawn, sharing the claim/mint/confirm function.
7. The PC worker: a small command that mints its token (a day), run when `make pm2` restarts
   `worker-trusted`. Then the old wallet login of that user is no longer used.
8. Only then drop `Role::Worker` and `User::attribution_ttl` (a stored `"worker"` role would
   otherwise fail to read), and the compute tests' `[Role::Worker, Role::Api]` loops.

Not before step 5: `presign_attributed` is live, and a `todo!` repository behind it would panic in
production.

## EC2 bootstrap (the token, and the env)

What a launched EC2 worker does at boot is `playground/setup/h3.6000.aws.sh` (`bake` once into an
AMI, `boot` on every boot) started by `ec2-userdata.sh`. Today the worker's wallet key comes with
`.env.trusted`, pulled from the private bucket on every boot. It becomes the token:

- **The token goes in the user-data, and plap-ec2 owns that text.** The api sends the token and
  the worker id (`SpawnRequest`); plap-ec2 builds the thin user-data (today's `ec2-userdata.sh`)
  with the token in it. The first run writes the token to `$APP_DIR/.worker-token`, owned by the app
  user, mode 0600; the per-boot runner reads it from there, since user-data itself runs once and
  the scratch disk is empty after a stop. After a long break the token can be past its `exp`:
  accepted, the machine is then past its own lifetime too.
- **Secret and static are split.** `.env.trusted` stays in the private bucket for what is the same
  on every machine and is not secret (`WORKDIR`, `MODEL_ROOTDIR`, `MAX_DATA_TRANSFER`, the plap-api
  url) and loses the wallet key. The token is the only per-machine value.
- **`worker-trusted` takes `WORKER_TOKEN` from its environment** instead of logging in with a
  wallet (its dotenv does not override what is already set, so pm2's `env` wins over the file).
  In `h3.6000.aws.sh` that is `pm2_apps` adding `WORKER_TOKEN` from the token file to the worker's
  `env`, and `worker_config` no longer expecting a key in `.env.trusted`. The worker binary change
  is a step of its own, before step 6 can go live.
- The user-data and the token are readable from the instance by any process on it (IMDS, hop limit
  2 for containers). Accepted: the token is one slot's, one generation's and short-lived.
- A correction to an earlier reading of the launch template: it may carry an instance profile by
  ARN (the check only printed a profile *name*), and the boot script needs one to read the private
  bucket. So an EC2 worker can have AWS credentials (S3 read of the boot prefix and the models),
  unlike a dash one.
- `playground/setup/h3.6000.sh` (dash) has the same wallet key and is replaced by the push of the
  token and a token-using script when dash is designed.

## Open

- A slot is freed by the next run of its platform, up to ten minutes after its machine is gone: a
  hand terminate and an immediate respawn into a full pool waits for it. If that bites, a spawn that
  finds no free slot can run the same heal first (`plan` is pure and shared).
- `WorkerId` has no character rule yet (`Username` does).
- Strays are not hidden: the reaper lists with `ComputeClient::list_all`, so an instance nobody
  tagged (launched by hand, or before this) shows as an orphan, with no owner. It is told to
  Discord on every run and never ended (plap-ec2 only ends what it launched). That is noisy on
  purpose: a stray bills, and silence would say there is nothing to worry about. Mute the channel
  if it is too much.

## Direction: starting a dash worker (not designed yet)

Dash takes no startup script and no custom image, and a machine is reachable only after 2 to 3
minutes. So a dash spawn is two parts, unlike EC2's one call:

1. **Spawn (api):** claim the slot, `DashClient::spawn`, start the provisioning, return `Starting`.
2. **Provision (not in the api):** wait until `DashClient::ssh_endpoint` is reachable, ssh in
   (endpoint's own per-machine user and password, so no key of ours), write the worker's token to a
   0600 file over stdin and run the public setup script, then `Starting -> Active`; or terminate the
   machine and roll the slot back.

The direction is an AWS Step Functions (Standard) workflow with a small Lambda for its steps
(check, wait 15s, push, activate, rollback), named `{worker}-{generation}` so a second start of
the same spawn is refused. To keep in mind when it is designed:
- The execution history keeps every state's input and output: no token and no ssh password in
  them. The token is minted in the push step, with `exp` from `spawned_at`.
- A provisioning deadline from `spawned_at` ends a stuck one, and the reaper should end a dash slot
  still `Starting` past it (terminate, `LaunchFailed`) instead of healing it to `Active`.
- Rollback must work whether the reaper moved the slot to `Active` meanwhile or not.
- `russh` (ssh) belongs behind an optional cargo feature of the provisioner only, so the other
  binaries don't pay its build time. `aws-sdk-sfn` is for starting the workflow from the api.
  Neither is added yet.

