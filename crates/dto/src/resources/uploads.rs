use std::collections::BTreeMap;

use domain::storage::{StoragePath, StoragePrefix};
use pkg::{auth::claims::Username, json_type, types::strings::Filename};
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
    /// headers the PUT must carry besides the body, or storage refuses it
    /// (e.g. `x-amz-acl: public-read`)
    #[serde(default)]
    pub headers: BTreeMap<String, String>,
    /// where the file will be stored
    pub path: StoragePath,
    /// where it can be fetched from once uploaded (the files are public-read)
    #[serde(default)]
    pub public_url: String,
}
json_type!(PresignUploadResponse);
impl DTO for PresignUploadResponse {}

#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct UploadListPayload {
    /// whose uploads
    pub username: Username,
    /// the day they were uploaded on, `YYYY-MM-DD` (UTC, like the upload path)
    pub date: chrono::NaiveDate,
}
json_type!(UploadListPayload);

#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct UploadedFile {
    pub path: StoragePath,
    /// where the file can be fetched from
    pub url: String,
}

#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct UploadListResponse {
    /// every file of that user and day, whatever folder it is in, oldest first
    pub files: Vec<UploadedFile>,
}
json_type!(UploadListResponse);
impl DTO for UploadListResponse {}
