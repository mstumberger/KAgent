// The title of the parent of the open sub-page, from the shell to the page's frame (`SectionPage`), so no
// page file names it. `null` on a page without a parent.
import { createContext } from "react";

export const ParentTitle = createContext<string | null>(null);
