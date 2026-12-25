//! The bill, and the machines that do the work. Model control is on the Models page.

use chrono::{Datelike, NaiveDate};
use domain::{
    billing::{DailyPriced, Priced},
    commands::compute::{ComputeCommand, ComputeInstanceID},
    errors::DomainError,
};
use dto::resources::billing::BillResponse;
use leptos::prelude::*;
use pkg::{
    auth::claims::JWT,
    types::{
        money::{Amount, Idr, Usd},
        time::Timestamp,
    },
};
use wasm_bindgen_futures::spawn_local;

use super::plap_at;
use crate::{
    api::plap::PlapApi,
    components::{dash_bar::DashBar, page_title::use_page_title},
    env::ENV,
    session,
};

mod workers;

/// The GPU instance types the backend lets a creator spawn. `None` is the
/// template's own type.
const INSTANCE_TYPES: [&str; 2] = ["g6.xlarge", "g7e.2xlarge"];

/// `n` with `sep` between each group of three digits: `1234567` is `1.234.567` for `'.'`.
fn grouped(n: i64, sep: char) -> String {
    let digits = n.unsigned_abs().to_string();
    let mut out = String::new();
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push(sep);
        }
        out.push(c);
    }
    if n < 0 {
        out.insert(0, '-');
    }
    out
}

/// `$1,234.56`
fn usd_text(amount: Amount<Usd>) -> String {
    let cents = (amount.get() * 100.0).round() as i64;
    let sign = if cents < 0 { "-" } else { "" };
    let cents = cents.abs();
    format!("{sign}${}.{:02}", grouped(cents / 100, ','), cents % 100)
}

/// `Rp 1.234.567`, whole rupiah
fn idr_text(amount: Amount<Idr>) -> String {
    format!("Rp {}", grouped(amount.rounded(), '.'))
}

/// `2026-12-20 12:00 UTC`
fn time_text(at: Timestamp) -> String {
    at.utc()
        .map(|t| t.format("%Y-%m-%d %H:%M UTC").to_string())
        .unwrap_or_else(|| "an unknown time".to_string())
}

/// One figure of the bill: dollars, and rupiah when it has them.
fn priced_text(priced: &Priced) -> String {
    match priced.idr {
        Some(idr) => format!("{} · {}", usd_text(priced.usd), idr_text(idr)),
        None => usd_text(priced.usd),
    }
}

/// Today, UTC (the way AWS bills), from the browser's clock.
fn today() -> NaiveDate {
    Timestamp((js_sys::Date::now() / 1000.0) as i64)
        .utc()
        .map(|t| t.date_naive())
        .unwrap_or_default()
}

/// One cell per day of the month, **from `today` back to the 1st**, which is the order the page
/// lists them in (three to a row). Today comes first even though AWS has not got its figures
/// yet (they lag a day or more): its cell is `None`, and the page says the data is still being
/// prepared, and so for every other day AWS has not reported. A bill of an earlier month (stale,
/// at the turn of the month) starts from its own last day instead.
fn day_cells(daily: &[DailyPriced], today: NaiveDate) -> Vec<(NaiveDate, Option<&DailyPriced>)> {
    let (Some(first), Some(last)) = (daily.first(), daily.last()) else {
        return Vec::new();
    };
    let same_month = |a: NaiveDate, b: NaiveDate| (a.year(), a.month()) == (b.year(), b.month());
    let newest = if same_month(today, first.date) {
        today.max(last.date)
    } else {
        last.date
    };
    let start = newest.with_day(1).unwrap_or(newest);
    let mut cells = Vec::new();
    let mut date = newest;
    while date >= start {
        cells.push((date, daily.iter().find(|day| day.date == date)));
        match date.pred_opt() {
            Some(before) => date = before,
            None => break,
        }
    }
    cells
}

/// The month's AWS bill, above the compute panel, for the owner only.
///
/// - Loads once on mount (`PlapApi::bill`); the server caches it for a day, so it is not polled
///   and has no refresh button.
/// - `NotAllowed` renders **nothing at all**, not an error: for anyone but the owner the panel
///   does not exist. Any other error is shown in the panel, like the compute panel's.
/// - The daily rows are collapsed until asked for; everything else is always shown.
/// - Shows, in this order: `current`, `estimate`, `estimate_with_tax` (each USD, and IDR when it
///   has it: "Rp 1.234.567"), then the daily rows as a list, the ones `estimated` marked as still
///   being added to. The empty `estimate` (the 1st of the month, no day complete) says "not
///   enough days yet".
/// - **"as of <fetched_at>"** is always shown, and when `stale` is set a warning with its text
///   sits next to it: the figures are old and could not be renewed.
/// - When there is a `rate`, the line "1 USD = Rp N (<date>)" says which one the rupiah used.
#[component]
fn BillPanel(api: PlapApi) -> impl IntoView {
    let bill = LocalResource::new(move || {
        let api = api.clone();
        async move { api.bill().await }
    });

    view! {
        <Suspense fallback=|| {
            view! { <p class="muted panel-note">"Loading the bill…"</p> }
        }>
            {move || Suspend::new(async move {
                match bill.await {
                    // not for you: the panel does not exist
                    Err(DomainError::NotAllowed(_)) => ().into_any(),
                    Err(e) => {
                        view! {
                            <section class="panel bill-panel">
                                <header class="panel-head">
                                    <h2 class="panel-title">"AWS bill"</h2>
                                </header>
                                <p class="auth-error panel-note">
                                    {format!("Failed to load the bill: {e}")}
                                </p>
                            </section>
                        }
                            .into_any()
                    }
                    Ok(BillResponse(bill)) => {
                        let estimate = |label: String, figure: Option<Priced>| {
                            let text = figure
                                .map(|f| priced_text(&f))
                                .unwrap_or_else(|| "not enough days yet".to_string());
                            view! {
                                <li class="bill-row">
                                    <span class="field-label">{label}</span>
                                    <span>{text}</span>
                                </li>
                            }
                        };
                        let tax = bill.tax.0;
                        view! {
                            <section class="panel bill-panel">
                                <header class="panel-head">
                                    <h2 class="panel-title">{format!("AWS bill · {}", bill.month)}</h2>
                                    <span class="muted">
                                        {format!("as of {}", time_text(bill.fetched_at))}
                                    </span>
                                    {bill
                                        .stale
                                        .map(|why| {
                                            view! {
                                                <span class="auth-error" title=why.clone()>
                                                    {format!("stale: {why}")}
                                                </span>
                                            }
                                        })}
                                </header>
                                <ul class="bill-figures">
                                    <li class="bill-row">
                                        <span class="field-label">"So far"</span>
                                        <span>{priced_text(&bill.current)}</span>
                                    </li>
                                    {estimate("Month end".to_string(), bill.estimate)}
                                    {estimate(
                                        format!("Month end, with {tax}% tax"),
                                        bill.estimate_with_tax,
                                    )}
                                </ul>
                                {bill
                                    .rate
                                    .map(|rate| {
                                        let at = time_text(rate.fetched_at);
                                        let per = Amount::<Idr>::new(rate.rate.get())
                                            .map(idr_text)
                                            .unwrap_or_default();
                                        view! {
                                            <p class="muted panel-note">
                                                {format!("1 USD = {per} ({at})")}
                                            </p>
                                        }
                                    })}
                                // closed at first: the figures above stay in view either way
                                <details class="bill-breakdown">
                                    <summary class="panel-note">"Daily breakdown"</summary>
                                    <ul class="bill-daily">
                                        {day_cells(&bill.daily, today())
                                            .into_iter()
                                            .map(|(date, day)| {
                                                let title = date.to_string();
                                                let figure = match day {
                                                    Some(day) => {
                                                        view! {
                                                            <span>{priced_text(&day.priced)}</span>
                                                        }
                                                            .into_any()
                                                    }
                                                    None => {
                                                        view! {
                                                            <span class="muted">"data still preparing…"</span>
                                                        }
                                                            .into_any()
                                                    }
                                                };
                                                view! {
                                                    <li class="bill-day" title=title>
                                                        <span class="field-label">
                                                            {format!("#{}", date.day())}
                                                        </span>
                                                        {figure}
                                                    </li>
                                                }
                                            })
                                            .collect_view()}
                                    </ul>
                                </details>
                            </section>
                        }
                            .into_any()
                    }
                }
            })}
        </Suspense>
    }
}

/// Launch/list/start/stop/reboot panel for the EC2 instances behind `hq`.
/// Only creators may use it; anyone else gets the backend's error.
#[component]
fn ComputePanel(api: PlapApi, set_session: WriteSignal<Option<JWT>>) -> impl IntoView {
    let (status, set_status) = signal(String::new());
    // empty = the template's own type
    let (instance_type, set_instance_type) = signal(String::new());
    let (reload, set_reload) = signal(0u32);

    let items = LocalResource::new({
        let api = api.clone();
        move || {
            let api = api.clone();
            reload.track();
            async move { api.list_compute().await }
        }
    });

    let on_type_change =
        move |ev: leptos::ev::Event| set_instance_type.set(event_target_value(&ev));

    // shared by the "Launch on demand" / "Launch spot instance" buttons — uses
    // whichever instance type is selected in the picker above.
    let launch = {
        let api = api.clone();
        move |spot: bool| {
            let api = api.clone();
            let tipe = Some(instance_type.get_untracked()).filter(|t| !t.is_empty());
            let kind = if spot { "spot" } else { "on-demand" };
            set_status.set(format!("Launching {kind} instance…"));
            spawn_local(async move {
                match api.spawn_compute(tipe, spot).await {
                    Ok(dto) => set_status.set(format!("Launched {kind} {}", dto.0.id)),
                    Err(e) => set_status.set(format!("Launch failed: {e}")),
                }
                set_reload.update(|n| *n += 1);
            });
        }
    };
    let on_launch_on_demand = {
        let launch = launch.clone();
        move |_| launch(false)
    };
    let on_launch_spot = move |_| launch(true);

    // shared by the Start/Stop/Reboot buttons on every row — only the command differs.
    let dispatch = {
        let api = api.clone();
        move |id: ComputeInstanceID, command: ComputeCommand| {
            let api = api.clone();
            let label = format!("{command:?}");
            set_status.set(format!("{label} {id}…"));
            spawn_local(async move {
                match api.control_compute(id.clone(), command).await {
                    Ok(_) => set_status.set(format!("{label} sent to {id}")),
                    Err(e) => set_status.set(format!("{label} on {id} failed: {e}")),
                }
                set_reload.update(|n| *n += 1);
            });
        }
    };

    view! {
        <section class="panel compute-panel">
            <header class="panel-head">
                <h2 class="panel-title">"Compute"</h2>
                <select class="panel-input compute-region" on:change=on_type_change>
                    <option value="" selected=true>
                        "template type"
                    </option>
                    {INSTANCE_TYPES
                        .iter()
                        .map(|t| view! { <option value=*t>{*t}</option> })
                        .collect_view()}
                </select>
                <button class="ghost-btn" on:click=on_launch_on_demand>
                    "Launch on demand"
                </button>
                <button class="ghost-btn" on:click=on_launch_spot>
                    "Launch spot instance"
                </button>
                <button
                    class="peek-btn panel-refresh"
                    title="Refresh"
                    on:click=move |_| set_reload.update(|n| *n += 1)
                >
                    "↻"
                </button>
            </header>

            {move || {
                let s = status.get();
                (!s.is_empty()).then(|| view! { <p class="panel-status">{s}</p> })
            }}

            <Suspense fallback=|| {
                view! { <p class="muted panel-note">"Loading…"</p> }
            }>
                {
                    let dispatch = dispatch.clone();
                    move || {
                        let dispatch = dispatch.clone();
                        Suspend::new(async move {
                            match items.await {
                                Ok(resp) => {
                                    if resp.instances.is_empty() {
                                        return view! {
                                            <p class="muted panel-note">
                                                "No instances."
                                            </p>
                                        }
                                            .into_any();
                                    }
                                    let rows = resp
                                        .instances
                                        .into_iter()
                                        .map(|inst| {
                                            let id = inst.id.clone();
                                            let is_spot = inst.is_spot;
                                            let ip = inst
                                                .ip
                                                .map(|ip| ip.to_string())
                                                .unwrap_or_else(|| "-".to_string());
                                            let meta = format!(
                                                "{} · {}{} · {ip}",
                                                inst.status,
                                                inst.tipe,
                                                if inst.is_spot { " · spot" } else { "" },
                                            );
                                            let start = {
                                                let dispatch = dispatch.clone();
                                                let id = id.clone();
                                                move |_| dispatch(id.clone(), ComputeCommand::Start)
                                            };
                                            let stop = {
                                                let dispatch = dispatch.clone();
                                                let id = id.clone();
                                                move |_| dispatch(id.clone(), ComputeCommand::Stop)
                                            };
                                            let reboot = {
                                                let dispatch = dispatch.clone();
                                                let id = id.clone();
                                                move |_| dispatch(id.clone(), ComputeCommand::Reboot)
                                            };
                                            let terminate = {
                                                let dispatch = dispatch.clone();
                                                let id = id.clone();
                                                move |_| {
                                                    dispatch(id.clone(), ComputeCommand::Terminate)
                                                }
                                            };
                                            view! {
                                                <li class="cmd">
                                                    <div class="cmd-main">
                                                        <span class="cmd-id">{id.to_string()}</span>
                                                        <span class="cmd-prio">{meta}</span>
                                                    </div>
                                                    <div class="cmd-actions">
                                                        <button class="peek-btn" on:click=start>
                                                            "Start"
                                                        </button>
                                                        // a spot instance can only be terminated
                                                        {(!is_spot)
                                                            .then(|| {
                                                                view! {
                                                                    <button class="peek-btn" on:click=stop>
                                                                        "Stop"
                                                                    </button>
                                                                }
                                                            })}
                                                        <button class="peek-btn" on:click=reboot>
                                                            "Reboot"
                                                        </button>
                                                        <button
                                                            class="peek-btn danger"
                                                            on:click=terminate
                                                        >
                                                            "Terminate"
                                                        </button>
                                                    </div>
                                                </li>
                                            }
                                        })
                                        .collect_view();
                                    view! { <ul class="item-list cmd-list">{rows}</ul> }.into_any()
                                }
                                Err(DomainError::NotAllowed(_)) => {
                                    request_animation_frame(move || {
                                        session::clear();
                                        set_session.set(None);
                                    });
                                    view! {
                                        <p class="muted panel-note">
                                            "Session expired — returning to sign in…"
                                        </p>
                                    }
                                        .into_any()
                                }
                                Err(err) => {
                                    view! {
                                        <p class="auth-error">{format!("Failed to load: {err}")}</p>
                                    }
                                        .into_any()
                                }
                            }
                        })
                    }
                }
            </Suspense>
        </section>
    }
}

#[component]
pub fn Controls(jwt: JWT, set_session: WriteSignal<Option<JWT>>) -> impl IntoView {
    use_page_title(|| "Controls · Project-Plap".to_string());
    let account = jwt.clone();
    let api = plap_at(&jwt, ENV.api_remote);

    view! {
        <main class="dash">
            <DashBar jwt=account set_session />

            <section class="dash-body wide">
                <h1>"Controls"</h1>
                <BillPanel api=api.clone() />
                <workers::Workers api set_session />
            </section>
        </main>
    }
}

#[cfg(test)]
mod tests {
    use pkg::types::{
        money::{Amount, Idr, Usd},
        time::Timestamp,
    };

    use chrono::NaiveDate;
    use domain::billing::{DailyPriced, Priced};

    use super::{day_cells, grouped, idr_text, time_text, usd_text};

    #[test]
    fn digits_are_grouped_by_three() {
        assert_eq!(grouped(0, '.'), "0");
        assert_eq!(grouped(999, '.'), "999");
        assert_eq!(grouped(1_000, '.'), "1.000");
        assert_eq!(grouped(1_234_567, '.'), "1.234.567");
        assert_eq!(grouped(-1_234, ','), "-1,234");
    }

    #[test]
    fn dollars_have_cents_and_rupiah_are_whole() {
        assert_eq!(usd_text(Amount::<Usd>::new(1234.5).unwrap()), "$1,234.50");
        assert_eq!(usd_text(Amount::<Usd>::new(0.05).unwrap()), "$0.05");
        assert_eq!(
            idr_text(Amount::<Idr>::new(1_234_567.4).unwrap()),
            "Rp 1.234.567"
        );
    }

    #[test]
    fn a_time_is_said_in_utc() {
        assert_eq!(time_text(Timestamp(1_797_768_000)), "2026-12-20 12:00 UTC");
    }

    fn date(d: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(2026, 12, d).unwrap()
    }

    fn day(d: u32) -> DailyPriced {
        DailyPriced {
            date: date(d),
            priced: Priced {
                usd: Amount::<Usd>::new(1.0).unwrap(),
                idr: None,
            },
            estimated: false,
        }
    }

    #[test]
    fn the_days_run_from_today_back_to_the_first_and_today_may_be_missing() {
        // AWS has reported the 1st to the 18th; it is the 20th
        let daily: Vec<DailyPriced> = (1..=18).map(day).collect();
        let cells = day_cells(&daily, date(20));
        let dates: Vec<u32> = cells
            .iter()
            .map(|(d, _)| d.format("%d").to_string().parse().unwrap())
            .collect();
        assert_eq!(dates, (1..=20).rev().collect::<Vec<_>>());
        assert!(cells[0].1.is_none() && cells[1].1.is_none());
        assert!(cells[2].1.is_some());
    }

    #[test]
    fn a_bill_of_an_earlier_month_starts_from_its_own_last_day() {
        let daily: Vec<DailyPriced> = (1..=31).map(day).collect();
        let january = NaiveDate::from_ymd_opt(2027, 1, 1).unwrap();
        let cells = day_cells(&daily, january);
        assert_eq!(cells.len(), 31);
        assert_eq!(cells[0].0, date(31));
        assert!(day_cells(&[], january).is_empty());
    }
}
