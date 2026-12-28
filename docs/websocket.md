# Websocket

Tells a user's browser that a file is on its way into their folder. The `ws` Lambda is behind API Gateway v2 (WebSocket) on its own domain (terraform's `ws_domain`; the `ws_url` output).

- Connect with `new WebSocket(url, ["plap.v1", token])`, where `token` is the session token from login. A bad or missing token is refused (401). The room is the token's username; a client can't name one.
- On every signed upload (`/hq/upload/presign` and `.../attributed`) the API sends everyone in that user's room `{"msg": "newFile", "type": "video" | "image", "public_url": "..."}`. The file may not be uploaded yet.
- When a worker reports that a queued generation failed (`POST /hq/work/finish`), everyone in the room of whoever queued it gets `{"msg": "jobFailed", "action_id", "draft_id"?, "error"}`, shown as a toast. `worker-trusted` records failures itself, so they send nothing.
- Clients send nothing that is acted on. API Gateway closes idle sockets after 10 minutes and any socket after 2 hours: ping, and reconnect.
- The API pushes through API Gateway's management API, authorized by IAM. Connections are kept in `<stage>-ws_connections` and get nothing after their token expires.
- Deploy with `make ws-deploy` and `make api-deploy`. `envs/.env.ws` needs the API's `AUTH_SECRET` (and `AUTH_MIN_IAT` if the API sets it). Without `WS_MANAGEMENT_ENDPOINT` (local runs) nothing is pushed.
- The frontend listens on the URL in its build-time `PLAP_WS` (empty: it doesn't listen), see [frontend.md](frontend.md).
