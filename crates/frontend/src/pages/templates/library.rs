//! The storylines the templates page knows about, and their trips to and from the
//! template API.

use std::collections::BTreeSet;

use domain::{
    storage::StoragePath,
    storyboard::storyline::{Storyline, StorylineId, StorylineType},
};
use leptos::prelude::*;
use wasm_bindgen_futures::spawn_local;

use super::{blank_draft, checkpoint_for, workflow_for, Doc};
use crate::api::template::TemplateApi;

#[derive(Clone, Copy)]
pub(super) struct Library {
    api: StoredValue<TemplateApi>,
    /// owns the storyline signals, including the ones made outside of rendering
    owner: StoredValue<Option<Owner>>,
    /// ids stored on the server
    saved: RwSignal<Vec<StorylineId>>,
    /// storylines opened or created in this session
    opened: RwSignal<Vec<(StorylineId, RwSignal<Doc>)>>,
    pub selected: RwSignal<Option<StorylineId>>,
    /// last list, open or create error
    pub error: RwSignal<Option<String>>,
}

impl Library {
    /// Must be called while the page is being built.
    pub fn new(api: TemplateApi) -> Self {
        Self {
            api: StoredValue::new(api),
            owner: StoredValue::new(Owner::current()),
            saved: RwSignal::new(Vec::new()),
            opened: RwSignal::new(Vec::new()),
            selected: RwSignal::new(None),
            error: RwSignal::new(None),
        }
    }

    /// Every id that can be selected, sorted.
    pub fn ids(&self) -> Vec<StorylineId> {
        let mut ids: BTreeSet<String> = self
            .saved
            .with(|s| s.iter().map(|id| id.0.clone()).collect());
        self.opened
            .with(|o| ids.extend(o.iter().map(|(id, _)| id.0.clone())));
        ids.into_iter().map(StorylineId).collect()
    }

    /// The type of storyline `id`: known for sure once it's opened, otherwise
    /// guessed from its name. `None` for a name without a type prefix.
    pub fn tipe_of(&self, id: &StorylineId) -> Option<StorylineType> {
        let opened = self
            .opened
            .with(|o| o.iter().find(|(x, _)| x == id).map(|(_, doc)| *doc));
        match opened {
            Some(doc) => Some(doc.with(|d| d.storyline.tipe)),
            None => tipe_from_name(&id.0),
        }
    }

    /// The selected storyline, once it's loaded.
    pub fn current(&self) -> Option<(StorylineId, RwSignal<Doc>)> {
        let selected = self.selected.get()?;
        self.opened
            .with(|o| o.iter().find(|(id, _)| *id == selected).cloned())
    }

    /// Fetches the saved ids.
    pub fn refresh(self) {
        let api = self.api.get_value();
        spawn_local(async move {
            match api.list().await {
                Ok(ids) => {
                    let ids: Vec<StorylineId> = ids.into_iter().map(StorylineId).collect();
                    // merged, so a save that finished first isn't lost
                    self.saved.try_update(|s| s.extend(ids));
                }
                Err(e) => {
                    self.error
                        .try_set(Some(format!("Failed to list storylines: {e}")));
                }
            }
        });
    }

    /// Selects `id`, reading it from the server the first time. Later selections
    /// reuse the copy in memory, unsaved edits included.
    pub fn open(self, id: Option<StorylineId>) {
        self.error.set(None);
        self.selected.set(id.clone());
        let Some(id) = id else { return };
        if self.is_opened(&id) {
            return;
        }
        let api = self.api.get_value();
        spawn_local(async move {
            let reply = api.read(id.clone()).await;
            // the page may be gone by now
            if self.opened.try_with_untracked(|_| ()).is_none() {
                return;
            }
            match reply {
                Ok(storyline) => {
                    if !self.is_opened(&id) {
                        let saved = serde_json::to_value(&storyline).ok();
                        self.insert(id, storyline, saved);
                    }
                }
                Err(e) => {
                    self.error.set(Some(format!("Failed to open {id}: {e}")));
                    // cleared so that picking it again retries
                    if self.selected.get_untracked() == Some(id) {
                        self.selected.set(None);
                    }
                }
            }
        });
    }

    /// Starts an unsaved storyline called `name`, prefixed with its type. Returns
    /// whether it was created.
    pub fn create(self, name: &str, tipe: StorylineType) -> bool {
        let named = prefixed_name(name, tipe);
        let id = StorylineId(named.clone().unwrap_or_default());
        // the id is the last segment of the storage key, and saving overwrites
        let problem = if named.is_none() || id.0.contains('/') {
            Some("A name is required and can't contain `/`".to_string())
        } else if untrack(|| self.ids()).contains(&id) {
            Some(format!("{id} already exists"))
        } else {
            None
        };
        if problem.is_some() {
            self.error.set(problem);
            return false;
        }
        let (_, workflow) = workflow_for(tipe);
        let storyline = Storyline {
            id: id.clone(),
            tipe,
            checkpoint: checkpoint_for(tipe).to_string(),
            wf_path: Some(StoragePath(workflow.to_string())),
            scenes: vec![blank_draft(tipe)],
            params: Default::default(),
        };
        self.error.set(None);
        self.insert(id.clone(), storyline, None);
        self.selected.set(Some(id));
        true
    }

    /// Writes the storyline as it is now. Edits made while the request is in
    /// flight stay unsaved.
    pub fn save(self, doc: RwSignal<Doc>) {
        if doc.with_untracked(|d| d.saving || d.deleting || !d.is_unsaved()) {
            return;
        }
        let storyline = doc.with_untracked(|d| d.storyline.clone());
        let api = self.api.get_value();
        doc.update(|d| {
            d.saving = true;
            d.sync_error = None;
        });
        spawn_local(async move {
            let id = storyline.id.clone();
            let snapshot = serde_json::to_value(&storyline).ok();
            let reply = api.write(storyline).await;
            let succeeded = reply.is_ok();
            doc.try_update(|d| {
                d.saving = false;
                match reply {
                    Ok(()) => d.saved = snapshot,
                    Err(e) => d.sync_error = Some(format!("Failed to save: {e}")),
                }
            });
            if succeeded {
                self.saved.try_update(|s| s.push(id));
            }
        });
    }

    /// Deletes the storyline. One that was never saved is only dropped here, so
    /// it can't take a stored storyline of the same name with it.
    pub fn delete(self, doc: RwSignal<Doc>) {
        if doc.with_untracked(|d| d.saving || d.deleting) {
            return;
        }
        let (id, never_saved) = doc.with_untracked(|d| (d.storyline.id.clone(), d.saved.is_none()));
        if never_saved {
            self.remove(&id, doc);
            return;
        }
        let api = self.api.get_value();
        doc.update(|d| {
            d.deleting = true;
            d.sync_error = None;
        });
        spawn_local(async move {
            match api.delete(id.clone()).await {
                Ok(()) => self.remove(&id, doc),
                Err(e) => {
                    doc.try_update(|d| {
                        d.deleting = false;
                        d.sync_error = Some(format!("Failed to delete: {e}"));
                    });
                }
            }
        });
    }

    /// Forgets a deleted storyline. Safe to call after the page is gone.
    fn remove(self, id: &StorylineId, doc: RwSignal<Doc>) {
        if self.selected.try_get_untracked().flatten().as_ref() == Some(id) {
            self.selected.set(None);
        }
        self.saved.try_update(|s| s.retain(|x| x != id));
        self.opened.try_update(|o| o.retain(|(x, _)| x != id));
        doc.try_update(Doc::clear);
    }

    fn is_opened(&self, id: &StorylineId) -> bool {
        self.opened
            .with_untracked(|o| o.iter().any(|(x, _)| x == id))
    }

    fn insert(self, id: StorylineId, storyline: Storyline, saved: Option<serde_json::Value>) {
        let create = || RwSignal::new(Doc::new(storyline, saved));
        let doc = self.owner.with_value(|owner| match owner {
            Some(owner) => owner.with(create),
            None => create(),
        });
        self.opened.update(|o| o.push((id, doc)));
    }
}

const STORYLINE_TYPES: [StorylineType; 2] = [StorylineType::T2I, StorylineType::I2V];

/// What new storylines of type `tipe` have in front of their names.
fn name_prefix(tipe: StorylineType) -> &'static str {
    match tipe {
        StorylineType::T2I => "t2i-",
        StorylineType::I2V => "i2v-",
    }
}

/// The type a storyline's name says it is, for ones that weren't opened yet.
fn tipe_from_name(name: &str) -> Option<StorylineType> {
    STORYLINE_TYPES.into_iter().find(|tipe| {
        let prefix = name_prefix(*tipe);
        name.get(..prefix.len())
            .is_some_and(|head| head.eq_ignore_ascii_case(prefix))
    })
}

/// `name` behind its type's prefix, e.g. `t2i-forest`. A prefix that was typed
/// in isn't repeated. `None` if there's no name besides the prefix.
fn prefixed_name(name: &str, tipe: StorylineType) -> Option<String> {
    let prefix = name_prefix(tipe);
    let mut rest = name.trim();
    while let Some((head, tail)) = rest.split_at_checked(prefix.len()) {
        if !head.eq_ignore_ascii_case(prefix) {
            break;
        }
        rest = tail.trim_start();
    }
    (!rest.is_empty()).then(|| format!("{prefix}{rest}"))
}

#[cfg(test)]
mod tests {
    use domain::storyboard::storyline::StorylineType;

    use super::{prefixed_name, tipe_from_name};

    fn t2i(name: &str) -> Option<String> {
        prefixed_name(name, StorylineType::T2I)
    }

    #[test]
    fn names_get_the_type_prefix() {
        assert_eq!(t2i(" forest ").as_deref(), Some("t2i-forest"));
        assert_eq!(
            prefixed_name("forest", StorylineType::I2V).as_deref(),
            Some("i2v-forest")
        );
        assert_eq!(t2i("é").as_deref(), Some("t2i-é"));
    }

    #[test]
    fn a_typed_prefix_is_not_repeated() {
        for name in ["t2i-forest", "T2I-forest", "t2i-t2i-forest"] {
            assert_eq!(t2i(name).as_deref(), Some("t2i-forest"), "{name}");
        }
    }

    #[test]
    fn the_type_is_read_from_the_name() {
        assert_eq!(tipe_from_name("t2i-forest"), Some(StorylineType::T2I));
        assert_eq!(tipe_from_name("I2V-forest"), Some(StorylineType::I2V));
        assert_eq!(tipe_from_name("forest"), None);
        assert_eq!(tipe_from_name("é"), None);
    }

    #[test]
    fn a_name_is_required() {
        for name in ["", "  ", "t2i-", "t2i- "] {
            assert_eq!(t2i(name), None, "{name:?}");
        }
    }
}
