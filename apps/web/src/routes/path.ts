// Every screen's path. The route table in `routes/index.tsx` maps each one to its page; links use
// `link` to fill in ids.

const path = {
  /** The first assistant (the default screen). */
  home: "/",
  chat: "/chats/:chatId",
  search: "/search",
  scheduled: "/scheduled",
  scheduleNew: "/scheduled/new",
  schedule: "/scheduled/:scheduleId",
  assistantNew: "/assistants/new",
  agentNew: "/agents/new",
  /** An assistant or an agent. */
  persona: "/assistants/:personaId",
  newThread: "/assistants/:personaId/new",
  personaSettings: "/assistants/:personaId/settings",
  /** What assistants and agents did for others. */
  activity: "/activity",

  settings: "/settings",
  account: "/settings/account",
  appearance: "/settings/appearance",
  instructions: "/settings/instructions",
  memory: "/settings/memory",
  notes: "/settings/notes",
  features: "/settings/features",
  usage: "/settings/usage",
  review: "/settings/review",
  retention: "/settings/retention",
  plugins: "/settings/plugins",
  pluginBrowse: "/settings/plugins/browse",
  pluginSources: "/settings/plugins/sources",
  devices: "/settings/devices",
  encryption: "/settings/encryption",
  connections: "/settings/connections",
  connectionNew: "/settings/connections/new",
  connection: "/settings/connections/:connectionId",
  providers: "/settings/providers",
  provider: "/settings/providers/:providerId",
  toolServers: "/settings/tools",
  toolServerNew: "/settings/tools/new",
  toolServer: "/settings/tools/:serverId",
  users: "/settings/users",
  userNew: "/settings/users/new",
  user: "/settings/users/:userId",

  /** Sign in. */
  login: "/login",
  /** Create an account while registration is open. */
  register: "/register",
  /** Create the first (administrator) account with the setup token. */
  setup: "/setup",
  /** Set the password of an invited or reset account (the enrollment is in the fragment). */
  enroll: "/enroll",
  /** Native builds: choose the server. */
  connect: "/connect",
  /** Where a tool server's OAuth sign-in comes back to; needs no session. */
  oauthDone: "/oauth/done",

  notFound: "*",
} as const;

const id = (value: string) => encodeURIComponent(value);

/** Paths with their ids filled in. */
export const link = {
  chat: (chatId: string) => `/chats/${id(chatId)}`,
  schedule: (scheduleId: string) => `/scheduled/${id(scheduleId)}`,
  persona: (personaId: string) => `/assistants/${id(personaId)}`,
  newThread: (personaId: string) => `/assistants/${id(personaId)}/new`,
  personaSettings: (personaId: string) => `/assistants/${id(personaId)}/settings`,
  provider: (providerId: string) => `/settings/providers/${id(providerId)}`,
  connection: (connectionId: string) => `/settings/connections/${id(connectionId)}`,
  toolServer: (serverId: string) => `/settings/tools/${id(serverId)}`,
  user: (userId: string) => `/settings/users/${id(userId)}`,
} as const;

export default path;
