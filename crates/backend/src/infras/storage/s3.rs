// #[cfg(feature = "datatransfer")]
use std::path::PathBuf;
// #[cfg(feature = "datatransfer")]
use std::{path::Path, process::Stdio};

use aws_config::SdkConfig;
use aws_sdk_s3::{
    primitives::ByteStream,
    types::ObjectCannedAcl::{self},
    Client,
};
use domain::storage::{DirTree, ItemVersion};
// #[cfg(feature = "datatransfer")]
use tokio::process::Command;
// #[cfg(feature = "datatransfer")]
use tokio::sync::OnceCell;

use crate::application::ports::clients::storage::{PresignedPut, StorageClient};
use domain::{
    commands::compute::ComputeRegion,
    errors::DomainError,
    storage::{StorageBucket, StoragePath, StoragePrefix},
};

#[derive(Debug, Clone)]
pub struct S3Storage {
    client: Client,
    region: ComputeRegion,
    bucket: String,
    // #[cfg(feature = "datatransfer")]
    bucket_region: OnceCell<String>,
    // set none if bucket doesnt allow acl
    acl: Option<ObjectCannedAcl>,
    /*
     * @description
     * every remote path is taken relative to this; `key` prepends it and `ls`
     * (via `unkey`) strips it back off, so callers never see it.
     *
     * valid rootdir = ""
     * this will generate:
     * "" + <remote_path> => "s3://<bucket>/remote_path/to/target/file";
     * remote_path must not start with "/", so the "/", if needed should be added on the rootdir
     *
     * another valid rootdir = "root/"
     * this will generate:
     * "root/" + <remote_path> => "s3://<bucket>/root/remote_path/to/target/file"
     *
     * rootdir = "/"
     * this make ugly remote_path
     * "/" + <remote_path> => "s3://<bucket>//remote_path/to/target/file" <- double "//" after <bucket>
     */
    rootdir: StoragePrefix,
    // read only through the `datatransfer` cp helpers (`abs_path` / `assert_within_limit`)
    #[cfg_attr(not(feature = "datatransfer"), allow(dead_code))]
    local_workdir: StoragePrefix,
    #[cfg_attr(not(feature = "datatransfer"), allow(dead_code))]
    max_size: i64, // in bytes (e.g: 50 GB) => (50 * 1024 * 1024 * 1024);
}

impl S3Storage {
    pub fn new(
        config: SdkConfig,
        region: ComputeRegion,
        bucket: String,
        rootdir: StoragePrefix,
        local_workdir: StoragePrefix,
        max_size: i64,
        acl: Option<ObjectCannedAcl>,
    ) -> Self {
        let mut builder = config.to_builder();
        let sregion: String = region.into();
        builder.set_region(aws_config::Region::new(sregion));
        let reconfigured = builder.build();
        let client = aws_sdk_s3::Client::new(&reconfigured);
        Self {
            client,
            region,
            bucket,
            // #[cfg(feature = "datatransfer")]
            bucket_region: OnceCell::new(),
            rootdir,
            local_workdir,
            max_size,
            acl,
        }
    }

    // #[cfg(feature = "datatransfer")]
    async fn bucket_region(&self) -> Result<ComputeRegion, DomainError> {
        if let Some(region) = self.bucket_region.get() {
            return ComputeRegion::try_from(region.as_str())
                .map_err(|e| DomainError::Prerequisite(e.to_string()));
        }

        let out = self
            .client
            .get_bucket_location()
            .bucket(&self.bucket)
            .send()
            .await
            .map_err(|e| DomainError::Disconnected(e.to_string()))?;

        // an empty/absent constraint means the bucket lives in us-east-1
        let region = out
            .location_constraint()
            .map(|c| c.as_str())
            .filter(|s| !s.is_empty())
            .unwrap_or("us-east-1")
            .to_string();

        let computed = ComputeRegion::try_from(region.as_str())
            .map_err(|e| DomainError::Prerequisite(e.to_string()))?;

        // best-effort cache; if another call already won the race, its value is
        // equally valid so there's nothing to reconcile.
        let _ = self.bucket_region.set(region);

        Ok(computed)
    }

    // #[cfg(feature = "datatransfer")]
    async fn is_same_region(&self) -> Result<bool, DomainError> {
        let bucket_region = self.bucket_region().await?;
        Ok(bucket_region == self.region)
    }

    fn key(&self, path: &StoragePath) -> String {
        format!("{}{}", self.rootdir, path.0)
    }

    /// Inverse of [`Self::key`]: strip the `rootdir` that an S3 listing echoes
    /// back, so callers see keys in the same rootdir-relative space they pass
    /// to every other method.
    fn unkey(&self, key: &str) -> String {
        key.strip_prefix(self.rootdir.0.as_str())
            .unwrap_or(key)
            .to_string()
    }

    // #[cfg(feature = "datatransfer")]
    fn assert_within_limit(&self, size: i64) -> Result<(), DomainError> {
        if size > self.max_size {
            return Err(DomainError::TransferTooLarge {
                size: size as u64,
                limit: self.max_size as u64,
            });
        }
        Ok(())
    }

    // sums the size of every object under `key` and reports whether it's a
    // single exact-match object (plain `cp`) or a prefix (`cp --recursive`).
    // #[cfg(feature = "datatransfer")]
    async fn remote_extent(&self, key: &str) -> Result<(i64, bool), DomainError> {
        let mut total: i64 = 0;
        let mut count: u32 = 0;
        let mut exact_match = false;
        let mut token: Option<String> = None;

        loop {
            let mut req = self
                .client
                .list_objects_v2()
                .bucket(&self.bucket)
                .prefix(key);
            if let Some(t) = &token {
                req = req.continuation_token(t);
            }
            let out = req
                .send()
                .await
                .map_err(|e| DomainError::Disconnected(e.to_string()))?;

            for obj in out.contents() {
                count += 1;
                total += obj.size().unwrap_or(0);
                if obj.key() == Some(key) {
                    exact_match = true;
                }
            }

            token = match out.is_truncated() {
                Some(true) => out.next_continuation_token().map(str::to_string),
                _ => None,
            };
            if token.is_none() {
                break;
            }
        }

        if count == 0 {
            return Err(DomainError::Prerequisite(format!(
                "no objects found under s3://{}/{key}",
                self.bucket
            )));
        }

        Ok((total, !(count == 1 && exact_match)))
    }

    // #[cfg(feature = "datatransfer")]
    fn local_size(path: &Path) -> std::io::Result<i64> {
        let meta = std::fs::metadata(path)?;
        if meta.is_dir() {
            let mut total: i64 = 0;
            for entry in std::fs::read_dir(path)? {
                total += Self::local_size(&entry?.path())?;
            }
            Ok(total)
        } else {
            Ok(meta.len() as i64)
        }
    }

    /**
     * using spawn aws s3 cp because it is much more faster than buffer streaming.
     * because aws s3 cp is performing the task in multiple connection.
     */
    // #[cfg(feature = "datatransfer")]
    async fn spawn_cp(&self, args: &Vec<String>) -> Result<(), DomainError> {
        let mut cmd = Command::new("aws");
        cmd.args(args);
        tracing::info!("spawning aws command: aws {}", args.join(" "));
        let output = cmd
            .stdin(Stdio::null())
            .output()
            .await
            .map_err(|e| DomainError::Disconnected(e.to_string()))?;
        if !output.status.success() {
            let stderr = String::from_utf8_lossy(&output.stderr);
            return Err(DomainError::Disconnected(format!(
                "aws s3 cp failed: {stderr}"
            )));
        }
        tracing::info!("aws command finished\n({})", args.join(" "));
        Ok(())
    }
}

impl S3Storage {
    // #[cfg(feature = "datatransfer")]
    fn download_args(
        &self,
        remote: &StoragePath,
        local: &Path,
        recursive: bool,
    ) -> Result<Vec<String>, DomainError> {
        let key = self.key(remote);
        let src = format!("s3://{}/{key}", self.bucket);
        tracing::debug!("copying from {}", src);
        let dst = local
            .to_str()
            .ok_or_else(|| DomainError::Serialize("local path is not valid UTF-8".into()))?;
        tracing::debug!("copying from {}", dst);
        let mut args = vec!["s3".into(), "cp".into(), src, dst.into()];
        if recursive {
            args.push("--recursive".into());
        }
        Ok(args)
    }

    // #[cfg(feature = "datatransfer")]
    fn upload_args(
        &self,
        remote: &StoragePath,
        local: &Path,
        recursive: bool,
    ) -> Result<Vec<String>, DomainError> {
        let key = self.key(remote);
        let src = local
            .to_str()
            .ok_or_else(|| DomainError::Serialize("local path is not valid UTF-8".into()))?;
        let dst = format!("s3://{}/{key}", self.bucket);
        let mut args: Vec<String> = vec!["s3".into(), "cp".into(), src.into(), dst];
        if recursive {
            args.push("--recursive".into());
        }
        Ok(args)
    }

    fn is_legacy(&self) -> bool {
        self.bucket.contains(".")
    }
}

impl StorageClient for S3Storage {
    fn provider_name() -> String {
        "s3".into()
    }

    // #[cfg(feature = "datatransfer")]
    fn abs_path(&self, path: &Path) -> PathBuf {
        let path_str = path.to_str().unwrap_or_default();
        let dst = format!("{}{}", self.local_workdir, path_str);
        tracing::debug!("localhost path: {}", dst);
        PathBuf::from(dst)
    }

    fn bucket(&self) -> StorageBucket {
        StorageBucket(self.bucket.clone())
    }

    // #[cfg(feature = "datatransfer")]
    async fn download(&self, remote: &StoragePath, local: &Path) -> Result<u64, DomainError> {
        tracing::debug!("starting download");
        let same_region = self.is_same_region().await?;
        if !same_region {
            let err = DomainError::BillOptimization(
                "download capability is only allowed for same region".into(),
            );
            return Err(err);
        }
        let key = self.key(remote);
        let (size, recursive) = self.remote_extent(&key).await?;
        self.assert_within_limit(size)?;
        let args = self.download_args(remote, local, recursive)?;
        self.spawn_cp(&args).await?;
        Ok(size.max(0) as u64)
    }

    // #[cfg(feature = "datatransfer")]
    async fn upload(&self, local: &Path, remote: &StoragePath) -> Result<(), DomainError> {
        let same_region = self.is_same_region().await?;
        if !same_region {
            let err = DomainError::BillOptimization(
                "upload capability is only allowed for same region".into(),
            );
            return Err(err);
        }
        let size = Self::local_size(local).map_err(|e| DomainError::Disconnected(e.to_string()))?;
        self.assert_within_limit(size)?;
        let recursive = local.is_dir();
        let args = self.upload_args(remote, local, recursive)?;
        self.spawn_cp(&args).await
    }

    async fn read(&self, path: &StoragePath) -> Result<String, DomainError> {
        let out = self
            .client
            .get_object()
            .bucket(&self.bucket)
            .key(self.key(path))
            .send()
            .await
            .map_err(|e| {
                if e.as_service_error().is_some_and(|se| se.is_no_such_key()) {
                    return DomainError::NotFound;
                }
                DomainError::Disconnected(format!(
                    "reading {}: {}",
                    self.key(path),
                    aws_sdk_s3::error::DisplayErrorContext(e)
                ))
            })?;
        let bytes = out
            .body
            .collect()
            .await
            .map_err(|e| DomainError::Disconnected(e.to_string()))?
            .into_bytes();
        String::from_utf8(bytes.to_vec()).map_err(|e| DomainError::Serialize(e.to_string()))
    }

    async fn presigned_get(
        &self,
        path: &StoragePath,
        ttl: std::time::Duration,
    ) -> Result<String, DomainError> {
        let config = aws_sdk_s3::presigning::PresigningConfig::expires_in(ttl)
            .map_err(|e| DomainError::Serialize(e.to_string()))?;
        let req = self
            .client
            .get_object()
            .bucket(&self.bucket)
            .key(self.key(path))
            .presigned(config)
            .await
            .map_err(|e| DomainError::Disconnected(e.to_string()))?;
        Ok(req.uri().to_string())
    }

    async fn presigned_put(
        &self,
        path: &StoragePath,
        size: u64,
        ttl: std::time::Duration,
    ) -> Result<PresignedPut, DomainError> {
        let config = aws_sdk_s3::presigning::PresigningConfig::expires_in(ttl)
            .map_err(|e| DomainError::Serialize(e.to_string()))?;
        let length = i64::try_from(size).map_err(|e| DomainError::Serialize(e.to_string()))?;
        let mut builder = self
            .client
            .put_object()
            .bucket(&self.bucket)
            .key(self.key(path))
            // signed into the url, so S3 refuses any other body size
            .content_length(length);
        if let Some(acl) = &self.acl {
            // signed as a header: the uploader must send it, and can't pick another
            builder = builder.acl(acl.clone());
        }
        // signed like the acl; without it S3 calls the file `binary/octet-stream`
        if let Some(content_type) = content_type_of(path) {
            builder = builder.content_type(content_type);
        }
        let req = builder
            .presigned(config)
            .await
            .map_err(|e| DomainError::Disconnected(e.to_string()))?;
        // the client sets these two itself, from the url and the body
        let headers = req
            .headers()
            .filter(|(name, _)| !matches!(*name, "host" | "content-length"))
            .map(|(name, value)| (name.to_string(), value.to_string()))
            .collect();
        Ok(PresignedPut {
            url: req.uri().to_string(),
            headers,
        })
    }

    fn public_url(&self, path: &StoragePath) -> String {
        // if the bucket has '.', we cannot use <bucket>.<region> public url because the . is subdomain.
        if self.is_legacy() {
            // e.g: https://s3.ap-southeast-3.amazonaws.com/<bucket>/<rootdir>/<?path>
            format!(
                "https://s3.{}.amazonaws.com/{}/{}",
                self.region,
                self.bucket,
                self.key(path),
            )
        } else {
            // https://<bucket>.s3.ap-southeast-3.amazonaws.com/<rootdir>/<?path>
            format!(
                "https://{}.s3.{}.amazonaws.com/{}",
                self.bucket,
                self.region,
                self.key(path),
            )
        }
    }

    async fn ls(&self, prefix: &StoragePrefix, recursive: bool) -> Result<DirTree, DomainError> {
        let fullprefix = self.rootdir.at(prefix);
        let mut builder = self
            .client
            .list_objects()
            .bucket(&self.bucket)
            .prefix(fullprefix);
        if !recursive {
            builder = builder.delimiter("/");
        }
        let result = builder.send().await;
        let vs = match result {
            Err(x) => Err(DomainError::HttpConnectionFailed(x.to_string())),
            Ok(items) => {
                let vecs = {
                    let paths: Vec<StoragePath> = items
                        .contents()
                        .iter()
                        .map(|x| x.key.as_ref())
                        .filter(|x| x.is_some())
                        .map(|x| StoragePath(self.unkey(x.unwrap())))
                        .collect();
                    let prefixes: Vec<StoragePrefix> = items
                        .common_prefixes()
                        .iter()
                        .map(|x| x.prefix.as_ref())
                        .filter(|x| x.is_some())
                        .map(|x| StoragePrefix(self.unkey(x.unwrap())))
                        .collect();
                    DirTree { paths, prefixes }
                };
                Ok(vecs)
            }
        }?;
        Ok(vs)
    }

    async fn versions(&self, _path: &StoragePath) -> Result<ItemVersion, DomainError> {
        Err(DomainError::NotImplemented)
    }

    async fn delete(&self, path: &StoragePath) -> Result<(), DomainError> {
        self.client
            .delete_object()
            .bucket(&self.bucket)
            .key(self.key(path))
            .send()
            .await
            .map_err(|e| DomainError::Disconnected(e.to_string()))?;
        tracing::debug!("file deleted at {path}");
        Ok(())
    }

    async fn write(&self, path: &StoragePath, data: &[u8]) -> Result<(), DomainError> {
        let bytes = ByteStream::from(data.to_vec());
        let mut builder = self
            .client
            .put_object()
            .bucket(&self.bucket)
            .key(self.key(path))
            .body(bytes);
        if let Some(acl) = &self.acl {
            builder = builder.acl(acl.clone());
        }
        builder
            .send()
            .await
            .map_err(|e| DomainError::Disconnected(e.to_string()))?;
        tracing::debug!("file written into {path}");
        Ok(())
    }
}

#[cfg(feature = "future")]
impl From<ObjectVersion> for ItemVersion {
    fn from(value: ObjectVersion) -> Self {
        ItemVersion {
            key: value.key,
            version_id: value.version_id,
            last_modified: value
                .last_modified
                .and_then(|x| DateTime::from_timestamp(x.secs(), 0)),
            size: value.size,
            e_tag: value.e_tag,
        }
    }
}

/// what a browser should take the file at `path` for, going by its extension; `None` for
/// anything else than the formats we show
fn content_type_of(path: &StoragePath) -> Option<&'static str> {
    let (_, extension) = path.0.rsplit_once('.')?;
    match extension.to_ascii_lowercase().as_str() {
        "webp" => Some("image/webp"),
        "png" => Some("image/png"),
        "jpg" | "jpeg" => Some("image/jpeg"),
        "mp4" => Some("video/mp4"),
        "webm" => Some("video/webm"),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    #[cfg(feature = "future")]
    fn test_download_args() -> Result<(), DomainError> {
        use std::str::FromStr;

        let config = SdkConfig::builder()
            .behavior_version(aws_config::BehaviorVersion::latest())
            .build();
        let storage = S3Storage::new(
            config,
            ComputeRegion::AWSUsEast1,
            "test-bucket".into(),
            "models/".into(),
            "models/".into(),
            100,
            Some(PublicRead),
        );
        let remote = StoragePath("checkpoints/1322/x.safetensors".into());
        let local = PathBuf::from_str("models/checkpoints/x.safetensors")
            .map_err(|x| DomainError::UnknownError(x.to_string()))?;
        let recursive = true;
        let args = storage.download_args(&remote, &local, recursive)?;
        let expected =
            "s3 cp s3://test-bucket/models/checkpoints/1322/x.safetensors models/checkpoints/x.safetensors --recursive";
        let actual = args.join(" ");
        assert_eq!(&actual, expected);
        Ok(())
    }

    #[cfg(feature = "future")]
    #[test]
    fn test_upload_args() -> Result<(), DomainError> {
        let config = SdkConfig::builder()
            .behavior_version(aws_config::BehaviorVersion::latest())
            .build();
        let storage = S3Storage::new(
            config,
            ComputeRegion::AWSUsEast1,
            "test-bucket".into(),
            "models/".into(),
            "models/".into(),
            100,
            Some(PublicRead),
        );
        let remote = StoragePath("checkpoints/1322/x.safetensors".into());
        let local = PathBuf::from_str("models/checkpoints/x.safetensors")
            .map_err(|x| DomainError::UnknownError(x.to_string()))?;
        let recursive = true;
        let args = storage.upload_args(&remote, &local, recursive)?;
        let expected =
            "s3 cp models/checkpoints/x.safetensors s3://test-bucket/models/checkpoints/1322/x.safetensors --recursive";
        let actual = args.join(" ");
        assert_eq!(&actual, expected);
        Ok(())
    }

    #[tokio::test]
    async fn presigned_put_signs_the_acl() -> Result<(), DomainError> {
        let config = SdkConfig::builder()
            .behavior_version(aws_config::BehaviorVersion::latest())
            .credentials_provider(aws_sdk_s3::config::SharedCredentialsProvider::new(
                aws_sdk_s3::config::Credentials::new("key", "secret", None, None, "test"),
            ))
            .build();
        let storage = S3Storage::new(
            config,
            ComputeRegion::AWSUsEast1,
            "test-bucket".into(),
            "models/".into(),
            "models/".into(),
            100,
            Some(ObjectCannedAcl::PublicRead),
        );
        let put = storage
            .presigned_put(
                &StoragePath("uploads/x".into()),
                42,
                std::time::Duration::from_secs(60),
            )
            .await?;
        println!("{put:?}");
        assert!(put.url.contains("x-amz-acl"));
        assert_eq!(
            put.headers,
            vec![("x-amz-acl".to_string(), "public-read".to_string())]
        );
        Ok(())
    }

    #[tokio::test]
    async fn presigned_put_signs_the_content_type_of_the_format() -> Result<(), DomainError> {
        let config = SdkConfig::builder()
            .behavior_version(aws_config::BehaviorVersion::latest())
            .credentials_provider(aws_sdk_s3::config::SharedCredentialsProvider::new(
                aws_sdk_s3::config::Credentials::new("key", "secret", None, None, "test"),
            ))
            .build();
        let storage = S3Storage::new(
            config,
            ComputeRegion::AWSUsEast1,
            "test-bucket".into(),
            "models/".into(),
            "models/".into(),
            100,
            None,
        );
        let ttl = std::time::Duration::from_secs(60);
        for (name, expected) in [
            ("a.webp", Some("image/webp")),
            ("a.png", Some("image/png")),
            ("a.jpg", Some("image/jpeg")),
            ("a.MP4", Some("video/mp4")),
            ("a.webm", Some("video/webm")),
            ("a.txt", None),
            ("a", None),
        ] {
            let path = StoragePath(format!("uploads/{name}"));
            let put = storage.presigned_put(&path, 42, ttl).await?;
            let sent = put.headers.iter().find(|(key, _)| key == "content-type");
            assert_eq!(sent.map(|(_, value)| value.as_str()), expected, "{name}");
            assert_eq!(
                put.url.contains("content-type"),
                expected.is_some(),
                "{name}"
            );
        }
        Ok(())
    }

    #[tokio::test]
    async fn presigned_put_signs_the_content_length() -> Result<(), DomainError> {
        let config = SdkConfig::builder()
            .behavior_version(aws_config::BehaviorVersion::latest())
            .credentials_provider(aws_sdk_s3::config::SharedCredentialsProvider::new(
                aws_sdk_s3::config::Credentials::new("key", "secret", None, None, "test"),
            ))
            .build();
        let storage = S3Storage::new(
            config,
            ComputeRegion::AWSUsEast1,
            "test-bucket".into(),
            "models/".into(),
            "models/".into(),
            100,
            None,
        );
        let url = storage
            .presigned_put(
                &StoragePath("uploads/x".into()),
                42,
                std::time::Duration::from_secs(60),
            )
            .await?;
        println!("{url:?}");
        let url = url.url;
        assert!(url.contains("X-Amz-SignedHeaders=content-length%3Bhost"));
        // a checksum computed over the (empty) presign-time body would break every upload
        assert!(!url.to_lowercase().contains("checksum"));
        Ok(())
    }

    #[test]
    fn unkey_strips_rootdir() {
        use aws_config::{BehaviorVersion, SdkConfig};
        use domain::commands::compute::ComputeRegion;

        let mk = |rootdir: &str| {
            let config = SdkConfig::builder()
                .behavior_version(BehaviorVersion::latest())
                .build();
            super::S3Storage::new(
                config,
                ComputeRegion::AWSUsEast1,
                "test-bucket".into(),
                rootdir.into(),
                "models/".into(),
                100,
                None,
            )
        };

        let s = mk("comfyui/");
        // object keys an S3 listing echoes back carry the rootdir; `ls` hands
        // callers the same rootdir-relative space they pass to `key`.
        assert_eq!(
            s.unkey("comfyui/diffusion_models/3188/foo.safetensors"),
            "diffusion_models/3188/foo.safetensors",
        );
        // common-prefix ("directory") entries get the same treatment
        assert_eq!(s.unkey("comfyui/loras/"), "loras/");
        // a key that doesn't start with the rootdir is left as-is
        assert_eq!(s.unkey("diffusion_models/x"), "diffusion_models/x");
        // an empty rootdir is the identity
        assert_eq!(mk("").unkey("comfyui/x"), "comfyui/x");
    }
}
