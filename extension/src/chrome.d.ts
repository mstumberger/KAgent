// The part of the extension API this extension uses, typed by hand: no `@types/chrome` is installed and none is added. It types `chrome` in
// Chrome and Brave and `browser` in Firefox alike: `src/shared/ext.ts` picks one (docs/specs/extension.md section 12.4).

declare const __DAEMON__: string;

declare namespace chrome {
  namespace runtime {
    const id: string;
    interface MessageSender {
      id?: string;
      tab?: { id?: number; url?: string };
      url?: string;
    }
    function sendMessage(message: unknown): Promise<unknown>;
    function getURL(path: string): string;
    function openOptionsPage(): Promise<void>;
    const onMessage: {
      addListener(cb: (message: unknown, sender: MessageSender, respond: (response?: unknown) => void) => boolean | void): void;
    };
    const onInstalled: { addListener(cb: () => void): void };
    const onStartup: { addListener(cb: () => void): void };
  }
  namespace storage {
    interface Area {
      get(keys?: string | string[] | null): Promise<Record<string, unknown>>;
      set(items: Record<string, unknown>): Promise<void>;
      remove(keys: string | string[]): Promise<void>;
    }
    const local: Area;
    const session: Area;
  }
  namespace tabs {
    interface Tab {
      id?: number;
      url?: string;
      title?: string;
      windowId?: number;
    }
    function sendMessage(tabId: number, message: unknown): Promise<unknown>;
    function create(props: { url: string }): Promise<Tab>;
    function query(q: { active?: boolean; currentWindow?: boolean }): Promise<Tab[]>;
  }
  namespace scripting {
    function executeScript(inj: { target: { tabId: number }; files: string[]; world?: "ISOLATED" | "MAIN" }): Promise<unknown[]>;
  }
  namespace contextMenus {
    type Context = "selection" | "link" | "image" | "page";
    interface OnClickData {
      menuItemId: string | number;
      selectionText?: string;
      linkUrl?: string;
      srcUrl?: string;
      pageUrl?: string;
    }
    function create(props: { id: string; title: string; contexts: Context[] }): void;
    function removeAll(): Promise<void>;
    const onClicked: { addListener(cb: (info: OnClickData, tab?: tabs.Tab) => void): void };
  }
  namespace action {
    function setBadgeText(d: { text: string }): Promise<void>;
    function setBadgeBackgroundColor(d: { color: string }): Promise<void>;
    const onClicked: { addListener(cb: (tab: tabs.Tab) => void): void };
  }
  namespace windows {
    function create(props: { url: string; type: "popup"; width: number; height: number }): Promise<unknown>;
  }
}
