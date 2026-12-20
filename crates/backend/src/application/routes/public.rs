use pkg::displayable;
use serde::{Deserialize, Serialize};

#[derive(Debug, Serialize, Deserialize)]
pub enum PublicRoute {
    #[serde(rename = "/users/challenge")]
    GetChallenge,
    #[serde(rename = "/users/login")]
    SubmitAnswer,
    /// A dash machine asks for its token. No session: the credential is a creator's signature in
    /// the body (`StartupPayload`). Not routed yet, see `todos/feats/dash-startup.md`.
    #[serde(rename = "/agents/external/startup")]
    Startup,
    #[serde(rename = "/health-check")]
    Health,
}
displayable!(PublicRoute);
