# Frontend

`crates/frontend` is a Leptos CSR app built with [trunk](https://trunkrs.dev/) (`cargo install trunk`) to wasm. It is hosted on S3 + CloudFront (`terraform/frontend.tf`).

## Build-time config

Configuration is baked into the bundle by `crates/frontend/build.rs` and read in `crates/frontend/src/env.rs` (`ENV`). None of it is secret: it all ships to the browser. It is read from the **process env** only; `make` exports `envs/.env.frontend` (gitignored) into it. Nothing is committed, because the repo is public.

| key | meaning | required in a release build |
|---|---|---|
| `PLAP_API_LOCAL` | API base used for login, stories, uploads, t2i. `make frontend-build` sets it from terraform's `api_url` output | yes |
| `PLAP_API_REMOTE` | API base in front of the GPU server. The controls page picks local or remote for t2i, i2v and refine; only i2v defaults to remote | yes |
| `PLAP_MODEL_BUCKET` | S3 bucket with the `comfyui/` model tree the control panels list (terraform's `model_bucket`) | yes |
| `PLAP_IO_BUCKET` | S3 bucket for generated files (terraform's `output_bucket`) | yes |
| `PLAP_WS` | the websocket URL (`wss://...`, see [websocket.md](websocket.md)); empty means the frontend doesn't listen | no |

A debug build (`make frontend-serve`, `cargo check`, CI) uses placeholders for what is unset. A **release build fails in `build.rs`** when a required key is missing, so a bundle with a placeholder can't be shipped. `make frontend-deploy` builds in release.

## Commands

```bash
make frontend-serve    # trunk serve
make frontend-build    # release build into crates/frontend/dist
make frontend-deploy   # build, sync to the bucket, invalidate CloudFront (needs terraform applied)
```

CI only runs `cargo check -p frontend --target wasm32-unknown-unknown`.
