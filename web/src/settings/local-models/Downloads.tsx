// "Download from Hugging Face" (local-models.md section 11): one named file of a Hub repository. Nothing starts without the
// click on Download; what is coming down is in "Downloading" above.
import { useState } from "react";
import { GroupCard, Row } from "../ui";

export default function Downloads({ busy, onStart }: { busy: boolean; onStart: (repo: string, file: string) => void }) {
  const [repo, setRepo] = useState("");
  const [file, setFile] = useState("");
  const ready = repo.trim() !== "" && file.trim() !== "";
  return (
    <GroupCard title="Download from Hugging Face" description="One named .gguf file of a repository, into your models folder. It resumes after an interruption, is checked against the checksum the Hub publishes, and nothing starts until you press Download.">
      <Row label="Repository" hint="author/name, as on huggingface.co" stacked>
        <input type="text" aria-label="Repository" placeholder="unsloth/Qwen3-Coder-30B-A3B-Instruct-GGUF" value={repo} onChange={(e) => setRepo(e.target.value)} />
      </Row>
      <Row label="File" hint="The exact name of one file in it" stacked>
        <div className="lm-dir">
          <input type="text" aria-label="File" placeholder="Qwen3-Coder-30B-A3B-Instruct-Q4_K_M.gguf" value={file} onChange={(e) => setFile(e.target.value)} />
          <button
            type="button"
            className="primary"
            disabled={busy || !ready}
            onClick={() => {
              onStart(repo.trim(), file.trim());
              setFile("");
            }}
          >
            Download
          </button>
        </div>
      </Row>
    </GroupCard>
  );
}
