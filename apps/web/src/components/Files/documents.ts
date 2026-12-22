// What the file lists say about reading a document (`FEATURE_RAG`). Pure functions, so tests
// check every rule without a browser.

import type { DocumentFailure, FileResponse, ScannedPages } from "@copilot/contracts";
import { cost } from "@web/components/Chat/details";

export type DocumentNote = {
  text: string;
  tone: "muted" | "warn" | "danger";
  /** What the user can do about it. */
  action: "retry" | "scan" | null;
};

const FAILURE_MAP: Record<DocumentFailure, string> = {
  damaged: "This file could not be read. It is damaged.",
  encrypted: "This file could not be read. It opens only with a password.",
  too_large: "This file is too large to be read.",
  too_complex: "Reading this file took too long.",
};

/** Whether the server reads files of this type. */
export function isDocument(mediaType: string): boolean {
  return mediaType === "application/pdf" || mediaType.endsWith("wordprocessingml.document");
}

/** Whether something of `file` is still to be read, for a user who has documents read. */
export function isUnread(file: Pick<FileResponse, "mediaType" | "document">): boolean {
  if (!isDocument(file.mediaType)) return false;
  const { document } = file;
  if (document?.state === "ready") return document.scans !== null && !document.scans.waiting;
  return document === null || document.state === "reading";
}

function count(pages: number): string {
  return pages === 1 ? "1 scanned page" : `${pages} scanned pages`;
}

/** What is left of the scanned pages, for a server with a model that reads them. */
function scansNote({ pages, waiting, cost: price }: ScannedPages): DocumentNote {
  if (!waiting) return { text: `Reading ${count(pages)}...`, tone: "muted", action: null };
  const estimate = price === null ? "" : `, about ${cost(price)}`;
  return { text: `${count(pages)} not read yet${estimate}`, tone: "warn", action: "scan" };
}

/** The line under a document; `reads` is whether the user has documents read. */
export function documentNote(
  file: Pick<FileResponse, "mediaType" | "document" | "pageCount">,
  reads: boolean
): DocumentNote | null {
  if (!isDocument(file.mediaType)) return null;
  const { document } = file;
  if (!document) return reads ? { text: "Waiting to Be Read", tone: "muted", action: null } : null;
  switch (document.state) {
    case "reading":
      return { text: "Reading...", tone: "muted", action: null };
    case "failed":
      return { text: FAILURE_MAP[document.reason], tone: "danger", action: reads ? "retry" : null };
    case "ready": {
      const { blankPages, scans } = document;
      if (scans && reads) return scansNote(scans);
      if (blankPages === 0) return { text: "Ready to Search", tone: "muted", action: null };
      if (file.pageCount === null || blankPages >= file.pageCount) {
        return { text: "No text was found, for example in a scan.", tone: "warn", action: null };
      }
      const pages = `${blankPages} of ${file.pageCount} pages have no text`;
      return { text: `Ready to Search, but ${pages}`, tone: "warn", action: null };
    }
  }
}
