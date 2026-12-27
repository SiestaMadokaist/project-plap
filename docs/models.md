# Models

A workflow has **model slots** (a checkpoint or diffusion model) and may take **LoRAs**. Each pick has to be one of your models, with the slot's `loader` and `family`.

## Where your list comes from

```mermaid
flowchart TD
    civ["Civitai version ID"] -->|"Models page: save"| saved[("saved_models")]
    hand["users table, models<br/>(kept by hand)"] --> drop{"a LoRA?"}
    drop -->|yes| ignored["not read"]
    drop -->|no| merged["your models"]
    saved --> usable{"has a file name<br/>and a family?"}
    usable -->|no| hidden["not offered yet"]
    usable -->|yes| merged
    merged --> dropdown["Storyboard pickers<br/>saved first"]
    merged --> check["check before queue or call"]
```

- **LoRAs** come from saved models only.
- **Checkpoints and diffusion models** come from both. The dropdown marks each `(saved)` or `(legacy)`. Models that are not on Civitai can only be kept by hand for now.
- A model that is in both places is listed once, as saved.
- A saved model is listed whether or not the running box has downloaded it. Push it from the Models page first.

## What is kept for a saved model

| Field | Where it comes from |
|---|---|
| name, base model, size | Civitai |
| folder | the model's type and base model. It decides the loader: `loras` is `lora`, `diffusion_models` is `unet`, `checkpoints` is `checkpoint` |
| file name | Civitai's own, the same on every box |
| family | guessed from the base model (`Anima` is `anima`), correctable with the **Family** button |
| page | the model's page on Civitai |

Saving a model again reads Civitai again and keeps the family you set. One saved before a field existed gets it this way.

Because every box keeps Civitai's file name, two versions with the same file name replace each other.

## Downloading onto a box

```mermaid
sequenceDiagram
    participant F as Models page
    participant A as api
    participant Q as agent_commands
    participant W as Worker
    participant C as Civitai

    F->>A: queue the download
    A->>Q: command
    W->>A: POST /hq/work/next (external)
    A->>C: resolve the version
    A-->>W: a fresh signed URL
    W->>C: download into models/<folder>/
    W->>A: POST /hq/work/finish
```

`worker-trusted` reads the same queue directly and downloads with its own Civitai key.
