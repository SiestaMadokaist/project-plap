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
    /// a worker route: how setting the box up went
    #[serde(rename = "/hq/work/report")]
    HQWorkReport,
    /// owner only: the workers' slots
    #[serde(rename = "/hq/workers/init")]
    WorkerInit,
    #[serde(rename = "/hq/workers/renew")]
    WorkerRenew,
    #[serde(rename = "/hq/workers/reset")]
    WorkerReset,
    #[serde(rename = "/hq/workers/list")]
    WorkerList,
    /// GET: the running dash machines, to pick one for init
    #[serde(rename = "/hq/workers/dash/instances")]
    WorkerDashInstances,
    /// saved models, of any vendor: add is POST, list GET, delete DELETE (with a JSON body).
    #[serde(rename = "/hq/models/saved/add")]
    SavedModelAdd,
    #[serde(rename = "/hq/models/saved/list")]
    SavedModelList,
    #[serde(rename = "/hq/models/saved/delete")]
    SavedModelDelete,
    /// the caller's Ollama recipes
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
