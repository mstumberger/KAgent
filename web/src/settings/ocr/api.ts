// The routes of local OCR (ocr.md section 10.4) and what they answer.
import { api, ApiError } from "../../api";

export type OcrEngineSetting = "auto" | "ocria" | "tesseract";
export type ImagesMode = "picture" | "textFirst" | "textOnly";
export type OcrPhase = "notInstalled" | "downloading" | "paused" | "installing" | "installed" | "failed";

export interface OcrDownload {
  state: "notInstalled" | "downloading" | "paused" | "failed" | "installed";
  progress: number | null;
  error: string | null;
}

export interface OcrView {
  engine: OcrEngineSetting;
  images: ImagesMode;
  /** Some engine is installed and the engine setting allows it. */
  canRead: boolean;
  ocria: {
    state: OcrPhase;
    installed: boolean;
    step: string | null;
    progress: number | null;
    error: string | null;
    sizeMb: number | null;
    /** The text of the model's LICENSE file, once it is on disk. */
    licence: string | null;
    licenceSummary: string;
    licenceUrl: string;
    /** A file of it the Move would bring from the old folder (models-folder.md section 13). */
    inOldFolder?: string | null;
  };
  tesseract: {
    installed: boolean;
    version: string | null;
    /** Slovenian can be read: KAgent's data or the system's. */
    slv: boolean;
    slvInSystem: boolean;
    tessdata: OcrDownload & { installed: boolean; sizeMb: number; inOldFolder?: string | null };
  };
}

export interface OcrPage {
  text: string;
  plain: string;
  engine: "ocria" | "tesseract";
  ms: number;
  lines: { text: string; bbox: number[]; confidence: number }[];
  lowConfidence: boolean;
  note?: string;
}

export const ENGINE_LABEL: Record<string, string> = { ocria: "OCRia-nano-1", tesseract: "Tesseract" };

export const ocrApi = {
  view: () => api.get<OcrView>("/api/ocr"),
  install: (what: "ocria" | "tessdata", licenceAccepted?: boolean) => api.post<{ what: string }>("/api/ocr/install", { what, licenceAccepted }),
  /** `GET /api/ocr/licence`: the full licence as plain text. Only the owner's click asks for it. */
  licence: () => api.get<{ text: string; source: "installed" | "huggingface" }>("/api/ocr/licence"),
  remove: (what: "ocria" | "tessdata") => api.del<void>(`/api/ocr/${what}`),
  /** `POST /api/ocr/read`: one image in the field `image`. */
  async read(file: File): Promise<OcrPage> {
    const form = new FormData();
    form.append("image", file, file.name || "image");
    const res = await fetch("/api/ocr/read", { method: "POST", headers: { Authorization: `Bearer ${localStorage.getItem("kagent.token") ?? ""}` }, body: form });
    const data = await res.json().catch(() => ({}));
    if (!res.ok) throw new ApiError(res.status, data?.error?.code ?? "unknown", data?.error?.message ?? res.statusText);
    return data as OcrPage;
  },
};
