# Architecture

How the pieces fit. For what is deployed and how, see [infrastructure.md](infrastructure.md).

## The whole system

```mermaid
flowchart LR
    browser["Browser<br/>Leptos frontend"]

    subgraph aws["AWS"]
        api["api Lambda"]
        ws["ws Lambda"]
        cron["cron Lambda<br/>translations"]
        reaper["reaper Lambda"]
        ec2ctl["plap-ec2 Lambda"]
        ddb[("DynamoDB")]
        s3[("S3<br/>models, outputs")]
    end

    subgraph trusted["A machine you trust"]
        wt["worker-trusted"]
        comfy1["ComfyUI"]
    end

    subgraph rented["A rented GPU box"]
        we["worker-external"]
        comfy2["ComfyUI"]
    end

    civitai["Civitai"]
    discord["Discord"]

    browser -->|HTTPS| api
    browser <-->|websocket| ws
    browser -.->|direct| ollama["Ollama"]
    api --> ddb
    api --> s3
    api -->|push| browser
    api --> ec2ctl
    api -->|ssh setup| rented
    api --> civitai
    api --> discord
    wt --> ddb
    wt --> s3
    wt --> comfy1
    we -->|worker token| api
    we -->|signed URLs| s3
    we --> comfy2
    cron --> ddb
    reaper -->|ends idle EC2 machines| ec2ctl
    reaper --> ddb
```

The two workers differ in what they are trusted with:

| | `worker-trusted` | `worker-external` |
|---|---|---|
| Holds AWS keys | yes | no |
| Gets work from | the `agent_commands` table | `POST /hq/work/next` |
| Runs | every queued command | generation batches (images and video), and Civitai downloads |
| Uploads | [the same way](external-worker.md): through URLs the API signs | |

## Generating a file

```mermaid
sequenceDiagram
    actor U as You
    participant F as Frontend
    participant A as api
    participant Q as agent_commands
    participant W as Worker
    participant C as ComfyUI
    participant S as Output storage

    U->>F: Generate
    alt Queue
        F->>A: POST /agents/command/push/queue
        A->>A: check the workflow and each picked model
        A->>Q: one command for the batch
        W->>A: ask for work (external) or read the table (trusted)
        W->>C: one task at a time
    else Call (straight to the i2v server)
        F->>A: POST /agents/command/push/call
        A->>A: the same checks
        A->>C: every task
    end
    C-->>W: file in the watched folder
    W->>A: presign, with the proof in the file name
    A-->>W: signed URL
    A-->>F: websocket: newFile
    W->>S: PUT the file
```

A task that `worker-external` can't do is pushed to whoever queued it, and shown as a toast. The file name carries a proof of who asked for it, so a worker can't choose whose folder a file lands in. See [trusted-worker.md](trusted-worker.md).

## Backend layers

```mermaid
flowchart LR
    bin["src/bin/&lt;name&gt;<br/>routes and wiring"] --> usecases["application/usecases"]
    usecases --> ports["application/ports<br/>traits"]
    infras["infras<br/>DynamoDB, S3, HTTP, ssh"] -.->|implements| ports
    bin --> infras
    usecases --> domain["crates/domain<br/>types and rules"]
    usecases --> dto["crates/dto<br/>requests and responses"]
    frontend["crates/frontend"] --> dto
    frontend --> domain
```

The frontend and the API share `dto` and `domain`, so a change to a request shape fails to compile on both sides.

## Where data lives

| DynamoDB table (`<stage>-…`) | Holds |
|---|---|
| `users` | accounts, roles, models kept by hand |
| `saved_models` | each user's saved models |
| `agent_commands` | the work queue |
| `workers` | one row per GPU slot |
| `ws_connections` | open websockets |
| `translations`, `hot_reloads` | translations, and settings reread at run time |

Files (models, workflows, recipes, storylines, outputs) are in S3.
