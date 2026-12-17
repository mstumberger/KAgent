/** A time of the daemon (RFC 3339) as the owner's locale shows it; `never` when there is none. */
export function when(iso: string | null, never = "never"): string {
  if (!iso) return never;
  const date = new Date(iso);
  return Number.isNaN(date.getTime()) ? iso : date.toLocaleString();
}
