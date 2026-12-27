/** Model names suggested for Claude Code (coders.md section 3.2): from documentation, not tried. Suggestions only, any name of the
 * allowed shape may be typed. The one list of them is models.json, which the daemon reads too. */
import list from "./models.json";

export const CODER_MODELS: string[] = list.suggested;
