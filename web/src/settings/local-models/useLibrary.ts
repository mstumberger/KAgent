// GET /api/local-models/library: the model files. While a model of the router loads, its status is read again every 2 s
// (local-models.md section 13.7): the router sends no event.
import { useEffect } from "react";
import { useLoad } from "../useLoad";
import { libraryApi } from "./library-api";
import { useDownloadsEnded, useEvent, useOffload, useShown } from "./live";

export function useLibrary() {
  const offload = useOffload();
  const load = useLoad(() => libraryApi.view(offload), [offload]);
  const [lib, patch] = useShown(load.data);
  useEvent((ev) => {
    if (ev.type === "localModelsChanged" && ev.pulls.length === 0) load.reload();
  });
  useDownloadsEnded(load.reload);
  const loading = lib?.files.some((f) => f.router?.status === "loading") ?? false;
  useEffect(() => {
    if (!loading) return;
    const t = window.setInterval(() => {
      void libraryApi.view(offload).then(
        (files) => patch(() => files),
        () => undefined,
      );
    }, 2000);
    return () => {
      window.clearInterval(t);
    };
  }, [loading, offload, patch]);
  return { lib, load };
}
