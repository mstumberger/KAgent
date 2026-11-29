// The task file of a conversation ("Where it is", agent-loop.md E.5) read for the screen: the daemon writes it as markdown
// (`# Where it is`, `Goal:`, `Latest request:`, the sections Done, In progress, Left, Decisions and notes, Files touched).

export interface Where {
  goal: string;
  latest: string;
  done: string[];
  doing: string[];
  left: string[];
  notes: string[];
  files: string[];
}

const sectionKey = (title: string): keyof Where | null => {
  switch (title) {
    case "Done":
      return "done";
    case "In progress":
      return "doing";
    case "Left":
      return "left";
    case "Decisions and notes":
      return "notes";
    case "Files touched":
      return "files";
    default:
      return null;
  }
};

/** The parts of the file's text. A line that says "(nothing open)", "(none)" or "(no step yet)" is no item; the list of steps loses its number. */
export function parseWhere(text: string): Where {
  const out: Where = { goal: "", latest: "", done: [], doing: [], left: [], notes: [], files: [] };
  let section: keyof Where | null = null;
  for (const raw of text.split("\n")) {
    const line = raw.trim();
    if (line.startsWith("## ")) {
      section = sectionKey(line.slice(3));
    } else if (line.startsWith("Goal: ")) {
      out.goal = line.slice(6);
    } else if (line.startsWith("Latest request: ")) {
      out.latest = line.slice(16);
    } else if (section && section !== "goal" && section !== "latest" && line !== "") {
      const item = section === "done" ? line.replace(/^\d+\.\s*/, "").replace(/^-\s*/, "") : line.replace(/^-\s*/, "");
      if (!/^\((nothing open|none|no step yet)\)$/.test(item) && !/^\d+ earlier steps not listed$/.test(item)) out[section].push(item);
    }
  }
  return out;
}
