# Rented GPU boxes

A rented machine (dash, or any vendor over ssh) holds a **slot**: a row of the `workers` table for one engine (`rtx4090`, `b6000`, `h200`). How many rows an engine has is how many of it can run at once. Its worker token is good for that slot only.

## Setting one up

```mermaid
sequenceDiagram
    actor O as Owner
    participant A as api
    participant B as GPU box
    participant S as S3
    participant D as Discord

    O->>A: POST /hq/workers/init (profile, vendor, instance_id)
    A->>A: claim a slot, issue a token
    A->>B: ssh: fetch start.sh and run it in the background
    Note over A,B: the token and signed URLs go on stdin
    A-->>O: started
    B->>B: write the token
    B->>S: download scripts and files (signed URLs)
    B->>B: install each component
    B->>B: wait until ComfyUI answers
    alt it worked
        B->>A: POST /hq/work/report: ready
    else it failed
        B->>A: POST /hq/work/report: failed-init (step, file:line)
    end
    A->>D: the message
```

`started` means the script is running, not that the box is ready. Wait for the Discord message, or read `~/start.log` on the box. A box that dies or loses its network says nothing.

The setup scripts (`playground/setup/dash/`) are not in this repository. The API only needs the URL of `start.sh`.

## A slot's life

```mermaid
stateDiagram-v2
    [*] --> Terminated
    Terminated --> Starting: init or spawn claims it
    Starting --> Active: its machine was launched
    Starting --> Terminated: the setup could not be started
    Active --> Terminated: reset, or reaped (EC2)
    Active --> Active: renew (new generation and token)
```

| Call (owner only) | Does |
|---|---|
| `/hq/workers/init` | claims a slot and sets the machine up. Repeating it on the same machine keeps the slot and does not extend its lifetime |
| `/hq/workers/renew` | a full lifetime and a new token. The old token stops working at once, and nothing is reinstalled |
| `/hq/workers/reset` | frees slots. **It does not stop the machine** |
| `/hq/workers/list` | every slot |

> **The reaper only ends EC2 machines.** A rented dash or ssh box keeps billing until you stop it at the vendor.
