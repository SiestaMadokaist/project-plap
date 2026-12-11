use domain::{
    errors::DomainError,
    storage::{StoragePath, StoragePrefix},
};
use dto::resources::workflows::WorkflowKind;

pub mod list;

/// where the workflows of `kind` are, inside the model storage's root folder
pub fn folder(kind: WorkflowKind) -> StoragePrefix {
    let name = match kind {
        WorkflowKind::T2i => "t2i",
        WorkflowKind::I2v => "i2v",
    };
    StoragePrefix(format!("workflows/{name}/"))
}

/// Whether `path` is one `/workflows/list` would list for `kind`: a `.json` file directly in
/// its folder. Keeps a client from having any other file of the model storage read.
pub fn is_workflow_of(kind: WorkflowKind, path: &StoragePath) -> bool {
    path.0.strip_prefix(&folder(kind).0).is_some_and(|name| {
        name.len() > ".json".len()
            && name.ends_with(".json")
            && !name.contains('/')
            && !name.contains('\\')
            && !name.starts_with('.')
    })
}

/// `is_workflow_of`, as the error a request gets
pub fn assert_workflow_of(
    kind: WorkflowKind,
    path: Option<&StoragePath>,
) -> Result<StoragePath, DomainError> {
    let folder = folder(kind);
    match path {
        Some(path) if is_workflow_of(kind, path) => Ok(path.clone()),
        Some(path) => Err(DomainError::ValidationError(format!(
            "{path} is not a workflow of {folder}"
        ))),
        None => Err(DomainError::ValidationError(format!(
            "a workflow of {folder} is needed"
        ))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn path(s: &str) -> StoragePath {
        StoragePath(s.into())
    }

    #[test]
    fn a_workflow_is_a_json_file_directly_in_its_folder() {
        assert!(is_workflow_of(
            WorkflowKind::I2v,
            &path("workflows/i2v/ltx.json")
        ));
        assert!(is_workflow_of(
            WorkflowKind::T2i,
            &path("workflows/t2i/anima v2.json")
        ));
        for bad in [
            "workflows/i2v/ltx.json",
            "workflows/t2i/../i2v/ltx.json",
            "workflows/t2i/sub/x.json",
            "workflows/t2i/x",
            "workflows/t2i/x.txt",
            "workflows/t2i/.json",
            "workflows/t2i/..json",
            "workflows/t2i-anima.json",
            "comfyui/workflows/t2i/x.json",
            "workflows/t2i/",
            "",
        ] {
            assert!(!is_workflow_of(WorkflowKind::T2i, &path(bad)), "{bad:?}");
        }
    }

    #[test]
    fn a_missing_or_foreign_path_is_a_validation_error() {
        let kind = WorkflowKind::I2v;
        assert_eq!(
            assert_workflow_of(kind, Some(&path("workflows/i2v/ltx.json")))
                .unwrap()
                .0,
            "workflows/i2v/ltx.json"
        );
        for bad in [None, Some(path("workflows/t2i/a.json"))] {
            let result = assert_workflow_of(kind, bad.as_ref());
            assert!(
                matches!(result, Err(DomainError::ValidationError(_))),
                "{bad:?}"
            );
        }
    }
}
