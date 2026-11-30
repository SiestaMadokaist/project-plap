//! The inference args of a scene. Each kind of storyline has its own inputs.

use domain::storyboard::inference::InferenceArgs;
use leptos::prelude::*;
use pkg::types::{
    time::Second,
    unit::{Counter, Px},
};

use super::Doc;
use crate::components::{
    number_input::{positive, NumberInput},
    size_input::{Size, SizeInput},
};

/// The inputs matching scene `scene`'s args, stored in its draft.
#[component]
pub(super) fn ArgsInput(doc: RwSignal<Doc>, scene: usize) -> impl IntoView {
    let is_video = doc.with_untracked(|d| {
        d.scene(scene)
            .is_some_and(|draft| matches!(draft.args, InferenceArgs::LTX(_)))
    });
    if is_video {
        view! { <VideoArgs doc scene /> }.into_any()
    } else {
        view! { <ImageArgs doc scene /> }.into_any()
    }
}

/// Text-to-image: size on one half, `n` and `step` on the other.
#[component]
fn ImageArgs(doc: RwSignal<Doc>, scene: usize) -> impl IntoView {
    let read = move |pick: fn(Size, u32, u32) -> u32| {
        Signal::derive(move || {
            doc.with(|d| match d.scene(scene).map(|draft| &draft.args) {
                Some(InferenceArgs::Anima(t2i)) => {
                    let size = Size {
                        width: unsigned(t2i.width.0),
                        height: unsigned(t2i.height.0),
                    };
                    pick(size, unsigned(t2i.n.0), unsigned(t2i.step.0))
                }
                _ => 0,
            })
        })
    };
    let width = read(|size, _, _| size.width);
    let height = read(|size, _, _| size.height);
    let size = Signal::derive(move || Size {
        width: width.get(),
        height: height.get(),
    });

    let on_size = Callback::new(move |size: Size| {
        update(doc, scene, |args| {
            if let InferenceArgs::Anima(t2i) = args {
                t2i.width = Px(signed(size.width));
                t2i.height = Px(signed(size.height));
            }
        });
    });
    let on_n = Callback::new(move |n| {
        update(doc, scene, |args| {
            if let InferenceArgs::Anima(t2i) = args {
                t2i.n = Counter(signed(n));
            }
        });
    });
    let on_step = Callback::new(move |step| {
        update(doc, scene, |args| {
            if let InferenceArgs::Anima(t2i) = args {
                t2i.step = Counter(signed(step));
            }
        });
    });

    view! {
        <div class="args-row">
            <SizeInput size on_commit=on_size />
            <div class="args-pair">
                <NumberInput label="N" value=read(|_, n, _| n) parse=positive on_commit=on_n />
                <NumberInput
                    label="Step"
                    value=read(|_, _, step| step)
                    parse=positive
                    on_commit=on_step
                />
            </div>
        </div>
    }
}

/// Image-to-video: duration and frame rate.
#[component]
fn VideoArgs(doc: RwSignal<Doc>, scene: usize) -> impl IntoView {
    let read = move |pick: fn(u32, u32) -> u32| {
        Signal::derive(move || {
            doc.with(|d| match d.scene(scene).map(|draft| &draft.args) {
                Some(InferenceArgs::LTX(i2v)) => {
                    let seconds = u32::try_from(i2v.duration.0).unwrap_or_default();
                    pick(seconds, unsigned(i2v.fps.0))
                }
                _ => 0,
            })
        })
    };

    let on_duration = Callback::new(move |seconds: u32| {
        update(doc, scene, |args| {
            if let InferenceArgs::LTX(i2v) = args {
                i2v.duration = Second(seconds.into());
            }
        });
    });
    let on_fps = Callback::new(move |fps| {
        update(doc, scene, |args| {
            if let InferenceArgs::LTX(i2v) = args {
                i2v.fps = Counter(signed(fps));
            }
        });
    });

    view! {
        <div class="args-row">
            <NumberInput
                label="Duration (s)"
                value=read(|seconds, _| seconds)
                parse=positive
                on_commit=on_duration
            />
            <NumberInput label="FPS" value=read(|_, fps| fps) parse=positive on_commit=on_fps />
        </div>
    }
}

fn update(doc: RwSignal<Doc>, scene: usize, change: impl FnOnce(&mut InferenceArgs)) {
    doc.update(|d| {
        if let Some(draft) = d.scene_mut(scene) {
            change(&mut draft.args);
        }
    });
}

/// Negative values only come from hand-edited data, and show as 0.
fn unsigned(value: i32) -> u32 {
    u32::try_from(value).unwrap_or_default()
}

/// The inputs never produce more than `i32::MAX`.
fn signed(value: u32) -> i32 {
    i32::try_from(value).unwrap_or(i32::MAX)
}
