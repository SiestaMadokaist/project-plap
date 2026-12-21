//! `startup <slot> <instance id>`: makes the ticket a dash machine starts with, and prints it.
//!
//! ```text
//! startup dash1 i-0123456789 | ssh dash 'curl -fsSL <start.sh> -o start.sh && PLAP_API_BASE=<api> bash start.sh <profile>'
//! ```
//!
//! It signs `startup_message(name, instance_id, now)` with the creator wallet (`STARTUP_PRIVKEY`) and prints
//! **one line of JSON on stdout, and nothing else**: a `StartupPayload`, `{ name, instance_id, iat, signature }`,
//! which is exactly the body `POST /agents/external/startup` takes. It makes no network call and
//! holds no state: running it twice makes two tickets, and a ticket is good for `TICKET_WINDOW`
//! seconds. Everything else (a usage line, an error) goes to stderr and a non-zero exit, so a
//! failed run can't pipe half a ticket into ssh.
//!
//! The ticket is not a secret to the machine it is meant for, but it opens a slot for a minute:
//! it is sent over ssh on stdin, not in a command line (which `ps` and shell history keep).
//! Why a signed ticket and not a login: see `todos/feats/dash-startup.md`.

mod env;

use anyhow::{bail, Result};
use backend::infras::authorizer::ecdsa::{eip191, PrivKey};
use domain::worker::startup::is_plain_instance_id;
use dto::resources::startup::StartupPayload;
use pkg::{
    auth::{
        claims::{WorkerId, WorkerInstanceId},
        startup::startup_message,
    },
    types::{crypto::EthPriv, time::Timestamp},
};

const USAGE: &str = "usage: startup <slot> <instance id>   (e.g. startup dash1 i-0123456789)";

/// The ticket for `name` and `instance`, signed at `now`. Pure, so a test can check it against
/// the api's own verifier.
fn ticket(
    key: &EthPriv,
    name: WorkerId,
    instance: WorkerInstanceId,
    now: Timestamp,
) -> Result<StartupPayload> {
    let key =
        PrivKey::new(key).map_err(|_| anyhow::anyhow!("STARTUP_PRIVKEY is not a valid key"))?;
    let signature = key.sign(&eip191(&startup_message(&name, &instance, now)));
    Ok(StartupPayload {
        name,
        instance_id: instance,
        iat: now,
        signature,
    })
}

fn main() -> Result<()> {
    backend::init_env();
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [name, instance] = args.as_slice() else {
        bail!("{USAGE}");
    };
    // what the api would refuse anyway, said here, before a key is read
    if name.is_empty()
        || name.len() > 64
        || name.chars().any(|c| c.is_control() || c.is_whitespace())
    {
        bail!("not a slot name: {name:?}\n{USAGE}");
    }
    let instance = WorkerInstanceId(instance.clone());
    if !is_plain_instance_id(&instance) {
        bail!(
            "not an instance id (1-64 of letters, digits, - _ .): {:?}\n{USAGE}",
            instance.0
        );
    }

    let env = env::StartupEnv::from_env()?;
    let payload = ticket(
        &env.privkey,
        WorkerId(name.clone()),
        instance,
        Timestamp::now(),
    )?;
    // one line, nothing else on stdout
    println!("{}", serde_json::to_string(&payload)?);
    Ok(())
}

#[cfg(test)]
mod tests {
    use backend::{
        application::ports::clients::startup::StartupTicketVerifier,
        infras::authorizer::startup::EthTicketVerifier,
    };

    use super::*;

    /// Hardhat's public dev account 0: never holds funds.
    const KEY: &str = "ac0974bec39a17e36ba4a6b4d238ff944bacb478cbed5efcae784d7bf4f2ff80";
    const ADDRESS: &str = "0xf39fd6e51aad88f6f4ce6ab8827279cfffb92266";

    fn made() -> StartupPayload {
        ticket(
            &EthPriv::try_from(KEY).unwrap(),
            WorkerId("dash1".into()),
            WorkerInstanceId("i-abc".into()),
            Timestamp(1_760_000_000),
        )
        .unwrap()
    }

    #[test]
    fn the_api_recovers_the_creators_address_from_what_this_prints() {
        let t = made();
        let who = EthTicketVerifier
            .signer(&t.name, &t.instance_id, t.iat, &t.signature)
            .unwrap();
        assert_eq!(who.get().s, ADDRESS);
    }

    #[test]
    fn it_is_one_line_of_the_payload_the_endpoint_takes() {
        let line = serde_json::to_string(&made()).unwrap();
        assert!(!line.contains('\n'));
        let v: serde_json::Value = serde_json::from_str(&line).unwrap();
        assert_eq!(v["name"], "dash1");
        assert_eq!(v["instance_id"], "i-abc");
        assert_eq!(v["iat"], 1_760_000_000);
        assert!(v["signature"].as_str().unwrap().starts_with("0x"));
        // and the endpoint reads it back
        let _: StartupPayload = serde_json::from_value(v).unwrap();
        assert!(!line.contains(KEY));
    }
}
