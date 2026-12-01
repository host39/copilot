// Custom request headers that Settings forms send (tool servers and provider connections): the
// rows the header editor holds, the server's rules for names and values, and the map a request
// carries. Each form passes the names its server sets itself.

/** One custom header row of the form; `id` keeps React's keys stable while rows are removed. */
export type HeaderRow = { id: number; name: string; value: string };

/** The server's limits (core's `shared::headers`). */
export const HEADERS_MAX = 32;
const HEADER_NAME_MAX_BYTES = 256;
const HEADER_VALUE_MAX_BYTES = 4096;
const HEADERS_MAX_BYTES = 8192;

const bytes = (text: string) => new TextEncoder().encode(text).length;

/** An HTTP token (RFC 9110). */
const TOKEN = /^[A-Za-z0-9!#$%&'*+.^_`|~-]+$/;

/** Control characters other than tab (Rust's `char::is_control`, which the server uses). */
const CONTROL = /(?!\t)\p{Cc}/u;

/**
 * Why one header is refused, with the server's message, or `undefined`. `reserved` says whether
 * Copilot sets the (lowercase) name itself; `seen` holds the lowercase names before it.
 */
export function headerProblem(
  name: string,
  value: string,
  seen: ReadonlySet<string>,
  reserved: (lower: string) => boolean
): string | undefined {
  const lower = name.toLowerCase();
  if (bytes(name) > HEADER_NAME_MAX_BYTES) {
    return `Header names may be at most ${HEADER_NAME_MAX_BYTES} characters long.`;
  }
  if (!TOKEN.test(name)) {
    return "Header names may contain only letters, digits, and !#$%&'*+-.^_`|~.";
  }
  if (reserved(lower)) return `The ${name} header is set by Copilot.`;
  if (seen.has(lower)) return `The ${name} header is listed twice.`;
  if (value === "") return `Enter a value for the ${name} header.`;
  if (bytes(value) > HEADER_VALUE_MAX_BYTES) {
    return `The ${name} header may be at most ${HEADER_VALUE_MAX_BYTES} bytes long.`;
  }
  if (CONTROL.test(value)) return `The ${name} header must be a single line.`;
  return undefined;
}

/** Why the rows are refused, or `undefined`. Rows with neither a name nor a value are ignored. */
export function rowsProblem(
  rows: readonly HeaderRow[],
  reserved: (lower: string) => boolean
): string | undefined {
  const seen = new Set<string>();
  let total = 0;
  for (const row of rows) {
    const name = row.name.trim();
    const value = row.value.trim();
    if (name === "" && value === "") continue;
    const message = headerProblem(name, value, seen, reserved);
    if (message) return message;
    seen.add(name.toLowerCase());
    if (seen.size > HEADERS_MAX) return `Enter at most ${HEADERS_MAX} custom headers.`;
    total += bytes(name) + bytes(value);
    if (total > HEADERS_MAX_BYTES) {
      return `Custom headers may hold at most ${HEADERS_MAX_BYTES} bytes in all.`;
    }
  }
  return undefined;
}

/** The headers the rows make, names and values trimmed; rows without a name are left out. */
export function headerMap(rows: readonly HeaderRow[]): Record<string, string> {
  // No prototype, so a header named `__proto__` is kept like any other.
  const headers: Record<string, string> = Object.create(null);
  for (const row of rows) {
    const name = row.name.trim();
    if (name !== "") headers[name] = row.value.trim();
  }
  return headers;
}

/**
 * Headers a provider adapter sets itself (core's `ProviderHeaders::reserved`): the key headers,
 * the Anthropic API version, LiteLLM's tags (`x-litellm-tags`, from the connection's or the
 * chat's tags) and its request for the streamed cost (`x-litellm-include-cost-in-streaming-usage`,
 * sent to own servers), and what HTTP and the request body decide.
 */
const PROVIDER_RESERVED = new Set([
  "accept",
  "accept-encoding",
  "anthropic-version",
  "authorization",
  "connection",
  "content-encoding",
  "content-length",
  "content-type",
  "host",
  "keep-alive",
  "proxy-authorization",
  "te",
  "transfer-encoding",
  "upgrade",
  "x-api-key",
  "x-goog-api-key",
  "x-litellm-include-cost-in-streaming-usage",
  "x-litellm-tags",
]);

/** Whether a provider adapter sets the (lowercase) header name itself. */
export function providerReserved(lower: string): boolean {
  return PROVIDER_RESERVED.has(lower);
}
