// Free-library tabs (Poly Haven, ambientCG). Placeholder until the tab UI lands.
import type { LibraryKey } from "./api";

export function renderFreeTab(_lib: LibraryKey, host: HTMLElement, _toast: (m: string) => void): void {
  const p = document.createElement("p");
  p.className = "empty";
  p.textContent = "Coming soon";
  host.replaceChildren(p);
}

/** A free-library download ended: the tab re-reads what's on disk. */
export function onFreeJobEnded(): void {}
