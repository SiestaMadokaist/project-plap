# Trying the API with Bruno

`bruno/plap-api/` is a [Bruno](https://www.usebruno.com/) collection with one request per endpoint (open it with the Bruno app, or the Bruno VS Code extension). It uses Bruno's YAML (OpenCollection) format, which needs Bruno 3.0 or newer.

| Folder | Requests |
|---|---|
| `public/` | `challenge`, `login`, `health` (no auth) |
| `models/` | `list`, `preview`, `user-models`, `workflows`, `workflow-meta` |
| `agents/` | `cp-model`, `list`, `delete`, `push-queue`, `push-call` |
| `compute/` | `list`, `spawn`, `control`, `dash-init`, `ssh-init` (owner only) |
| `hq/` | `presign`, `presign-attributed`, `worker-token` (owner only), `list-uploads`, `list-upload-dates` |
| `story/` | `themes`, `list`, `create`, `read`, `delete` |

Bodies are examples built from the payload types in `crates/dto`; edit them to taste.

## Running it locally

```bash
make dynamo       # start the dynamodb-local container (+ dynamodb-admin)
make dynamo-tables  # first time only: create the development-* tables (terraform/local)
make api-run      # axum server on http://localhost:3000 (ENV_PATH=.env.api.localhost)
```

Then select the **local** environment in Bruno. It defines `baseUrl` (`http://localhost:3000`) and `token`. Authorized requests send `Authorization: Bearer {{token}}`.

## Logging in

1. Send `public/challenge`. Its scripts set `iat` and `exp` from the current time (now - 5s and now + 1h) and, after the response, store `auth_code`, `auth_server_sign` and `auth_address` as runtime variables.
2. Sign the challenge `code` with your wallet.
3. Put the signature in `public/login` as `client_sign` and send it. The `challenge` object in the body must be exactly the one the server returned (same `iat` and `exp`).
4. Copy the returned token into the `token` variable of the **local** environment.

## Safe mode vs developer mode (read this if `login` gets empty variables)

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
- **Stage:** the API's `STAGE` decides which tables it uses (`<stage>-users`, ...). The local tables are created as `development-*`, so `envs/.env.api.localhost` needs `STAGE=development` and `AWS_ENDPOINT_URL_DYNAMODB=http://localhost:40000`.

## dash

`bruno/dash` is a second collection, for dash's own API. Pick the `packet` environment and put your dash API key in the
secret `apiKey`. Create, terminate, stop and start have not been tried: create costs money, and terminate and stop act on
`destroyId`, which stays empty until you mean it.
