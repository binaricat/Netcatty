import { createContext } from 'react';

export interface GlobalSessionSelectionContextValue {
  selectionMode: boolean;
  setSelectionMode: (active: boolean) => void;
}

export const GlobalSessionSelectionContext =
  createContext<GlobalSessionSelectionContextValue | null>(null);
