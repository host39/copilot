// Every Copilot API route, relative to `/api` (see the spec's HTTP API section). rsauth's routes
// (`/auth/*`, `/admin/users*`) come from `authRoutes` in `@copilot/contracts`. The native apps
// answer what is below `/app` themselves: call it with `{ root: true }`.

import { authRoutes } from "@copilot/contracts";

const id = (value: string) => encodeURIComponent(value);

const API = {
  auth: authRoutes,

  app: "/app",
  appEncryption: "/app/encryption",
  appRecoveryKey: "/app/encryption/recovery-key",
  appKey: "/app/encryption/key",
  appUnlock: "/app/encryption/unlock",
  appTakeOver: "/app/encryption/take-over",
  appStayOn: "/app/encryption/stay-on",
  appBelieveOff: "/app/encryption/believe-off",
  appWays: "/app/encryption/ways",
  appWay: (wayId: string) => `/app/encryption/ways/${id(wayId)}`,
  appConnections: "/app/connections",
  appBackgroundModels: "/app/background-models",
  appConnection: (connectionId: string) => `/app/connections/${id(connectionId)}`,

  encryption: "/encryption",

  settings: "/settings",
  capabilities: "/capabilities",

  retention: "/retention",
  retentionPreview: "/retention/preview",

  statistics: "/statistics",

  providers: "/providers",
  providerAccess: (providerId: string) => `/providers/${id(providerId)}/access`,

  models: "/models",

  personas: "/personas",
  persona: (personaId: string) => `/personas/${id(personaId)}`,
  /** The main thread of an assistant with privileges. */
  personaThread: (personaId: string) => `/personas/${id(personaId)}/thread`,
  personaFiles: (personaId: string) => `/personas/${id(personaId)}/files`,
  personaAccess: (personaId: string) => `/personas/${id(personaId)}/access`,
  personaPlugins: (personaId: string) => `/personas/${id(personaId)}/plugins`,
  personaPlugin: (personaId: string, pluginId: string) =>
    `/personas/${id(personaId)}/plugins/${id(pluginId)}`,

  memories: "/memories",
  memory: (memoryId: string) => `/memories/${id(memoryId)}`,

  notes: "/notes",
  note: (noteId: string) => `/notes/${id(noteId)}`,

  pluginSources: "/plugin-sources",
  pluginSource: (sourceId: string) => `/plugin-sources/${id(sourceId)}`,
  pluginSourceRefresh: (sourceId: string) => `/plugin-sources/${id(sourceId)}/refresh`,
  plugins: "/plugins",
  pluginReview: "/plugins/review",
  plugin: (pluginId: string) => `/plugins/${id(pluginId)}`,
  pluginModule: (pluginId: string) => `/plugins/${id(pluginId)}/module`,
  pluginUpgrade: (pluginId: string) => `/plugins/${id(pluginId)}/upgrade`,

  file: (fileId: string) => `/files/${id(fileId)}`,
  fileMove: (fileId: string) => `/files/${id(fileId)}/move`,
  fileContent: (fileId: string) => `/files/${id(fileId)}/content`,
  fileReading: (fileId: string) => `/files/${id(fileId)}/reading`,
  fileScan: (fileId: string) => `/files/${id(fileId)}/scan`,
  filePassage: (fileId: string, part: number) => `/files/${id(fileId)}/passages/${part}`,

  embedding: "/embedding",
  embeddingConfirm: "/embedding/confirm",

  chats: "/chats",
  chat: (chatId: string) => `/chats/${id(chatId)}`,
  chatRead: (chatId: string) => `/chats/${id(chatId)}/read`,
  chatClose: (chatId: string) => `/chats/${id(chatId)}/close`,
  chatReopen: (chatId: string) => `/chats/${id(chatId)}/reopen`,
  chatFiles: (chatId: string) => `/chats/${id(chatId)}/files`,
  chatMessages: (chatId: string) => `/chats/${id(chatId)}/messages`,
  chatRegenerate: (chatId: string) => `/chats/${id(chatId)}/regenerate`,
  chatRetry: (chatId: string) => `/chats/${id(chatId)}/retry`,
  chatDecisions: (chatId: string, messageId: string) =>
    `/chats/${id(chatId)}/messages/${id(messageId)}/decisions`,
  chatStream: (chatId: string) => `/chats/${id(chatId)}/stream`,
  chatStop: (chatId: string) => `/chats/${id(chatId)}/stop`,
  chatFork: (chatId: string) => `/chats/${id(chatId)}/fork`,
  chatSummary: (chatId: string) => `/chats/${id(chatId)}/summary`,
  chatCompact: (chatId: string) => `/chats/${id(chatId)}/compact`,
  chatAccess: (chatId: string) => `/chats/${id(chatId)}/access`,
  chatMemories: (chatId: string) => `/chats/${id(chatId)}/memories`,
  chatMemory: (chatId: string, memoryId: string) => `/chats/${id(chatId)}/memories/${id(memoryId)}`,
  chatSaveInstructions: (chatId: string) => `/chats/${id(chatId)}/save-instructions`,

  search: "/search",

  toolServers: "/tool-servers",
  toolServer: (serverId: string) => `/tool-servers/${id(serverId)}`,
  toolServerTest: (serverId: string) => `/tool-servers/${id(serverId)}/test`,
  toolServerReview: (serverId: string) => `/tool-servers/${id(serverId)}/review`,
  toolServerSignIn: (serverId: string) => `/tool-servers/${id(serverId)}/oauth/start`,
  toolServerConfirm: (serverId: string) => `/tool-servers/${id(serverId)}/oauth/confirm`,
  toolServerSignOut: (serverId: string) => `/tool-servers/${id(serverId)}/oauth`,
  toolServerAccess: (serverId: string) => `/tool-servers/${id(serverId)}/access`,

  sharedToolServers: "/shared/tool-servers",
  sharedToolServer: (serverId: string) => `/shared/tool-servers/${id(serverId)}`,
  sharedCredentials: (serverId: string) => `/shared/tool-servers/${id(serverId)}/credentials`,
  sharedSignIn: (serverId: string) => `/shared/tool-servers/${id(serverId)}/oauth/start`,
  sharedConfirm: (serverId: string) => `/shared/tool-servers/${id(serverId)}/oauth/confirm`,
  sharedSignOut: (serverId: string) => `/shared/tool-servers/${id(serverId)}/oauth`,

  userAccess: (userId: string) => `/users/${id(userId)}/access`,

  schedules: "/schedules",
  schedule: (scheduleId: string) => `/schedules/${id(scheduleId)}`,
  scheduleRun: (scheduleId: string) => `/schedules/${id(scheduleId)}/run`,
  schedulePreview: "/schedules/preview",

  events: "/events",
  deviceLink: (serverIds: readonly string[]) => `/devices/link?servers=${serverIds.join(",")}`,
  deviceReplies: (linkId: string) => `/devices/links/${id(linkId)}/replies`,
} as const;

export default API;
