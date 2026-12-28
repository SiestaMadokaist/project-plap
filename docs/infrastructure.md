# Infrastructure

Everything is in `terraform/`. Region and stage come from `variables.tf` (`region`, `stage`, default `production`); resource names are prefixed with the stage.

## What is deployed

| Piece | Terraform | Deploy |
|---|---|---|
| `api` Lambda behind an HTTP API (custom domain) | `lambda.tf`, `api_gateway_http.tf`, `api_domain.tf` | `make api-deploy` |
| `ws` Lambda behind a WebSocket API (custom domain) | `lambda.tf`, `api_gateway_ws.tf`, `ws_domain.tf` | `make ws-deploy` |
| `cron` Lambda, EventBridge schedules | `lambda.tf`, `eventbridge.tf` | `make deploy` |
| `reaper` Lambda, ends idle GPU machines | `lambda.tf`, `eventbridge.tf` | `make reaper-deploy` |
| EC2 control plane (node + typescript Lambda) | `ec2.tf` | `make ec2-deploy` |
| Frontend: S3, CloudFront, certificate, DNS | `frontend.tf` | `make frontend-deploy` |
| DynamoDB tables: `translations`, `users`, `workers`, `saved_models`, `hot_reloads`, `agent_commands`, `ws_connections` | `dynamodb.tf` | `make deploy` |
| IAM roles and policies (each permission says which code path needs it) | `iam.tf` | |
| Log groups (7-day retention) | `cloudwatch.tf` | |

Lambda runtime is `provided.al2023` on `arm64` (Graviton). Each Lambda ships its dotenv at the zip root and reads it through `ENV_PATH` (see `lambda.tf` and the `package` target of the Makefile). Details of each service: [ec2-control-plane.md](ec2-control-plane.md), [websocket.md](websocket.md).

## Nothing personal is committed

The repo is public, so no domain, bucket or account name is in the tracked files. Two gitignored files supply them:

- `terraform/terraform.tfvars` (from `terraform/terraform.tfvars.example`): the hosted zone, the six domains and the `model_bucket` / `output_bucket` names. The API and cron also need `PROMPTS_REGION`, `PROMPTS_BUCKET` and `PROMPTS_ROOTDIR=prompts/` in their env files; the folder holds `refine-image.txt`, `refine-video.txt` and `translate.txt`. The Lambda roles can read only the buckets terraform names, so keep the prompts in the output bucket. None has a default, so terraform stops if one is missing.
- The workers' slots are rows of the workers table, made by hand: `id`, `engine` (`local`, `ec2`, `rtx4090`, `b6000`, `h200`), `status` = `terminated`, `generation`, `statusSince` and `spawnedAt` = 0, and optionally `maximumLifetime` and `inactivityTolerance` in seconds. How many rows an engine has is how many of it can run at once.
- `POST /hq/workers/init` (owner only) sets up a rented machine: `profile`, `vendor`, `instance_id`, and `ssh` for a vendor other than `dash`. The API needs `WORKER_REGION`, `WORKER_BUCKET` (the model bucket) and `WORKER_ROOTDIR=worker/` in `envs/.env.api`; the private key for a vendor, if you log in by key, is the object `worker/sshkey/<vendor>` (a key with no passphrase; upload it with the aws cli).
- `POST /hq/workers/renew` (owner only) gives a held slot (`worker`) a full lifetime and a new token, and restarts its uploader without installing anything. The old token stops working at once.
- `POST /hq/workers/reset` (owner only) frees the held slots, or the one named by `worker`. It does not touch or stop the machines. `POST /hq/workers/list` shows every slot.
- A user's Ollama recipes (`POST /hq/ollama/recipes`, `/read`, `/create`, `/delete`) are kept at `<RECIPE_ROOTDIR><username>/<name>.json`. The API needs `RECIPE_REGION`, `RECIPE_BUCKET` (the model bucket) and `RECIPE_ROOTDIR=recipes/` in its env file, and does not start without them; `terraform apply` grants it `recipes/*` of that bucket.
- `terraform/backend.hcl` (from `terraform/backend.hcl.example`): the S3 bucket and region holding the state. A backend block can't read variables, so `make tf-init` passes this file with `-backend-config`.

Application config lives in the dotenv files under `envs/` (gitignored), which is where bucket names for the code go (`BILLING_BUCKET`, `OUTPUT_BUCKET`, `MODEL_BUCKET`, ...).

Moving to another account, bucket or domain: change those files, then also move what they point at. Terraform won't move the state, the Route 53 zone, the certificates' DNS validation or the objects in the buckets for you.

## First-time setup

Prerequisites: [Rust](https://rustup.rs/), [cargo-lambda](https://www.cargo-lambda.info/) for the Lambda binaries, [Terraform](https://developer.hashicorp.com/terraform/install) >= 1.5, AWS credentials (`~/.aws/credentials` or env vars), node for `nodes/ec2`, trunk for the frontend.

```bash
cp terraform/backend.hcl.example terraform/backend.hcl             # fill in
cp terraform/terraform.tfvars.example terraform/terraform.tfvars   # fill in
make tf-init
```

## Deploying

`make plan` and `make deploy` build and package first, so running them standalone is safe. A new table or permission needs `make deploy`: the per-component targets don't create them. A different stage: `make deploy STAGE=staging`.

`make api-deploy` first runs `make api-sanity`: it starts the api with `SANITY_RUN=true`, which reads and checks the env that is about to be zipped and exits without serving. A wrong value stops the deploy there, not at the first request.

## Cron schedules

Defined in `terraform/eventbridge.tf` (`cron_schedules`, `reaper_schedules`). The cron Lambda gets the rule's `input` as its event. The reaper runs every ten minutes for the `ec2` platform.
