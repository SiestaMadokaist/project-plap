//! `mint-worker-token <slot>`: prints a day-long token for the `local` slot of this PC, for
//! `worker-trusted`'s `WORKER_TOKEN`.
//!
//! ```text
//! WORKER_TOKEN="$(mint-worker-token pc)" worker-trusted
//! ```
//!
//! **The token is the only thing on stdout.** A usage line or an error goes to stderr with a
//! non-zero exit, so a failed mint can't hand a message to the worker as its token.
//! See `usecases::agent::mint_local_token`.

mod env;

fn main() -> anyhow::Result<()> {
    backend::init_env();
    let _env = env::MintEnv::from_env();
    todo!("mint token: slot from args; DDBWorkerRepository + WorkerJwt; MintLocalToken::exec; print the token")
}
