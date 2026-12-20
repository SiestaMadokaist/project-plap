# EC2 control plane (`nodes/ec2`)

A small node + typescript Lambda on its own domain (terraform variable `ec2_domain`; terraform: `terraform/ec2.tf`), so plap-api and the workers call it instead of going through plap-api. It runs in `var.region` (ap-southeast-1, with the users table) but works on instances in `ec2_region` (default `us-east-1`, where the models are): its EC2 client, the security group, the IAM ARNs, and the ids you give it (`ImageId`, `LaunchTemplateId`) are all of that region. It launches (spot) GPU instances, controls them, and keeps the caller's ip whitelisted in their security group. Like plap-api, every route is a `POST` with a JSON body.

| route | body | answer |
|---|---|---|
| `/compute/list` | | `{instances}`: ours that aren't gone. Callers take the ids to act on from here |
| `/compute/status` | `{instance_id}` | `{instance}` |
| `/compute/spawn` | `{input, ip?}` | `{instance}`, `pending`: wait for it on `status` |
| `/compute/start` | `{instance_id, ip?}` | `{instance}`, `ip` is whitelisted first (not for spot) |
| `/compute/stop` | `{instance_id}` | `{instance}` (not for spot) |
| `/compute/reboot`, `/compute/terminate` | `{instance_id}` | `{instance}` |
| `/compute/whitelist` | `{ip}` | `{}` |
| `/compute/dns/set` | `{ip}` | `{name, ip}`: points the engine domain at `ip` |
| `/compute/dns/clear` | `{ip}` | `{name, released}`: removes it, only if it still points at `ip` |

An instance is `{id, state, type, publicIp, privateIp, name, spot, launchedAt}`.

**Which instances.** There is no fixed id: instances come and go. The ones it controls are the ones with the tag `plap:managed=true`, which it puts on at launch; anything else is "unknown instance" (400), and IAM refuses it as well (the control actions need that tag on the resource).

**The engine's name.** The engine domain (terraform variable `ec2_engine_domain`, an A record, TTL 60s) is where ComfyUI is reached (`http://<ec2_engine_domain>:8188`). Nothing changes it on spawn: the instance does, once it is up, by calling `/compute/dns/set` with its own public ip (worker-trusted, signed as a `worker`), and `/compute/dns/clear` when it goes away. `set` refuses any ip that is not the public address of one of our pending or running instances, so a caller can't aim the name at somewhere else; `clear` deletes only if the record still points at that ip, so a late shutdown can't remove a newer instance's record. IPv4 only, and the IAM role may change only that one name, of type A, in the zone.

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
| `EC2_URL` | `https://<ec2_domain>`: an origin, no path (the route is what is signed) |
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
- Not ported from the older Python control plane: billing, model downloads, the queued (delayed) stop, the launch userscript (use the launch template's user data) and the persistent spot request workflow (terminate is enough for one-time spot).

## Idle instances

Nothing here ends an instance that has gone quiet: the `reaper` Lambda does, from outside the instance (`crates/reaper`, schedule in `terraform/eventbridge.tf`, `make reaper-deploy`). Its design is in `planning/ec2-reaper.md` and `planning/worker-split.md`.
