// What an answer cites, loaded with the first answer that has sources: the numbers in its text,
// the list under it, and the passage each opens.

import type { AnswerSource } from "@copilot/contracts";
import { useQuery } from "@tanstack/react-query";
import { describeError } from "@web/api/errors";
import { fetchPassage } from "@web/api/routes/documents";
import { keys } from "@web/api/routes/keys";
import { Markdown } from "@web/components/Chat/Markdown";
import { sourcePlace } from "@web/components/Chat/references";
import { Modal } from "@web/components/Dialog/Modal";
import { FormAlert } from "@web/components/Form/FormAlert";
import { marked, NUMBERS_TAG, placesOf, rehypeNumbers } from "@web/components/Sources/numbers";
import { PageLoading } from "@web/components/Suspense/PageLoading";
import { useMemo, useState } from "react";

function capital(text: string): string {
  return text.charAt(0).toUpperCase() + text.slice(1);
}

/** The passage behind a source, with its file and page. */
export function Passage({ source }: { source: AnswerSource }) {
  const passage = useQuery({
    queryKey: keys.passage(source.fileId, source.part),
    queryFn: ({ signal }) => fetchPassage(source.fileId, source.part, signal),
  });
  const place = sourcePlace(source);
  return (
    <div className="space-y-3">
      {place ? <p className="text-sm font-medium text-muted">{capital(place)}</p> : null}
      {source.scanned ? (
        <p className="text-sm text-warn">
          A model read this from a picture of the page. Check names and numbers in the file.
        </p>
      ) : null}
      {passage.isPending ? <PageLoading /> : null}
      <FormAlert>{passage.isError ? describeError(passage.error).message : null}</FormAlert>
      {passage.data ? (
        <p className="text-sm leading-relaxed break-words whitespace-pre-wrap">
          {passage.data.text}
        </p>
      ) : null}
    </div>
  );
}

function PassageDialog({ source, onClose }: { source: AnswerSource | null; onClose: () => void }) {
  return (
    <Modal open={source !== null} title={source?.name ?? ""} onClose={onClose}>
      {source ? <Passage source={source} /> : null}
    </Modal>
  );
}

/** "Source 1: manual.pdf, page 2". */
function sourceLabel(source: AnswerSource, place: number): string {
  return [`Source ${place + 1}: ${source.name}`, sourcePlace(source)].filter(Boolean).join(", ");
}

/** An answer's Markdown with a number for each source, which opens its passage. */
export function SourcedText({ text, sources }: { text: string; sources: AnswerSource[] }) {
  const [open, setOpen] = useState<AnswerSource | null>(null);
  const extension = useMemo(
    () => ({
      rehypePlugins: [rehypeNumbers],
      components: {
        [NUMBERS_TAG]: ({ title }: { title?: string }) => (
          <span className="whitespace-nowrap">
            {placesOf(title).map((place) => {
              const source = sources[place];
              return source ? (
                <button
                  key={place}
                  type="button"
                  onClick={() => setOpen(source)}
                  aria-label={sourceLabel(source, place)}
                  title={sourceLabel(source, place)}
                  className="source-number"
                >
                  {place + 1}
                </button>
              ) : null;
            })}
          </span>
        ),
      },
    }),
    [sources]
  );
  return (
    <>
      <Markdown extension={extension}>{marked(text, sources)}</Markdown>
      <PassageDialog source={open} onClose={() => setOpen(null)} />
    </>
  );
}

/** The numbered sources under an answer. */
export function SourceList({ sources }: { sources: AnswerSource[] }) {
  const [open, setOpen] = useState<AnswerSource | null>(null);
  return (
    <>
      <ol aria-label="Sources" className="flex flex-wrap items-center gap-1.5">
        {sources.map((source, place) => (
          <li key={source.reference} className="min-w-0">
            <button
              type="button"
              onClick={() => setOpen(source)}
              aria-label={sourceLabel(source, place)}
              className="chip"
            >
              <span className="text-muted">{place + 1}</span>
              <span className="truncate">{source.name}</span>
              {sourcePlace(source) ? (
                <span className="max-w-32 shrink-0 truncate text-muted">{sourcePlace(source)}</span>
              ) : null}
            </button>
          </li>
        ))}
      </ol>
      <PassageDialog source={open} onClose={() => setOpen(null)} />
    </>
  );
}
