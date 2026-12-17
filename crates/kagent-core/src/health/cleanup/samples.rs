//! Fixtures of the CLIs' output. EVERY ONE of them is "from documentation, not recorded": written from the documented formats of
//! `docker`, `podman` and `ollama` (docs.docker.com format reference, `podman --help`, `ollama list`), not captured on a machine, and listed
//! as unverified in the report of the stage. A real recording replaces each when one is made.

/// docker: `images --filter dangling=true --format '{{json .}}'` (from documentation, not recorded).
pub const DOCKER_IMAGES: &str = r#"{"Containers":"N/A","CreatedAt":"2026-10-01 10:00:00 +0200 CEST","CreatedSince":"2 months ago","Digest":"<none>","ID":"3f1e7c0d8a2b","Repository":"<none>","SharedSize":"N/A","Size":"1.24GB","Tag":"<none>","UniqueSize":"N/A","VirtualSize":"1.24GB"}
{"Containers":"N/A","CreatedAt":"2026-11-02 09:00:00 +0100 CET","CreatedSince":"4 weeks ago","Digest":"<none>","ID":"9a8b7c6d5e4f","Repository":"<none>","SharedSize":"N/A","Size":"312MB","Tag":"<none>","UniqueSize":"N/A","VirtualSize":"312MB"}
"#;

/// docker: `ps -a --format '{{json .}}'` (from documentation, not recorded). `9a8b7c6d5e4f` is used by `web`; `data` is mounted by `web`.
pub const DOCKER_PS_ALL: &str = r#"{"Command":"\"nginx\"","CreatedAt":"2026-12-01 08:00:00 +0100 CET","ID":"aaaaaaaaaaaa","Image":"9a8b7c6d5e4f","Labels":"","LocalVolumes":"1","Mounts":"data,/home/u/src","Names":"web","Networks":"bridge","Ports":"","RunningFor":"3 days ago","Size":"0B","State":"running","Status":"Up 3 days"}
{"Command":"\"job\"","CreatedAt":"2026-11-10 08:00:00 +0100 CET","ID":"c0ffee123456","Image":"app:1.0","Labels":"","LocalVolumes":"0","Mounts":"","Names":"old_job","Networks":"bridge","Ports":"","RunningFor":"3 weeks ago","Size":"0B","State":"exited","Status":"Exited (0) 3 weeks ago"}
"#;

/// docker: `ps -a --size --filter status=exited ... --format '{{json .}}'` (from documentation, not recorded); a name with a newline and an option-like id.
pub const DOCKER_PS_STOPPED: &str = r#"{"ID":"c0ffee123456","Image":"app:1.0","Names":"old_job","Size":"12.3kB (virtual 1.24GB)","State":"exited","Status":"Exited (0) 3 weeks ago"}
{"ID":"bbbbbbbbbbbb","Image":"app:2","Names":"evil\nname --force","Size":"0B (virtual 100MB)","State":"created","Status":"Created"}
{"ID":"dddddddddddd","Image":"app:3","Names":"running_one","Size":"1MB","State":"running","Status":"Up 2 hours"}
"#;

/// docker: `system df -v --format '{{json .}}'`, volumes part (from documentation, not recorded).
pub const DOCKER_DF_V: &str = r#"{"Images":[],"Containers":[],"Volumes":[{"Name":"pgdata","Driver":"local","Mountpoint":"/var/lib/docker/volumes/pgdata/_data","UsageData":{"RefCount":0,"Size":52428800}},{"Name":"data","Driver":"local","Mountpoint":"/var/lib/docker/volumes/data/_data","UsageData":{"RefCount":1,"Size":1024}},{"Name":"mystery","Driver":"local","Mountpoint":"/x","UsageData":{"RefCount":0,"Size":-1}},{"Name":"--all","Driver":"local","Mountpoint":"/y","UsageData":{"RefCount":0,"Size":10}}],"BuildCache":[]}
"#;

/// docker: `volume ls --filter dangling=true --format '{{json .}}'` (from documentation, not recorded).
pub const DOCKER_VOLUME_LS: &str = r#"{"Driver":"local","Labels":"","Links":"N/A","Mountpoint":"/var/lib/docker/volumes/pgdata/_data","Name":"pgdata","Scope":"local","Size":"N/A"}
"#;

/// docker: `system df --format '{{json .}}'` (from documentation, not recorded).
pub const DOCKER_DF: &str = r#"{"Active":"2","Reclaimable":"1.5GB (48%)","Size":"3.1GB","TotalCount":"5","Type":"Images"}
{"Active":"1","Reclaimable":"0B (0%)","Size":"1MB","TotalCount":"2","Type":"Containers"}
{"Active":"1","Reclaimable":"50MB (99%)","Size":"50MB","TotalCount":"2","Type":"Local Volumes"}
{"Active":"0","Reclaimable":"600MB","Size":"900MB","TotalCount":"30","Type":"Build Cache"}
"#;

/// podman: `images --format json` (a JSON array; from documentation, not recorded).
pub const PODMAN_IMAGES: &str = r#"[{"Id":"5f3a2b1c0d9e8f7a6b5c","Names":null,"Size":104857600,"Dangling":true,"Created":1760000000},{"Id":"1111111111112222","Names":["localhost/app:1"],"Size":5000,"Dangling":false}]"#;

/// podman: `ps -a --format json` (from documentation, not recorded).
pub const PODMAN_PS: &str = r#"[{"Id":"abcdef012345678","Names":["stopped_one"],"Image":"localhost/app:1","State":"exited","Mounts":["pvol"],"Size":2048},{"Id":"fedcba987654321","Names":["live"],"Image":"5f3a2b1c0d9e","State":"running","Mounts":[]}]"#;

/// podman: `volume ls --format json` (from documentation, not recorded).
pub const PODMAN_VOLUMES: &str = r#"[{"Name":"pvol","Driver":"local","Mountpoint":"/home/u/.local/share/containers/storage/volumes/pvol/_data"},{"Name":"unused","Driver":"local","Mountpoint":"/home/u/.local/share/containers/storage/volumes/unused/_data"}]"#;

/// `ollama list` (from documentation, not recorded).
pub const OLLAMA_LIST: &str = "NAME                         ID              SIZE      MODIFIED     \nqwen2.5:7b-instruct          845dbda0ea48    4.7 GB    2 weeks ago     \nllama3.2:latest              a80c4f17acd5    2.0 GB    3 months ago    \nhf.co/org/Name-GGUF:Q4_K_M   0123456789ab    5.1 GB    6 days ago      \n";
