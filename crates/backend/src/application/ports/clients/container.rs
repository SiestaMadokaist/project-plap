use domain::{commands::compute::GpuPreset, storyboard::workflow::WorkflowKind};

use crate::application::ports::clients::{
    attribution::AttributionSigner,
    authorizer::Authorizer,
    billing::{CostClient, RateClient},
    compute::ComputeClient,
    diffusions::DiffusionClient,
    inference_model_provider::InferenceModelProvider,
    notification::NotificationClient,
    push::PushClient,
    raws::RawsClient,
    refiner::RefinerClient,
    storage::StorageClient,
    token::TokenValidator,
    translator::TranslatorClient,
    uploads::UploadClient,
};

pub trait HasTranslator {
    type Translator: TranslatorClient;
    fn translator(&self) -> &Self::Translator;
}

pub trait HasRefiner {
    type Refiner: RefinerClient;
    fn refiner(&self) -> &Self::Refiner;
}

pub trait HasModelStorage {
    type ModelStorage: StorageClient;
    fn model_storage(&self) -> &Self::ModelStorage;
}

pub trait HasOutputStorage {
    type OutputStorage: StorageClient;
    fn output_storage(&self) -> &Self::OutputStorage;
}

pub trait HasAttributionSigner {
    type Signer: AttributionSigner;
    fn attribution_signer(&self) -> &Self::Signer;
}

pub trait HasUploadClient {
    type Upload: UploadClient;
    fn upload_client(&self) -> &Self::Upload;
}

pub trait HasCostClient {
    type Cost: CostClient;
    fn cost_client(&self) -> &Self::Cost;
}

pub trait HasRateClient {
    type Rate: RateClient;
    fn rate_client(&self) -> &Self::Rate;
}

pub trait HasCompute {
    type Compute: ComputeClient;
    /**
     * @todo:
     * this might need to be a Box to handle both dash and ec2 compute client.
     */
    fn compute(&self) -> &Self::Compute;
}

/// what a spawn launches from
pub trait HasGpuPreset {
    fn gpu_preset(&self) -> &GpuPreset;
}

pub trait HasPush {
    type Push: PushClient;
    fn push(&self) -> &Self::Push;
}

/// what spawning a machine mints its token with
pub trait HasWorkerTokenIssuer {
    type Issuer: crate::application::ports::clients::worker_token::WorkerTokenIssuer;
    fn worker_token_issuer(&self) -> &Self::Issuer;
}

/// what a worker's route checks its token with
pub trait HasWorkerTokenValidator {
    type WorkerValidator: crate::application::ports::clients::worker_token::WorkerTokenValidator;
    fn worker_token_validator(&self) -> &Self::WorkerValidator;
}

pub trait HasTokenValidator {
    type Validator: TokenValidator;
    fn token_validator(&self) -> &Self::Validator;
}

pub trait HasRaws {
    type Raws: RawsClient;
    fn raws(&self) -> Self::Raws;
}

pub trait HasNotification {
    type Notification: NotificationClient;
    fn notification(&self) -> Self::Notification;
}
// Doesn't fit impl_has!: no associated type, returns a trait object instead, as which server
// runs a workflow is chosen at run time.
pub trait HasDiffusion {
    /// the server that runs the workflows of `kind`: each kind may have a server of its own
    fn diffusion(&self, kind: WorkflowKind) -> Box<dyn DiffusionClient>;
}

pub trait HasCivitai {
    fn civitai(&self) -> Box<dyn InferenceModelProvider>;
}

pub trait HasAuthValidator {
    type Auth: Authorizer;
    // for now we can use &Self::Auth bcs we dont need ctx to be passed
    // for authorization client
    fn authorizer(&self) -> &Self::Auth;
}

pub trait HasDash {
    type Dash: crate::application::ports::clients::dash::DashClient;
    fn dash(&self) -> &Self::Dash;
}

pub trait HasRemoteShell {
    type Shell: crate::application::ports::clients::remote_shell::RemoteShell;
    fn remote_shell(&self) -> &Self::Shell;
}

pub trait HasSshKeys {
    type Keys: crate::application::ports::clients::ssh_keys::SshKeys;
    fn ssh_keys(&self) -> &Self::Keys;
}

/// where a dash machine gets `start.sh` from, and the api it calls
pub trait HasDashBootstrap {
    fn dash_bootstrap(&self) -> &domain::worker::startup::DashBootstrap;
}

pub trait HasModelCatalog {
    type Catalog: crate::application::ports::clients::model_catalog::ModelCatalog;
    fn model_catalog(&self) -> &Self::Catalog;
}

pub trait HasModelResolver {
    type Resolver: crate::application::ports::clients::model_resolver::ModelResolver;
    fn model_resolver(&self) -> &Self::Resolver;
}

pub trait HasWorkClient {
    type Work: crate::application::ports::clients::work::WorkClient;
    fn work_client(&self) -> &Self::Work;
}

pub trait HasDownloader {
    type Downloader: crate::application::ports::clients::downloader::Downloader;
    fn downloader(&self) -> &Self::Downloader;
}

pub trait HasWorkflowSource {
    type Source: crate::application::ports::clients::workflows::WorkflowSource;
    fn workflow_source(&self) -> &Self::Source;
}

/// whoever has model storage reads workflows out of it
impl<T: HasModelStorage> HasWorkflowSource for T {
    type Source = T::ModelStorage;
    fn workflow_source(&self) -> &Self::Source {
        self.model_storage()
    }
}
