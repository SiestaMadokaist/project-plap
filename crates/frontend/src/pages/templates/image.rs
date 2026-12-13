//! The source image of an image-to-video scene: a thumbnail that takes a dropped
//! or picked file and uploads it.

use domain::{storage::StoragePrefix, storyboard::inference::InferenceArgs};
use leptos::prelude::*;
use pkg::types::strings::{Filename, URL};
use wasm_bindgen_futures::spawn_local;
use web_sys::{File, HtmlInputElement, Url};

use super::Doc;
use crate::api::upload::UploadApi;

/// The folder scene images are uploaded to. No slash at the end: the API adds one.
const IMAGE_PREFIX: &str = "input";
/// The limit the presign endpoint enforces.
const MAX_IMAGE_BYTES: u32 = 20 * 1024 * 1024;

/// What this session knows about a scene's image, beyond the stored url.
#[derive(Default)]
pub(super) struct ImageState {
    /// object url of the file picked here, shown instead of the stored url
    preview: Option<String>,
    /// the preview being replaced, kept until the upload succeeds
    replaced: Option<String>,
    uploading: bool,
    error: Option<String>,
}

impl Doc {
    /// Releases what's held for scene `key`'s image.
    pub(super) fn forget_image(&mut self, key: usize) {
        if let Some(image) = self.images.remove(&key) {
            for url in image.preview.iter().chain(&image.replaced) {
                revoke(url);
            }
        }
    }

    /// Marks scene `key` as uploading, showing `preview` meanwhile. Returns
    /// whether it may start: one upload at a time per scene.
    fn start_upload(&mut self, key: usize, preview: Option<String>) -> bool {
        let busy = self.images.get(&key).is_some_and(|x| x.uploading);
        if busy || self.scene(key).is_none() {
            if let Some(preview) = preview {
                revoke(&preview);
            }
            return false;
        }
        let image = self.images.entry(key).or_default();
        image.replaced = std::mem::replace(&mut image.preview, preview);
        image.uploading = true;
        image.error = None;
        true
    }

    /// Stores the url in the draft. On failure the previous image comes back.
    fn finish_upload(&mut self, key: usize, reply: Result<URL, String>) {
        // gone if the scene was deleted meanwhile
        let Some(image) = self.images.get_mut(&key) else {
            return;
        };
        image.uploading = false;
        let replaced = image.replaced.take();
        match reply {
            Ok(url) => {
                if let Some(old) = replaced {
                    revoke(&old);
                }
                if let Some(InferenceArgs::LTX(i2v)) =
                    self.scene_mut(key).map(|draft| &mut draft.args)
                {
                    i2v.image_ref = Some(url);
                }
            }
            Err(e) => {
                if let Some(failed) = std::mem::replace(&mut image.preview, replaced) {
                    revoke(&failed);
                }
                image.error = Some(e);
            }
        }
    }

    pub(super) fn is_uploading(&self, key: usize) -> bool {
        self.images.get(&key).is_some_and(|x| x.uploading)
    }

    fn image_error(&mut self, key: usize, error: String) {
        self.images.entry(key).or_default().error = Some(error);
    }
}

fn revoke(object_url: &str) {
    // only fails for a url that isn't one, and there's nothing to do about it
    let _ = Url::revoke_object_url(object_url);
}

/// Whether files from outside the page are being dragged.
pub(super) fn is_file_drag(ev: &leptos::ev::DragEvent) -> bool {
    ev.data_transfer()
        .is_some_and(|t| t.types().includes(&"Files".into(), 0))
}

/// A storage-safe name for `name`, prefixed with `stamp` because uploads of the
/// same name on the same day would overwrite each other.
fn storage_name(stamp: u64, name: &str) -> String {
    let safe: String = name
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || "._-".contains(c) {
                c
            } else {
                '_'
            }
        })
        .collect();
    format!("{stamp}-{safe}")
}

/// Why `file` can't be a source image, if it can't.
fn problem(file: &File) -> Option<&'static str> {
    if !file.type_().starts_with("image/") {
        Some("Only images can be dropped here")
    } else if file.size() == 0.0 {
        Some("The file is empty")
    } else if file.size() > f64::from(MAX_IMAGE_BYTES) {
        Some("The image is larger than 20 MB")
    } else {
        None
    }
}

/// Checks `file`, then uploads it as scene `scene`'s image.
fn take_file(doc: RwSignal<Doc>, scene: usize, api: UploadApi, file: File) {
    if let Some(problem) = problem(&file) {
        doc.update(|d| d.image_error(scene, problem.to_string()));
        return;
    }
    let stamp = js_sys::Date::now() as u64;
    let filename = match Filename::try_from(storage_name(stamp, &file.name())) {
        Ok(filename) => filename,
        Err(e) => {
            doc.update(|d| d.image_error(scene, e.to_string()));
            return;
        }
    };
    // without a preview the upload still works
    let preview = Url::create_object_url_with_blob(&file).ok();
    if doc.try_update(|d| d.start_upload(scene, preview)) != Some(true) {
        return;
    }
    spawn_local(async move {
        let reply = api
            .upload(&file, StoragePrefix::from(IMAGE_PREFIX), filename)
            .await
            .map_err(|e| format!("Failed to upload: {e}"));
        doc.try_update(|d| d.finish_upload(scene, reply));
    });
}

/// A fixed-size thumbnail of scene `scene`'s image. Drop a file on it, or click
/// it to pick one.
#[component]
pub(super) fn SceneImage(
    doc: RwSignal<Doc>,
    scene: usize,
    api: StoredValue<UploadApi>,
) -> impl IntoView {
    let stored = Memo::new(move |_| {
        doc.with(|d| match d.scene(scene).map(|draft| &draft.args) {
            Some(InferenceArgs::LTX(i2v)) => i2v
                .image_ref
                .as_ref()
                .map(|url| url.0.clone())
                .filter(|url| !url.is_empty()),
            _ => None,
        })
    });
    let preview =
        Memo::new(move |_| doc.with(|d| d.images.get(&scene).and_then(|x| x.preview.clone())));
    let uploading =
        Memo::new(move |_| doc.with(|d| d.images.get(&scene).is_some_and(|x| x.uploading)));
    let error = move || doc.with(|d| d.images.get(&scene).and_then(|x| x.error.clone()));
    // the source that failed to load, so that a new one is tried again
    let broken = RwSignal::new(None::<String>);
    let over = RwSignal::new(false);

    let take = move |files: Option<web_sys::FileList>| {
        if let Some(file) = files.and_then(|files| files.get(0)) {
            take_file(doc, scene, api.get_value(), file);
        }
    };
    // anything but files, such as a scene being reordered, is left to the row
    let on_drag_over = move |ev: leptos::ev::DragEvent| {
        if is_file_drag(&ev) {
            ev.prevent_default();
            over.set(true);
        }
    };
    let on_drop = move |ev: leptos::ev::DragEvent| {
        if is_file_drag(&ev) {
            ev.prevent_default();
            over.set(false);
            take(ev.data_transfer().and_then(|t| t.files()));
        }
    };
    let on_pick = move |ev: leptos::ev::Event| {
        let input: HtmlInputElement = event_target(&ev);
        take(input.files());
        // otherwise picking the same file again isn't a change
        input.set_value("");
    };

    let source = move || preview.get().or_else(|| stored.get());
    // what the full size view can show: an image that is there and loads
    let viewable = move || source().filter(|s| broken.get().as_ref() != Some(s));
    let viewing = RwSignal::new(false);

    let thumbnail = move || {
        let Some(source) = source() else {
            return view! { <span>"Drop an image, or click to pick one"</span> }.into_any();
        };
        if broken.get().as_ref() == Some(&source) {
            let name = source.rsplit('/').next().unwrap_or_default().to_string();
            return view! { <span>"No preview: " {name}</span> }.into_any();
        }
        let failed = source.clone();
        view! {
            <img
                src=source
                alt="Source image"
                draggable="false"
                on:error=move |_| broken.set(Some(failed.clone()))
            />
        }
        .into_any()
    };

    view! {
        <div class="scene-column scene-image">
            <span class="field-label">
                {move || if uploading.get() { "Image · uploading…" } else { "Image" }}
            </span>
            <label
                class="dropzone"
                class:over=move || over.get()
                on:dragover=on_drag_over
                on:dragleave=move |_| over.set(false)
                on:drop=on_drop
            >
                {thumbnail}
                <input type="file" accept="image/*" on:change=on_pick />
            </label>
            {move || {
                viewable()
                    .map(|source| {
                        view! {
                            <button class="link-btn" on:click=move |_| viewing.set(true)>
                                "View full size"
                            </button>
                            <Show when=move || viewing.get()>
                                <ImageModal source=source.clone() open=viewing />
                            </Show>
                        }
                    })
            }}
            {move || error().map(|e| view! { <p class="auth-error">{e}</p> })}
        </div>
    }
}

/// `source` as large as the screen allows, over everything else. Click outside
/// the image, the ✕ or Esc closes it.
#[component]
fn ImageModal(source: String, open: RwSignal<bool>) -> impl IntoView {
    // removed together with the modal
    let esc = window_event_listener(leptos::ev::keydown, move |ev| {
        if ev.key() == "Escape" {
            open.set(false);
        }
    });
    on_cleanup(move || esc.remove());

    view! {
        <div class="lightbox" on:click=move |_| open.set(false)>
            <button class="lightbox-close" title="Close (Esc)" on:click=move |_| open.set(false)>
                "✕"
            </button>
            <img
                src=source
                alt="Source image, full size"
                // the image itself isn't a place to close from
                on:click=|ev| ev.stop_propagation()
            />
        </div>
    }
}

#[cfg(test)]
mod tests {
    use pkg::types::strings::Filename;

    use super::storage_name;

    #[test]
    fn storage_names_are_valid_filenames() {
        for name in ["photo.jpg", "my photo (1).png", "é/..\\x", ""] {
            let stored = storage_name(1, name);
            assert!(Filename::try_from(stored.clone()).is_ok(), "{stored}");
        }
    }

    #[test]
    fn storage_names_keep_what_is_allowed() {
        assert_eq!(storage_name(7, "a b(1).png"), "7-a_b_1_.png");
    }
}
