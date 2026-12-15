# 10 — The API layer: the frontend's side of the DTO contract

## Layout

```
src/api/
  auth.rs      AuthApi      public endpoints: /users/challenge, /users/login
  plap.rs      PlapApi      models, commands, compute, inference
  template.rs  TemplateApi  storyline templates CRUD
  upload.rs    UploadApi    presigned S3 uploads, listing files by day
  worker.rs    WorkerApi    LLM refiner (kept separate: it will move off Lambda)
```

Each client is a struct of `{ auth: JWT, host: URL, ... }` with one `async fn` per
endpoint, and a private `send` that attaches the token and decodes the envelope.
Components never build requests. They call `api.list_models(...)`.

## One call, end to end

```rust
// src/api/plap.rs:58
pub async fn list_models(&self, prefix: StoragePrefix, recursive: bool)
    -> Result<models::GetListResponse, DomainError>
{
    let payload = dto::resources::models::GetListPayload { prefix, recursive }; // DTO in
    let url = self.host.e("/models/list");
    let builder = Request::post(&url.0).json(&payload)
        .map_err(|x| DomainError::Serialize(x.to_string()))?;
    let resp = self.send::<models::GetListResponse>(builder).await?;            // DTO out
    resp.get()                                                                   // unwrap envelope
}
```

- `GetListPayload` and `GetListResponse` are the **same Rust types** the backend
  usecase uses (`crates/dto`). This is the payoff of a Rust frontend, and it's what
  the AGENTS.md rule protects: change the DTO and both sides stop compiling until
  they agree.
- `Response<D>` (`dto/src/response.rs`) is the envelope, `success(D) | failure{code, error}`.
  `.get()` turns it into `Result<D, DomainError>`, so a server-side `DomainError`
  arrives on the client as the **same enum**, and the UI can `match` on it:

```rust
// src/pages/controls.rs:349
Err(DomainError::NotAllowed(_)) => {
    request_animation_frame(move || { session::clear(); set_session.set(None); });
    view! { <p>"Session expired — returning to sign in…"</p> }.into_any()
}
```

(`request_animation_frame` postpones the logout until after this render. Writing
`set_session` *while* rendering would tear down the tree that is being built.)

## Typed wrappers all the way down

Arguments are newtypes, not strings: `StoragePrefix`, `StoragePath`, `StorylineId`,
`URL`, `JWT`, `ActionId`. They come from `domain` / `pkg`, the same crates as the
backend. The frontend gets the backend's type safety for free, so passing a
`StoragePath` where a `StoragePrefix` is expected is a compile error, in the browser
too.

## Where the token lives: `session.rs`

```rust
pub fn load() -> Option<JWT>   // localStorage "plap.jwt"
pub fn save(jwt: &JWT)
pub fn clear()
pub fn claims(jwt: &JWT) -> Option<AuthClaims>   // decode the payload for *display only*
```

The module doc states the trade-off honestly: `localStorage` can be read by any
script on the page (XSS), and this is accepted because there's no cookie backend.
`claims()` doesn't verify the signature. Only the server can do that, so it's used
only to show the username.

The token flows: `session::load()` → the `App` signal → the `jwt` prop of each page →
`XxxApi::new(jwt, ...)` → the `Authorization` header in `send`.

## Uploads skip the API

`UploadApi::upload` (`upload.rs:36`) is a two-step flow worth understanding:

1. POST `/hq/upload/presign` → the API answers with a presigned S3 URL and the
   headers it signed.
2. PUT the file **straight to S3** with those headers and *no* `Authorization`
   (the signature in the URL is the permission).

The Lambda never sees the bytes. On the backend you'd call that the "valet key"
pattern.

## Exercises

1. Add a `TemplateApi::rename(id, new_id)` stub. List every crate you'd touch
   (hint: `dto`, a backend usecase, the route, this file) and decide which DTO it
   should use, following AGENTS.md.
2. The four `send` functions are nearly identical. Write down how they differ.
   (`upload.rs` returns `D`, the others `Response<D>`.) Then read chapter 12.
3. Expire your token (edit it in devtools → Application → Local Storage) and visit
   each page. Which pages send you back to login and which only show an error?
