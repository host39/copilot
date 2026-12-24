// The route table: every path in `path.ts` and its screen. The signed-in shell shows pages
// beside the sidebar and opens Settings, Search, Scheduled, New Project, New Assistant, and New Agent as
// dialogs over them (`routes/dialogs.ts`). Screens load on demand, so a screen's code (and the Markdown renderer)
// stays off the sign-in screens.

import { GuestOnly, RequireAdmin, RequireServer, RequireSession } from "@web/auth/guards";
import { RouteDialog } from "@web/components/Dialog/RouteDialog";
import { EncryptionGate } from "@web/components/Encryption/EncryptionGate";
import { AppShell } from "@web/components/Layout/AppShell";
import { isNative } from "@web/config";
import path from "@web/routes/path";
import { lazy, useEffect } from "react";
import { Navigate, Route, Routes } from "react-router-dom";
import "@web/assets/styles/main.css";

const Login = lazy(() => import("@web/routes/auth/login/page"));
const Register = lazy(() => import("@web/routes/auth/register/page"));
const Setup = lazy(() => import("@web/routes/auth/setup/page"));
const Enroll = lazy(() => import("@web/routes/auth/enroll/page"));
const Connect = lazy(() => import("@web/routes/connect/page"));
const SignInDone = lazy(() => import("@web/routes/oauth-done/page"));

const Home = lazy(() => import("@web/routes/home/page"));
const Chat = lazy(() => import("@web/routes/chat/page"));
const Projects = lazy(() => import("@web/routes/projects/page"));
const Project = lazy(() => import("@web/routes/project/page"));
const NotFound = lazy(() => import("@web/routes/not-found/page"));

const Activity = BUILD_SPECIALISTS ? lazy(() => import("@web/routes/activity/page")) : null;

const loadSearch = () => import("@web/routes/search/page");
const loadAddProject = () => import("@web/routes/project/add");
const loadScheduled = () => import("@web/routes/scheduled/page");
const loadSettings = () => import("@web/routes/settings/layout");
const Search = lazy(loadSearch);
const Scheduled = lazy(loadScheduled);
const Schedule = lazy(() => import("@web/routes/schedule/page"));
const AddProject = lazy(loadAddProject);
const AddAgent = BUILD_SPECIALISTS ? lazy(() => import("@web/routes/project/agent")) : null;

const Settings = lazy(loadSettings);
const Account = lazy(() => import("@web/routes/settings/account/page"));
const Appearance = lazy(() => import("@web/routes/settings/appearance/page"));
const HomeSettings = lazy(() => import("@web/routes/settings/home/page"));
const Instructions = lazy(() => import("@web/routes/settings/instructions/page"));
const Memory = BUILD_MEMORY ? lazy(() => import("@web/routes/settings/memory/page")) : null;
const Notes = lazy(() => import("@web/routes/settings/notes/page"));
const FeatureSettings = lazy(() => import("@web/routes/settings/features/page"));
const Usage = lazy(() => import("@web/routes/settings/usage/page"));
const Review = lazy(() => import("@web/routes/settings/review/page"));
const Retention = lazy(() => import("@web/routes/settings/retention/page"));
const Plugins = BUILD_PLUGINS ? lazy(() => import("@web/routes/settings/plugins/page")) : null;
const PluginBrowse = BUILD_PLUGINS
  ? lazy(() => import("@web/routes/settings/plugins/browse"))
  : null;
const PluginSources = BUILD_PLUGINS
  ? lazy(() => import("@web/routes/settings/plugins/sources"))
  : null;
const Devices = lazy(() => import("@web/routes/settings/devices/page"));
const Encryption = lazy(() => import("@web/routes/settings/encryption/page"));
const Connections = lazy(() => import("@web/routes/settings/connections/page"));
const Connection = lazy(() => import("@web/routes/settings/connection/page"));
const Providers = lazy(() => import("@web/routes/settings/providers/page"));
const Provider = lazy(() => import("@web/routes/settings/provider/page"));
const ToolServers = lazy(() => import("@web/routes/settings/tool-servers/page"));
const ToolServer = lazy(() => import("@web/routes/settings/tool-server/page"));
const Users = lazy(() => import("@web/routes/settings/users/page"));
const User = lazy(() => import("@web/routes/settings/user/page"));
const MissingSection = lazy(() => import("@web/routes/settings/missing"));

/** The pages beside the sidebar; a dialog's address shows the page it opened over instead. */
const pages = (
  <>
    <Route path={path.home} element={<Home />} />
    <Route path={path.chat} element={<Chat />} />
    <Route path={path.projects} element={<Projects />} />
    <Route path={path.project} element={<Project />} />
    <Route path={path.activity} element={Activity ? <Activity /> : <NotFound />} />
    <Route path={path.notFound} element={<NotFound />} />
  </>
);

/**
 * The screens that open as dialogs over the page (`routes/dialogs.ts` names their addresses).
 * Each frame stays open while its child routes change.
 */
const dialogs = (
  <>
    <Route element={<RouteDialog title="Search" placement="palette" bare />}>
      <Route path={path.search} element={<Search />} />
    </Route>
    <Route element={<RouteDialog title="New Project" />}>
      <Route path={path.projectNew} element={<AddProject />} />
    </Route>
    <Route element={<RouteDialog title="New Assistant" />}>
      <Route
        path={path.assistantNew}
        element={AddAgent ? <AddAgent assistant /> : <MissingSection />}
      />
    </Route>
    <Route element={<RouteDialog title="New Agent" />}>
      <Route path={path.agentNew} element={AddAgent ? <AddAgent /> : <MissingSection />} />
    </Route>
    <Route element={<RouteDialog title="Scheduled" placement="large" bare />}>
      <Route path={path.scheduled} element={<Scheduled />} />
      <Route path={path.scheduleNew} element={<Schedule />} />
      <Route path={path.schedule} element={<Schedule />} />
      <Route path={`${path.scheduled}/*`} element={<Navigate to={path.scheduled} replace />} />
    </Route>
    <Route element={<RouteDialog title="Settings" placement="wide" bare />}>
      <Route path={path.settings} element={<Settings />}>
        <Route index element={<Account />} />
        <Route path={path.account} element={<Account />} />
        <Route path={path.appearance} element={<Appearance />} />
        <Route path={path.homeSettings} element={<HomeSettings />} />
        <Route path={path.instructions} element={<Instructions />} />
        <Route path={path.memory} element={Memory ? <Memory /> : <MissingSection />} />
        <Route path={path.notes} element={<Notes />} />
        <Route path={path.features} element={<FeatureSettings />} />
        <Route path={path.usage} element={<Usage />} />
        <Route path={path.review} element={<Review />} />
        <Route path={path.retention} element={<Retention />} />
        <Route path={path.plugins} element={Plugins ? <Plugins /> : <MissingSection />} />
        <Route
          path={path.pluginBrowse}
          element={PluginBrowse ? <PluginBrowse /> : <MissingSection />}
        />
        <Route
          path={path.pluginSources}
          element={PluginSources ? <PluginSources /> : <MissingSection />}
        />
        <Route path={path.devices} element={<Devices />} />
        <Route path={path.encryption} element={<Encryption />} />
        <Route path={path.connections} element={<Connections />} />
        <Route path={path.connectionNew} element={<Connection />} />
        <Route path={path.connection} element={<Connection />} />
        <Route path={path.toolServers} element={<ToolServers />} />
        <Route path={path.toolServerNew} element={<ToolServer />} />
        <Route path={path.toolServer} element={<ToolServer />} />
        <Route element={<RequireAdmin fallback={<MissingSection />} />}>
          <Route path={path.providers} element={<Providers />} />
          <Route path={path.provider} element={<Provider />} />
          <Route path={path.users} element={<Users />} />
          <Route path={path.userNew} element={<User />} />
          <Route path={path.user} element={<User />} />
        </Route>
        <Route path="*" element={<MissingSection />} />
      </Route>
    </Route>
    <Route path="*" element={null} />
  </>
);

/**
 * Fetches the dialogs' code once the signed-in screen is idle, so Ctrl+K and the others open with
 * their content at once (the first load stays as small as before).
 */
function Preload() {
  useEffect(() => {
    const load = () => {
      for (const start of [loadSearch, loadSettings, loadAddProject, loadScheduled]) {
        start().catch(() => undefined);
      }
    };
    if (typeof requestIdleCallback === "function") {
      const id = requestIdleCallback(load, { timeout: 4_000 });
      return () => cancelIdleCallback(id);
    }
    const timer = setTimeout(load, 2_000);
    return () => clearTimeout(timer);
  }, []);
  return null;
}

export function AppRouter() {
  return (
    <Routes>
      <Route
        path={path.connect}
        element={isNative() ? <Connect /> : <Navigate to={path.home} replace />}
      />
      <Route path={path.oauthDone} element={<SignInDone />} />
      <Route element={<RequireServer />}>
        <Route path={path.enroll} element={<Enroll />} />
        <Route element={<GuestOnly />}>
          <Route path={path.login} element={<Login />} />
          <Route path={path.register} element={<Register />} />
          <Route path={path.setup} element={<Setup />} />
        </Route>

        <Route element={<RequireSession />}>
          <Route
            path="*"
            element={
              <EncryptionGate>
                <AppShell pages={pages} dialogs={dialogs} />
                <Preload />
              </EncryptionGate>
            }
          />
        </Route>
      </Route>
    </Routes>
  );
}
