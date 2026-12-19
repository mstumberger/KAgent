// The context menus (docs/specs/extension.md section 8.4): two entries for each of a selection, a link, an image and the page, and one
// to pick a part of the page.

import { ext } from "../shared/ext.ts";

export const IDS = {
  sendSelection: "send-selection",
  quickSelection: "quick-selection",
  sendLink: "send-link",
  quickLink: "quick-link",
  sendImage: "send-image",
  quickImage: "quick-image",
  sendPage: "send-page",
  quickPage: "quick-page",
  pick: "pick",
} as const;

export function make(): void {
  void ext.contextMenus.removeAll().then(() => {
    const entry = (id: string, title: string, context: chrome.contextMenus.Context): void => ext.contextMenus.create({ id, title, contexts: [context] });
    entry(IDS.sendSelection, "Send to KAgent", "selection");
    entry(IDS.quickSelection, "Quick ticket", "selection");
    entry(IDS.sendLink, "Send link to KAgent", "link");
    entry(IDS.quickLink, "Quick ticket for this link", "link");
    entry(IDS.sendImage, "Send image to KAgent", "image");
    entry(IDS.quickImage, "Quick ticket for this image", "image");
    entry(IDS.sendPage, "Send page to KAgent", "page");
    entry(IDS.quickPage, "Quick ticket for this page", "page");
    entry(IDS.pick, "Pick a part of the page for KAgent", "page");
  });
}
