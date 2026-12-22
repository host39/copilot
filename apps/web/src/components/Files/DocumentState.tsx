// How far reading a document is, under its name in a file list (loaded with the first document).

import type { FileResponse } from "@copilot/contracts";
import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { describeError } from "@web/api/errors";
import { fetchReading, readAgain } from "@web/api/routes/documents";
import { keys } from "@web/api/routes/keys";
import { documentNote, isUnread } from "@web/components/Files/documents";
import { useReadsDocuments } from "@web/hooks/useSwitches";

/** How often a document that is being read is asked about. */
const CHECK_MS = 2_000;

const TONE_CLASS_MAP = { muted: "text-muted", warn: "text-warn", danger: "text-danger" } as const;

/** The state of `file`, and Try Again after a failure. */
export function DocumentState({
  file,
  onChanged,
}: {
  file: FileResponse;
  onChanged: (file: FileResponse) => void;
}) {
  const note = documentNote(file, useReadsDocuments());
  const retry = useMutation({ mutationFn: () => readAgain(file.id), onSuccess: onChanged });
  if (!note) return null;
  return (
    <span role="status" className={`text-xs ${TONE_CLASS_MAP[note.tone]}`}>
      {retry.error ? describeError(retry.error).message : note.text}
      {note.retry ? (
        <button
          type="button"
          onClick={() => retry.mutate()}
          disabled={retry.isPending}
          aria-label={`Try to Read ${file.name} Again`}
          className="text-link ml-2 pointer-coarse:py-2"
        >
          Try Again
        </button>
      ) : null}
    </span>
  );
}

/** The state of a file attached to the message being written, asked for until it is read. */
export function AttachedDocument({ fileId }: { fileId: string }) {
  const client = useQueryClient();
  const reads = useReadsDocuments();
  const file = useQuery({
    queryKey: keys.fileReading(fileId),
    queryFn: ({ signal }) => fetchReading(fileId, signal),
    refetchInterval: ({ state }) =>
      reads && state.data && isUnread(state.data) ? CHECK_MS : false,
  });
  if (!file.data) return null;
  return (
    <DocumentState
      file={file.data}
      onChanged={(saved) => client.setQueryData(keys.fileReading(fileId), saved)}
    />
  );
}
