// The state of market watch for the News and prices page: read on the page, and again when it asks (after a key).
import { getState } from "../../markets";
import { useLoad } from "../useLoad";

export const useMarketState = () => useLoad(() => getState(), []);
