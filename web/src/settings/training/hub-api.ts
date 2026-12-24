// The routes of the download of a training dataset from the Hugging Face Hub (docs/specs/datasets.md sections 3 and 11) and what they answer.
// Everything that comes from the Hub through the daemon is untrusted data: the page shows it as text and nothing else.
import { api } from "../../api";

export type Source = "repo" | "parquet";
export type Gated = "no" | "auto" | "manual";
export type ItemState = "downloading" | "preparing" | "needsPrepare" | "ready" | "failed" | "cancelled";

export interface CardFacts {
  prettyName?: string | null;
  licence: string[];
  licenceName?: string | null;
  /** Text, never a link. */
  licenceLink?: string | null;
  languages: string[];
  tasks: string[];
  sizeCategories: string[];
  tags: string[];
  gated: Gated;
  private: boolean;
}

export interface SplitView {
  config: string;
  split: string;
  rows?: number | null;
  bytesParquet?: number | null;
  columns?: number | null;
}

export interface Feature {
  name: string;
  kind: string;
}

export interface Cell {
  text: string;
  cut: boolean;
}

export interface RowsView {
  config: string;
  split: string;
  columns: string[];
  rows: Cell[][];
  truncated: boolean;
}

export interface ViewerView {
  state: "ok" | "none" | "pending";
  reason?: string | null;
  retryAfterS?: number | null;
  splits: SplitView[];
  features: Feature[];
  /** The sizes are lower bounds ("at least"). */
  partial: boolean;
}

export interface HubFile {
  path: string;
  size: number;
  sha256?: string | null;
  blob?: string | null;
  format: "parquet" | "jsonl" | "json";
  config?: string | null;
  split?: string | null;
}

export interface SourceView {
  files: HubFile[];
  totalBytes: number;
}

export interface NotOffered {
  path: string;
  size: number;
  reason: string;
}

export interface Mapping {
  instruction: string;
  solution: string;
  tests?: string | null;
  explanation?: string | null;
}

export interface Preview {
  previewId: string;
  /** The dataset's page, built by the daemon from the checked id: the only address the page links to. */
  url: string;
  repo: string;
  revision: string;
  /** The gated sentence: shown first, and no download is offered. */
  gatedText: string | null;
  card: CardFacts;
  readme: { text: string; cut: boolean } | null;
  viewer: ViewerView;
  firstRows: RowsView | null;
  rowsReason: string | null;
  repoFiles: SourceView;
  parquetFiles: SourceView | null;
  notOffered: NotOffered[];
  notOfferedCount: number;
  listingCut: boolean;
  mappingGuess: Mapping;
  freeBytes: number | null;
  modelsDir: string;
  viewerCalls: number;
}

/** A split's rows, or the viewer's own answer when it gave none. */
export type RowsAnswer = RowsView | { viewer: ViewerView };

export interface ItemFile {
  path: string;
  kind: "data" | "card" | "licence";
  size: number;
  doneBytes: number;
  /** "done", "gone", or the state of the file's download row ("queued", "downloading", "verifying", "paused", "failed"). */
  state: string;
  downloadId: string;
}

export interface Item {
  key: string;
  repo: string;
  revision: string;
  source: Source;
  folder: string;
  files: ItemFile[];
  mapping: Mapping;
  cardLicence: string[];
  licence: string | null;
  state: ItemState;
  error: string | null;
  rows: number | null;
  dropped: number | null;
  datasetId: string | null;
  note?: string | null;
  createdAt: string;
}

export interface Limits {
  maxFiles: number;
  maxTotalGb: number;
  warnGb: number;
  maxFileGb: number;
}

export interface ItemList {
  items: Item[];
  limits: Limits;
}

/** The body of a download: exactly these five keys. */
export interface DownloadBody {
  previewId: string;
  source: Source;
  files: string[];
  mapping: Mapping;
  licenceRead: boolean;
}

const base = "/api/training/hub";

export const hubApi = {
  preview: (repo: string) => api.post<Preview>(`${base}/preview`, { repo }),
  rows: (previewId: string, config: string, split: string) => api.post<RowsAnswer>(`${base}/preview/rows`, { previewId, config, split }),
  list: () => api.get<ItemList>(`${base}/datasets`),
  download: (body: DownloadBody) => api.post<{ item: Item }>(`${base}/datasets`, body),
  cancel: (key: string) => api.post<void>(`${base}/datasets/${encodeURIComponent(key)}/cancel`),
  prepare: (key: string) => api.post<{ key: string }>(`${base}/datasets/${encodeURIComponent(key)}/prepare`),
  remove: (key: string) => api.del<{ leftInPlace: string[] }>(`${base}/datasets/${encodeURIComponent(key)}`),
};

/** A byte count in words (the daemon sends bytes). */
export function bytes(n: number): string {
  if (n >= 1024 ** 3) return `${(n / 1024 ** 3).toFixed(1)} GB`;
  if (n >= 1024 ** 2) return `${(n / 1024 ** 2).toFixed(1)} MB`;
  if (n >= 1024) return `${(n / 1024).toFixed(1)} KB`;
  return `${n} B`;
}

/** The only address the page links to: the dataset's page on the Hub for an id of the checked shape. Anything else is shown as text. */
export function datasetLink(url: string): string | null {
  return /^https:\/\/huggingface\.co\/datasets\/[A-Za-z0-9._-]+\/[A-Za-z0-9._-]+$/.test(url) ? url : null;
}

export const isRows = (a: RowsAnswer): a is RowsView => "columns" in a;
