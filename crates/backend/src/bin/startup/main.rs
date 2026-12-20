//! `startup <name>`: makes the ticket a dash machine starts with, and prints it.
//!
//! ```text
//! startup dash1 | ssh dash 'cat > /tmp/ticket.json && curl -fsSL <start.sh> | bash'
//! ```
//!
//! It signs `startup_message(name, now)` with the creator wallet (`STARTUP_PRIVKEY`) and prints
//! **one line of JSON on stdout, and nothing else**: a `StartupPayload`, `{ name, iat, signature }`,
//! which is exactly the body `POST /agents/external/startup` takes. It makes no network call and
//! holds no state: running it twice makes two tickets, and a ticket is good for `TICKET_WINDOW`
//! seconds. Everything else (a usage line, an error) goes to stderr and a non-zero exit, so a
//! failed run can't pipe half a ticket into ssh.
//!
//! The ticket is not a secret to the machine it is meant for, but it opens a slot for a minute:
//! it is sent over ssh on stdin, not in a command line (which `ps` and shell history keep).
//! Why a signed ticket and not a login: see `todos/feats/dash-startup.md`.

mod env;

fn main() -> anyhow::Result<()> {
    backend::init_env();
    let _env = env::StartupEnv::from_env();
    todo!("startup: args -> WorkerId; sign eip191(startup_message(name, now)); print the StartupPayload as one line of JSON")
}
