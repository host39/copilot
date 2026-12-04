// The Linux and Android apps receive `copilot://` links (`listenAppLinks`): a tool server
// sign-in that the browser hands back. Each link that answers a sign-in this app started is
// finished here (`finishLink`) and opens that server's page with the result; any other link is
// ignored. The handling loads on demand in native builds only, so the web app's first load
// carries none of it.

import { useQueryClient } from "@tanstack/react-query";
import { describeError } from "@web/api/errors";
import { keys } from "@web/api/routes/keys";
import { isNative, serverUrl } from "@web/config";
import { log } from "@web/logging";
import { listenAppLinks } from "@web/native";
import { link } from "@web/routes/path";
import type { LinkedState } from "@web/routes/settings/tool-server/app-link";
import { useEffect } from "react";
import { useNavigate } from "react-router-dom";

/** Listens for app links while the signed-in shell is mounted (native builds only). */
export function useAppLinks(): void {
  const client = useQueryClient();
  const navigate = useNavigate();
  useEffect(() => {
    if (!isNative()) return;
    let stop: (() => void) | undefined;
    let gone = false;
    const handle = async (url: string) => {
      const { finishLink } = await import("@web/routes/settings/tool-server/app-link");
      const outcome = await finishLink(url, serverUrl());
      switch (outcome.kind) {
        case "signed-in": {
          const saved = outcome.server;
          // A user a server is shared with gets the shared shape, which has its own cache.
          if ("oauth" in saved) client.setQueryData(keys.toolServer(saved.id), saved);
          void client.invalidateQueries({ queryKey: keys.toolServers });
          void client.invalidateQueries({ queryKey: keys.sharedToolServers });
          const state: LinkedState = { linked: "signed-in" };
          navigate(link.toolServer(saved.id), { state });
          return;
        }
        case "failed": {
          const state: LinkedState = {
            linked: "problem",
            message: describeError(outcome.error).message,
          };
          navigate(`${link.toolServer(outcome.server)}?code`, { state });
          return;
        }
        case "expired": {
          const state: LinkedState = {
            linked: "problem",
            message:
              "That link from the browser came too late for this app. Enter the code the browser shows, or sign in again.",
          };
          navigate(`${link.toolServer(outcome.server)}?code`, { state });
          return;
        }
        default:
          log("warn", "web.sign-in.link-ignored", { reason: outcome.reason });
      }
    };
    listenAppLinks((url) => void handle(url)).then(
      (unlisten) => {
        if (gone) unlisten();
        else stop = unlisten;
      },
      (error: unknown) => log("error", "web.sign-in.links-failed", { reason: String(error) })
    );
    return () => {
      gone = true;
      stop?.();
    };
  }, [client, navigate]);
}
