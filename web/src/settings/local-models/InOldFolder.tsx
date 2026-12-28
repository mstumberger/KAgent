// A model file KAgent already has in the old folder (models-folder.md section 13): the Move brings it, so the card says so in place of
// Install, with a link to the Move card. The path is the daemon's data: shown as text, never as markup.

import { showView } from "../../store";

/** The daemon's words, the same as the start of its answer to an install while the file is there. */
export const IN_OLD_FOLDER = "in the old folder: Move brings it (nothing is downloaded)";

const LOCAL_MODELS = "#view=settings&section=local-models";

/** The Move is on Local models: scrolled to when it is on this page, else that page is opened. */
function toMove(e: React.MouseEvent<HTMLAnchorElement>) {
  e.preventDefault();
  const card = document.querySelector(".lm-move");
  if (card) card.scrollIntoView({ block: "start" });
  else showView("settings", "local-models");
}

export function InOldFolder({ what, from }: { what: string; from: string }) {
  return (
    <p className="hint lm-in-old-folder" data-in-old-folder="">
      {`${what} is ${IN_OLD_FOLDER}: `}
      <code>{from}</code>{" "}
      <a href={LOCAL_MODELS} onClick={toMove}>
        Open the Move
      </a>
    </p>
  );
}
