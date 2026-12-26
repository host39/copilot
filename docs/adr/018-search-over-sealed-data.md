# ADR-018: Search over Sealed Text and Vectors

## Status

Accepted for the server storage change in [#144](https://github.com/host39/copilot/issues/144). This changes the search design in [ADR-009](./009-memories-and-search.md) and [ADR-012](./012-optional-rag.md). The separate private mode in [ADR-013](./013-encrypted-accounts.md) stays on Linux and Android.

## Context

A database copy must reveal neither message text nor a searchable representation of it. PostgreSQL currently ranks text with full-text indexes and compares vectors with pgvector. Storing either representation alongside sealed data would defeat part of the protection. A user still needs to find a chat by a prefix and retrieve a relevant passage even when it shares no words with the question.

## Decision

**Scan one authorized account in bounded pages on the server.** Keep text projections and vectors sealed at rest. Apply owner, scope, model, visibility, time and revision filters before reading ciphertext. Enforce them again when fetching winners. Open only the fields needed for ranking, one row at a time. Keep a bounded set of best scores and IDs, then fetch the winning text for snippets. Never pass opened content back to SQL for ranking, spill it to disk, log it or retain an unbounded account cache.

Start with at most 256 records or 2 MiB of sealed projections per page, whichever comes first. Handle a larger permitted row alone. Bound active scans across requests, stop cancelled work and preserve stable ordering across page boundaries. Keep the existing per-route eligibility, scoring, tie order, result limits and lexical/semantic merge. File term weights may require a second pass for document frequencies. Preserve the stored half precision of embeddings and compare every eligible vector by cosine similarity. Messages have no embeddings.

## Evidence

Run the [standalone fixture](../../scripts/tests/sealed-search/src/main.rs) from the repository root. It has a separate lockfile, uses the [RSAuth sealer at the approved revision](https://github.com/atb00ker/rsauth/blob/68a58c14bc71dd66b7f7b8119aa9f83aa028c8f4/docs/integration.md#encryption-at-rest) and generates only synthetic rows in memory.

```sh
cargo run --release --locked --manifest-path scripts/tests/sealed-search/Cargo.toml
```

Measured on one thread of an AMD EPYC 9V74, Linux x86-64, Rust 1.101.0, default release settings, four CPU equivalents and 16 GiB available to the container. Each size has three independent corpora plus 16 matching rows belonging to another account per corpus. No request may return another account’s row. Each query runs once in a first pass and three more times with alternating order of the strategies. Times are wall-clock milliseconds per query. First is the first-pass mean with the fixture already resident. Warm p50 and p95 use nearest ranks over 36 word queries or 24 vector queries per cell.

- **Words** use 12 queries over 128, 512 and 2,048 byte messages in a 70/25/5 mix. They include common and rare prefixes, multiple terms, punctuation in messages, digits, accents and misses. All prefixes must match. The synthetic scorer counts matches and keeps 20 results. The keyed variant builds distinct prefixes up to four characters per row using RSAuth’s lookup hash over account ID and prefix. It opens the shortest matching posting list and checks every full prefix.
- **Vectors** use eight queries over 1,536-dimensional half-precision embeddings per corpus, retaining 10 notes or 40 file chunks. The keyed variant visits matching word labels first and then all remaining rows. Each query has two tied best results outside the word matches. Both variants must find the expected first ID with the appropriate tie order.

| Corpus | Rows | Scan first | Scan p50 | Scan p95 | Keyed first | Keyed p50 | Keyed p95 |
| --- | --- | --- | --- | --- | --- | --- | --- |
| Messages | 10,000 | 42.96 | 38.19 | 79.16 | 14.79 | 4.14 | 48.60 |
| Notes | 10,000 | 128.48 | 71.49 | 427.43 | 95.13 | 72.02 | 88.79 |
| File chunks | 10,000 | 129.28 | 72.63 | 192.28 | 93.31 | 76.48 | 166.24 |
| Messages | 100,000 | 401.88 | 378.29 | 488.46 | 146.44 | 38.78 | 455.89 |
| Notes | 100,000 | 833.32 | 882.80 | 1314.82 | 750.81 | 872.71 | 1341.01 |
| File chunks | 100,000 | 865.09 | 827.91 | 1377.44 | 871.21 | 817.13 | 1439.35 |

The scan met the budgets below at both sizes. At 100,000 messages keyed prefixes saved 340 ms at the median but only 33 ms at p95. They could not exclude any vectors without changing the result. Those savings do not justify retaining a record of shared terms.

**Acceptance budgets.** For the same synthetic workload on this class of host, target warm p95 under 250 ms for 10,000 messages and 1 s for 100,000. For notes and file chunks separately target 500 ms and 2 s. Require identical ordered results and zero foreign rows. These are engineering budgets for the search stage of #144. Check the integrated path against them before rollout and report database and model time separately. Keep measurements opt-in so CI scheduling noise cannot fail routine tests.

The word index opened an average of 2,980 rows at 10,000 and 29,849 at 100,000. Building it from the sealed projections took 0.77 s and 12.10 s. At 100,000 it required 8,610,956 postings. The hashes and packed 64-bit row IDs alone took 69,077,437 bytes, compared with 36,906,672 bytes of sealed message projections. Both counts include the extra account. An in-memory map also needs buckets, capacities and allocation overhead. For vectors the one-label index is deliberately cheap. It changes visitation order only.

**Correctness and memory.** Both strategies returned identical ordered IDs and scores on all paired queries. Each vector search opened every eligible row. Restricting it to word matches would miss the first result on every semantic query by construction. The fixture retains ciphertext and the comparison index in memory. Per query it borrows posting lists, opens one row at a time (largest sealed row 2,097 bytes of text or 3,121 bytes of vector data) and retains at most 41 score/ID slots including insertion space. At 1,536 dimensions the vector, half-precision decoding array, expanded values and query together occupy 18,432 bytes, plus 656 bytes for those slots. These payload counts exclude allocator and library overhead. Linux reported about 306 MiB of resident memory during the larger vector runs, including the complete synthetic corpus. The production design reads only a page at a time.

**Limits.** This measures application work against resident ciphertext. It excludes PostgreSQL, storage and network traffic, actual cold I/O, embedding generation, snippets, concurrency and writes. The simplified tokenization and score do not establish parity with PostgreSQL’s parser, `ts_rank` or `ts_rank_cd`. Each corpus represents an already scoped, current model. Shared-host scheduling and the small sample affect the tail. Compare strategies on the same host before relying on small differences.

## Consequences

- A copied database has no term postings, plaintext full-text index or exposed vectors. Search needs no second durable index to synchronize or rebuild during key rotation.
- CPU and read traffic grow with eligible rows. A 100,000-vector scan reads about 312 MB of sealed values. Apply all safe scope filters first. Revisit a capped, evictable in-process cache only if measured request latency requires it. Include invalidation on edits, deletions, model changes, access changes and private-mode transitions in that evaluation.
- Before replacing the old queries, use isolated synthetic SQL fixtures as the reference for ordered results, ties and snippets. Cover title priority, ended chats, message prefixes, retrieval OR queries and file weights, note and memory substring filters, correction dates, scope, model changes, empty results and cross-account isolation. Compare the complete sealed path on the same data, including database transfer and concurrent requests.

## Alternatives Considered

| Alternative | Reason to decline |
| --- | --- |
| Store keyed word prefixes | Faster for selective queries, but common terms still require many opens. Repeated terms and their frequencies remain visible within each account. RSAuth recommends lookup hashes for random codes. Rebuilding and maintaining postings adds substantial storage and work. |
| Shortlist vectors by word matches | Excludes valid semantic results. Visiting the shortlist and then every other vector preserves recall but saves no openings. |
| Decode a whole account at once | Memory scales with history and concurrent requests. A bounded scan can compute the same ranking. |

## References

- [Copilot #144](https://github.com/host39/copilot/issues/144)
- [RSAuth ADR-028](https://github.com/atb00ker/rsauth/blob/68a58c14bc71dd66b7f7b8119aa9f83aa028c8f4/docs/adr/028-server-side-encryption.md)
