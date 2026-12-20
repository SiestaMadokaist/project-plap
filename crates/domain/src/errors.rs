use serde::{Deserialize, Serialize};

pub struct ErrCtx {}

#[derive(Debug, thiserror::Error, Serialize, Deserialize, Clone)]

pub enum DomainError {
    #[error("failed")]
    Unhandled,

    #[error("unknown error: {0}")]
    UnknownError(String),

    #[error("validation error: {0}")]
    ValidationError(String),

    #[error("prerequisite not satisfied")]
    Prerequisite(String),

    #[error("action: {0} is not allowed")]
    NotAllowed(String),

    #[error("not implemented")]
    NotImplemented,

    #[error("not found")]
    NotFound,

    #[error("disconnected error: {0}")]
    Disconnected(String),

    #[error("serialization error: {0}")]
    Serialize(String),

    #[error("rate limited by upstream API")]
    RateLimited,

    #[error("upstream API error: {0}")]
    ApiError(String),

    #[error("upstream returned an empty response")]
    EmptyResponse,

    #[error("upstream response had no content")]
    MissingContent,

    #[error("payload incomplete")]
    MissingPayload,

    #[error("http connection failed: {0}")]
    HttpConnectionFailed(String),

    #[error("http error: {0}")]
    HttpError(String),

    #[error("invalid selector: {0}")]
    InvalidSelector(String),

    #[error("Invalid region: {0}")]
    InvalidRegion(String),

    #[error("Bill Optimization: {0}")]
    BillOptimization(String),

    /// The market has no machine of that kind to give right now (EC2's `InsufficientInstanceCapacity`
    /// and the spot ones). Not a bug and not an outage: it is what lets a spawn that prefers spot
    /// fall back to on-demand, so the control plane must report it as this and nothing else.
    #[error("no capacity for it right now")]
    NoCapacity,

    /// ollama shares the GPU with ComfyUI, so nothing may use it while the queue runs
    #[error("the gpu is in use by the inference queue")]
    GPUInUse,

    #[error("transfer size {size} bytes exceeds the {limit} byte limit")]
    TransferTooLarge { size: u64, limit: u64 },
}

impl From<serde_json::Error> for DomainError {
    fn from(value: serde_json::Error) -> Self {
        DomainError::Serialize(value.to_string())
    }
}
