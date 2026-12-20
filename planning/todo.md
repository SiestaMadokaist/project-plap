# Next

Not designed yet: each of these needs a brainstorm before a skeleton. Newest at the bottom.

## 1. Monthly bill: current -> expected

Show the month's bill so far, what it will be at the end of the month (with and without tax, in
USD and in IDR), and the days it is made of. **EC2/AWS only** (dash is not included), and the
**whole account's** bill (not only what carries the project's tag).

### The response

- `current`: the month so far, the sum of `daily`.
- `daily`: one amount per day of the month so far.
- `estimate`: the month's end, by **hourly** linear projection: `current / hours_elapsed *
  hours_in_month`, where `hours_elapsed` runs from the start of the month to the moment the figures
  are *as of* (see below), not to "now". Without tax.
- `estimate_with_tax`: `estimate` + 12%. The 12% is config (`BILLING_TAX_PERCENT`, 12), not a
  constant in the code. Not decided: whether `current` gets a with-tax figure too.
- IDR: each amount above as IDR as well, from a free exchange-rate API (see below). Absent, not
  an error, when no rate could be had.
- `fetched_at`: when the file was made. **Always sent**, so the page can say "as of ...".
- `stale`: set (with the reason: the refresh failed) when the file is older than a day and
  could not be renewed. The page shows the data **and says it is stale**; it is never silently old.

### One Cost Explorer call, cached in S3 for at least a day

The Cost Explorer API is charged per request (a few cents each): refetching on every open of the
dashboard would snowball. So the page reads the cached file, and only a file that is older than a
day (or absent) makes a request. One call (`GetCostAndUsage`, daily granularity, the month to date)
gives `current` and `daily`.

1. read `cost-ec2.json` from S3;
2. fresh (under a day old): answer with it;
3. stale or absent: call Cost Explorer, write the file, answer with it;
4. the call failed: with an old file, answer with it flagged `stale`; without one, an error.

**No lock.** A lambda has no shared memory to lock with, so two opens at once may both refresh: it
costs a second request now and then, and the file is the same either way. Accepted.

- The file is **`cost-ec2.json`** (not `cost.json`): dash may be added someday, as `cost-dash.json`,
  each with its own source.
- Config, in the api's dotenv: **`BILLING_REGION`**, **`BILLING_BUCKET`**, **`BILLING_ROOTDIR`**
  (the cache's own bucket and folder, like `TEMPLATE_*`), `BILLING_TAX_PERCENT`, and `BILLING_RATE_PAIR` (the Indodax market id, default `usdtidr`:
  they have renamed pairs before).
- **`BILLING_REGION` must be `us-east-1`**: Cost Explorer's endpoint is only there, and the one
  variable is the client's and the bucket's, so the bucket lives there too. Checked when the env is
  read, so a wrong one stops the api at startup and not at the first dashboard open.
- The api role needs `ce:GetCostAndUsage`, and S3 read and write on the cache's folder.

### "As of": what Cost Explorer tells us

To check in the API reference before relying on it: `GetCostAndUsage` gives each period an
`Estimated` flag (the figure is not final), and nothing I know of says *when* it was calculated.
AWS's data lags (up to a day), so the last day is partial. If there is no calculation time, `as of`
is `fetched_at`, which is too late by the lag, and the estimate runs low. **Decided: the days before the fetch day**, by date: the `Estimated` flag turned out to mark the
whole open month, so it can't tell complete days from partial ones. Cost Explorer's own `GetCostForecast` exists too, but it is another
paid request and not linear; the linear one was chosen.

### IDR

**Indodax's public API**, as the rate: `GET https://indodax.com/api/ticker/usdtidr` (no key,
limit 180 requests/minute, [docs](https://github.com/btcid/indodax-official-api-docs/blob/master/Public-RestAPI.md)).
Tried once on 2026-12-20: it answered `{"ticker":{"buy":"18475","last":"18475","sell":"18476",
"high":..,"low":..,"vol_idr":..,"vol_usdt":..,"server_time":1797757619}}`.

- The rate is `ticker.last`, a **string** (parse it as a decimal, not a float). USDT stands for
  USD here: a small gap against the real USD/IDR is accepted, since it is only a display (the bill
  itself is in USD, and it is not for trading).
- The docs say times are in milliseconds, but `server_time` in the ticker came back in **seconds**.
  Don't trust either: the rate's date is **our own fetch time**, not Indodax's.
- It is fetched **together with the cost refresh** (so at most once a day) and kept in the same
  file with its date, so the page shows which rate it used. A failed rate call does not fail the
  refresh: the file is written without IDR. A rate that is not a positive number is a failure of
  the rate, not a rate.
- Binance was looked at and dropped: USDT/IDRT was delisted on 2024-11-06.

### Checked when the api is deployed

`SANITY_RUN=true` already makes the api's `main` return right after it has read its env
(`bin/api/main.rs`), and `ApiEnv::from_env` is where a bad `BILLING_REGION` should panic. But
**nothing runs it today**: `make api-deploy` doesn't (the Makefile has no `SANITY_RUN`). To get what
was asked for, `api-package` (or `api-deploy`) needs a step that runs the *host* build with
`SANITY_RUN=true ENV_PATH=envs/.env.api cargo run -p backend --bin api` before the zip is made (the
arm64 lambda binary can't run on this machine).

Open, for the brainstorm: the exact figures' type (money as a decimal string or as integer cents,
not `f64`), and who may read the dashboard (every logged-in user, or only the owner: it is the
whole account's bill).

## 2. Outputs page: a selector to show images

The outputs page (`crates/frontend/src/pages/outputs.rs`) lists videos only: its listing is
`list(date, Medium::Video)`. It needs a selector (images or videos) to show the images too.

- **The floating preview modal is not affected.** It is a separate component
  (`components/live_preview.rs`) and keeps working as it does.
- Related, earlier note: videos are the bigger need, images are secondary. So the default stays
  videos, and images are the other choice.

## 3. Settings in other tabs (earlier)

The frontend's localStorage settings (the i2v host, the preview autoplay) are read once when a page
opens, so a change in one tab isn't seen by a Storyboard already open in another. A small listener
for the browser's `storage` event would do it, without a new dependency.
