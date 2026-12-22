// What the file lists say about reading a document (`FEATURE_RAG`). Pure functions, so tests
// check every rule without a browser.

import type { DocumentFailure, FileResponse } from "@copilot/contracts";

export type DocumentNote = {
  text: string;
  tone: "muted" | "warn" | "danger";
  /** Reading it again may help. */
  retry: boolean;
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

/** Whether `file` is still to be read, for a user who has documents read. */
export function isUnread(file: Pick<FileResponse, "mediaType" | "document">): boolean {
  return (
    isDocument(file.mediaType) && (file.document === null || file.document.state === "reading")
  );
}

/** The line under a document; `reads` is whether the user has documents read. */
export function documentNote(
  file: Pick<FileResponse, "mediaType" | "document" | "pageCount">,
  reads: boolean
): DocumentNote | null {
  if (!isDocument(file.mediaType)) return null;
  const { document } = file;
  if (!document) return reads ? { text: "Waiting to Be Read", tone: "muted", retry: false } : null;
  switch (document.state) {
    case "reading":
      return { text: "Reading...", tone: "muted", retry: false };
    case "failed":
      return { text: FAILURE_MAP[document.reason], tone: "danger", retry: reads };
    case "ready": {
      const { blankPages } = document;
      if (blankPages === 0) return { text: "Ready to Search", tone: "muted", retry: false };
      if (file.pageCount === null || blankPages >= file.pageCount) {
        return { text: "No text was found, for example in a scan.", tone: "warn", retry: false };
      }
      const pages = `${blankPages} of ${file.pageCount} pages have no text`;
      return { text: `Ready to Search, but ${pages}`, tone: "warn", retry: false };
    }
  }
}
