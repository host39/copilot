import type { EmbeddingResponse } from "@copilot/contracts";
import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { describeError } from "@web/api/errors";
import { confirmEmbedding, fetchEmbedding } from "@web/api/routes/documents";
import { keys } from "@web/api/routes/keys";
import { Badge } from "@web/components/Badge/Badge";
import Button from "@web/components/Button/Button";
import { cost } from "@web/components/Chat/details";
import { FormAlert } from "@web/components/Form/FormAlert";
import { QueryState } from "@web/components/Settings/QueryState";
import { plural, shortTokens } from "@web/routes/settings/format";

/** How often the work that is left is asked for while there is some. */
const CHECK_MS = 5_000;

/** The work that is left, in words: "3 files and 1 note left, about 12K tokens and $0.0012". */
export function workLeft({ files, notes, tokens, cost: price }: EmbeddingResponse): string {
  const left = [files > 0 && plural(files, "file"), notes > 0 && plural(notes, "note")];
  const texts = left.filter(Boolean).join(" and ");
  if (!texts) return "Every document and note is ready.";
  const estimate = `about ${shortTokens(tokens)} tokens${price > 0 ? ` and ${cost(price)}` : ""}`;
  return `${texts} left, ${estimate}`;
}

/** The embedding model, the work that is left for it, and Start for one that waits. */
export function EmbeddingCard({
  embedding,
  busy,
  onConfirm,
}: {
  embedding: EmbeddingResponse;
  busy: boolean;
  onConfirm: () => void;
}) {
  return (
    <div className="space-y-3 rounded-md border border-line px-4 py-3">
      <div>
        <p className="flex flex-wrap items-center gap-2 text-sm font-medium">
          <span className="break-all">{embedding.model}</span>
          {embedding.confirmed ? null : <Badge tone="warn">Waiting for You</Badge>}
          {embedding.error ? <Badge tone="danger">Not Working</Badge> : null}
        </p>
        <p className="text-sm text-muted">{workLeft(embedding)}</p>
      </div>
      {embedding.error ? <p className="text-sm text-danger">{embedding.error}</p> : null}
      {embedding.confirmed ? null : (
        <>
          <p className="text-sm">
            {`These texts go to ${embedding.service}. What another model prepared is deleted. Until you start it, search finds words only.`}
          </p>
          <Button onClick={onConfirm} busy={busy}>
            Start Using This Model
          </Button>
        </>
      )}
    </div>
  );
}

/** Settings, Providers: the model that lets search find documents and notes by meaning (administrators). */
export default function EmbeddingModel() {
  const client = useQueryClient();
  const embedding = useQuery({
    queryKey: keys.embedding,
    queryFn: ({ signal }) => fetchEmbedding(signal),
    refetchInterval: ({ state }) =>
      state.data && state.data.files + state.data.notes > 0 ? CHECK_MS : false,
  });
  const confirm = useMutation({
    mutationFn: confirmEmbedding,
    onSuccess: (saved) => client.setQueryData(keys.embedding, saved),
  });
  return (
    <section aria-labelledby="embedding-title" className="space-y-3">
      <div>
        <h2 id="embedding-title" className="text-base font-semibold">
          Search by Meaning
        </h2>
        <p className="text-sm text-muted">
          This model prepares documents and notes, so that search also finds what is said in other
          words.
        </p>
      </div>
      <QueryState query={embedding}>
        <FormAlert>{confirm.error ? describeError(confirm.error).message : null}</FormAlert>
        {embedding.data ? (
          <EmbeddingCard
            embedding={embedding.data}
            busy={confirm.isPending}
            onConfirm={() => confirm.mutate()}
          />
        ) : null}
      </QueryState>
    </section>
  );
}
