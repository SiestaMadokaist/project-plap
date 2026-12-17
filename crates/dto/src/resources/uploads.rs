use std::collections::BTreeMap;

use domain::{
    storage::{StoragePath, StoragePrefix},
    storyboard::inference::Medium,
};
use pkg::{
    auth::claims::Username,
    json_type,
    types::{strings::Filename, time::Timestamp},
};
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
    /// the day the uploads were made on, `YYYY-MM-DD` (UTC, like the upload path). They are
    /// the logged-in user's: whose uploads are listed is not up to the request.
    pub date: chrono::NaiveDate,
    /// which of that day's outputs: they are stored apart
    pub medium: Medium,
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
    /// every output of that kind, of that user and day, oldest first
    pub files: Vec<UploadedFile>,
}
json_type!(UploadListResponse);
impl DTO for UploadListResponse {}

/// The days the logged-in user has uploads on.
#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct UploadDatesResponse {
    /// newest first; each is the `date` of an `UploadListPayload`
    pub dates: Vec<chrono::NaiveDate>,
}
json_type!(UploadDatesResponse);
impl DTO for UploadDatesResponse {}

/// `PresignUploadPayload`, for a file made for someone else: the worker that finds the file
/// stores it in the folder of whoever asked for it. The proof of that is in the file's name
/// (see `pkg::auth::attribution`), and the api checks it.
#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct PresignAttributedPayload {
    pub username: Username,
    /// when the api made the proof, unix seconds
    pub issued_at: Timestamp,
    /// the mac of the proof, lowercase hex
    pub signature: String,
    pub size: u64,
    pub filename: Filename,
    pub prefix: StoragePrefix,
}
json_type!(PresignAttributedPayload);
