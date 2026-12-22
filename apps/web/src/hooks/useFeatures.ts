import type { Features } from "@copilot/contracts";
import { useQuery } from "@tanstack/react-query";
import { keys } from "@web/api/routes/keys";
import { fetchCapabilities } from "@web/api/routes/tool-servers";

const NONE: Features = {
  memory: false,
  retrieval: false,
  rag: false,
  specialists: false,
  plugins: false,
};

/** What both the server and this bundle have; nothing while the server's answer is unknown. */
export function builtFeatures(server: Features | undefined): Features {
  if (!server) return NONE;
  return {
    memory: BUILD_MEMORY && server.memory,
    retrieval: BUILD_RETRIEVAL && server.retrieval,
    rag: BUILD_RETRIEVAL && BUILD_RAG && server.rag,
    specialists: BUILD_SPECIALISTS && server.specialists,
    plugins: BUILD_PLUGINS && server.plugins,
  };
}

/** The optional features whose screens show. */
export function useFeatures(): Features {
  const capabilities = useQuery({
    queryKey: keys.capabilities,
    queryFn: ({ signal }) => fetchCapabilities(signal),
  });
  return builtFeatures(capabilities.data?.features);
}
