// The downloads of the daemon: read once, then as its events say. A read that began before an event does not put the older
// list back over the event's.
import { useRef } from "react";
import { useLoad } from "../useLoad";
import { downloadsApi, type Download } from "./library-api";
import { useEvent, useShown } from "./live";

export function useDownloads() {
  const seq = useRef<{ reads: number; event: number; rows: Download[] }>({ reads: 0, event: 0, rows: [] });
  const load = useLoad(async () => {
    const my = ++seq.current.reads;
    const list = await downloadsApi.list();
    return my <= seq.current.event ? seq.current.rows : list;
  }, []);
  const [rows, patch] = useShown(load.data);
  useEvent((ev) => {
    if (ev.type !== "modelDownloadsChanged") return;
    seq.current.event = seq.current.reads;
    seq.current.rows = ev.downloads;
    patch(() => ev.downloads);
  });
  return { downloads: rows ?? NONE, load };
}

const NONE: Download[] = [];
