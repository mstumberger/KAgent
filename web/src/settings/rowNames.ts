// The names a `Row` or a `Field` gives to the controls under it (ui-settings.md section 4): the id of its label and of its hint.
// A control with no `aria-label` of its own is named by the label; every one is described by the hint.
import { createContext, useContext } from "react";

export interface RowNames {
  labelId?: string;
  hintId?: string;
}

/** `{}` is the default, and what a popup or a dialog opened from inside a row provides again. */
export const RowNamesContext = createContext<RowNames>({});

export const useRowNames = (): RowNames => useContext(RowNamesContext);
