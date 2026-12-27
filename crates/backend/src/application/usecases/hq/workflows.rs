use std::collections::BTreeMap;

use domain::{
    errors::DomainError,
    storage::StoragePath,
    storyboard::{
        inference::MAX_LORAS,
        workflow::{WorkflowKind, WorkflowName},
    },
    user::User,
};
use pkg::comfy::workflow::template::{Loader, ModelSlot, WorkflowFile, WorkflowMeta};

pub mod cache;
pub mod expand;
pub mod list;
pub mod meta;

/// Where the workflow a task names is: by its name, in the folder of the task's `kind`.
pub fn workflow_path(
    kind: WorkflowKind,
    name: Option<&WorkflowName>,
) -> Result<StoragePath, DomainError> {
    match name {
        Some(name) => Ok(name.path(kind)),
        None => Err(DomainError::ValidationError(format!(
            "a {} workflow is needed",
            kind.suffix()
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

/// The workflow takes LoRAs, and the user may run each one asked for.
pub fn assert_loras(user: &User, meta: &WorkflowMeta, loras: &[String]) -> Result<(), DomainError> {
    if loras.is_empty() {
        return Ok(());
    }
    let Some(accepted) = &meta.loras else {
        return Err(DomainError::ValidationError(format!(
            "{} takes no LoRA",
            meta.label
        )));
    };
    if loras.len() > MAX_LORAS {
        return Err(DomainError::ValidationError(format!(
            "at most {MAX_LORAS} LoRAs"
        )));
    }
    let slot = ModelSlot {
        slot: "lora".into(),
        titles: Vec::new(),
        loader: Loader::Lora,
        family: accepted.family.clone(),
    };
    for (i, file) in loras.iter().enumerate() {
        if loras[..i].contains(file) {
            return Err(DomainError::ValidationError(format!(
                "{file} is picked twice"
            )));
        }
        if !user.may_use(&slot, file) {
            return Err(DomainError::NotAllowed(format!(
                "{file} is not one of your {} LoRAs",
                accepted.family
            )));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_task_finds_its_workflow_in_the_folder_of_its_kind() {
        let name = WorkflowName("ltx".into());
        let path = workflow_path(WorkflowKind::I2v, Some(&name)).unwrap();
        assert_eq!(path.0, "workflows/i2v/ltx.json");
        // the same name for a text to image task is another file
        let path = workflow_path(WorkflowKind::T2i, Some(&name)).unwrap();
        assert_eq!(path.0, "workflows/t2i/ltx.json");
        let result = workflow_path(WorkflowKind::I2v, None);
        assert!(matches!(result, Err(DomainError::ValidationError(_))));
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
                role: domain::user::Role::Creator,
                attribution_ttl: None,
                is_owner: false,
                username: Username("alice".into()),
                activated_at: None,
                address: Eth0x::eth("0xf39fd6e51aad88f6f4ce6ab8827279cfffb92266").unwrap(),
                created_at: Timestamp(1),
                last_login: None,
                models: vec![AllowedModel {
                    file: "ltx.safetensors".into(),
                    loader: Loader::Checkpoint,
                    family: "ltx".into(),
                    saved: false,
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
                loras: None,
                last_frame: None,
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
