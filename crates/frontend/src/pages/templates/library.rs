//! The storylines the templates page knows about, and their trips to and from the
//! template API.

use domain::storyboard::{
    draft::DraftID,
    storyline::{Storyline, StorylineId, StorylineType},
    workflow::{KindedName, Theme, WorkflowKind},
};
use leptos::prelude::*;
use pkg::{auth::claims::Username, types::error::FormatError};
use wasm_bindgen_futures::spawn_local;

use super::{blank_draft, Doc};
use crate::api::template::TemplateApi;

#[derive(Clone, Copy)]
pub(super) struct Library {
    api: StoredValue<TemplateApi>,
    /// who the drafts made here are by
    author: StoredValue<Username>,
    /// owns the storyline signals, including the ones made outside of rendering
    owner: StoredValue<Option<Owner>>,
    /// the themes the user keeps templates in
    themes: RwSignal<Vec<Theme>>,
    /// the theme whose templates are listed
    pub theme: RwSignal<Option<Theme>>,
    /// ids stored on the server, of the themes opened so far
    saved: RwSignal<Vec<StorylineId>>,
    /// storylines opened or created in this session
    opened: RwSignal<Vec<(StorylineId, RwSignal<Doc>)>>,
    pub selected: RwSignal<Option<StorylineId>>,
    /// last list, open or create error
    pub error: RwSignal<Option<String>>,
}

impl Library {
    /// Must be called while the page is being built.
    pub fn new(api: TemplateApi, author: Username) -> Self {
        Self {
            api: StoredValue::new(api),
            author: StoredValue::new(author),
            owner: StoredValue::new(Owner::current()),
            themes: RwSignal::new(Vec::new()),
            theme: RwSignal::new(None),
            saved: RwSignal::new(Vec::new()),
            opened: RwSignal::new(Vec::new()),
            selected: RwSignal::new(None),
            error: RwSignal::new(None),
        }
    }

    /// Every theme that can be selected: the user's, and the ones started here.
    pub fn themes(&self) -> Vec<Theme> {
        let mut themes = self.themes.get();
        for id in self
            .opened
            .with(|o| o.iter().map(|(id, _)| id.theme.clone()).collect::<Vec<_>>())
        {
            if !themes.contains(&id) {
                themes.push(id);
            }
        }
        themes.sort();
        themes
    }

    /// Every id of the selected theme that can be selected, sorted.
    pub fn ids(&self) -> Vec<StorylineId> {
        let Some(theme) = self.theme.get() else {
            return Vec::new();
        };
        let mut ids: Vec<StorylineId> = self.saved.get();
        self.opened
            .with(|o| ids.extend(o.iter().map(|(id, _)| id.clone())));
        ids.retain(|id| id.theme == theme);
        ids.sort_by(|a, b| a.name.cmp(&b.name));
        ids.dedup();
        ids
    }

    /// The type of storyline `id`, which its name says.
    pub fn tipe_of(id: &StorylineId) -> StorylineType {
        match id.kind() {
            WorkflowKind::T2i => StorylineType::T2I,
            WorkflowKind::I2v => StorylineType::I2V,
        }
    }

    /// The selected storyline, once it's loaded.
    pub fn current(&self) -> Option<(StorylineId, RwSignal<Doc>)> {
        let selected = self.selected.get()?;
        self.opened
            .with(|o| o.iter().find(|(id, _)| *id == selected).cloned())
    }

    /// Whether any storyline opened or made here has unsaved changes, on show or
    /// not. Not reactive: for asking at the moment it matters.
    pub fn has_unsaved(&self) -> bool {
        self.opened
            .with_untracked(|o| o.iter().any(|(_, doc)| doc.with_untracked(Doc::is_unsaved)))
    }

    /// Makes `url` the preview of the draft `id`, if a storyline opened here has
    /// it.
    pub fn set_preview(&self, id: DraftID, url: String) {
        let docs: Vec<RwSignal<Doc>> = self
            .opened
            .with_untracked(|o| o.iter().map(|(_, doc)| *doc).collect());
        for doc in docs {
            // left alone otherwise, so nothing redraws
            if doc.with_untracked(|d| d.wants_preview(&id, &url)) {
                doc.update(|d| d.set_preview(&id, url.clone()));
            }
        }
    }

    /// Fetches the themes.
    pub fn refresh(self) {
        let api = self.api.get_value();
        spawn_local(async move {
            match api.themes().await {
                Ok(themes) => {
                    self.themes.try_set(themes);
                }
                Err(e) => {
                    self.error
                        .try_set(Some(format!("Failed to list themes: {e}")));
                }
            }
        });
    }

    /// Shows the templates of `theme`, fetching their ids. The storyline on show stays
    /// only if it is of that theme.
    pub fn open_theme(self, theme: Option<Theme>) {
        self.error.set(None);
        if self
            .selected
            .get_untracked()
            .is_some_and(|id| Some(&id.theme) != theme.as_ref())
        {
            self.selected.set(None);
        }
        self.theme.set(theme.clone());
        let Some(theme) = theme else { return };
        let api = self.api.get_value();
        spawn_local(async move {
            match api.list(theme.clone()).await {
                // merged, so a save that finished first isn't lost
                Ok(ids) => {
                    self.saved.try_update(|s| {
                        s.extend(ids);
                        s.dedup();
                    });
                }
                Err(e) => {
                    self.error
                        .try_set(Some(format!("Failed to list {theme}: {e}")));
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

    /// Starts an unsaved, blank storyline named by `input` (`theme/name`).
    pub fn create(self, input: &str, tipe: StorylineType) -> Result<(), String> {
        let id = new_id(input, None, tipe)?;
        if untrack(|| self.ids_of(&id.theme)).contains(&id) {
            return Err(format!("{id} already exists"));
        }
        let storyline = Storyline {
            id: id.clone(),
            tipe,
            // picked per slot once the workflow is known
            models: Default::default(),
            // the first one the server lists, once it is open
            workflow: None,
            scenes: vec![blank_draft(tipe)],
            params: Default::default(),
        };
        self.error.set(None);
        self.insert(id.clone(), storyline, None);
        self.theme.set(Some(id.theme.clone()));
        self.selected.set(Some(id));
        Ok(())
    }

    /// Keeps a copy of `doc`'s storyline under the id `input` names (`theme/name`), opens it and
    /// saves it. A storyline of another kind starts over with that kind's defaults. Nothing
    /// is overwritten: the id has to be new.
    pub fn save_as(
        self,
        doc: RwSignal<Doc>,
        input: &str,
        tipe: StorylineType,
    ) -> Result<(), String> {
        let id = new_id(input, None, tipe)?;
        if untrack(|| self.ids_of(&id.theme)).contains(&id) {
            return Err(format!("{id} already exists"));
        }
        let mut storyline = doc.with_untracked(|d| d.storyline.clone());
        if storyline.tipe != tipe {
            // what a scene's parameters and the workflow mean depends on the kind
            storyline.tipe = tipe;
            storyline.workflow = None;
            storyline.models.clear();
            for scene in &mut storyline.scenes {
                scene.args = blank_draft(tipe).args;
                scene.preview = None;
            }
        }
        // the copy's drafts are its own: `Doc` gives them new ids
        for scene in &mut storyline.scenes {
            scene.id = None;
        }
        storyline.id = id.clone();
        self.error.set(None);
        self.insert(id.clone(), storyline, None);
        self.theme.set(Some(id.theme.clone()));
        self.selected.set(Some(id.clone()));
        let copy = self
            .opened
            .with_untracked(|o| o.iter().find(|(x, _)| *x == id).map(|(_, doc)| *doc));
        if let Some(copy) = copy {
            self.save(copy);
        }
        Ok(())
    }

    /// The ids known for `theme`, of the server or started here.
    fn ids_of(&self, theme: &Theme) -> Vec<StorylineId> {
        let mut ids: Vec<StorylineId> = self.saved.get_untracked();
        self.opened
            .with_untracked(|o| ids.extend(o.iter().map(|(id, _)| id.clone())));
        ids.retain(|id| &id.theme == theme);
        ids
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
        let create = || RwSignal::new(Doc::new(storyline, saved, self.author.get_value()));
        let doc = self.owner.with_value(|owner| match owner {
            Some(owner) => owner.with(create),
            None => create(),
        });
        self.opened.update(|o| o.push((id, doc)));
    }
}

/// The id for `input`: a name, or `theme/name`. The name gets the type's kind (`v1` is `v1.t2i`
/// for a T2I storyline), and one typed in isn't repeated.
pub(super) fn new_id(
    input: &str,
    theme: Option<&Theme>,
    tipe: StorylineType,
) -> Result<StorylineId, String> {
    let reason = |e: FormatError| match e {
        FormatError::InvalidPrefix(why) | FormatError::InvalidContent(why) => why,
    };
    let input = input.trim();
    let (theme, base) = match input.split_once('/') {
        Some((theme, base)) => (
            Theme::try_from(theme.trim().to_string()).map_err(reason)?,
            base.trim(),
        ),
        None => (
            theme
                .cloned()
                .ok_or("Choose a theme first, or write the name as theme/name")?,
            input,
        ),
    };
    let suffix = tipe.kind().suffix();
    let base = base.strip_suffix(&format!(".{suffix}")).unwrap_or(base);
    let name = KindedName::try_from(format!("{base}.{suffix}")).map_err(reason)?;
    Ok(StorylineId { theme, name })
}

#[cfg(test)]
mod tests {
    use domain::storyboard::{storyline::StorylineType, workflow::Theme};

    use super::new_id;

    fn theme(name: &str) -> Theme {
        Theme::try_from(name.to_string()).unwrap()
    }

    fn id(input: &str, tipe: StorylineType) -> Result<String, String> {
        new_id(input, Some(&theme("beach")), tipe).map(|id| id.to_string())
    }

    #[test]
    fn a_name_gets_the_kind_of_its_type_in_the_selected_theme() {
        assert_eq!(
            id(" v1 ", StorylineType::T2I).as_deref(),
            Ok("beach/v1.t2i")
        );
        assert_eq!(id("v1", StorylineType::I2V).as_deref(), Ok("beach/v1.i2v"));
    }

    #[test]
    fn a_typed_kind_is_not_repeated() {
        assert_eq!(
            id("v1.t2i", StorylineType::T2I).as_deref(),
            Ok("beach/v1.t2i")
        );
        // another kind than the type's is not the type's name
        assert!(id("v1.i2v", StorylineType::T2I).is_err());
    }

    #[test]
    fn a_theme_can_be_written_in_front() {
        assert_eq!(
            id("city/night", StorylineType::T2I).as_deref(),
            Ok("city/night.t2i")
        );
        assert!(id("Bad/night", StorylineType::T2I).is_err());
    }

    #[test]
    fn a_theme_is_needed_from_somewhere() {
        assert!(new_id("v1", None, StorylineType::T2I).is_err());
        assert!(new_id("city/v1", None, StorylineType::T2I).is_ok());
    }

    #[test]
    fn a_name_is_required_and_plain() {
        for name in ["", "  ", ".t2i", "A", "a b", "a/b/c", "../x"] {
            assert!(id(name, StorylineType::T2I).is_err(), "{name:?}");
        }
    }
}
