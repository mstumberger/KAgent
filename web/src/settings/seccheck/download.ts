// A download of an export (security-checks.md section 20.4). The route needs the owner's token, so the page fetches the bytes and hands
// them to the browser as a file, under the name the daemon gave.
import { ApiError } from "../../api";

export async function download(path: string): Promise<string> {
  const res = await fetch(path, { headers: { Authorization: `Bearer ${localStorage.getItem("kagent.token") ?? ""}` } });
  if (!res.ok) {
    const err = (await res.json().catch(() => ({})))?.error ?? {};
    throw new ApiError(res.status, err.code ?? "unknown", err.message ?? res.statusText);
  }
  const name = /filename="([A-Za-z0-9_.-]+)"/.exec(res.headers.get("content-disposition") ?? "")?.[1] ?? "kagent-security";
  const url = URL.createObjectURL(await res.blob());
  const link = document.createElement("a");
  link.href = url;
  link.download = name;
  link.click();
  setTimeout(() => {
    URL.revokeObjectURL(url);
  }, 30000);
  return name;
}
