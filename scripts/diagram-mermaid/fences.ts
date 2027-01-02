// Twelve fences in the way models write them (written by hand for this test, from documentation, not recorded from a model).
export const REALISTIC: readonly [string, string][] = [
  ["login flow", `flowchart TD
    A[Start] --> B{User logged in?}
    B -->|Yes| C[Show dashboard]
    B -->|No| D[Show login page]
    D --> E[Enter credentials]
    E --> F{Valid?}
    F -->|Yes| C
    F -->|No| D`],
  ["architecture", `graph LR
    subgraph Frontend
        UI[React UI]
        Plasmoid[Plasma widget]
    end
    subgraph Backend
        API[HTTP API]
        Agent[Agent loop]
        DB[(SQLite)]
    end
    UI -->|WebSocket| API
    Plasmoid --> API
    API --> Agent
    Agent --> DB
    classDef store fill:#f9f,stroke:#333;
    class DB store`],
  ["pipeline", `flowchart LR
    A[Commit] --> B[Build]
    B --> C[Unit tests]
    C --> D{Passed?}
    D -- Yes --> E([Deploy])
    D -- No --> F[Notify author]
    F -.-> A
    style E fill:#9f9`],
  ["decision with quotes", `flowchart TD
    start((Start)) --> check["Check disk space (df -h)"]
    check --> full{"More than 90%?"}
    full -- "yes" --> clean["Clean journal &amp; caches"]
    full -- "no" --> done((Done))
    clean --> done`],
  ["data flow", `%%{init: {'theme': 'neutral'}}%%
flowchart TB
    Client & Mobile --> LB[Load balancer]
    LB ==> S1[Server 1] & S2[Server 2]
    S1 & S2 --> Cache[(Redis)]
    S1 --x Legacy[Legacy service]`],
  ["states as a flow", `graph TD
    Idle --> Listening : wake word
    Listening --> Thinking
    Thinking --> Speaking
    Speaking --> Idle`],
  ["oauth", `sequenceDiagram
    autonumber
    participant U as User
    participant C as Client App
    participant A as Auth Server
    participant R as Resource Server
    U->>C: Click "Log in"
    C->>A: Authorization request
    A-->>U: Login page
    U->>A: Credentials
    A-->>C: Authorization code
    C->>A: Exchange code for token
    A-->>C: Access token
    C->>R: API call with token
    R-->>C: Protected data`],
  ["api with alt", `sequenceDiagram
    actor User
    User->>+API: POST /orders
    API->>+DB: Insert order
    alt Success
        DB-->>API: Order id
        API-->>User: 201 Created
    else Failure
        DB--xAPI: Constraint violation
        API-->>-User: 400 Bad Request
    end
    deactivate DB`],
  ["retry loop", `sequenceDiagram
    participant W as Worker
    participant Q as Queue
    loop Every 5 seconds
        W->>Q: Poll
        Q-->>W: Job or nothing
    end
    Note over W,Q: Jobs are retried 3 times
    opt Job failed
        W-)Q: Requeue
    end`],
  ["parallel", `sequenceDiagram
    title Startup
    Daemon->>Daemon: Load config
    par Start voice
        Daemon->>Voice: start()
    and Start watcher
        Daemon->>Watcher: start()
    end
    Note right of Watcher: Runs in the background`],
  ["tool approval", `sequenceDiagram
    participant M as Model
    participant K as KAgent
    participant O as Owner
    M->>K: tool call
    K->>K: assess risk
    critical Ask the owner
        K->>O: approval card
        O-->>K: Allow
    option Timeout
        K-->>M: refused
    end
    K-->>M: result`],
  ["dns", `flowchart TD
    A[Browser] -->|1. query| B(Resolver)
    B -->|2. ask| C{{Root server}}
    C -->|3. referral| B
    B --> D[TLD server]
    D --> E[Authoritative server]
    E -->|IP address| B
    B --> A`],
];
