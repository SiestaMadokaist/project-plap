# Monthly bill: design and order of work

The owner's dashboard shows this month's AWS bill: so far, estimated for the month's end, with tax,
per day, and in rupiah. The decisions are in `planning/todo.md`, item 1; this is what was
written and what is left. Skeleton only: every body is a `todo!("billing: ...")`, every new spec is
`#[ignore]`d with the reason `billing: not implemented yet (todo!)`.

## Decisions (answered by the owner)

- **Estimate = the days before the fetch day.** The average of the days dated before the day the
  snapshot was fetched (UTC), times the days in the month: fetched on the 2nd, the 1st alone is
  scaled up; on the 5th, the 1st to the 4th. The 1st has none: the page says "not enough days yet".
  Cost Explorer's `Estimated` flag is **not** used: it marks the whole open month (found out when
  the first version, which used it, showed no estimate on the 20th). Yesterday may still lag a
  little, so the figure can run slightly low. It moves once a day, not hourly.
- **Owner only: `User::is_owner`** (bool in the users table, kept by hand, absent = no). No RBAC.
  Not the owner is `NotAllowed`, and the page shows nothing for it.
- **Cache: `s3://virginia-ramadoka/cost-explorers/cost-ec2.json`** (`BILLING_BUCKET=virginia-ramadoka`,
  `BILLING_ROOTDIR=cost-explorers/`, `BILLING_REGION=us-east-1`, `BILLING_TAX_PERCENT=12`).
- **Placed in the `hq/controls` page**, above the compute panel.
- **Money is typed, the number is `f64`**: `pkg::types::money` has `Amount<C>` (finite, may be negative:
  AWS gives credits back) and `Rate<Base, Quote>` (finite, above zero), with `Usd` and `Idr` as
  type-level markers. A dollar cannot be added to a rupiah or turned into one without a rate; it
  is a compile error. On the wire both carry their currency (`{"currency":"USD","amount":12.3}`)
  and are refused when read as another, so a file of an older shape fails and is not shown.
- **Tax is `Percent`** (`Percent(12.0)` is 12%), with `From` both ways to `Multiplier`
  (`Multiplier(0.12)` is the same 12%) in `pkg::types::unit`.
- **Rate from Indodax** (`/api/ticker/{pair}`): `Rate::<Usd, Idr>::new` is what refuses a rate of 0.
  **The pair is config**, `BILLING_RATE_PAIR` (default `usdtidr`), because Indodax has renamed pairs
  before. Only `a-z0-9` is taken (`IndodaxPair`: it goes into a URL path), and an answer with no
  `ticker` is an error naming the pair. The rate is best effort, so a renamed pair would show as
  rupiah quietly gone: the error is logged, and says to look at `/api/pairs`.
- **No `ec2`/`dash` enum.** One file name, one const (`domain::billing::COST_FILE`).

## What the skeleton holds

| where | what |
|---|---|
| `pkg/src/types/money.rs` | `Currency`, `Usd`, `Idr`, `Amount<C>`, `Rate<B, Q>`, `MoneyError`: 12 specs |
| `pkg/src/types/unit.rs` | `Percent` <-> `Multiplier` (implemented, tested) |
| `domain/src/billing.rs` | `DailyCost`, `IdrRate`, `CostSnapshot` (`is_fresh`, `current`, `estimate`), `Priced`, `Bill`, `bill_of`: pure; 8 specs |
| `domain/src/user.rs` | `User::is_owner` (and `isOwner` in the Dynamo item, skipped when false) |
| `backend/.../ports/clients/billing.rs` | `CostClient`, `RateClient`; `HasCostClient`, `HasRateClient` |
| `backend/.../ports/repository/billing.rs` | `BillingCache`; `HasBillingCache` |
| `backend/.../usecases/billing/bill.rs` | `BillSvc`: the five steps in its doc comment; 8 specs |
| `backend/src/infras/cost_explorer.rs` | `AwsCostExplorer`, `BillingEnv` (`from_vars` validates) |
| `backend/src/infras/indodax.rs` | `IndodaxRates` |
| `backend/src/infras/repos/multi/billing.rs` | `S3BillingCache` |
| `dto/src/resources/billing.rs` | `BillResponse(Bill)`; no payload |
| `terraform/iam.tf` | `ce:GetCostAndUsage` on `*`; Get/Put on `cost-explorers/*` |
| `frontend` | `PlapApi::bill`, `BillPanel` (neither mounted) |
| `routes/authorized.rs` | `AuthorizedRoute::Billing` = `/hq/billing`, **declared, not routed** |

New dependency: `aws-sdk-costexplorer`.

## Order of work

Implement (backend / frontend roles), then wire. `rg 'todo!\("billing'` lists every body.

0. `pkg/types/money.rs`: every body, serde included; un-ignore its specs.
1. `domain/billing.rs`: `is_fresh`, `current`, `estimate`, `Priced::at`, `bill_of`; un-ignore its specs.
2. `BillingEnv::from_vars`.
3. `S3BillingCache`. Check against the real `S3Storage`: reading one exact key (as
   `S3PresetRepository::get`); if it lists first, widen the IAM statement to the prefix.
4. `IndodaxRates` (specs against a local server or a fixed body: `base` is a parameter for this).
5. `AwsCostExplorer`. Open points to settle in the SDK docs: whether a day with no cost is listed;
   the day's time zone (assumed UTC); the end date is exclusive. **Do not run it against AWS to
   find out in a test: every call is charged.**
6. `BillSvc`, then un-ignore its specs.

Wiring (each needs the owner's go; none runs `plan` or `apply`):

7. `ApiEnv::from_env` reads `BillingEnv::from_vars(...)` (this is also the **sanity check**: it
   runs before `if env.sanity_run()` returns). `ApiRepos` / `ApiClients` build `S3BillingCache`,
   `AwsCostExplorer` (client made for `us-east-1`), `IndodaxRates`. Route `/hq/billing` in
   `bin/api/routes/authorized.rs`.
8. Mount `BillPanel` in `Controls`.
9. `envs/.env.api` (not read by this session): `BILLING_REGION`, `BILLING_BUCKET`, `BILLING_ROOTDIR`,
   `BILLING_TAX_PERCENT`, and optionally `BILLING_RATE_PAIR` (Indodax market id, default `usdtidr`).
10. `Makefile`: a step before `api-package` that runs the api on the host with
    `SANITY_RUN=true ENV_PATH=envs/.env.api` (it needs a host build; `api-build` is a cross build),
    so a wrong `BILLING_REGION` stops `make api-deploy`, not the first request.
11. Set `isOwner = true` on the owner's row in `{stage}-users` by hand.
12. `make api-deploy` and `terraform apply` for `iam.tf`.

## Cost

Each `GetCostAndUsage` is charged, a few cents. The cache keeps one answer a day, so about 30 calls
a month, if nothing else asks. A sloppy loop costs more than the feature saves: nothing in tests
calls the real client.
