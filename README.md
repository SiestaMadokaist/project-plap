# Project PLAP (PipeLine AI Production)
A personal playground repository where I tinker with Rust, practice writing cleaner code, and build random tools for whatever has caught my attention lately.
---

### What's in here right now

* **ComfyUI Storyboard Runner:** Generates image sequences from templates with dynamic variables, then queues them up to run remotely.
* **EC2 Spot Worker Manager:** A small control script/service to spin up and tear down cheap AWS Spot instances automatically so running ComfyUI doesn't drain my wallet.
* **Syosetu Novel Tracker:** Keeps track of light novel chapter updates on Syosetu and pipes new releases through auto-translation.

---

### On the backlog / Planned experiments

* [ ] **Timelocked Savings Wallet:** A simple smart contract to lock away crypto funds until a set date so I can't touch them.


## Components

| Binary | Runs on | Trigger | Timeout |
|---|---|---|---|
| `api` | Lambda | HTTP API Gateway v2 (catch-all) | 10s |
| `ws` | Lambda | WebSocket API Gateway v2 | 10s |
| `cron` | Lambda | EventBridge schedules | 900s |
| `worker-trusted` | your own PC | long-running process, not event-triggered | n/a |

Lambda runtime: `provided.al2023`, architecture: `arm64` (Graviton), memory: `512MB`.

`worker-trusted` polls a DynamoDB command queue (`agent_commands` table) for image-generation work, runs it on a local ComfyUI, and tracks its progress. It also copies models to/from S3. It's not deployed with `cargo-lambda` since it isn't a Lambda — see [Trusted worker](#trusted-worker) below.

## Prerequisites

- [Rust](https://rustup.rs/)
- [cargo-lambda](https://www.cargo-lambda.info/): `cargo install cargo-lambda` (for the 3 Lambda binaries only)
- [Terraform](https://developer.hashicorp.com/terraform/install) >= 1.5
- AWS credentials configured (`~/.aws/credentials` or env vars)

## First-time setup

```bash
make tf-init   # initialises Terraform, pulls providers, sets up S3 backend
```

Terraform state is stored in `s3://serverless.ramadoka.com/terraform/rust-api/terraform.tfstate`.

## Workflow

```bash
make verify       # check + lint + test + typos
make check        # cargo check
make lint         # cargo clippy --features datatransfer -D warnings (a few style lints allowed, see Makefile)
make fix          # cargo fix --features datatransfer
make fmt          # cargo fmt
make test         # cargo test --features datatransfer
make coverage     # cargo llvm-cov --features datatransfer --html

make build        # cross-compile api/ws/cron to arm64 Linux (target/lambda/<fn>/bootstrap)
make package      # build + zip into dist/
make plan         # package + terraform plan
make deploy       # package + terraform apply

make api-build    # build/package/deploy just api, skipping ws/cron (still WIP path)
make api-package
make api-deploy

make api-run      # axum server for api on http://localhost:3000 (BIND_ADDR to change; IS_LAMBDA=true serves api gateway events instead, set in the deployed `envs/.env.api`)
make api-invoke   # invoke api locally with /tmp/api.json
make ws-invoke    # invoke ws locally with events/ws.json
make cron-invoke  # invoke cron locally with events/cron.json

make clean        # remove build artifacts and dist/
```

`make plan` and `make deploy` always build first — running them standalone is safe.

## The `datatransfer` feature

Model/output file transfer (upload, download, `abs_path`) is gated behind a Cargo feature flag, `datatransfer`, and is required by (and only by) the `worker-trusted` binary — `Cargo.toml` sets `required-features = ["datatransfer"]` on it. The 3 Lambda binaries never compile that code path at all.

Why it's split out:
- **Cost.** This project doesn't want that traffic going through Lambda — hence `worker-trusted`, not `api`/`cron`, does the heavy model/output transfers.
- **Speed.** For large files (model weights, generated images), `S3Storage::upload`/`download` shell out to `aws s3 cp`, which parallelizes over multiple connections and is significantly faster than the single-connection S3 SDK client. For small payloads (JSON metadata, translated text), `S3Storage::read`/`write` use the SDK directly instead — spawning a subprocess isn't worth it at that size.

`make lint`/`make test`/`make coverage` all pass `--features datatransfer` so that code path stays covered; `make check`/`make build` (for the Lambda binaries) intentionally don't.

## Infrastructure

```
terraform/
  main.tf              provider (AWS ap-southeast-1), S3 backend
  variables.tf         stage, region, memory, etc.
  lambda.tf            3 Lambda functions
  api_gateway_http.tf  HTTP API v2 → api Lambda
  api_gateway_ws.tf    WebSocket API v2 → ws Lambda
  cloudwatch.tf        Log groups (7-day retention)
  eventbridge.tf       cron rules → cron Lambda
  outputs.tf           api_endpoint, ws_endpoint, lambda ARNs
```

### Cron schedules

| Rule | Schedule (UTC) | Input |
|---|---|---|
| translate_deathflag | `cron(30 * * * ? *)` (hourly, :30) | `cron/translate`, novel `n4449cj` |
| translate_re0 | `cron(0 * * * ? *)` (hourly, :00) | `cron/translate`, novel `n2267be` |

## Stories

Saved storylines are kept per user and theme: `<username>/<theme>/<name>.json` in the template storage, where `name` is `<base>.t2i` or `<base>.i2v` (so `alice/beach-vacation/v1.t2i.json` and `alice/beach-vacation/v1.i2v.json` are two stories of one theme). A story's id is `{ "theme", "name" }`; the kind in the name must match its `tipe`.

- `POST /story/themes` gives the caller's themes, `POST /story/templates {theme}` the stories of one theme (loaded per theme, since you mostly stay in one). A new theme exists once a story is saved in it.
- Stories saved without a theme (the old flat layout) are not listed.

## Websocket

Tells a user's browser that a file is on its way into their folder.

- Connect to `wss://plap-ws.ramadoka.com` (the `ws_url` terraform output) with `new WebSocket(url, ["plap.v1", token])`, where `token` is the session token from login. A bad or missing token is refused (401). The room is the token's username; a client can't name one.
- On every signed upload (`/hq/upload/presign` and `.../attributed`) the API sends everyone in that user's room `{"msg": "newFile", "type": "video" | "image", "public_url": "..."}`. The file may not be uploaded yet.
- Clients send nothing that is acted on. API Gateway closes idle sockets after 10 minutes and any socket after 2 hours: ping, and reconnect.
- The API pushes through API Gateway's management API, authorized by IAM. Connections are kept in `<stage>-ws_connections` and get nothing after their token expires.
- `make ws-deploy` and `make api-deploy`. `envs/.env.ws` needs the API's `AUTH_SECRET` (and `AUTH_MIN_IAT` if the API sets it). Without `WS_MANAGEMENT_ENDPOINT` (local runs) nothing is pushed.

## Trusted worker

`worker-trusted` is a plain Rust binary (not a Lambda) that runs on your own PC, with AWS access keys:

- Polls the `agent_commands` DynamoDB table and works on the unfinished command with the lowest `priority`.
- An inference command is a batch: one task is sent to ComfyUI (`T2I_HOST` or `I2V_HOST`, by the kind of the task) at a time, and the queue is read again after each one.
- A workflow file is `{ "meta": { "label", "models": [{ "slot", "titles", "loader", "family" }] }, "nodes": <ComfyUI API export> }` (samples in `samples/inputs/jsons/infras/comfyui/workflows/`). A bare export is refused.
- Workflows are general, not tied to a story: the model storage holds them as `workflows/<kind>/<name>.json` (`workflows/t2i/portrait.json`, `workflows/i2v/ltx.json`), with a plain name (lowercase letters, digits, `_` and `-`). `/workflows/list {kind}` gives the names of one kind. A task names its workflow as `"workflow": "portrait"`, never as a path; the kind is the one its arguments have (anima → t2i, ltx → i2v), so it can only use a workflow of its own kind. It also picks a model for each slot (`models: { "<slot>": "<file>" }`). The API refuses the request unless each pick is in the user's `models` list (`{ file, loader, family }`, kept by hand in the users table) with the slot's `loader` and `family`. The worker puts each pick into the nodes titled in its slot (`unet_name` or `ckpt_name`); every other model stays the workflow's own.
- Two ways to run the same tasks, so the frontend decides with two buttons: `POST /agents/command/push/queue` puts the batch in the agent queue as one command (`{command}`; the worker runs it, and its progress is the command's), and `POST /agents/command/push/call` sends it straight to the ComfyUI at `I2V_HOST` (`{prompt_ids}`, no command, nothing to watch). Both take any task, t2i or i2v, run the same checks, and refuse the whole batch if one task fails. An i2v task's `image_ref` must be a file of the output storage; the API copies it onto the server that runs the task.
- The API names the video ComfyUI saves after a proof that the user asked for it: `<username>-<issued_at>-<mac>_<counter>_.mp4`, where the mac is an HMAC-SHA256 made with `USER_SALT` (`envs/.env.api`, at least 16 characters, never given to a worker). It is made when the request arrives, queued or called, and a queued task carries it as `output_stem` (a request can't set it). `worker-external` reads the proof from the file name and asks `POST /hq/upload/presign/attributed`. Only a user with `role: worker` may, and the proof may be as old as that worker's own `attribution_ttl` seconds (default 300): a worker of ours can be given an hour (a queued job waits), one we trust less keeps 5 minutes. A file with no proof, or one the API refuses (expired, invalid), is uploaded into the worker's own folder.
- A user's `role` is `creator` (the default, also for accounts made before roles) or `worker`, and `attribution_ttl` (seconds, worker only) is set by hand in the users table, like `models`.
- Usernames are lowercase letters, digits, `_` and `-` only, checked wherever one is read (token, database, request).
- A task must name its workflow: there is no built-in default.
- A rejected, failed or interrupted prompt fails its command. If ComfyUI or DynamoDB is unreachable, the command stays queued.
- Generated files stay in ComfyUI's output folder; the worker doesn't upload them.
- Copies models from / to S3 using the `datatransfer` feature described above.
- Reads `envs/.env.trusted`. `make trusted-watch` (also part of `make pm2`) rebuilds and restarts it on source changes.

## External worker

`worker-external` (`crates/backend/src/bin/worker_external`, listener in `backend/src/trigger/output_listener.rs`) runs next to the GPU machine, which isn't fully trusted: it **needs no AWS keys** and wires no AWS client. It only logs in to the API with a wallet and uploads through URLs the API signs.

- Watches `WATCH_DIR` (subfolders included) for `png`, `jpg`, `jpeg`, `webp`, `mp4`. Files already there at startup are ignored.
- A file is uploaded only after its size and modification time stay unchanged for `STABLE_SECONDS` (default 1), and is re-checked right before reading.
- For every watched type the content must also be complete, however long the file has been idle (e.g. a writer waiting for its turn on a shared GPU): a png needs its `IEND` chunk, a webp its declared size, an mp4 its top level boxes ending exactly at the end of the file with a `moov` index. A file that fails the check is logged once and looked at again every second. A jpg needs its end marker.
- Logs in with the wallet (`/users/challenge`, `/users/login`), asks `/hq/upload/presign`, then `PUT`s the file with the headers the API signed. It refuses to upload unless `x-amz-acl: public-read` is among them, so every upload is public.
- Failed uploads retry up to 5 times; an expired session logs in again.
- A file named after an API proof (see the generate endpoint above) is uploaded into the folder of the user it names; any other file, or one whose proof the API refuses, goes into the worker's own folder.
- Env (`envs/.env.external`): `PLAP_API_BASE`, `WATCH_DIR`, `WALLET_PRIVKEY` (use a throwaway wallet), optional `UPLOAD_PREFIX` (default `outputs`), `STABLE_SECONDS`. `make external-watch` runs it.
- The output bucket must have ACLs enabled (not "bucket owner enforced") for `public-read` to work.

## Trying the API with Bruno

`bruno/plap-api/` is a [Bruno](https://www.usebruno.com/) collection with one request per endpoint (open it with the Bruno app, or the Bruno VS Code extension). It uses Bruno's YAML (OpenCollection) format, which needs Bruno 3.0 or newer.

| Folder | Requests |
|---|---|
| `public/` | `challenge`, `login`, `health` (no auth) |
| `models/` | `list`, `preview` |
| `agents/` | `cp-model`, `list`, `delete`, `push/queue`, `push/call` |
| `hq/` | `presign` |
| `story/` | `list`, `create`, `read`, `delete` |

Bodies are examples built from the payload types in `crates/dto`; edit them to taste.

### Running it locally

```bash
make dynamo       # start the dynamodb-local container (+ dynamodb-admin)
make dynamo-tables  # first time only: create the development-* tables (terraform/local)
make api-run      # axum server on http://localhost:3000 (ENV_PATH=.env.api.localhost)
```

Then select the **local** environment in Bruno. It defines `baseUrl` (`http://localhost:3000`) and `token`. Authorized requests send `Authorization: Bearer {{token}}`.

### Logging in

1. Send `public/challenge`. Its scripts set `iat` and `exp` from the current time (now - 5s and now + 1h) and, after the response, store `auth_code`, `auth_server_sign` and `auth_address` as runtime variables.
2. Sign the challenge `code` with your wallet.
3. Put the signature in `public/login` as `client_sign` and send it. The `challenge` object in the body must be exactly the one the server returned (same `iat` and `exp`).
4. Copy the returned token into the `token` variable of the **local** environment.

### Safe mode vs developer mode (read this if `login` gets empty variables)

Bruno runs request scripts in one of two modes, set per collection:

| | Safe mode | Developer mode |
|---|---|---|
| Scripts run in | a sandbox | Node, with full access to the machine |
| `bru.setVar(...)` shared between requests | **no**, each request is isolated (unless you use the runner) | **yes** |

This collection needs **developer mode**, because `public/challenge` stores `auth_code`, `auth_server_sign` and `auth_address` with `bru.setVar`, and `public/login` reads them as `{{auth_code}}` and so on.

**Symptoms of being in safe mode:** `login` is sent with the literal text `{{auth_code}}` (or an empty value) in its body, and the server answers with a failure. In the script console, `bru.getVar("auth_code")` prints `undefined` in `login`, even though `challenge` just succeeded.

**To fix it:** switch the collection to **Developer Mode** in the Bruno app (the Safe Mode / Developer Mode setting for the collection; Bruno may ask you to confirm), then send `challenge` again, then `login`. Variables are in memory only, so they are lost whenever Bruno restarts or you reopen the collection. Just run `challenge` again.

**Why it isn't left on by default:** developer-mode scripts can read files and run commands, so any collection you open in that mode can run arbitrary code on your machine. It's fine for this one because the scripts are in this repo (date arithmetic and `bru.setVar` calls). Keep safe mode for collections you didn't write.

**Without developer mode:** run `challenge` and `login` together in the Bruno runner, where variables carry across a run. The wallet signature step in between can't be automated, so developer mode is the practical choice.

Notes:
- **The token:** `environments/local.yml` is tracked by git, so don't commit a real token there. Mark `token` as a secret in Bruno's environment editor, or keep the filled-in file out of git.
- **Stage:** the API's `STAGE` decides which tables it uses (`<stage>-users`, ...). The local tables are created as `development-*`, so `.env.api.localhost` needs `STAGE=development` and `AWS_ENDPOINT_URL_DYNAMODB=http://localhost:40000`.

## Endpoints

After `make deploy`, Terraform outputs:

```
api_endpoint = "https://<id>.execute-api.ap-southeast-1.amazonaws.com"
ws_endpoint  = "wss://<id>.execute-api.ap-southeast-1.amazonaws.com/prod"
```

> Custom domain / Route 53 is not configured — endpoints use the default API Gateway URLs.

## Environment

Each Lambda receives `ENV_PATH=".env.prod"` and `RUST_LOG="info"`. Place secrets in `.env.prod` (gitignored). `worker-trusted` reads `envs/.env.trusted`.

To deploy a different stage:

```bash
make deploy STAGE=staging
```

## EC2 control plane (`nodes/ec2`)

A small node + typescript Lambda at `https://plap-ec2.ramadoka.com` (terraform: `terraform/ec2.tf`), so plap-api and the workers call it instead of going through plap-api. It runs in `var.region` (ap-southeast-1, with the users table) but works on instances in `ec2_region` (default `us-east-1`, where the models are): its EC2 client, the security group, the IAM ARNs, and the ids you give it (`ImageId`, `LaunchTemplateId`) are all of that region. It launches (spot) GPU instances, controls them, and keeps the caller's ip whitelisted in their security group. Like plap-api, every route is a `POST` with a JSON body.

| route | body | answer |
|---|---|---|
| `/compute/list` | | `{instances}`: ours that aren't gone. Callers take the ids to act on from here |
| `/compute/status` | `{instance_id}` | `{instance}` |
| `/compute/spawn` | `{input, ip?}` | `{instance}`, `pending`: wait for it on `status` |
| `/compute/start` | `{instance_id, ip?}` | `{instance}`, `ip` is whitelisted first (not for spot) |
| `/compute/stop` | `{instance_id}` | `{instance}` (not for spot) |
| `/compute/reboot`, `/compute/terminate` | `{instance_id}` | `{instance}` |
| `/compute/whitelist` | `{ip}` | `{}` |
| `/compute/dns/set` | `{ip}` | `{name, ip}`: points `plap-engine.ramadoka.com` at `ip` |
| `/compute/dns/clear` | `{ip}` | `{name, released}`: removes it, only if it still points at `ip` |

An instance is `{id, state, type, publicIp, privateIp, name, spot, launchedAt}`.

**Which instances.** There is no fixed id: instances come and go. The ones it controls are the ones with the tag `plap:managed=true`, which it puts on at launch; anything else is "unknown instance" (400), and IAM refuses it as well (the control actions need that tag on the resource).

**The engine's name.** `plap-engine.ramadoka.com` (`ec2_engine_domain`, an A record, TTL 60s) is where ComfyUI is reached (`http://plap-engine.ramadoka.com:8188`). Nothing changes it on spawn: the instance does, once it is up, by calling `/compute/dns/set` with its own public ip (worker-trusted, signed as a `worker`), and `/compute/dns/clear` when it goes away. `set` refuses any ip that is not the public address of one of our pending or running instances, so a caller can't aim the name at somewhere else; `clear` deletes only if the record still points at that ip, so a late shutdown can't remove a newer instance's record. IPv4 only, and the IAM role may change only that one name, of type A, in the zone.

**Spawn.** `input` is the EC2 `RunInstances` input, in its own names, but only `ImageId`, `InstanceType`, `LaunchTemplate` (`LaunchTemplateId`, `Version`) and `InstanceMarketOptions` (`{MarketType: "spot"}`) are taken; one of `ImageId` or `LaunchTemplate` is needed. Any other key is a 400, not ignored: a caller that could set `UserData`, `IamInstanceProfile`, `SecurityGroupIds` or tags could run its own code with our instance profile, so those come from the launch template or are fixed by the service (the profile is the launch template's, or `ec2_instance_profile` when spawning from an `ImageId` alone; either way only the role `ec2_instance_role` can be passed. The count is one). `InstanceType` has to be one of `ec2_instance_types` (with none, nothing can be spawned, and IAM has no launch permission), and at most `ec2_max_instances` of ours may exist at once.

```json
{ "input": { "ImageId": "ami-0123456789abcdef0", "InstanceType": "g5.xlarge",
             "InstanceMarketOptions": { "MarketType": "spot" } }, "ip": "203.0.113.7" }
```

**Who may call.** A caller is a user of plap-api (the `users` table) whose `role` is `api` (plap-api itself) or `worker`, set by hand like `models`. There is no session and no shared key: every request is signed with the caller's wallet (the same key that logs it into plap-api: `API_PRIVKEY`, whose address is the user's `address`).

- Headers: `x-timestamp` = unix seconds (decimal), `x-signature` = `0x` + 65 bytes of hex (`r || s || v`, `v` = 27/28), the EIP-191 `personal_sign` of this text, with `\n` between the lines:

  ```
  plap-ec2 v1
  POST /compute/start
  1797034352
  <sha256 of the exact body bytes, lowercase hex>
  ```

  An empty body hashes the empty string. The route, the body and the time are in it, so a signature fits one call only, and is refused when the time is more than 60 seconds off.
- There is no `x-address`: the signer's address is recovered from the signature and looked up by the table's `address` index. No signature, or a bad or old one, is 401; a wallet that isn't a user with role `api` or `worker` is 403.
- What is found is remembered for a day in the Lambda's memory, as `<address>:<role>`; a refusal is never remembered. So a role taken away still works until the day ends or the Lambda is redeployed (`make ec2-deploy`), and a grant works at once. A recycled Lambda starts with an empty memory.
- It is replayable for the minute the time allows, by someone who could read the request: TLS covers that.

**plap-api's side.** `crates/backend/src/infras/ec2.rs` (`PlapEc2`, behind the `ComputeClient` port, `HasCompute`) signs every call with the api's own wallet. Three variables in `envs/.env.api`, all or none (one without the others stops the api at start):

| variable | value |
|---|---|
| `EC2_URL` | `https://plap-ec2.ramadoka.com`: an origin, no path (the route is what is signed) |
| `API_PRIVKEY` | the api's own wallet, not `AUTH_PRIVKEY` (which only signs login challenges) |
| `API_ADDRESS` | its address, lowercase; checked against the key at start, and the `address` of the api's row in the users table (`role = "api"`) |

With none of them set (a local run) every compute call is a `Prerequisite` error. `signed_message` there and `signedMessage` in `nodes/ec2/src/signed.ts` say the same text; a test holds the Rust signature to the bytes the node code makes for it, so a change to either shows up in the other's tests. The api's own timeout (10s on the Lambda) is why the client gives up after 9s.

**For the frontend: `/hq/compute/*`.** plap-api exposes the control plane to creators (the role `creator` only, for now), all `POST`:

| route | body | answer |
|---|---|---|
| `/hq/compute/list` | `{}` | `{instances: [{ip, id, is_spot, status, type}]}` |
| `/hq/compute/spawn` | `{instance_type?, spot?}` | the instance, `pending` |
| `/hq/compute/control` | `{instance_id, command}`, command = `start`, `stop`, `reboot` or `terminate` | the instance |

The caller never sends where to launch from or its own address. A spawn launches from `GPU_LAUNCH_TEMPLATE` (with `GPU_LAUNCH_VERSION`) and/or `GPU_IMAGE_ID` in `envs/.env.api` (ids of the control plane's region, empty = spawn refused). The address that is let in is read from the request: the API Gateway's source ip, or else the last address of `X-Forwarded-For` (the one our proxy appended; with a CDN in front, which appends its own, this has to change). `spawn`, `start` and `reboot` are refused with a 400 when it can't be read, and nothing is launched or started.

**The rest**
- The whitelist opens every tcp and udp port to that ip (a single address, never a range), and revokes the rules it made earlier for another address of the same family (it marks its own rules, and never touches others).
- All configuration is read in `nodes/ec2/src/env.ts` (`ENV`), nothing else touches `process.env`; terraform sets it (`STAGE`, `EC2_REGION`, `DNS_NAME`, `HOSTED_ZONE_ID`, `SECURITY_GROUP`, `TAG_KEY`, `IAM_INSTANCE_PROFILE`, `INSTANCE_TYPES`, `MAX_INSTANCES`).
- `make ec2-test` runs the typecheck and tests; `make ec2-deploy` builds, packages and applies the targeted plan. Put `ec2_instance_types` (and `ec2_max_instances`) in a gitignored `terraform/terraform.tfvars`.
- Not ported from `project-ramadoka`: billing, model downloads, the queued (delayed) stop, the launch userscript (use the launch template's user data) and the persistent spot request workflow (terminate is enough for one-time spot).
