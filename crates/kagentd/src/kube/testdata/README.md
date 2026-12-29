# Fixtures of the kube tool

None of these files was recorded from a cluster or a real kubectl. Each stands for an output the documentation describes only in part.

| File | From |
|---|---|
| `pods.json` | written by hand; field paths from memory (`docs/specs/kubernetes.md` section 2, M5, M6), not recorded |
| `events.json` | written by hand; both shapes of an event from memory (M5), not recorded |
| `history.txt` | the columns of the Deployment page of kubernetes.io (F19), from documentation, not recorded |
| `top.txt` | columns from memory (M8), not recorded |

The owner records real ones with `scripts/kube-record.sh` against a throwaway cluster; they go to `recorded/` and replace these.
