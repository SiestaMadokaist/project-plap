use pkg::displayable;
use serde::{Deserialize, Serialize};

#[derive(Debug, Serialize, Deserialize)]
pub enum AuthorizedRoute {
    #[serde(rename = "/models/list")]
    ListModels,
    #[serde(rename = "/workflows/list")]
    WorkflowList,
    #[serde(rename = "/workflows/meta")]
    WorkflowMeta,
    /// a worker route: a workflow with its nodes, to run it
    #[serde(rename = "/workflows/expand")]
    WorkflowExpand,
    #[serde(rename = "/users/models")]
    UserModels,
    #[serde(rename = "/models/preview")]
    ModelPreview,
    #[serde(rename = "/agents/command/cp")]
    AgentModelCP,
    #[serde(rename = "/agents/command/list")]
    CommandList,
    #[serde(rename = "/agents/command/delete")]
    CommandDelete,
    // #[serde(rename = "/agents/command/delete")]
    // AgentCommandDelete,
    #[serde(rename = "/agents/command/push/queue")]
    CommandQueue,
    #[serde(rename = "/agents/command/push/call")]
    CommandCall,
    #[serde(rename = "/hq/compute/list")]
    ComputeList,
    #[serde(rename = "/hq/compute/spawn")]
    ComputeSpawn,
    #[serde(rename = "/hq/compute/control")]
    ComputeControl,
    #[serde(rename = "/hq/upload/presign")]
    HQUploadPresign,
    #[serde(rename = "/hq/upload/presign/attributed")]
    HQUploadPresignAttributed,
    /// a worker route: the worker's own file
    #[serde(rename = "/hq/upload/presign/worker")]
    HQUploadPresignWorker,
    /// a worker route: the next job for this worker
    #[serde(rename = "/hq/work/next")]
    HQWorkNext,
    /// a worker route: how a job ended
    #[serde(rename = "/hq/work/finish")]
    HQWorkFinish,
    /// owner only: set up a rented dash machine as a worker
    #[serde(rename = "/hq/compute/dash/init")]
    ComputeDashInit,
    /// owner only: set up a machine rented anywhere, with a login or the key kept for its provider
    #[serde(rename = "/hq/compute/ssh/init")]
    ComputeSshInit,
    /// owner only: a new token and a full lifetime for a dash machine that is set up
    #[serde(rename = "/hq/compute/dash/renew")]
    ComputeDashRenew,
    /// owner only: the same for a machine set up over ssh
    #[serde(rename = "/hq/compute/ssh/renew")]
    ComputeSshRenew,
    /// owner only: free ssh slots
    #[serde(rename = "/hq/compute/ssh/reset")]
    ComputeSshReset,
    /// the caller's Ollama recipes. Not in the router until the usecases are written
    #[serde(rename = "/hq/ollama/recipes")]
    RecipeList,
    #[serde(rename = "/hq/ollama/recipes/read")]
    RecipeRead,
    #[serde(rename = "/hq/ollama/recipes/create")]
    RecipeWrite,
    #[serde(rename = "/hq/ollama/recipes/delete")]
    RecipeDelete,
    /// owner only: a token for a `local` slot
    #[serde(rename = "/hq/workers/token")]
    HQWorkerToken,
    #[serde(rename = "/hq/upload/list")]
    HQUploadList,
    #[serde(rename = "/hq/upload/dates")]
    HQUploadDates,
    #[serde(rename = "/story/templates")]
    TemplateList,
    #[serde(rename = "/story/themes")]
    TemplateThemes,
    #[serde(rename = "/story/templates/create")]
    TemplateWrite,
    #[serde(rename = "/story/templates/delete")]
    TemplateDelete,
    #[serde(rename = "/story/templates/read")]
    TemplateRead,
    // Presets. The frontend's PresetApi writes these paths by hand, as
    // TemplateApi does.
    #[serde(rename = "/story/presets")]
    PresetList,
    #[serde(rename = "/story/presets/read")]
    PresetRead,
    #[serde(rename = "/story/presets/create")]
    PresetWrite,
    #[serde(rename = "/story/presets/delete")]
    PresetDelete,
    // The owner's AWS bill (owner only).
    #[serde(rename = "/hq/billing")]
    Billing,
    #[serde(rename = "/refiner/refine")]
    Refine,
}
displayable!(AuthorizedRoute);
