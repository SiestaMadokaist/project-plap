//! The images of an image-to-video scene, the one it starts from and, for the
//! workflows that take one, the one it ends on: thumbnails that take a dropped or
//! picked file and upload it.

use domain::{
    storage::StoragePrefix,
    storyboard::inference::{InferenceArgs, I2V},
};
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

/// Which of a video's images: the one it starts from, or the one it ends on.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub(super) enum Frame {
    First,
    Last,
}

impl Frame {
    /// Where `args` keep this frame's image.
    fn url(self, args: &I2V) -> Option<&URL> {
        match self {
            Frame::First => args.image_ref.as_ref(),
            Frame::Last => args.last_image_ref.as_ref(),
        }
    }

    fn set_url(self, args: &mut I2V, url: URL) {
        match self {
            Frame::First => args.image_ref = Some(url),
            Frame::Last => args.last_image_ref = Some(url),
        }
    }
}

/// Where a picture sits in its scene.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Slot {
    Frame(Frame),
    /// the result of a still
    Preview,
}

/// The pictures the full size view steps through, and the one it starts on.
#[derive(Clone, Default)]
pub(super) struct Gallery {
    images: Vec<String>,
    at: usize,
}

/// The position `by` away from `at` among `count`, stopping at either end.
fn step(at: usize, count: usize, by: isize) -> usize {
    at.saturating_add_signed(by).min(count.saturating_sub(1))
}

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
    /// Releases what's held for scene `key`'s images.
    pub(super) fn forget_images(&mut self, key: usize) {
        for frame in [Frame::First, Frame::Last] {
            if let Some(image) = self.images.remove(&(key, frame)) {
                for url in image.preview.iter().chain(&image.replaced) {
                    revoke(url);
                }
            }
        }
    }

    /// Marks scene `key`'s `frame` as uploading, showing `preview` meanwhile.
    /// Returns whether it may start: one upload at a time per image.
    fn start_upload(&mut self, key: usize, frame: Frame, preview: Option<String>) -> bool {
        let busy = self.images.get(&(key, frame)).is_some_and(|x| x.uploading);
        if busy || self.scene(key).is_none() {
            if let Some(preview) = preview {
                revoke(&preview);
            }
            return false;
        }
        let image = self.images.entry((key, frame)).or_default();
        image.replaced = std::mem::replace(&mut image.preview, preview);
        image.uploading = true;
        image.error = None;
        true
    }

    /// Stores the url in the draft. On failure the previous image comes back.
    fn finish_upload(&mut self, key: usize, frame: Frame, reply: Result<URL, String>) {
        // gone if the scene was deleted meanwhile
        let Some(image) = self.images.get_mut(&(key, frame)) else {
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
                    frame.set_url(i2v, url);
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

    /// What scene `key`'s first image shows: the file picked here, else the stored one.
    pub(super) fn first_image(&self, key: usize) -> Option<String> {
        self.frame_image(key, Frame::First)
    }

    /// What scene `key`'s `frame` shows: the file picked here, else the stored one.
    fn frame_image(&self, key: usize, frame: Frame) -> Option<String> {
        let picked = self
            .images
            .get(&(key, frame))
            .and_then(|image| image.preview.clone());
        picked.or_else(|| match &self.scene(key)?.args {
            InferenceArgs::LTX(i2v) => frame
                .url(i2v)
                .map(|url| url.0.clone())
                .filter(|url| !url.is_empty()),
            _ => None,
        })
    }

    /// Every picture of the storyboard, in scene order: the images a video starts and ends
    /// on, and the result of a still. It starts on scene `key`'s `slot`, shown from `shown`,
    /// which may not be the address the scene has for it.
    pub(super) fn gallery(&self, key: usize, slot: Slot, shown: String) -> Gallery {
        let ends_on_image = self.meta.as_ref().is_some_and(|m| m.last_frame.is_some());
        let mut images = Vec::new();
        let mut at = None;
        for (&scene, draft) in self.keys.iter().zip(&self.storyline.scenes) {
            let slots = match draft.args {
                InferenceArgs::LTX(_) if ends_on_image => vec![
                    (
                        Slot::Frame(Frame::First),
                        self.frame_image(scene, Frame::First),
                    ),
                    (
                        Slot::Frame(Frame::Last),
                        self.frame_image(scene, Frame::Last),
                    ),
                ],
                InferenceArgs::LTX(_) => vec![(
                    Slot::Frame(Frame::First),
                    self.frame_image(scene, Frame::First),
                )],
                InferenceArgs::Anima(_) => vec![(
                    Slot::Preview,
                    draft.preview.as_ref().map(|url| url.0.clone()),
                )],
            };
            for (here, image) in slots {
                if scene == key && here == slot {
                    at = Some(images.len());
                    images.push(shown.clone());
                } else if let Some(image) = image {
                    images.push(image);
                }
            }
        }
        // not found: it is shown on its own
        match at {
            Some(at) => Gallery { images, at },
            None => Gallery {
                images: vec![shown],
                at: 0,
            },
        }
    }

    pub(super) fn is_uploading(&self, key: usize) -> bool {
        [Frame::First, Frame::Last]
            .iter()
            .any(|frame| self.images.get(&(key, *frame)).is_some_and(|x| x.uploading))
    }

    fn image_error(&mut self, key: usize, frame: Frame, error: String) {
        self.images.entry((key, frame)).or_default().error = Some(error);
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

/// Checks `file`, then uploads it as scene `scene`'s `frame`.
fn take_file(doc: RwSignal<Doc>, scene: usize, frame: Frame, api: UploadApi, file: File) {
    if let Some(problem) = problem(&file) {
        doc.update(|d| d.image_error(scene, frame, problem.to_string()));
        return;
    }
    let stamp = js_sys::Date::now() as u64;
    let filename = match Filename::try_from(storage_name(stamp, &file.name())) {
        Ok(filename) => filename,
        Err(e) => {
            doc.update(|d| d.image_error(scene, frame, e.to_string()));
            return;
        }
    };
    // without a preview the upload still works
    let preview = Url::create_object_url_with_blob(&file).ok();
    if doc.try_update(|d| d.start_upload(scene, frame, preview)) != Some(true) {
        return;
    }
    spawn_local(async move {
        let reply = api
            .upload(&file, StoragePrefix::from(IMAGE_PREFIX), filename)
            .await
            .map_err(|e| format!("Failed to upload: {e}"));
        doc.try_update(|d| d.finish_upload(scene, frame, reply));
    });
}

/// The image column of scene `scene`: its first frame, and its last one if the
/// picked workflow ends on an image.
#[component]
pub(super) fn SceneImages(
    doc: RwSignal<Doc>,
    scene: usize,
    api: StoredValue<UploadApi>,
) -> impl IntoView {
    let ends_on_image =
        Memo::new(move |_| doc.with(|d| d.meta.as_ref().is_some_and(|m| m.last_frame.is_some())));

    view! {
        <div class="scene-column scene-image">
            <SceneImage doc scene frame=Frame::First api />
            <Show when=move || ends_on_image.get()>
                <SceneImage doc scene frame=Frame::Last api />
            </Show>
        </div>
    }
}

/// A fixed-size thumbnail of one of scene `scene`'s images. Drop a file on it,
/// or click it to pick one.
#[component]
fn SceneImage(
    doc: RwSignal<Doc>,
    scene: usize,
    frame: Frame,
    api: StoredValue<UploadApi>,
) -> impl IntoView {
    let (name, alt) = match frame {
        Frame::First => ("Image", "Source image"),
        Frame::Last => ("Last image (optional)", "Last image"),
    };
    let stored = Memo::new(move |_| {
        doc.with(|d| match d.scene(scene).map(|draft| &draft.args) {
            Some(InferenceArgs::LTX(i2v)) => frame
                .url(i2v)
                .map(|url| url.0.clone())
                .filter(|url| !url.is_empty()),
            _ => None,
        })
    });
    let preview = Memo::new(move |_| {
        doc.with(|d| {
            d.images
                .get(&(scene, frame))
                .and_then(|x| x.preview.clone())
        })
    });
    let uploading = Memo::new(move |_| {
        doc.with(|d| d.images.get(&(scene, frame)).is_some_and(|x| x.uploading))
    });
    let error = move || doc.with(|d| d.images.get(&(scene, frame)).and_then(|x| x.error.clone()));
    // the source that failed to load, so that a new one is tried again
    let broken = RwSignal::new(None::<String>);
    let over = RwSignal::new(false);

    let take = move |files: Option<web_sys::FileList>| {
        if let Some(file) = files.and_then(|files| files.get(0)) {
            take_file(doc, scene, frame, api.get_value(), file);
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
    let gallery = StoredValue::new(Gallery::default());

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
                alt=alt
                draggable="false"
                on:error=move |_| broken.set(Some(failed.clone()))
            />
        }
        .into_any()
    };

    view! {
        <div class="scene-frame">
            <span class="field-label">
                {name}
                {move || uploading.get().then_some(" · uploading…")}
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
                        let open = move |_| {
                            let found = doc
                                .with_untracked(|d| {
                                    d.gallery(scene, Slot::Frame(frame), source.clone())
                                });
                            gallery.set_value(found);
                            viewing.set(true);
                        };
                        view! {
                            <button class="link-btn" on:click=open>
                                "View full size"
                            </button>
                            <Show when=move || viewing.get()>
                                <ImageModal gallery=gallery.get_value() alt open=viewing />
                            </Show>
                        }
                    })
            }}
            {move || error().map(|e| view! { <p class="auth-error">{e}</p> })}
        </div>
    }
}

/// A picture of `gallery` as large as the screen allows, over everything else. ← and →
/// step to the one before or after. Click outside the image, the ✕ or Esc closes it.
#[component]
pub(super) fn ImageModal(
    gallery: Gallery,
    alt: &'static str,
    open: RwSignal<bool>,
) -> impl IntoView {
    let count = gallery.images.len();
    let at = RwSignal::new(gallery.at);
    let images = StoredValue::new(gallery.images);
    let go = move |by: isize| at.update(|at| *at = step(*at, count, by));
    // computed here: a `>` inside the view's attributes would end the tag early
    let at_last = move || at.get() + 1 >= count;

    // removed together with the modal
    let keys = window_event_listener(leptos::ev::keydown, move |ev| {
        if ev.ctrl_key() || ev.alt_key() || ev.meta_key() {
            return;
        }
        match ev.key().as_str() {
            "Escape" => open.set(false),
            // the page behind would otherwise scroll as well
            "ArrowLeft" => {
                ev.prevent_default();
                go(-1);
            }
            "ArrowRight" => {
                ev.prevent_default();
                go(1);
            }
            _ => {}
        }
    });
    on_cleanup(move || keys.remove());

    view! {
        <div class="lightbox" on:click=move |_| open.set(false)>
            <button class="lightbox-close" title="Close (Esc)" on:click=move |_| open.set(false)>
                "✕"
            </button>
            <img
                src=move || images.with_value(|images| images.get(at.get()).cloned())
                alt=alt
                // the image itself isn't a place to close from
                on:click=|ev| ev.stop_propagation()
            />
            <Show when=move || { count > 1 }>
                // neither is this
                <div class="lightbox-nav" on:click=|ev| ev.stop_propagation()>
                    <button
                        class="ghost-btn"
                        title="Previous (←)"
                        disabled=move || at.get() == 0
                        on:click=move |_| go(-1)
                    >
                        "‹"
                    </button>
                    <span>{move || format!("{} / {count}", at.get() + 1)}</span>
                    <button class="ghost-btn" title="Next (→)" disabled=at_last on:click=move |_| go(1)>
                        "›"
                    </button>
                </div>
            </Show>
        </div>
    }
}

#[cfg(test)]
mod tests {
    use pkg::types::strings::Filename;

    use super::{step, storage_name};

    #[test]
    fn stepping_stops_at_either_end() {
        assert_eq!(step(1, 3, 1), 2);
        assert_eq!(step(2, 3, 1), 2);
        assert_eq!(step(1, 3, -1), 0);
        assert_eq!(step(0, 3, -1), 0);
    }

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
