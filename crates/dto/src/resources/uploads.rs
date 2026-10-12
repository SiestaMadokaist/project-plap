use domain::storage::{StoragePath, StoragePrefix};
use pkg::{json_type, types::strings::Filename};
use serde::{Deserialize, Serialize};

use crate::response::DTO;

#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct PresignUploadPayload {
    /// exact size of the file to be uploaded, in bytes
    pub size: u64,
    pub filename: Filename,
    pub prefix: StoragePrefix,
}
json_type!(PresignUploadPayload);

#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct PresignUploadResponse {
    /// presigned PUT url; the request body must be exactly the declared size
    pub url: String,
    /// where the file will be stored
    pub path: StoragePath,
}
json_type!(PresignUploadResponse);
impl DTO for PresignUploadResponse {}
