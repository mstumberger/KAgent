// The state of market watch for the settings page: read once, and again when the page asks (after a switch or a key).
import { useEffect, useState } from "react";
import { getState, type MarketState } from "../../markets";

export function useMarketState() {
  const [state, setState] = useState<MarketState | null>(null);
  const reload = () => void getState().then(setState);
  useEffect(() => {
    void getState().then(setState);
  }, []);
  return [state, reload] as const;
}
