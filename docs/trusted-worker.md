# Trusted worker

`worker-trusted` is a plain Rust binary (not a Lambda) that runs on a machine you trust, with AWS access keys. It reads `envs/.env.trusted`. `make trusted-watch` (also part of `make pm2`) rebuilds and restarts it on source changes.

## What it does

- Polls the `agent_commands` DynamoDB table and works on the unfinished command with the lowest `priority`.
- An inference command is a batch: one task is sent to ComfyUI (`T2I_HOST` or `I2V_HOST`, by the kind of the task) at a time, and the queue is read again after each one.
- Copies models from / to S3.
- A rejected, failed or interrupted prompt fails its command. If ComfyUI or DynamoDB is unreachable, the command stays queued.
- Uploads finished files from `WATCH_DIR` as [external-worker.md](external-worker.md) describes, unless `UPLOAD_OUTPUT=false`. It needs `PLAP_API_BASE` and `WORKER_TOKEN` for that. A refused token stops the uploads only; the queue goes on.
- `WORKER_TOKEN` comes from `POST /hq/workers/token` (owner only, `bruno/plap-api/hq/worker-token.yml`), for a slot row of platform `local`. It lasts 30 days; changing the row's `generation` revokes it.

## Workflows

A workflow file is `{ "meta": { "label", "models": [{ "slot", "titles", "loader", "family" }] }, "nodes": <ComfyUI API export> }` (samples in `samples/inputs/jsons/infras/comfyui/workflows/`). A bare export is refused.

- Workflows are general, not tied to a story: the model storage holds them as `workflows/<kind>/<name>.json` (`workflows/t2i/portrait.json`, `workflows/i2v/ltx.json`), with a plain name (lowercase letters, digits, `_` and `-`). `/workflows/list {kind}` gives the names of one kind.
- A task names its workflow as `"workflow": "portrait"`, never as a path, and must name one: there is no built-in default. The kind is the one its arguments have (anima → t2i, ltx → i2v), so a task can only use a workflow of its own kind.
- A task also picks a model for each slot (`models: { "<slot>": "<file>" }`). The API refuses the request unless each pick is in the user's `models` list (`{ file, loader, family }`, kept by hand in the users table) with the slot's `loader` and `family`. The worker puts each pick into the nodes titled in its slot (`unet_name` or `ckpt_name`); every other model stays the workflow's own.

## Queue or call

Two ways to run the same tasks, so the frontend decides with two buttons:

- `POST /agents/command/push/queue` puts the batch in the agent queue as one command (`{command}`; the worker runs it, and its progress is the command's).
- `POST /agents/command/push/call` sends it straight to the ComfyUI at `I2V_HOST` (`{prompt_ids}`, no command, nothing to watch).

Both take any task, t2i or i2v, run the same checks, and refuse the whole batch if one task fails. An i2v task's `image_ref` must be a file of the output storage; the API copies it onto the server that runs the task.

## Who made a file: the attribution proof

The API names the video ComfyUI saves after a proof that the user asked for it: `<username>-<issued_at>-<mac>_<counter>_.mp4`, where the mac is an HMAC-SHA256 made with `USER_SALT` (`envs/.env.api`, at least 16 characters, never given to a worker).

- It is made when the request arrives, queued or called. A queued task carries it as `output_stem` (a request can't set it).
- The uploader reads the proof from the file name and asks `POST /hq/upload/presign/attributed`. Only a worker token may, and the proof may be as old as that slot's own `attribution_ttl` seconds (default 300): a worker of ours can be given an hour (a queued job waits), one we trust less keeps 5 minutes.
- A file with no proof, or one the API refuses (expired, invalid), is uploaded into `worker/<slot>/`.

## Users

- A user's `role` is `creator` (the default, also for accounts made before roles) or `worker`. `attribution_ttl` (seconds, worker only) is set by hand in the users table, like `models`.
- Usernames are lowercase letters, digits, `_` and `-` only, checked wherever one is read (token, database, request).

## Deploying the binary to a GPU box

`make trusted-deploy MODEL_BUCKET=<bucket>` builds it and copies it, and the box's env file (`TRUSTED_ENV`, default `envs/.env.trusted.remote`, which holds a wallet key and a worker token), to `s3://<MODEL_BUCKET>/comfyui/setup/`. `MODEL_BUCKET` is the same bucket as terraform's `model_bucket` and has no default. A running box doesn't see it: copy it again and `pm2 restart worker-trusted`.

It is a native build, not a cross build: it needs an x86_64 machine, and the box's glibc must be at least the build machine's (built on Ubuntu 24.04, it won't start on 22.04).
