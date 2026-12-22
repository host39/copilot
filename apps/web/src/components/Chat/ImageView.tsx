import { useQuery } from "@tanstack/react-query";
import { fetchFileContent } from "@web/api/routes/files";
import { keys } from "@web/api/routes/keys";
import { FileChip } from "@web/components/Chat/FileChip";
import { saveBlob } from "@web/components/Files/save";
import { useObjectUrl } from "@web/hooks/useObjectUrl";
import { useEffect, useRef, useState } from "react";
import { LuDownload } from "react-icons/lu";

/** The box an image waits in. */
const WAITING =
  "flex h-48 w-64 max-w-full items-center justify-center rounded-md border border-line bg-raised text-sm text-muted";

/** Whether the element came near the screen once, so a long chat loads only the images looked at. */
function useNear<T extends Element>() {
  const ref = useRef<T>(null);
  const [near, setNear] = useState(false);
  useEffect(() => {
    if (near || !ref.current) return;
    const observer = new IntersectionObserver(
      (entries) => {
        if (entries.some((entry) => entry.isIntersecting)) setNear(true);
      },
      { rootMargin: "400px" }
    );
    observer.observe(ref.current);
    return () => observer.disconnect();
  }, [near]);
  return { ref, near };
}

/** An image the model is still drawing. */
export function Drawing() {
  return (
    <div className={WAITING}>
      <span className="animate-pulse">Drawing...</span>
    </div>
  );
}

/**
 * An image in a message with its download button. Its bytes come with the token, never through a
 * URL that carries it. One that cannot be shown is a file chip instead.
 */
export function ImageView({ fileId, name }: { fileId: string; name: string }) {
  const { ref, near } = useNear<HTMLDivElement>();
  const [broken, setBroken] = useState(false);
  const content = useQuery({
    queryKey: keys.fileContent(fileId),
    queryFn: ({ signal }) => fetchFileContent(fileId, signal),
    enabled: near,
    staleTime: Number.POSITIVE_INFINITY,
  });
  const url = useObjectUrl(content.data);
  if (content.isError || broken) return <FileChip fileId={fileId} name={name} />;
  return (
    <div ref={ref} className="group/image relative w-fit max-w-full">
      {url && content.data ? (
        <>
          <img
            src={url}
            alt={name}
            onError={() => setBroken(true)}
            className="max-h-96 max-w-full rounded-md border border-line"
          />
          <button
            type="button"
            onClick={() => void saveBlob(content.data, name).catch(() => setBroken(true))}
            aria-label={`Download ${name}`}
            title={`Download ${name}`}
            className="absolute top-2 right-2 inline-flex size-9 items-center justify-center rounded-md border border-line bg-canvas hover:bg-raised pointer-fine:opacity-0 pointer-fine:transition-opacity pointer-fine:group-focus-within/image:opacity-100 pointer-fine:group-hover/image:opacity-100"
          >
            <LuDownload aria-hidden />
          </button>
        </>
      ) : (
        <div className={WAITING}>Loading image...</div>
      )}
    </div>
  );
}
