//! Tuning values. Session, login-throttle, password, and
//! Argon2 values belong to rsauth.

/// Database reads a use case runs at once (`parallel-db-reads`: the pool holds 4 connections).
pub const MAX_PARALLEL_READS: usize = 4;

/// Default page size. A request may override it.
pub const DEFAULT_PAGE_SIZE: u32 = 25;

/// Connect timeout of every outbound connection (providers and MCP servers). Outbound clients
/// have no total timeout, because it would cut long streams; the idle timeouts below end a
/// response that stops sending.
pub const OUTBOUND_CONNECT_TIMEOUT_SECS: u64 = 10;
/// Longest silence in a provider response. Reasoning models may think for minutes before the
/// first byte.
pub const PROVIDER_IDLE_TIMEOUT_SECS: u64 = 300;
/// A whole request for something a provider's server may not have (a LiteLLM proxy's
/// deployments, llama.cpp's properties): a slower answer counts as none.
pub const API_PROBE_TIMEOUT_SECS: u64 = 5;
/// Timeout of one MCP tool call.
pub const MCP_CALL_TIMEOUT_SECS: u64 = 60;
/// Longest silence in an MCP response: a call never outlives its timeout anyway.
pub const MCP_IDLE_TIMEOUT_SECS: u64 = MCP_CALL_TIMEOUT_SECS;
/// Tool result text kept for the model and for storage.
pub const MCP_RESULT_MAX_BYTES: usize = 65_536;
/// Largest MCP response (JSON body or SSE event) the client accepts.
pub const MCP_RESPONSE_MAX_BYTES: usize = 4_194_304;
/// One MCP connection attempt, lifecycle included (`server/discover`, `initialize`, or both).
pub const MCP_CONNECT_TIMEOUT_SECS: u64 = 15;
/// A whole MCP tool listing: connecting, every page, and closing.
pub const MCP_LIST_TIMEOUT_SECS: u64 = 30;
/// Closing an MCP connection (a legacy session's `DELETE`).
pub const MCP_CLOSE_TIMEOUT_SECS: u64 = 5;
/// `tools/list` pages read in one listing.
pub const MCP_LIST_MAX_PAGES: usize = 16;
/// Tools one server may list. Providers accept far fewer per request; the cap bounds the work
/// a hostile server's listing can cause.
pub const MCP_TOOLS_MAX: usize = 512;
/// After a failed listing, a turn lists that server again only after this long (its stale list,
/// if any, is used meanwhile), so a server that is down slows at most one turn every few minutes.
pub const TOOL_REFRESH_BACKOFF_SECS: i64 = 300;
/// Tool list cache lifetime when the server sends no `ttlMs`.
pub const TOOL_CACHE_DEFAULT_TTL_SECS: u64 = 3_600;
/// Longest tool list cache lifetime, whatever `ttlMs` the server sends.
pub const TOOL_CACHE_MAX_TTL_SECS: u64 = 86_400;
/// How long a tool server sign-in may take: its `state` and PKCE verifier are kept this long.
pub const SIGN_IN_FLOW_SECS: i64 = 600;
/// Wrong confirmation codes a held sign-in takes before it is dropped (the code has about 34
/// bits, and the held flow lives `SIGN_IN_FLOW_SECS`).
pub const SIGN_IN_CONFIRM_ATTEMPTS: u32 = 5;
/// An access token this close to its expiry counts as expired, so it is refreshed before a
/// request rather than failing in the middle of a run.
pub const TOKEN_EXPIRY_SKEW_SECS: i64 = 60;
/// One OAuth request (metadata, registration, or token), connecting included.
pub const OAUTH_TIMEOUT_SECS: u64 = 15;
/// Largest OAuth response (metadata, registration, or token) the client reads.
pub const OAUTH_RESPONSE_MAX_BYTES: usize = 65_536;
/// Longest pre-registered OAuth client id or secret a user may enter.
pub const OAUTH_CLIENT_MAX_CHARS: usize = 512;
/// How long a stdio tool server's process may take from its start to the end of the MCP
/// handshake; past it the process is killed. Longer than `MCP_CONNECT_TIMEOUT_SECS` because a
/// program may load a runtime first.
pub const MCP_STDIO_START_TIMEOUT_SECS: u64 = 30;
/// Longest stdio server program path an administrator may enter.
pub const STDIO_COMMAND_MAX_CHARS: usize = 1_024;
/// Arguments of a stdio server, and the longest one.
pub const STDIO_ARGS_MAX: usize = 64;
pub const STDIO_ARG_MAX_CHARS: usize = 4_096;
/// Environment variables of a stdio server, the longest name, and the longest value.
pub const STDIO_ENV_MAX: usize = 64;
pub const STDIO_ENV_NAME_MAX_CHARS: usize = 128;
pub const STDIO_ENV_VALUE_MAX_CHARS: usize = 8_192;
/// Longest working directory of a stdio server, relative to `MCP_STDIO_DIR`.
pub const STDIO_CWD_MAX_CHARS: usize = 255;
/// A stdio server's stderr goes to the log (`mcp.stdio.stderr`) one line at a time, each cut to
/// this many bytes, and at most `STDIO_STDERR_MAX_LINES` lines per process; the rest is read and
/// dropped, so a chatty process cannot fill the log or block on a full pipe.
pub const STDIO_STDERR_LINE_MAX_BYTES: usize = 1_024;
pub const STDIO_STDERR_MAX_LINES: usize = 200;
/// Longest name of the computer that runs a device tool server.
pub const DEVICE_NAME_MAX_CHARS: usize = 100;
/// Tool servers one device link may serve.
pub const DEVICE_LINK_SERVERS_MAX: usize = 64;
/// Device links a user may have open; one more ends the oldest.
pub const DEVICE_LINKS_PER_USER: usize = 8;
/// Device replies of one user read into memory at the same time; the next ones wait unread.
pub const DEVICE_REPLIES_PER_USER: usize = 4;
/// Provider rounds per turn before tool calls get `cancelled` results.
pub const MAX_TOOL_ROUNDS: u32 = 8;
/// An answer may stream text, reasoning, and tool calls of up to its output token limit times
/// `BYTES_PER_TOKEN` times this, and never more than `ANSWER_MAX_BYTES`; past that the engine
/// ends it as a bad response and keeps what streamed. Providers that ignore the limit cannot
/// grow one answer without bound.
pub const ANSWER_SLACK: u64 = 4;
pub const ANSWER_MAX_BYTES: u64 = 8 * 1_024 * 1_024;
/// Parts (text, reasoning, tool calls) of one answer.
pub const ANSWER_MAX_PARTS: usize = 256;
/// Sample rate of spoken reply audio: `pcm16` is 24 kHz mono 16-bit little-endian (OpenAI
/// Chat Completions audio output), which the saved WAV file states.
pub const AUDIO_OUT_SAMPLE_RATE: u32 = 24_000;
/// Spoken reply audio of one answer: five minutes of 24 kHz PCM16 (checked in P2.B against
/// OpenAI's `pcm16` output).
pub const AUDIO_OUT_MAX_BYTES: u64 = AUDIO_CLIP_MAX_SECS as u64 * AUDIO_OUT_SAMPLE_RATE as u64 * 2;
/// Images one answer may hold.
pub const IMAGE_OUT_MAX_BYTES: u64 = 32 * 1_024 * 1_024;
/// The largest event or body of an answer that may hold images, which come as base64.
pub const IMAGE_RESPONSE_MAX_BYTES: usize = 48 * 1_024 * 1_024;
/// Output token limit of a model without one: this, or a quarter of its context window when
/// that is smaller.
pub const DEFAULT_MAX_OUTPUT_TOKENS: u32 = 8_192;
/// The same for a model with `reasoning`: its reasoning tokens count against the limit (OpenAI
/// `max_completion_tokens`), so a high-effort answer needs more room.
pub const DEFAULT_REASONING_OUTPUT_TOKENS: u32 = 32_768;
/// Request size limits, as encoded bytes (base64 adds about 33%) and PDF pages. Rough values
/// until P2.B verifies each provider; Gemini's OpenAI-compatible endpoint takes less.
pub const REQUEST_MAX_BYTES: u64 = 32 * 1_024 * 1_024;
pub const GEMINI_REQUEST_MAX_BYTES: u64 = 20 * 1_024 * 1_024;
pub const REQUEST_MAX_PDF_PAGES: u32 = 100;
/// Voice and format of spoken replies (`audio_out` models with Speak replies on).
pub const AUDIO_OUT_VOICE: &str = "alloy";
pub const AUDIO_OUT_FORMAT: &str = "pcm16";
/// Live runs per user.
pub const MAX_ACTIVE_RUNS_PER_USER: usize = 3;
/// Uploads whose bodies are read at once, per user and in all (each is held in memory whole);
/// more wait their turn.
pub const UPLOADS_PER_USER: usize = 2;
pub const UPLOADS_AT_ONCE: usize = 4;
/// An upload body may take `UPLOAD_GRACE_SECS` plus one second per `UPLOAD_MIN_BYTES_PER_SEC`
/// it has sent so far: a client slower than that (or one that stops sending) is refused, so it
/// cannot hold an upload slot for long.
pub const UPLOAD_GRACE_SECS: u64 = 30;
pub const UPLOAD_MIN_BYTES_PER_SEC: u64 = 16 * 1_024;
/// File downloads sent at once, per user and in all; more wait their turn.
pub const DOWNLOADS_PER_USER: usize = 4;
pub const DOWNLOADS_AT_ONCE: usize = 32;
/// A download reads its file in pieces of this size, one query each.
pub const DOWNLOAD_CHUNK_BYTES: u64 = 512 * 1_024;
/// A download whose client takes no piece for this long ends, freeing its slot.
pub const DOWNLOAD_STALL_SECS: u64 = 60;
/// Longest wait for a request's headers once a connection is open.
pub const HEADER_READ_TIMEOUT_SECS: u64 = 30;
/// Scheduled runs that execute at once.
pub const MAX_SCHEDULED_RUNS: usize = 2;
/// Longest scheduled run (a fire or a Run now): past it the run is stopped and recorded as
/// failed, so its slot frees for other schedules.
pub const SCHEDULED_RUN_MAX_SECS: u64 = 30 * 60;
pub const SCHEDULER_TICK_SECS: u64 = 30;
/// A run that nobody recorded the end of counts as interrupted after this long.
pub const SCHEDULED_RUN_ABANDONED_SECS: u64 = SCHEDULED_RUN_MAX_SECS + 5 * 60;
/// How late a run may start before it counts as missed (`OnMissed`).
pub const SCHEDULE_MISSED_SECS: u64 = 60 * 60;
/// Shortest gap between two fires of a schedule.
pub const SCHEDULE_MIN_INTERVAL_MINUTES: u32 = 15;
/// Enabled schedules per user.
pub const MAX_SCHEDULES_PER_USER: u32 = 20;
/// Consecutive failed runs before a schedule disables itself.
pub const SCHEDULE_MAX_FAILURES: u32 = 3;
/// Personas, and chats, that a review can read.
pub const REVIEW_PICKS_MAX: usize = 50;
/// Chats that one run of a review reads at most, the ones used last first.
pub const REVIEW_CHATS_MAX: usize = 50;
/// The tokens that the chats may take in one run of a review.
pub const REVIEW_TOKENS_MIN: u32 = 1_000;
pub const REVIEW_TOKENS_MAX: u32 = 200_000;
/// Messages that notes cover go after this many days, unless the user chose others, or none.
pub const MESSAGE_DAYS: u32 = 90;
/// The days a user can choose.
pub const RETENTION_DAYS_MIN: u32 = 30;
pub const RETENTION_DAYS_MAX: u32 = 3_650;
/// The limits a user can set for the size of all threads, in megabytes.
pub const RETENTION_LIMIT_MB_MIN: u32 = 10;
pub const RETENTION_LIMIT_MB_MAX: u32 = 1_000_000;
/// How long new rules wait before they remove anything.
pub const RETENTION_NOTICE_DAYS: i64 = 7;
/// Threads used in this many days, and the messages of these days, stay whatever the limit for
/// the size.
pub const RETENTION_RECENT_DAYS: i64 = 7;
/// Hours between two runs of a user's rules.
pub const RETENTION_RUN_HOURS: i64 = 24;
/// The open threads whose names the main thread knows, those used last.
pub const OPEN_THREADS: u32 = 30;
/// The days the usage numbers go back, unless asked for others, and at most.
pub const STATISTICS_DAYS: u32 = 30;
pub const STATISTICS_DAYS_MAX: u32 = 365;
/// From this much of its model's context window on, a chat counts as close to its limit.
pub const STATISTICS_FULL_PERCENT: u32 = 80;
/// The tools and chats the usage numbers name.
pub const STATISTICS_ROWS: u32 = 10;
/// How often runs that are due are looked for, and for how many users at once.
pub const RETENTION_TICK_SECS: u64 = 60 * 60;
pub const RETENTION_USERS_PER_TICK: u32 = 1_000;
/// Time between two reads of every provider's model list.
pub const MODEL_REFRESH_SECS: u64 = 15 * 60;
/// The longest model list a refresh accepts.
pub const MAX_MODELS_PER_PROVIDER: usize = 2_000;
/// Longest model id a refresh accepts (remote display names are cut to `NAME_MAX_CHARS`).
pub const MODEL_ID_MAX_CHARS: usize = 256;
/// The turns a chat opens with, and that each look further back adds.
pub const MESSAGE_TURNS: usize = 20;
/// Chat titles are the first user message, cut to this many characters.
pub const TITLE_MAX_CHARS: usize = 60;
/// The most of a chat's messages that a request carries, in estimated tokens, and what a user may
/// choose instead. A smaller context window allows less. Without a limit of its own, a chat
/// that never ends would send a full window with every question.
pub const MESSAGE_TOKENS: u32 = 50_000;
pub const MESSAGE_TOKENS_MIN: u32 = 10_000;
pub const MESSAGE_TOKENS_MAX: u32 = 1_000_000;
/// A chat that fills more than this share of the room for its messages is summarized in the
/// background once it has been idle for `COMPACT_IDLE_SECS`, so the turn that would cross the
/// limit does not wait for it.
pub const COMPACT_SOFT_PERCENT: u64 = 75;
pub const COMPACT_IDLE_SECS: u64 = 60;
/// Background summaries written at once, so they never crowd a model server.
pub const COMPACT_AT_ONCE: usize = 2;
/// The share of the room for messages that the newest turns keep, word for word, after a
/// compaction. Half leaves room for as much again before the next one.
pub const COMPACT_KEEP_PERCENT: u64 = 50;
/// Longest summary, or an eighth of the context window when that is smaller.
pub const SUMMARY_MAX_TOKENS: u64 = 4_096;
/// What one summary request reads when the model's context window is unknown.
pub const SUMMARY_CHUNK_TOKENS: u64 = 32_000;
/// Requests of one compaction; what is left over is for the next one.
pub const SUMMARY_MAX_REQUESTS: usize = 16;
/// A thread closes once nobody used it for this long, and one that worked on a task of another
/// assistant this long after its answer: a follow-up often comes soon.
pub const CLOSE_AFTER_DAYS: i64 = 14;
pub const CLOSE_TASK_AFTER_HOURS: i64 = 24;
/// A closed thread can be restored for this many days. Then only its notes and files are left.
pub const CLOSED_DAYS: i64 = 7;
/// Threads closed, given their notes, and deleted, per tick at most.
pub const CLOSE_PER_TICK: u32 = 1_000;
/// Once a question is older than this, the turns older than `FOLD_KEEP_DAYS` are folded too,
/// however little of the context window is used, so that they have a note long before they may be
/// removed. The days between keep a chat that is used daily from being folded daily.
pub const FOLD_AFTER_DAYS: i64 = 14;
pub const FOLD_KEEP_DAYS: i64 = 7;
/// Chats with such questions that one run folds for a user.
pub const FOLD_CHATS_PER_RUN: u32 = 100;
/// Longest note, whoever wrote it, and how many a page lists.
pub const NOTE_MAX_CHARS: usize = 8_000;
pub const NOTES_PER_PAGE: u32 = 50;
/// How much of a tool result, and of a call's arguments, a summary request reads.
pub const SUMMARY_TOOL_MAX_CHARS: usize = 2_000;
/// Persona files above this share of the context window warn.
pub const CONTEXT_WARN_RATIO: f64 = 0.8;
/// Token estimates for persona files and context windows (rough, by design).
pub const TOKENS_PER_PDF_PAGE: u32 = 3_000;
pub const TOKENS_PER_IMAGE: u32 = 1_600;
pub const BYTES_PER_TOKEN: u64 = 4;
/// Audio, by how long it plays: Gemini documents 32 tokens per second, the most of the
/// providers that state a rate, so a clip never counts for less than it costs.
pub const TOKENS_PER_AUDIO_SECOND: u64 = 32;
/// Longest audio in a chat: a push-to-talk clip (the client stops recording there), any audio
/// file uploaded to a chat (refused past it), and a spoken reply (`AUDIO_OUT_MAX_BYTES`).
pub const AUDIO_CLIP_MAX_SECS: u32 = 300;
/// Sample rate the client records push-to-talk clips at (16 kHz mono PCM16 WAV).
pub const AUDIO_SAMPLE_RATE: u32 = 16_000;
pub const SSE_KEEP_ALIVE_SECS: u64 = 15;
/// A stream left open checks its session again this often, and ends once the session has ended
/// (signed out, revoked, expired, or the account disabled or deleted).
pub const SESSION_RECHECK_SECS: u64 = 60;
/// A `GET /api/events` stream ends after this long and the client connects again, so a session
/// signed out elsewhere stops receiving events within this time.
pub const EVENTS_STREAM_MAX_SECS: u64 = 900;
/// Run streams (the turn routes and `GET /api/chats/{id}/stream`) and `GET /api/events` streams
/// a user may have open at once; opening one more ends the user's oldest.
pub const CHAT_STREAMS_PER_USER: usize = 16;
pub const EVENT_STREAMS_PER_USER: usize = 8;
/// What a run's replay buffer may hold across all its answers: their text, the 4 bytes that mark
/// where each merged delta ended, and the other events. Past it the run is stopped, so a provider
/// that streams tiny deltas through a long tool loop cannot grow one run without bound.
pub const RUN_BUFFER_MAX_BYTES: usize = 32 * 1_024 * 1_024;
/// On shutdown, live runs get this long to finish on their own; then they are cancelled and get
/// up to `SHUTDOWN_DRAIN_SECS` more to save their partial answers. Stopping a run (or deleting
/// its chat or persona) waits up to `SHUTDOWN_DRAIN_SECS` for it to save too.
pub const SHUTDOWN_GRACE_SECS: u64 = 5;
pub const SHUTDOWN_DRAIN_SECS: u64 = 10;
/// Then open connections, such as a slow download, are dropped so they cannot keep the process
/// alive.
pub const SHUTDOWN_LIMIT_SECS: u64 = SHUTDOWN_GRACE_SECS + SHUTDOWN_DRAIN_SECS + 5;

/// Defaults of `MAX_UPLOAD_MB` and `MAX_STORAGE_MB_PER_USER` (read by `AppConfig::parse`).
pub const DEFAULT_MAX_UPLOAD_MB: u64 = 25;
pub const DEFAULT_MAX_STORAGE_MB_PER_USER: u64 = 1_024;

/// Longest name of a provider, model, persona, schedule, or tool server.
pub const NAME_MAX_CHARS: usize = 100;
/// Longest file name (display only).
pub const FILE_NAME_MAX_CHARS: usize = 255;

/// Longest memory, and how many a user, or one persona, keeps. Together they bound what the
/// memories add to a prompt.
pub const MEMORY_MAX_CHARS: usize = 500;
pub const MEMORIES_PER_LEVEL: usize = 50;
/// Proposed memories that may wait for the user, per level.
pub const PROPOSALS_PER_LEVEL: usize = 20;

/// A searchable piece of a text file, in characters, and how much of it the next piece repeats.
pub const CHUNK_CHARS: usize = 1_500;
pub const CHUNK_OVERLAP_CHARS: usize = 200;
/// How much of a Word file's heading a found piece names, in characters.
pub const HEADING_MAX_CHARS: usize = 200;
/// The largest document Copilot reads, and the most it takes from one.
pub const DOCUMENT_MAX_BYTES: u64 = 100 * 1_024 * 1_024;
pub const DOCUMENT_MAX_PAGES: usize = 5_000;
pub const DOCUMENT_TEXT_MAX_BYTES: usize = 16 * 1_024 * 1_024;
/// The XML one part of a Word file unpacks to.
pub const DOCUMENT_XML_MAX_BYTES: u64 = 128 * 1_024 * 1_024;
/// The address space, processor time, and time of the process that reads a document.
pub const DOCUMENT_READER_MEMORY_BYTES: u64 = 1_024 * 1_024 * 1_024;
pub const DOCUMENT_READER_CPU_SECS: u64 = 60;
pub const DOCUMENT_READER_TIMEOUT_SECS: u64 = 120;
/// How often the server looks for unread documents without being told, and how long it waits
/// after an error, at first and at most.
pub const DOCUMENT_CHECK_SECS: u64 = 5 * 60;
pub const DOCUMENT_RETRY_SECS: u64 = 5;

/// The longest side of the picture of a scanned page, in pixels: the first whose file is small
/// enough for every provider.
pub const SCAN_SIDES_PX: [u16; 3] = [1_600, 1_200, 800];
pub const SCAN_PICTURE_MAX_BYTES: usize = 3_500_000;
/// What a vision model may write for one page; a full page of small print takes about half.
pub const SCAN_OUTPUT_TOKENS: u32 = 4_096;
/// A document with more scanned pages waits for its user, unless the operator says otherwise.
pub const SCAN_MAX_PAGES: u32 = 20;
pub const SCAN_PROMPT: &str = "Write down all text on this page exactly as it stands, from top to \
     bottom, and tables row by row. Add nothing of your own. If the page has no text at all, write \
     only: NO TEXT";
/// The answer [`SCAN_PROMPT`] asks for when a page is blank, because a model cannot say nothing.
pub const SCAN_BLANK: &str = "NO TEXT";

/// How many texts one embedding request holds. Hosted services take 100 or more; a small local
/// machine needs a while for each.
pub const EMBEDDING_BATCH: usize = 32;
/// How often a rate-limited embedding request is sent, and the longest wait between two. A
/// service that asks for more gets an error instead, and the caller comes back later.
pub const EMBEDDING_ATTEMPTS: u32 = 3;
pub const EMBEDDING_WAIT_MAX_SECS: u64 = 20;

/// How long a search waits for the vector of its question. A local service may have to load the
/// model first.
pub const EMBEDDING_QUERY_SECS: u64 = 15;

/// The longest question the model may search with.
pub const SEARCH_QUERY_CHARS: usize = 1_000;
/// What one search gives the model.
pub const FILE_PASSAGES: u32 = 8;
/// How many pieces a search by word and one by meaning each give before they are merged.
pub const FILE_CANDIDATES: u32 = 40;
pub const CHAT_PASSAGES: u32 = 30;
pub const NOTE_PASSAGES: u32 = 10;
/// Longest text of one message in a search result, and of all of them.
pub const CHAT_PASSAGE_CHARS: usize = 2_000;
pub const CHAT_RESULT_CHARS: usize = 24_000;
/// Longest text of one note in a search result, and of all of them.
pub const NOTE_PASSAGE_CHARS: usize = 4_000;
pub const NOTE_RESULT_CHARS: usize = 12_000;
/// Chats a chat may name as the ones it reads.
pub const READABLE_CHATS_MAX: usize = 100;
/// Assistants and agents per user: a turn that may ask them lists each one.
pub const PERSONAS_MAX: usize = 100;
/// Longest text that says what a persona is for.
pub const PERSONA_PURPOSE_MAX_CHARS: usize = 300;
/// Longest answer of a specialist that goes back to the chat that asked; its own chat keeps all.
pub const SPECIALIST_ANSWER_CHARS: usize = 24_000;
/// Longest wait for a specialist's answer; past it the specialist is stopped.
pub const SPECIALIST_RUN_MAX_SECS: u64 = 15 * 60;

/// Marketplaces and repositories a user adds, repositories in a marketplace, and plugins in a
/// repository.
pub const PLUGIN_SOURCES_MAX: usize = 20;
pub const PLUGIN_REPOSITORIES_MAX: usize = 100;
pub const PLUGINS_PER_REPOSITORY: usize = 200;
/// Plugins one marketplace shows, over all its repositories.
pub const PLUGINS_PER_MARKETPLACE: usize = 1_000;
/// Largest marketplace file or repository manifest, and largest plugin file.
pub const PLUGIN_MANIFEST_BYTES: usize = 512 * 1024;
pub const PLUGIN_FILE_BYTES: usize = 256 * 1024;
/// Largest WebAssembly module of a plugin, and how many a user installs: the server keeps a copy
/// of each.
pub const PLUGIN_MODULE_BYTES: usize = 4 * 1_024 * 1_024;
pub const PLUGIN_MODULES_MAX: usize = 20;
/// Hosts and tools of one module, and the JSON of all its tools. A chat with the plugin on sends
/// them with every request.
pub const PLUGIN_HOSTS_MAX: usize = 16;
pub const PLUGIN_SECRETS_MAX: usize = 8;
pub const PLUGIN_TOOLS_MAX: usize = 64;
pub const PLUGIN_TOOLS_BYTES: usize = 64 * 1_024;
/// Installed plugins per user: a turn lists every skill and workflow that is on.
pub const PLUGINS_MAX: usize = 100;
/// Installed rules per user, and the longest: together they bound what rules add to a prompt.
pub const PLUGIN_RULES_MAX: usize = 20;
pub const PLUGIN_RULE_MAX_CHARS: usize = 4_000;
pub const PLUGIN_TEXT_MAX_CHARS: usize = 40_000;
pub const PLUGIN_DESCRIPTION_MAX_CHARS: usize = 1_024;
