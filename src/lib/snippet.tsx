import type { ReactNode } from "react";

// Must match SNIPPET_MARK_OPEN / SNIPPET_MARK_CLOSE in src-tauri/src/db/mod.rs.
const MARK_OPEN = "\uE000";
const MARK_CLOSE = "\uE001";

/** Render an FTS snippet as text nodes plus <mark> elements; session text is never parsed as HTML. */
export function renderSnippet(snippet: string): ReactNode[] {
  const nodes: ReactNode[] = [];
  let rest = snippet;
  let key = 0;
  while (rest.length > 0) {
    const open = rest.indexOf(MARK_OPEN);
    if (open === -1) break;
    const close = rest.indexOf(MARK_CLOSE, open + 1);
    if (close === -1) break;
    if (open > 0) nodes.push(rest.slice(0, open));
    nodes.push(<mark key={key++}>{rest.slice(open + 1, close)}</mark>);
    rest = rest.slice(close + 1);
  }
  const tail = rest.split(MARK_OPEN).join("").split(MARK_CLOSE).join("");
  if (tail) nodes.push(tail);
  return nodes;
}
