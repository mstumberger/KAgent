import { lazy, Suspense, useEffect, useState, useSyncExternalStore } from "react";
import { api, captureToken, initialSection, initialSession, initialView } from "./api";
import { startRouter } from "./router/router";
import { openSession, refreshSessions, useStore } from "./store";
import Sidebar from "./components/Sidebar";
import { init } from "./storeEvents";
import { installDiagnostics } from "./diag";
import ResizeEdges from "./components/ResizeEdges";
import ErrorBoundary from "./components/ErrorBoundary";
import Toasts from "./components/Toasts";
import WinBar, { WindowControlsContext, type WindowControls } from "./components/WinBar";
import { useNarrow } from "./components/sidebar/useNarrow";
import SidePane from "./components/work/SidePane";
import { usePane } from "./components/work/state";
import { countRender } from "./perfCount";
import { voice } from "./voice/controller";
import { startIfAsked } from "./voice/listenStart";
import { isPref, readPref, storePref, subscribeSystemTheme, systemTheme, themeOf, type ThemePref } from "./theme";
import { isSkin, readSkin, storeSkin, type Skin } from "./skin";
import SettingsPage from "./settings/SettingsPage";
import Chat from "./views/Chat";
import System from "./views/System";
import Voice from "./views/Voice";
import Overlay from "./views/Overlay";
import Alerts from "./views/Alerts";
import Changes from "./views/Changes";
import Security from "./views/Security";
import Network from "./views/Network";
import Tasks from "./views/Tasks";
import Tickets from "./views/Tickets";
import Time from "./views/Time";
import Runs from "./views/runs";
import { postReady } from "./ready";
import { hostIsMaximized, hostMinimize, hostToggleMax, isTauriHost, markHost } from "./host";

// The Flows view loads at its first use, and its canvas library with it (flow-canvas.md section 3).
const Flows = lazy(() => import("./views/flows"));

/** Widget (compact) and full layout live in one page so voice survives the switch. */
function initialCompact(): boolean {
  const q = new URLSearchParams(location.search);
  return q.has("compact") || q.has("overlay");
}

function setCompactInUrl(compact: boolean) {
  const q = new URLSearchParams(location.search);
  q.delete("overlay");
  if (compact) q.set("compact", "");
  else q.delete("compact");
  const qs = q.toString().replace(/=(&|$)/g, "$1");
  history.replaceState(null, "", `${location.pathname}${qs ? `?${qs}` : ""}${location.hash}`);
}

export default function App() {
  const s = useStore();
  countRender("App");
  const pane = usePane();
  const narrow = useNarrow();
  const [compact, setCompact] = useState(initialCompact);
  // The main window maximized by the window manager, as the daemon last answered (shell.md section 10.9).
  const [maximized, setMaximized] = useState(false);
  const isApp = new URLSearchParams(location.search).has("app");
  // Local switch (from the daemon's `layout` command) vs. a click here, which also asks
  // the daemon to resize and pin the window.
  const applyLayout = (mode: string) => {
    const c = mode === "compact";
    setCompact(c);
    setCompactInUrl(c);
    if (c) setMaximized(false);
    if (!c) document.documentElement.classList.remove("overlay-mode");
  };
  // In the daemon's window the daemon changes the window first (it stays visible and frameless) and this page takes the layout when
  // the call is answered, a moment after the window changed size, so the two change together (shell.md sections 10.8, 10.9).
  const switchLayout = (mode: "compact" | "full") => {
    if (!isApp) {
      applyLayout(mode);
      return;
    }
    void api
      .post("/api/ui/window", { mode })
      .catch(() => {})
      .then(() => {
        applyLayout(mode);
        postReady(mode);
      });
  };
  useEffect(() => {
    const onLayout = (e: Event) => {
      const layout = String((e as CustomEvent).detail);
      applyLayout(layout);
      postReady(layout);
    };
    window.addEventListener("kagent-layout", onLayout);
    // On load only: a widget layout opened in a big window (restart) becomes the full
    // layout. Never while the user resizes (that once flipped layouts mid-drag).
    if (isApp && new URLSearchParams(location.search).has("compact") && window.innerWidth >= 720 && window.innerHeight >= 520) applyLayout("full");
    return () => {
      window.removeEventListener("kagent-layout", onLayout);
    };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);
  const tauri = isApp && isTauriHost();
  // With the Tauri host the page asks the host (five commands, host.ts); the window manager may also maximize it (a key, a snap), so the
  // state is read again whenever the window changes size. The corners are round only while it is not maximized.
  useEffect(() => {
    markHost(maximized);
  }, [maximized]);
  useEffect(() => {
    if (!tauri) return;
    const sync = () => void hostIsMaximized().then(setMaximized);
    sync();
    window.addEventListener("resize", sync);
    return () => {
      window.removeEventListener("resize", sync);
    };
  }, [tauri]);
  const toggleMax = () => {
    if (tauri) {
      void hostToggleMax().then(setMaximized);
      return;
    }
    void api
      .post<{ ok?: boolean; maximized?: boolean }>("/api/ui/window", { maximize: "toggle" })
      .then((r) => {
        if (r?.ok) setMaximized(!!r.maximized);
      })
      .catch(() => {});
  };
  const [token, setToken] = useState<string | null>(null);
  // Until the ticket is exchanged there is nothing to show; a refusal says why (shell.md section 10.4).
  const [gate, setGate] = useState<{ ready: boolean; refused?: string }>({ ready: false });
  // The owner's choice (auto by default) and the theme in use (theme.ts).
  const [pref, setPref] = useState<ThemePref>(readPref);
  // The skin (skin.ts): System Interface by default, KAgent the look before v0.0.3.
  const [skin, setSkin] = useState<Skin>(readSkin);
  const system = useSyncExternalStore(subscribeSystemTheme, systemTheme, systemTheme);
  const theme = themeOf(pref, system);

  useEffect(() => {
    void captureToken().then(({ token: t, refused }) => {
      setToken(t);
      setGate({ ready: true, refused });
      if (!t) return;
      // The address is the place the window opens at (shell.md section 2); before anything is read from the daemon.
      // The first real paint of the window: the daemon shows it then (shell.md section 10.8).
      postReady();
      startRouter({ view: initialView, section: initialSection, session: initialSession });
      init();
      installDiagnostics();
      void startIfAsked();
      voice.onSession((id) => void refreshSessions().then(() => openSession(id)));
    });
    const onTheme = (e: Event) => {
      const v = (e as CustomEvent).detail;
      if (isPref(v)) setPref(v);
    };
    const onSkin = (e: Event) => {
      const v = (e as CustomEvent).detail;
      if (isSkin(v)) setSkin(v);
    };
    window.addEventListener("kagent-theme", onTheme);
    window.addEventListener("kagent-skin", onSkin);
    return () => {
      window.removeEventListener("kagent-theme", onTheme);
      window.removeEventListener("kagent-skin", onSkin);
    };
  }, []);

  useEffect(() => {
    document.documentElement.dataset.theme = theme;
    document.documentElement.dataset.themePref = pref;
    document.documentElement.dataset.skin = skin;
    storePref(pref);
    storeSkin(skin);
  }, [theme, pref, skin]);

  if (token && compact) {
    return (
      <ErrorBoundary name="widget">
        <ResizeEdges />
        <Toasts compact />
        <Overlay onExpand={() => switchLayout("full")} onHide={() => void api.post("/api/ui/window", { mode: "hidden" })} />
      </ErrorBoundary>
    );
  }

  if (!token) {
    if (!gate.ready) return null;
    return (
      <div className="gate">
        <h1>KAgent</h1>
        <p role="alert">{gate.refused ?? "No token. Open KAgent from the tray (or run scripts/kagent-open.sh), or start the daemon first."}</p>
      </div>
    );
  }

  // The main window has no system frame (shell.md section 10.9): the page's window buttons (WinBar.tsx, one group at the
  // top right: in the strip of the view, or in the side pane's header while the pane is open) shrink, minimize, maximize and close it, and the
  // resize edges resize it. A tab and the widget have none.
  const win: WindowControls | null = isApp
    ? { shrink: () => switchLayout("compact"), close: () => void api.post("/api/ui/window", { mode: "hidden" }), maximized, toggleMax, minimize: tauri ? hostMinimize : () => void api.post("/api/ui/window", { minimize: true }) }
    : null;
  return (
    <WindowControlsContext.Provider value={win}>
    <div className="app">
      {isApp && !maximized && <ResizeEdges />}
      <div className="shell">
      <Sidebar />
      <main className={pane ? "with-pane" : ""}>
        <div className="view">
        {isApp && !(pane && !narrow) && <WinBar />}
        <ErrorBoundary key={s.view} name={s.view} resetKey={s.view === "settings" ? s.settingsSection : s.placeId}>
        {s.view === "chat" && <Chat />}
        {s.view === "voice" && <Voice />}
        {s.view === "tasks" && <Tasks />}
        {s.view === "tickets" && <Tickets />}
        {s.view === "time" && <Time />}
        {s.view === "runs" && <Runs />}
        {s.view === "flows" && (
          <Suspense fallback={<div role="status" aria-label="Flows is loading" />}>
            <Flows />
          </Suspense>
        )}
        {s.view === "alerts" && <Alerts />}
        {s.view === "changes" && <Changes />}
        {s.view === "security" && <Security />}
        {s.view === "network" && <Network />}
        {s.view === "settings" && <SettingsPage />}
        {s.view === "system" && <System />}
        </ErrorBoundary>
        </div>
        <SidePane />
      </main>
      </div>
      <Toasts />
    </div>
    </WindowControlsContext.Provider>
  );
}
