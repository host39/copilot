// TanStack Query keys. Keys are prefixes of each other where one change makes several answers
// stale: invalidating `providers` also refreshes every connection's access, and
// invalidating `chats` refreshes the sidebar's lists together with every open chat.

import type {
  ChatListQuery,
  MemoryListQuery,
  NoteListQuery,
  ProjectListQuery,
  ScheduleListQuery,
} from "@copilot/contracts";

/** The filters of a chat list (`GET /chats` without its cursor). */
export type ChatFilter = Omit<ChatListQuery, "cursor">;

export const keys = {
  sessions: ["auth", "sessions"] as const,
  settings: ["settings"] as const,
  /** What is removed after a time or above a size. */
  retention: ["retention"] as const,
  /** What the answers of the last `days` add up to. */
  statistics: (days: number) => ["statistics", days] as const,
  /** How the end-to-end encryption of the account stands. */
  encryption: ["encryption"] as const,
  /** The AI connections of an encrypted account. */
  connections: ["connections"] as const,
  /** The models that work on the documents of an encrypted account. */
  backgroundModels: ["background-models"] as const,
  /** What the server lets the caller do (`GET /capabilities`). */
  capabilities: ["capabilities"] as const,

  providers: ["providers"] as const,
  providerAccess: (providerId: string) => ["providers", providerId, "access"] as const,
  /** The model that searches documents by meaning. */
  embedding: ["embedding"] as const,
  /** The model picker (`GET /models`). */
  models: ["models"] as const,

  toolServers: ["tool-servers"] as const,
  toolServer: (serverId: string) => ["tool-servers", serverId] as const,

  /** What is shared with the caller (regular users). */
  sharedToolServers: ["shared", "tool-servers"] as const,
  sharedToolServer: (serverId: string) => ["shared", "tool-servers", serverId] as const,
  toolServerAccess: (serverId: string) => ["tool-servers", serverId, "access"] as const,
  /** What one user is granted; a prefix of nothing else. */
  userAccess: (userId: string) => ["admin", "users", userId, "access"] as const,

  users: ["admin", "users"] as const,
  /** Every account, for the Access sections' pickers (user ids are UUIDs, never `all`). */
  usersAll: ["admin", "users", "all"] as const,
  usersPage: (offset: number) => ["admin", "users", "page", offset] as const,
  user: (userId: string) => ["admin", "users", userId] as const,

  fileContent: (fileId: string) => ["files", fileId, "content"] as const,

  projects: ["projects"] as const,
  projectList: (query: ProjectListQuery) => ["projects", "list", query] as const,
  project: (projectId: string) => ["projects", projectId] as const,
  projectFiles: (projectId: string) => ["projects", projectId, "files"] as const,
  projectAccess: (projectId: string) => ["projects", projectId, "access"] as const,
  projectPlugins: (projectId: string) => ["projects", projectId, "plugins"] as const,

  /** How far reading a file attached to a message is. */
  fileReading: (fileId: string) => ["files", fileId, "reading"] as const,
  /** The passage behind a source of an answer. */
  passage: (fileId: string, part: number) => ["files", fileId, "passages", part] as const,

  /** The projects with a role; a project's name is in each. */
  specialists: ["specialists"] as const,

  memories: ["memories"] as const,
  memoryList: (query: MemoryListQuery) => ["memories", "list", query] as const,
  /** The memories of one chat, stale with every other memory. */
  chatMemories: (chatId: string) => ["memories", "chat", chatId] as const,

  notes: ["notes"] as const,
  noteList: (query: NoteListQuery) => ["notes", "list", query] as const,

  plugins: ["plugins"] as const,
  plugin: (pluginId: string) => ["plugins", pluginId] as const,
  pluginSources: ["plugin-sources"] as const,

  chats: ["chats"] as const,
  /** The pages of one chat list (an infinite query). Chat ids are UUIDs, never `list`, `runs`, `activity`, or `latest`. */
  chatList: (filter: ChatFilter) => ["chats", "list", filter] as const,
  /** The latest schedule runs, for the sidebar's unread count. */
  runs: ["chats", "runs"] as const,
  /** The latest chats specialists answer tasks in, for the sidebar's unread count. */
  activity: ["chats", "activity"] as const,
  /** The most recently updated chat, whose model a new chat starts with. */
  latestChat: ["chats", "latest"] as const,
  chat: (chatId: string) => ["chats", chatId] as const,
  chatMessages: (chatId: string) => ["chats", chatId, "messages"] as const,
  chatSummary: (chatId: string) => ["chats", chatId, "summary"] as const,
  chatAccess: (chatId: string) => ["chats", chatId, "access"] as const,

  search: (text: string) => ["search", text] as const,

  schedules: ["schedules"] as const,
  /** Schedule ids are UUIDs, never `list` or `preview`. */
  scheduleList: (query: ScheduleListQuery) => ["schedules", "list", query] as const,
  schedule: (scheduleId: string) => ["schedules", scheduleId] as const,
  schedulePreview: (cron: string, timezone: string) =>
    ["schedules", "preview", cron, timezone] as const,
} as const;
