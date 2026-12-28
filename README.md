# PLAP (PipeLine AI Production)

A pipeline for producing AI images and video. You write a storyline from templates with dynamic variables, queue it to ComfyUI on a GPU machine, and the finished files land in your folder in the browser. It also manages the GPU machines (EC2 spot instances are started, controlled and reaped automatically; GPUs rented elsewhere are set up over ssh) and shows what they cost.

It is written in Rust (a Leptos frontend, AWS Lambda backends and two workers) with a small TypeScript Lambda for EC2.

## Components

| Component | Where | Runs on | Trigger |
|---|---|---|---|
| `api` | `crates/backend` | Lambda (arm64) | HTTP API Gateway v2, catch-all. Also runs as an axum server locally |
| `ws` | `crates/backend` | Lambda | WebSocket API Gateway v2: tells a browser a file is coming ([docs](docs/websocket.md)) |
| `cron` | `crates/backend` | Lambda | EventBridge schedules |
| `reaper` | `crates/reaper` | Lambda | EventBridge, every 10 minutes: ends idle or overdue GPU machines |
| `plap-ec2` | `nodes/ec2` | Lambda (node) | HTTP: launches and controls GPU instances ([docs](docs/ec2-control-plane.md)) |
| `worker-trusted` | `crates/backend` | a machine you trust | long-running; polls the command queue and drives ComfyUI ([docs](docs/trusted-worker.md)) |
| `worker-external` | `crates/backend` | next to a GPU you don't fully trust | long-running; uploads finished files, no AWS keys ([docs](docs/external-worker.md)) |
| frontend | `crates/frontend` | S3 + CloudFront | browser, Leptos CSR compiled to wasm ([docs](docs/frontend.md)) |

```mermaid
flowchart LR
    browser["Browser"] --> api["api"]
    api --> data[("DynamoDB + S3")]
    api --> queue["command queue"]
    trusted["worker-trusted"] --> queue
    external["worker-external<br/>(rented GPU)"] --> api
    trusted --> comfy["ComfyUI"]
    external --> comfy2["ComfyUI"]
    reaper["reaper"] -->|idle EC2 machines| ec2["plap-ec2"]
    api --> ec2
```

The full picture, with how a file gets generated, is in [docs/architecture.md](docs/architecture.md).

Shared crates: `domain` (types and rules), `dto` (the request and response types of every endpoint), `pkg` (helpers: auth, ComfyUI, prompts, ...).

The backend is layered: usecases in `crates/backend/src/application`, ports in `application/ports`, adapters in `infras`, and each binary's wiring in `src/bin/<name>`. Every usecase payload and response is a dedicated type in `dto`; see [agents/AGENTS.md](agents/AGENTS.md) for why.

## Quick start

Prerequisites: [Rust](https://rustup.rs/), [cargo-lambda](https://www.cargo-lambda.info/), [trunk](https://trunkrs.dev/), Docker (for DynamoDB local), Node, and for deploying [Terraform](https://developer.hashicorp.com/terraform/install) >= 1.5 with AWS credentials.

```bash
make dynamo          # dynamodb-local container (+ admin UI)
make dynamo-tables   # first time only: the development-* tables
make api-run         # api on http://localhost:3000, ENV_PATH=envs/.env.api.localhost
make frontend-serve  # the frontend (trunk serve)
make pm2             # or: the above plus the trusted worker, in the background
```

Every dotenv file lives in `envs/` (gitignored). To poke at the API by hand, use the [Bruno collection](docs/bruno.md).

## Workflow

```bash
make verify          # check + lint + test + typos (backend)
make fmt             # cargo fmt
make fullcheck       # what CI runs, all jobs (ci-build ci-lint ci-test ci-typos ci-frontend)
make coverage        # llvm-cov html report

make build           # cross-compile api/ws/cron/reaper to arm64 Linux
make package         # build + zip into dist/
make plan            # package + terraform plan
make deploy          # package + terraform apply

make api-deploy      # one component at a time:
make ws-deploy       #   also reaper-deploy, ec2-deploy, frontend-deploy,
                     #   trusted-deploy (the GPU worker binary)
make clean
```

`make api-deploy` checks the api's env first (`SANITY_RUN`) and stops before building if a value is wrong. See the Makefile for the rest; every target has a comment saying what it needs.

## Configuration and the public repo

The repo is public, so no domain, bucket or account name is committed. They live in gitignored files:

| File | Holds |
|---|---|
| `envs/.env.*` | each component's runtime config and secrets |
| `terraform/terraform.tfvars` | the hosted zone, domains and bucket names ([example](terraform/terraform.tfvars.example)) |
| `terraform/backend.hcl` | the terraform state bucket ([example](terraform/backend.hcl.example)) |

## Documentation

| | |
|---|---|
| [docs/architecture.md](docs/architecture.md) | diagrams: the system, generating a file, backend layers, data |
| [docs/models.md](docs/models.md) | saved models, the storyboard's list, downloads |
| [docs/rented-boxes.md](docs/rented-boxes.md) | setting up a rented GPU, its slot and token |
| [docs/infrastructure.md](docs/infrastructure.md) | what is deployed, terraform layout, first-time setup, schedules |
| [docs/frontend.md](docs/frontend.md) | build-time config and why a release build can fail |
| [docs/ec2-control-plane.md](docs/ec2-control-plane.md) | the GPU instance control plane, request signing, `/hq/compute/*` |
| [docs/trusted-worker.md](docs/trusted-worker.md) | the command queue, workflows, models, attribution of outputs |
| [docs/external-worker.md](docs/external-worker.md) | how finished files are uploaded |
| [docs/websocket.md](docs/websocket.md) | new-file notifications |
| [docs/stories.md](docs/stories.md) | how storylines are stored |
| [docs/bruno.md](docs/bruno.md) | trying the API by hand, logging in with a wallet |
| [agents/](agents/) | instructions for AI collaborators (`AGENTS.md`, `designer.md`, ...) |
