// Every shared settings field on one page, against fakes, for scripts/test-settings-form-web.py. Not part of the product:
// the suite builds it by itself (ui-settings.md section 27). `?skin=si|kagent&theme=dark|light` choose the look.
import { StrictMode } from "react";
import { createRoot } from "react-dom/client";
import "@fontsource-variable/sora";
import "@fontsource-variable/nunito";
import "../src/index.css";
import "../src/settings/controls.css";
import "../src/settings/settings.css";
import Harness from "./Harness";

const query = new URLSearchParams(location.search);
document.documentElement.dataset.skin = query.get("skin") ?? "si";
document.documentElement.dataset.theme = query.get("theme") ?? "dark";

createRoot(document.getElementById("root")!).render(
  <StrictMode>
    <Harness />
  </StrictMode>,
);
