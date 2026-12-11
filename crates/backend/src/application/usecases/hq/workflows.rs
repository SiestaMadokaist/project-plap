use std::collections::BTreeMap;

use domain::{
    errors::DomainError,
    storage::{StoragePath, StoragePrefix},
    user::User,
};
use dto::resources::workflows::WorkflowKind;
use pkg::comfy::workflow::template::{WorkflowFile, WorkflowMeta};

pub mod list;
pub mod meta;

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

/// A workflow as stored: `{ "meta", "nodes" }`. A bare export is refused.
pub fn parse_workflow(path: &StoragePath, json: &str) -> Result<WorkflowFile, DomainError> {
    serde_json::from_str(json).map_err(|e| {
        DomainError::ValidationError(format!("{path} is not a workflow with its meta: {e}"))
    })
}

/// Every model slot of the workflow has a pick, and the user may run each pick in its slot.
pub fn assert_models(
    user: &User,
    meta: &WorkflowMeta,
    picked: &BTreeMap<String, String>,
) -> Result<(), DomainError> {
    if let Some(unknown) = picked
        .keys()
        .find(|name| !meta.models.iter().any(|slot| &slot.slot == *name))
    {
        return Err(DomainError::ValidationError(format!(
            "`{unknown}` is not a model slot of {}",
            meta.label
        )));
    }
    for slot in &meta.models {
        let file = picked.get(&slot.slot).ok_or_else(|| {
            DomainError::ValidationError(format!("pick a model for `{}`", slot.slot))
        })?;
        if !user.may_use(slot, file) {
            return Err(DomainError::NotAllowed(format!(
                "{file} is not one of your {} {} models",
                slot.family, slot.loader
            )));
        }
    }
    Ok(())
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

    mod models {
        use domain::user::AllowedModel;
        use pkg::{
            auth::claims::Username,
            comfy::workflow::template::{Loader, ModelSlot},
            types::{crypto::Eth0x, time::Timestamp},
        };

        use super::super::*;

        fn alice() -> User {
            User {
                username: Username("alice".into()),
                activated_at: None,
                address: Eth0x::eth("0xf39fd6e51aad88f6f4ce6ab8827279cfffb92266").unwrap(),
                created_at: Timestamp(1),
                last_login: None,
                models: vec![AllowedModel {
                    file: "ltx.safetensors".into(),
                    loader: Loader::Checkpoint,
                    family: "ltx".into(),
                }],
            }
        }

        fn meta() -> WorkflowMeta {
            WorkflowMeta {
                label: "LTX".into(),
                models: vec![ModelSlot {
                    slot: "video".into(),
                    titles: vec!["Load Checkpoint".into()],
                    loader: Loader::Checkpoint,
                    family: "ltx".into(),
                }],
            }
        }

        fn picked(pairs: &[(&str, &str)]) -> BTreeMap<String, String> {
            pairs
                .iter()
                .map(|(a, b)| (a.to_string(), b.to_string()))
                .collect()
        }

        #[test]
        fn a_pick_of_hers_that_fits_the_slot_passes() {
            assert!(
                assert_models(&alice(), &meta(), &picked(&[("video", "ltx.safetensors")])).is_ok()
            );
        }

        #[test]
        fn anything_else_is_refused() {
            let cases = [
                picked(&[]),
                picked(&[("video", "other.safetensors")]),
                picked(&[("video", "ltx.safetensors"), ("image", "ltx.safetensors")]),
            ];
            for case in cases {
                assert!(assert_models(&alice(), &meta(), &case).is_err(), "{case:?}");
            }
        }

        #[test]
        fn a_bare_export_is_not_a_workflow() {
            let path = StoragePath("workflows/i2v/x.json".into());
            let result =
                parse_workflow(&path, r#"{"1": {"class_type": "KSampler", "inputs": {}}}"#);
            assert!(matches!(result, Err(DomainError::ValidationError(_))));
        }
    }
}
