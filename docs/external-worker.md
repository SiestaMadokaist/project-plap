# External worker

`worker-external` (`crates/backend/src/bin/worker_external`, listener in `crates/backend/src/trigger/output_listener.rs`) runs next to the GPU machine, which isn't fully trusted: it **needs no AWS keys** and wires no AWS client. It only logs in to the API with a wallet and uploads through URLs the API signs. `make external-watch` runs it; `make external-build` makes a release binary in `dist/`.

## Watching

- Watches `WATCH_DIR` (subfolders included) for `png`, `jpg`, `jpeg`, `webp`, `mp4`. Files already there at startup are ignored.
- A file is uploaded only after its size and modification time stay unchanged for `STABLE_SECONDS` (default 1), and is re-checked right before reading.
- The content must also be complete, however long the file has been idle (e.g. a writer waiting for its turn on a shared GPU): a png needs its `IEND` chunk, a jpg its end marker, a webp its declared size, an mp4 its top level boxes ending exactly at the end of the file with a `moov` index. A file that fails the check is logged once and looked at again every second.

## Uploading

- Logs in with the wallet (`/users/challenge`, `/users/login`), asks `/hq/upload/presign`, then `PUT`s the file with the headers the API signed. It refuses to upload unless `x-amz-acl: public-read` is among them, so every upload is public.
- Failed uploads retry up to 5 times; an expired session logs in again.
- A file named after an API proof (see "Who made a file" in [trusted-worker.md](trusted-worker.md)) is uploaded into the folder of the user it names; any other file, or one whose proof the API refuses, goes into the worker's own folder.

## Env

`envs/.env.external`:

| key | |
|---|---|
| `PLAP_API_BASE` | the API's origin |
| `WATCH_DIR` | where ComfyUI writes |
| `WALLET_PRIVKEY` | use a throwaway wallet |
| `UPLOAD_PREFIX` | optional, default `outputs` |
| `STABLE_SECONDS` | optional, default 1 |

The output bucket must have ACLs enabled (not "bucket owner enforced") for `public-read` to work.
