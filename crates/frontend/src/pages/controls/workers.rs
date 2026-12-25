//! The worker slots, and the three ways to fill one: EC2, dash, and a machine reached by SSH.

use std::net::IpAddr;

use domain::{
    commands::ssh::{HostKey, SshProvider},
    errors::DomainError,
    worker::{startup::DashProfile, Engine, WorkerInstanceId},
};
use dto::resources::workers::{
    DashMachine, InitSshLogin, InitWorkerPayload, RenewWorkerPayload, ResetWorkerPayload,
    SshAccess, WorkerLeaseResponse, WorkerSlot,
};
use leptos::prelude::*;
use pkg::auth::claims::{WorkerId, JWT};
use wasm_bindgen_futures::spawn_local;

use super::{time_text, ComputePanel};
use crate::api::plap::PlapApi;

/// the vendor with an api: its machines need no address or login from us
const DASH: &str = "dash";

/// The SSH vendors offered, each with the user its machines are logged in to as.
const VENDORS: [(&str, &str); 1] = [("rackloom", "root")];

const PROFILES: [DashProfile; 3] = [
    DashProfile::Anima4090,
    DashProfile::H3Rtx6000,
    DashProfile::H3H200,
];

#[derive(Clone, Copy, PartialEq, Eq)]
enum Tab {
    Ec2,
    Dash,
    Ssh,
}

fn engine_label(engine: Engine) -> &'static str {
    match engine {
        Engine::Local => "Local",
        Engine::Ec2 => "EC2",
        Engine::Rtx4090 => "RTX 4090",
        Engine::B6000 => "B6000",
        Engine::H200 => "H200",
    }
}

/// `dash · i-123 · until … · last seen …`, or `free`.
fn slot_text(slot: &WorkerSlot) -> String {
    let parts: Vec<String> = [
        slot.vendor.as_ref().map(ToString::to_string),
        slot.instance_id.as_ref().map(|id| id.0.clone()),
        slot.expires_at.map(|at| format!("until {}", time_text(at))),
        slot.last_activity
            .map(|at| format!("last seen {}", time_text(at))),
    ]
    .into_iter()
    .flatten()
    .collect();
    if parts.is_empty() {
        "free".into()
    } else {
        parts.join(" · ")
    }
}

/// `pod · RTX 4090 · 24 GB · dynamic · $0.55/h`, with what dash says. A machine with no name is
/// shown by its id.
fn machine_text(machine: &DashMachine) -> String {
    let name = machine
        .name
        .clone()
        .unwrap_or_else(|| machine.instance_id.0.clone());
    let gpu = machine.product.clone().map(|p| match machine.gpu_count {
        Some(n) if n > 1 => format!("{n}× {p}"),
        _ => p,
    });
    [
        Some(name),
        gpu,
        machine.vram_gb.map(|gb| format!("{gb} GB")),
        machine.billing.clone(),
        machine
            .hourly_cents
            .map(|c| format!("${}.{:02}/h", c / 100, c % 100)),
    ]
    .into_iter()
    .flatten()
    .collect::<Vec<_>>()
    .join(" · ")
}

/// The machine to keep picked after a listing: the one picked before if it is still there, else
/// the first. Empty when there is none.
fn picked_of(machines: &[DashMachine], before: &str) -> String {
    machines
        .iter()
        .find(|m| m.instance_id.0 == before)
        .or_else(|| machines.first())
        .map(|m| m.instance_id.0.clone())
        .unwrap_or_default()
}

fn lease_text(lease: &WorkerLeaseResponse) -> String {
    format!(
        "{} is held until {}",
        lease.worker.0,
        time_text(lease.expires_at)
    )
}

fn parse_instance(raw: &str) -> Result<WorkerInstanceId, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err("The instance id is empty".into());
    }
    Ok(WorkerInstanceId(trimmed.into()))
}

/// What the SSH form holds, as typed.
#[derive(Clone, Default)]
struct Access {
    ip: String,
    port: String,
    username: String,
    password: String,
    use_key: bool,
    host_key: String,
}

impl Access {
    /// What the form starts with for `vendor`, all of it the owner's to change: the key kept for
    /// the vendor, its usual user, and port 22.
    fn for_vendor(vendor: &str) -> Self {
        let username = VENDORS
            .iter()
            .find(|(name, _)| *name == vendor)
            .map_or("", |(_, user)| user);
        Access {
            port: "22".into(),
            username: username.into(),
            use_key: true,
            ..Default::default()
        }
    }
}

/// An empty port is 22, an empty username `root`.
fn ssh_access(typed: &Access) -> Result<SshAccess, String> {
    let ip: IpAddr = typed
        .ip
        .trim()
        .parse()
        .map_err(|_| format!("'{}' is not an IP address", typed.ip.trim()))?;
    let port = match typed.port.trim() {
        "" => 22,
        port => port
            .parse()
            .ok()
            .filter(|p| *p > 0)
            .ok_or(format!("'{port}' is not a port"))?,
    };
    let username = match typed.username.trim() {
        "" => "root",
        name => name,
    }
    .to_string();
    let login = if typed.use_key {
        InitSshLogin::Key { username }
    } else if typed.password.is_empty() {
        return Err("The password is empty".into());
    } else {
        InitSshLogin::Password {
            username,
            password: typed.password.clone(),
        }
    };
    let host_key = Some(typed.host_key.trim())
        .filter(|k| !k.is_empty())
        .map(|k| HostKey(k.into()));
    Ok(SshAccess {
        ip,
        port,
        login,
        host_key,
    })
}

/// What a button asks of the api. **May hold a password: no `Debug`, never stored.**
enum Ask {
    Init(InitWorkerPayload),
    Renew(RenewWorkerPayload),
    Reset(WorkerId),
}

/// The slots and the tabs that fill them. Only the owner may list or change slots: anyone else
/// sees the api's refusal there, and keeps the EC2 tab.
#[component]
pub fn Workers(api: PlapApi, set_session: WriteSignal<Option<JWT>>) -> impl IntoView {
    let tab = RwSignal::new(Tab::Ec2);
    let status = RwSignal::new(String::new());
    let busy = RwSignal::new(false);
    let reload = RwSignal::new(0u32);
    // the slot whose SSH machine is being renewed: the form then asks only how to reach it
    let renewing = RwSignal::new(None::<WorkerId>);
    let profile = RwSignal::new(DashProfile::Anima4090);
    let dash_instance = RwSignal::new(String::new());
    let vendor = RwSignal::new(VENDORS[0].0.to_string());
    let ssh_instance = RwSignal::new(format!("{}-1", VENDORS[0].0));
    let access = RwSignal::new(Access::for_vendor(VENDORS[0].0));

    let slots = LocalResource::new({
        let api = api.clone();
        move || {
            let api = api.clone();
            reload.track();
            async move { api.list_workers().await }
        }
    });

    // asked of dash when the tab is first opened, and by its refresh button
    let dash_seen =
        Memo::new(move |prev: Option<&bool>| prev == Some(&true) || tab.get() == Tab::Dash);
    let dash_reload = RwSignal::new(0u32);
    let machines = LocalResource::new({
        let api = api.clone();
        move || {
            let api = api.clone();
            let seen = dash_seen.get();
            dash_reload.track();
            async move {
                if !seen {
                    return Ok(Vec::new());
                }
                let listed = api.list_dash_machines().await.map(|r| r.machines);
                if let Ok(found) = &listed {
                    dash_instance.try_update(|picked| *picked = picked_of(found, picked));
                }
                listed
            }
        }
    });

    let send = Callback::new({
        let api = api.clone();
        move |ask: Ask| {
            if busy.get_untracked() {
                return;
            }
            busy.set(true);
            status.set("Working… setting a machine up can take a while.".into());
            let api = api.clone();
            spawn_local(async move {
                let done: Result<String, DomainError> = match &ask {
                    Ask::Init(payload) => api.init_worker(payload).await.map(|l| lease_text(&l)),
                    Ask::Renew(payload) => api.renew_worker(payload).await.map(|l| lease_text(&l)),
                    Ask::Reset(worker) => {
                        let payload = ResetWorkerPayload {
                            worker: Some(worker.clone()),
                        };
                        api.reset_worker(&payload)
                            .await
                            .map(|_| format!("{} is free", worker.0))
                    }
                };
                match done {
                    Ok(text) => {
                        status.try_set(text);
                        // used once: not kept in the form
                        access.try_update(|a| a.password.clear());
                        renewing.try_set(None);
                    }
                    Err(e) => {
                        status.try_set(format!("Failed: {e}"));
                    }
                }
                busy.try_set(false);
                reload.try_update(|n| *n += 1);
            });
        }
    });

    let slot_row = move |slot: WorkerSlot| {
        let title = format!(
            "{} · {} · {}",
            slot.worker.0,
            engine_label(slot.engine),
            slot.status
        );
        let meta = slot_text(&slot);
        let actions = slot.vendor.clone().map(|held_by| {
            let worker = slot.worker.clone();
            let renew = {
                let worker = worker.clone();
                move |_| {
                    if held_by.0 == DASH {
                        send.run(Ask::Renew(RenewWorkerPayload {
                            worker: worker.clone(),
                            ssh: None,
                        }));
                    } else {
                        renewing.set(Some(worker.clone()));
                        tab.set(Tab::Ssh);
                    }
                }
            };
            let reset = move |_| {
                let question = format!("Free {}? Its machine is left running.", worker.0);
                if window().confirm_with_message(&question).unwrap_or(false) {
                    send.run(Ask::Reset(worker.clone()));
                }
            };
            view! {
                <div class="cmd-actions">
                    <button class="peek-btn" disabled=move || busy.get() on:click=renew>
                        "Renew"
                    </button>
                    <button class="peek-btn danger" disabled=move || busy.get() on:click=reset>
                        "Reset"
                    </button>
                </div>
            }
        });
        view! {
            <li class="cmd">
                <div class="cmd-main">
                    <span class="cmd-id">{title}</span>
                    <span class="cmd-prio">{meta}</span>
                </div>
                {actions}
            </li>
        }
    };

    let tab_button = move |of: Tab, label: &'static str| {
        view! {
            <button
                class="ghost-btn"
                aria-pressed=move || (tab.get() == of).to_string()
                on:click=move |_| tab.set(of)
            >
                {label}
            </button>
        }
    };

    let profile_picker = move || {
        view! {
            <label class="field-label">"Profile"</label>
            <select
                class="panel-input"
                on:change=move |ev| {
                    let value = event_target_value(&ev);
                    if let Some(picked) = PROFILES.into_iter().find(|p| p.name() == value) {
                        profile.set(picked);
                    }
                }
            >
                {PROFILES
                    .into_iter()
                    .map(|p| {
                        view! {
                            <option value=p.name() prop:selected=move || profile.get() == p>
                                {format!("{} · {}", p.name(), engine_label(p.engine()))}
                            </option>
                        }
                    })
                    .collect_view()}
            </select>
        }
    };

    let init_dash = move |_| match parse_instance(&dash_instance.get_untracked()) {
        Ok(instance_id) => send.run(Ask::Init(InitWorkerPayload {
            profile: profile.get_untracked(),
            vendor: SshProvider(DASH.into()),
            instance_id,
            ssh: None,
        })),
        Err(e) => status.set(e),
    };

    let submit_ssh = move |_| {
        let ask = ssh_access(&access.get_untracked()).and_then(|ssh| {
            if let Some(worker) = renewing.get_untracked() {
                return Ok(Ask::Renew(RenewWorkerPayload {
                    worker,
                    ssh: Some(ssh),
                }));
            }
            Ok(Ask::Init(InitWorkerPayload {
                profile: profile.get_untracked(),
                vendor: SshProvider::try_from(vendor.get_untracked().trim().to_string())
                    .map_err(|e| e.to_string())?,
                instance_id: parse_instance(&ssh_instance.get_untracked())?,
                ssh: Some(ssh),
            }))
        });
        match ask {
            Ok(ask) => send.run(ask),
            Err(e) => status.set(e),
        }
    };

    // one text field of the SSH form
    let field = move |label: &'static str,
                      kind: &'static str,
                      placeholder: &'static str,
                      get: fn(&Access) -> String,
                      set: fn(&mut Access, String)| {
        view! {
            <label class="field-label">{label}</label>
            <input
                class="panel-input"
                type=kind
                placeholder=placeholder
                autocomplete="off"
                // LastPass leaves it alone: these are a rented box's login, not this site's
                data-lpignore="true"
                prop:value=move || access.with(get)
                on:input=move |ev| access.update(|a| set(a, event_target_value(&ev)))
            />
        }
    };

    view! {
        // the slots on the left, what fills them on the right
        <div class="worker-columns">
            <div class="panel-col">
                <section class="panel">
                    <header class="panel-head">
                        <h2 class="panel-title">"Workers"</h2>
                        <button
                            class="peek-btn panel-refresh"
                            title="Refresh"
                            on:click=move |_| reload.update(|n| *n += 1)
                        >
                            "↻"
                        </button>
                    </header>

                    {move || {
                        let s = status.get();
                        (!s.is_empty()).then(|| view! { <p class="panel-status">{s}</p> })
                    }}

                    <Suspense fallback=|| view! { <p class="muted panel-note">"Loading…"</p> }>
                        {move || Suspend::new(async move {
                            match slots.await {
                                Ok(resp) if resp.slots.is_empty() => {
                                    view! { <p class="muted panel-note">"No slots."</p> }.into_any()
                                }
                                Ok(resp) => {
                                    let rows = resp.slots.into_iter().map(slot_row).collect_view();
                                    view! { <ul class="item-list cmd-list">{rows}</ul> }.into_any()
                                }
                                Err(e) => {
                                    view! { <p class="auth-error">{format!("Failed to load: {e}")}</p> }
                                        .into_any()
                                }
                            }
                        })}
                    </Suspense>
                </section>
            </div>

            <div class="panel-col">
                <div class="tab-bar">
                    {tab_button(Tab::Ec2, "EC2")} {tab_button(Tab::Dash, "Dash")}
                    {tab_button(Tab::Ssh, "SSH")}
                </div>

                // all three stay mounted, so a tab keeps what was typed into it
                <div style:display=move || if tab.get() == Tab::Ec2 { "" } else { "none" }>
                    <ComputePanel api set_session />
                </div>

                <section
                    class="panel"
                    style:display=move || if tab.get() == Tab::Dash { "" } else { "none" }
                >
                    <header class="panel-head">
                        <h2 class="panel-title">"Dash"</h2>
                    <button
                        class="peek-btn panel-refresh"
                        title="Refresh"
                        on:click=move |_| dash_reload.update(|n| *n += 1)
                    >
                        "↻"
                    </button>
                    </header>
                    {profile_picker()}
                    <label class="field-label">"Machine"</label>
                    <Suspense fallback=|| view! { <p class="muted panel-note">"Asking dash…"</p> }>
                        {move || Suspend::new(async move {
                            match machines.await {
                                Ok(found) if found.is_empty() => {
                                    view! { <p class="muted panel-note">"No machine is running on dash."</p> }
                                        .into_any()
                                }
                                Ok(found) => {
                                    view! {
                                        <select
                                            class="panel-input"
                                            on:change=move |ev| dash_instance.set(event_target_value(&ev))
                                        >
                                            {found
                                                .into_iter()
                                                .map(|machine| {
                                                    let text = machine_text(&machine);
                                                    let id = machine.instance_id.0;
                                                    let value = id.clone();
                                                    view! {
                                                        <option
                                                            value=value
                                                            prop:selected=move || dash_instance.with(|p| *p == id)
                                                        >
                                                            {text}
                                                        </option>
                                                    }
                                                })
                                                .collect_view()}
                                        </select>
                                    }
                                        .into_any()
                                }
                                Err(e) => {
                                    view! { <p class="auth-error">{format!("Failed to list: {e}")}</p> }.into_any()
                                }
                            }
                        })}
                    </Suspense>
                    <div class="panel-actions">
                        <button
                            class="ghost-btn"
                            disabled=move || busy.get() || dash_instance.with(String::is_empty)
                            on:click=init_dash
                        >
                            "Init"
                        </button>
                    </div>
                </section>

                <section
                    class="panel"
                    style:display=move || if tab.get() == Tab::Ssh { "" } else { "none" }
                >
                    <header class="panel-head">
                        <h2 class="panel-title">
                            {move || match renewing.get() {
                                Some(worker) => format!("SSH · renew {}", worker.0),
                                None => "SSH".to_string(),
                            }}
                        </h2>
                    </header>
                    // a renewal names its slot, which says the rest
                    <div style:display=move || if renewing.with(Option::is_none) { "" } else { "none" }>
                        {profile_picker()}
                        <label class="field-label">"Vendor"</label>
                        <select
                            class="panel-input"
                            on:change=move |ev| {
                                let picked = event_target_value(&ev);
                                // the login that goes with it; the address is the machine's, and is kept
                                access.update(|a| {
                                    let defaults = Access::for_vendor(&picked);
                                    a.username = defaults.username;
                                    a.use_key = defaults.use_key;
                                });
                                vendor.set(picked);
                            }
                        >
                            {VENDORS
                                .into_iter()
                                .map(|(name, _)| {
                                    view! {
                                        <option value=name prop:selected=move || vendor.with(|v| v == name)>
                                            {name}
                                        </option>
                                    }
                                })
                                .collect_view()}
                        </select>
                        <label class="field-label">"Instance id"</label>
                        <input
                            class="panel-input"
                            placeholder="a name for this box"
                            prop:value=move || ssh_instance.get()
                            on:input=move |ev| ssh_instance.set(event_target_value(&ev))
                        />
                    </div>
                    {field("IP", "text", "203.0.113.5", |a| a.ip.clone(), |a, v| a.ip = v)}
                    {field("Port", "number", "22", |a| a.port.clone(), |a, v| a.port = v)}
                    {field("User", "text", "root", |a| a.username.clone(), |a, v| a.username = v)}
                    <label class="field-label">
                        <input
                            type="checkbox"
                            prop:checked=move || access.with(|a| a.use_key)
                            on:change=move |ev| access.update(|a| a.use_key = event_target_checked(&ev))
                        />
                        " Use the key kept for this vendor"
                    </label>
                    <div style:display=move || if access.with(|a| a.use_key) { "none" } else { "" }>
                        {field("Pass", "password", "", |a| a.password.clone(), |a, v| a.password = v)}
                    </div>
                    {field(
                        "Host key (optional)",
                        "text",
                        "SHA256:…",
                        |a| a.host_key.clone(),
                        |a, v| a.host_key = v,
                    )}
                    <div class="panel-actions">
                        <button class="ghost-btn" disabled=move || busy.get() on:click=submit_ssh>
                            {move || if renewing.with(Option::is_some) { "Renew" } else { "Init" }}
                        </button>
                        {move || {
                            renewing
                                .with(Option::is_some)
                                .then(|| {
                                    view! {
                                        <button class="ghost-btn" on:click=move |_| renewing.set(None)>
                                            "Cancel"
                                        </button>
                                    }
                                })
                        }}
                    </div>
                </section>
            </div>
        </div>
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn typed() -> Access {
        Access {
            ip: "203.0.113.5".into(),
            password: "p".into(),
            ..Default::default()
        }
    }

    fn machine(id: &str) -> DashMachine {
        DashMachine {
            instance_id: WorkerInstanceId(id.into()),
            name: None,
            product: None,
            billing: None,
            gpu_count: None,
            vram_gb: None,
            hourly_cents: None,
        }
    }

    #[test]
    fn a_machine_is_told_with_what_dash_says() {
        assert_eq!(machine_text(&machine("i-a")), "i-a");
        let full = DashMachine {
            name: Some("pod".into()),
            product: Some("RTX 4090".into()),
            billing: Some("dynamic".into()),
            gpu_count: Some(2),
            vram_gb: Some(24),
            hourly_cents: Some(105),
            ..machine("i-a")
        };
        assert_eq!(
            machine_text(&full),
            "pod · 2× RTX 4090 · 24 GB · dynamic · $1.05/h"
        );
    }

    #[test]
    fn the_picked_machine_stays_while_it_is_listed() {
        let listed = [machine("a"), machine("b")];
        assert_eq!(picked_of(&listed, "b"), "b");
        assert_eq!(picked_of(&listed, "gone"), "a");
        assert_eq!(picked_of(&[], "b"), "");
    }

    #[test]
    fn rackloom_starts_with_its_key_as_root_on_22() {
        let mut access = Access::for_vendor("rackloom");
        access.ip = "203.0.113.5".into();
        let ssh = ssh_access(&access).unwrap();
        assert_eq!(ssh.port, 22);
        assert!(matches!(
            ssh.login,
            InitSshLogin::Key { username } if username == "root"
        ));
    }

    #[test]
    fn the_port_and_username_have_defaults() {
        let ssh = ssh_access(&typed()).unwrap();
        assert_eq!(ssh.port, 22);
        assert!(ssh.host_key.is_none());
        assert!(matches!(
            ssh.login,
            InitSshLogin::Password { username, .. } if username == "root"
        ));
    }

    #[test]
    fn a_key_login_needs_no_password_and_a_password_login_does() {
        let mut access = typed();
        access.password.clear();
        assert!(ssh_access(&access).is_err());
        access.use_key = true;
        assert!(matches!(
            ssh_access(&access).unwrap().login,
            InitSshLogin::Key { .. }
        ));
    }

    #[test]
    fn a_bad_address_or_port_is_refused() {
        let mut access = typed();
        access.port = "0".into();
        assert!(ssh_access(&access).is_err());
        access.port = String::new();
        access.ip = "box.example".into();
        assert!(ssh_access(&access).is_err());
    }
}
