// What the page says in its own words, and which field a refusal of the daemon is about. The daemon's sentences are shown as they are
// (remote.md section 4.4): only their place is chosen here; one that names no field stands under the Save button.
import type { RemoteView } from "./api";

/** The words the owner types for mode public (remote.md section 3.1). Shown to be read, never put into the field. */
export const ACKNOWLEDGEMENT = "I understand that anyone on the internet can reach this Gateway";

export type FieldName = "address" | "port" | "advertise" | "pairingAddress" | "pairingPort" | "publicAcknowledgement" | "certFile" | "keyFile";

/** `address:port`, an IPv6 address in brackets. */
export function endpoint(address: string, port: number | string): string {
  return `${address.includes(":") ? `[${address}]` : address}:${port}`;
}

/** The public warning (remote.md section 4.5), word for word. */
export function publicWarning(address: string, port: number | string): string {
  const at = address ? endpoint(address, port) : `<address>:${port}`;
  return `WARNING: remote access is PUBLIC. Anyone on the internet can reach this Gateway at ${at}. A single bug in it, in its TLS library or in KAgent is enough to hand this machine to a stranger. The address of your home is exposed to everyone who looks. Use mode vpn unless you have no other way.`;
}

/** The state in one sentence. */
export function stateSentence(view: RemoteView): string {
  const { settings, gateway } = view;
  if (gateway.state === "off") return "Remote access is off.";
  if (gateway.state === "running") return `Remote access is on in mode ${settings.mode} at ${endpoint(gateway.address ?? settings.address, gateway.port ?? settings.port)}.`;
  const what = gateway.state === "starting" ? "is starting" : gateway.state === "lost" ? "is not connected" : `did not start${gateway.status === null ? "" : ` (status ${gateway.status})`}`;
  if (settings.mode === "off") return `Remote access is off: the Gateway ${what}.`;
  return `Remote access is set to mode ${settings.mode} at ${endpoint(settings.address, settings.port)}, and the Gateway ${what}.`;
}

export function fieldOf(sentence: string, ports: { port: string; pairingPort: string }): FieldName | null {
  const taken = sentence.match(/^refused: port (\d+) is already used by /);
  if (taken) return taken[1] !== ports.port && taken[1] === ports.pairingPort ? "pairingPort" : "port";
  const table: [RegExp, FieldName][] = [
    [/^refused: the pairing address /, "pairingAddress"],
    [/publicAcknowledgement/, "publicAcknowledgement"],
    [/needs the address the phone connects to|cannot be read: advertise /, "advertise"],
    [/needs an address|is not an IP address|means every network|is this machine itself|is not an address the Gateway can use|is a public address|is a shared carrier/, "address"],
    [/cannot be read: pairingPort /, "pairingPort"],
    [/cannot be read: port /, "port"],
    [/cannot be read: certFile /, "certFile"],
    [/cannot be read: keyFile /, "keyFile"],
  ];
  return table.find(([pattern]) => pattern.test(sentence))?.[1] ?? null;
}

/** The refusal of a save that only lacks the Gateway key: the daemon says it when everything else passed. */
export const NO_KEY = /there is no Gateway key/;
