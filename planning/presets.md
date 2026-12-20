# Plan: presets

Status: designed as a compiling skeleton (every body `todo!`, every new test `#[ignore]`d); nothing
live uses it. Written by the designer role (`agents/designer.md`). List what is left with
`rg 'todo!\("presets'`, and the specs with `cargo test --workspace --exclude frontend -- --ignored presets`.

## The shape

- A preset is a name, some params and some LoRA changes
  (`domain::storyboard::preset::{Preset, PresetName, LoraChange, LoraAction}`), kept by its owner as
  `<username>/presets/<name>.json`: the same S3 storage as the stories (same bucket, same root), so
  there is **no new bucket and no new IAM**.
- **It is copied onto scenes, not linked.** Editing or deleting a preset changes no story.
- The server only keeps them: list (names, sorted), read, write (create or replace), delete. The
  owner is always the token's. **Applying is done by the frontend**, on the open storyline, with
  `Storyline::apply` (pure, in `domain`): it needs no server and it is the same code the tests run.
- `Storyline::apply(&preset, range)`:
  - params: the preset's keys replace the scene's values of them; the scene's other params stay
    (`Raw::set_params` already does this);
  - LoRAs: `InferenceArgs::apply_loras` per scene: `Add` appends the file unless the scene has it,
    `Remove` takes it out unless it hasn't (no-op both ways);
  - **all or nothing**: the range and the LoRA changes of every scene are checked before one is
    touched (`ApplyError::{Range, Loras{scene, why}}`).
- A scene holds at most `MAX_LORAS` (8) LoRAs; a preset holds at most `MAX_PRESET_LORAS` (20)
  changes. So an `Add` can be refused by a scene that is nearly full, and says which scene.

## Decisions to confirm (I assumed these)

1. **Params merge, they don't wipe.** "Replace the scene's params" is taken as "replace the keys the
   preset names". A preset for one character (`mc`, `mc:hair`) must not delete the scene's
   background params. Say if you want the whole map replaced instead.
2. **A video scene can't take an `Add`.** `i2v` scenes have no LoRAs: a preset with an `add`
   applied to one is refused (`LorasError::Unsupported`), naming the scene; a `remove` is a no-op
   there. The other choice is to skip the LoRAs silently on videos, which hides a mistake.
3. **`presets` is not a theme.** The themes are the folders of `<username>/`, so the new
   `<username>/presets/` folder would show up in the theme picker, and a story written into it would
   sit among the presets. `Theme::try_from` must refuse `presets` (spec: `presets_is_not_a_theme`).
   Any story already under a theme `presets` would stop being read: there should be none.
4. **Names are slugs** (lowercase, digits, `_`, `-`), like themes: `zongli`, not `Zongli Genshin`.
   The name is the file name, so nothing else is safe in a key.
5. **One entry per LoRA file** in a preset (`PresetError::DuplicateLora`): `add x` and `remove x` in
   one preset contradict each other, and the order of the list would then matter.
6. **List gives names, not presets.** One `ls`, and each preset is read when picked (the list is a
   handful of names; reading all of them would be a GET each).
7. **A write is "last one wins"**, no version check. One user, one editor at a time.
8. **A LoRA of a preset is not checked against the workflow or the user's models** when applied.
   It is, when the scene is queued (`assert_loras`), and `LoraInput` already shows
   "can't be used with this workflow" on the scene.

## Clearing the LoRAs of a range

Not a preset: a preset's `remove` names one file, and "all of them" would have to be listed. It is
its own operation, with no server side: `Storyline::clear_loras(range) -> Result<usize, RangeError>`
(how many scenes had some), over `InferenceArgs::clear_loras() -> bool`. Videos are skipped, not
refused. The only failure is a range outside the storyline, and then nothing is touched. Nothing is
asked first (nothing is saved until Save). Frontend: `Doc::clear_loras` and the `ClearLoras` button
("Clear LoRAs (#3–#7)"), hidden on an image-to-video storyline.

**One range for the three buttons.** `QueueRange` keeps its own picked range today. Queue, Apply
preset and Clear LoRAs must act on the same one, or they could hit different scenes: the range
moves out of `QueueRange` into one signal on the page, handed to all three, and the scenes in it
are marked in the list. That changes live code (`QueueRange`), so it is step 5, not the skeleton.

Not decided, left for when it hurts: a preset that replaces the LoRAs instead of changing them
(`replace_loras: bool`, `#[serde(default)]`: clear, then apply). Today it is two clicks: Clear
LoRAs, then Apply preset.

## Not done, and why: `scene.loras` as a set

`T2I::loras` is still `Vec<String>`. `apply_loras` keeps it free of duplicates itself, so presets
don't need the set. Changing the type is possible, and I'd do it as its own step (below), because it
is not additive:

- it **changes what the chain looks like**: `Vec` is the order the user picked, and
  `comfyui.rs` chains the LoRAs in that order (`set_loras`). A `BTreeSet` chains them sorted by
  name. LoRA patches add up, so the result should hardly change, but it is not guaranteed bit for
  bit, and `LoraInput` would show the tags sorted, not in pick order. (`IndexSet` keeps the order,
  but is a new dependency for 8 items.)
- sites: `domain::storyboard::inference` (the field, its `skip_serializing_if`, the tests),
  `assert_loras` (takes `&[String]`; its "picked twice" check could not happen any more),
  `infras/diffusions/comfyui.rs` (`set_loras(&args.loras)`), `frontend/.../loras.rs` and
  `components/tag_input.rs` (`Vec<String>` in and out), and the literals in the tests of backend
  (5) and the frontend (`blank_draft`).
- the stored JSON does not change (an array reads as a set); stories that hold a duplicate would
  lose it on the next read.

## What is additive and safe (done)

`domain::storyboard::preset` (rewritten: it was a test-only type, used by nothing live),
`InferenceArgs::apply_loras`, `Storyline::apply` (new signature, body `todo!`; **nothing live
called it**), `dto::resources::presets`, `PresetRepository` + `HasPreset`, `S3PresetRepository`,
`usecases::preset::{list,read,write,delete}`, the four `AuthorizedRoute::Preset*` paths (declared,
**not routed**), `frontend::api::preset::PresetApi`, `frontend/.../templates/presets.rs` (not
mounted).

## Changed in existing code

- `Storyline::apply`: `(&mut self, Preset, RangeSlice) -> Result<(), RangeError>` became
  `(&mut self, &Preset, RangeSlice) -> Result<(), ApplyError>`, and **its body is `todo!` now**: it
  used to do the range and params part. Its six range tests are `#[ignore]`d with the rest, and are
  the spec for the part that has to come back (the old body is in git, `92a6b06`'s parent).
- `workflow::is_plain` is `pub(crate)` (for `PresetName`).
- `terraform/iam.tf`: removed the `PresetsReadWrite` statement: it granted DynamoDB on a
  `{stage}-presets` table that does not exist and, with S3, never will.

## Order of work (each step keeps the system working)

1. **Domain.** `PresetName` (`is_plain`), `file`/`from_file`, `Preset::validate`, `PresetError`'s
   `Display` and `From`, `InferenceArgs::{apply_loras, clear_loras}`, `Storyline::{apply, clear_loras}` (they share
   the range check), and `Theme::try_from`
   refusing `presets`. Un-ignore its tests. Nothing live calls any of it; safe on its own.
2. **Backend adapter and usecases.** `S3PresetRepository` (`key`, `presets_in`, the four calls;
   `get` maps a missing object to `NotFound`), the four `*Svc`. Un-ignore their tests. Not routed.
3. **Wire the api.** `ApiRepos` gets `HasPreset` (an `S3PresetRepository` over the same
   `S3Storage` the stories use: `bin/api/bootstrap/repo.rs`), and the four routes in
   `bin/api/routes/authorized.rs`. **Needs steps 1 and 2 done**: the constructor and the
   routes must not be `todo!` when this ships. Nothing in the frontend calls them yet.
4. **Frontend API and state.** `PresetApi`, `Presets`, `PresetForm`, `Doc::apply_preset`.
5. **Frontend UI.** `PresetPanel`, `ApplyPreset` and `ClearLoras`. First move the picked range out
   of `QueueRange` into one page signal (live code: `QueueRange` keeps working on it), then mount
   `ApplyPreset` and `ClearLoras` next to `<QueueRange>` in `StorylineView`, `PresetPanel` on the page, `presets.refresh()` when it opens, and remove the
   `#[allow(dead_code)]` on `mod presets`. **Needs 3 deployed** (`make api-deploy`).
6. **Optional, separate:** `scene.loras` as a set, per the note above.

## Open

- A preset can name a LoRA file the user has since deleted. `apply` copies it on; the scene's
  `LoraInput` flags it as one that can't be used. Shown in the panel too, as written in
  `PresetPanel`'s doc; whether it should be dropped on save is not decided.
- No rename in the API: a rename is a write under the new name and a delete of the old, from the
  frontend (`Presets::save`'s `old`). A crash between the two leaves both: harmless.
- Applying doesn't save the storyline, and there is no undo beyond not saving: the page's
  "unsaved changes" tag is the safety net.

## Categories (added after the first skeleton)

A preset is filed under a category: `characters/zongli`, `background/cybercity`. One level, no
deeper. Kept as `<username>/presets/<category>/<name>.json`.

- **Types** (`domain::storyboard::preset`): `PresetCategory` and `PresetName` (the same slug rule as
  a theme), `PresetId { category, name }` (ordered by category, then name; `file()` =
  `<category>/<name>.json`, `from_file` takes exactly that and nothing deeper), and
  `Preset { id, params, loras }`: `id` replaces `name`, nested like `Storyline.id`. The path is
  the authority.
- **Identity is the pair.** `characters/zongli` and `outfits/zongli` are two presets. Moving a
  preset to another category, or renaming it, is a write under the new id and a delete of the old
  one (`Presets::save`'s `old` is a `PresetId` now).
- **A category exists while it has a preset** (S3 has no empty folders). One is made by typing it
  in the form; the last preset deleted takes it away. A category is required.
- **List** is one recursive `ls` of `<username>/presets/`: `list(owner) -> Vec<PresetId>`, sorted
  by category, then name. Only exactly `presets/<category>/<name>.json` counts: a file straight in
  `presets/`, a deeper folder, a non-`.json`, a bad category or name is ignored.
- **Nothing was deployed**, so there is no migration of stored presets and no compatibility with
  the flat `presets/<name>.json` shape: it is simply not read any more.
- The reservation of `presets` as a theme is unchanged: the folder is still `presets/`.

Skeleton changes (everything else in the earlier commits keeps its code; the types and signatures
were changed, and these bodies are `todo!("presets: ...")` again, their specs `#[ignore]`d):
`PresetCategory::try_from`, `PresetId::{file, from_file, fmt}`, `S3PresetRepository::{key, list}`
and `presets_in`, and in the frontend `PresetForm::id`, `id_of_option`, `categories` and
`by_category`. `rg 'todo!\("presets'` lists them.

Left for the implementer: the pickers (`PresetPanel` and `ApplyPreset`) still list ids flat, as
`category/name`; they should use `by_category` for `<optgroup>`s. The form has a category field with
a `<datalist>` of the existing categories (`categories`).
