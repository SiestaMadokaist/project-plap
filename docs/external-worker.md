# External worker

`worker-external` (`crates/backend/src/bin/worker_external`, listener in `crates/backend/src/trigger/output_listener.rs`) runs next to the GPU machine, which isn't fully trusted: it **needs no AWS keys** and wires no AWS client. It holds no wallet key: it calls the API with its worker token and uploads through URLs the API signs. `make external-watch` runs it; `make external-build` makes a release binary in `dist/`.

With `MODELS_DIR` set it also asks the API for work (downloads and generation tasks, images and video), see [architecture.md](architecture.md). Setting up the box it runs on is in [rented-boxes.md](rented-boxes.md).

## Watching

- Watches `WATCH_DIR` (subfolders included) for `png`, `jpg`, `jpeg`, `webp`, `mp4`. Files already there at startup are ignored.
- A file is uploaded only after its size and modification time stay unchanged for `STABLE_SECONDS` (default 1), and is re-checked right before reading.
- The content must also be complete, however long the file has been idle (e.g. a writer waiting for its turn on a shared GPU): a png needs its `IEND` chunk, a jpg its end marker, a webp its declared size, an mp4 its top level boxes ending exactly at the end of the file with a `moov` index. A file that fails the check is logged once and looked at again every second.

## Uploading

- Asks the API for a signed URL, with `WORKER_TOKEN` (no login), then `PUT`s the file with the headers the API signed. It refuses to upload unless `x-amz-acl: public-read` is among them, so every upload is public.
- A file is removed from `WATCH_DIR` once it is uploaded, unless it was written to meanwhile (then it is uploaded again). Files that were not uploaded, or were there at startup, stay. ComfyUI's history on that machine no longer shows the removed ones.
- Failed uploads retry up to 5 times. A refused token (expired, the slot ended or taken by another machine) is final: the process exits with code 77 and is not to be restarted. The API reports it on Discord.
- A file named after an API proof (see "Who made a file" in [trusted-worker.md](trusted-worker.md)) is uploaded into the folder of the user it names (`/hq/upload/presign/attributed`); any other file, or one whose proof the API refuses, goes into `worker/<slot>/` (`/hq/upload/presign/worker`). Nothing in the UI lists that folder yet.

## Env

`envs/.env.external`:

| key | |
|---|---|
| `PLAP_API_BASE` | the API's origin |
| `WATCH_DIR` | where ComfyUI writes |
| `WORKER_TOKEN` | the token of this machine's slot; a secret |
| `UPLOAD_PREFIX` | optional, default `outputs` |
| `STABLE_SECONDS` | optional, default 1 |
| `WORK_POLL_SECONDS` | optional, default 10: how often work is asked for without being rung (above 0) |

The output bucket must have ACLs enabled (not "bucket owner enforced") for `public-read` to work.
