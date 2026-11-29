import { ApiError } from "@web/api/client";
import { confirmSignIn } from "@web/api/routes/tool-servers";
import { useToken } from "@web/auth/session";
import Button from "@web/components/Button/Button";
import { CenteredPage } from "@web/components/Layout/CenteredPage";
import { PageTitle } from "@web/components/Layout/PageTitle";
import { link } from "@web/routes/path";
import { appLink, firstOpen } from "@web/routes/settings/tool-server/app-link";
import {
  confirmationCode,
  doneMessage,
  isServerId,
  linkStateParam,
  type SignInResult,
} from "@web/routes/settings/tool-server/sign-in";
import { useEffect, useRef, useState } from "react";
import { LuCheck, LuCopy, LuExternalLink } from "react-icons/lu";
import { useLocation, useNavigate, useSearchParams } from "react-router-dom";

/** The code, large and selectable, with a button that copies it. */
function Code({ code }: { code: string }) {
  const [copied, setCopied] = useState<boolean>();
  return (
    <div className="mt-6 flex flex-col items-center gap-3">
      <p className="text-sm text-muted">
        Code:{" "}
        <output className="select-all font-mono text-3xl tracking-widest text-fg">{code}</output>
      </p>
      <Button
        variant="secondary"
        onClick={() => {
          const clipboard = globalThis.navigator?.clipboard;
          if (!clipboard) {
            setCopied(false);
            return;
          }
          clipboard.writeText(code).then(
            () => setCopied(true),
            () => setCopied(false)
          );
        }}
      >
        {copied ? <LuCheck aria-hidden /> : <LuCopy aria-hidden />}
        {copied ? "Copied" : "Copy code"}
      </Button>
      <p className="min-h-5 text-sm text-muted" aria-live="polite">
        {copied === false ? "Copying did not work here: select the code and copy it." : null}
      </p>
    </div>
  );
}

/** What the page's URL says: the server, the code, and the app link of a native sign-in. */
function read(params: URLSearchParams, hash: string) {
  const server = params.get("server");
  const id = server && isServerId(server) ? server : null;
  const code = params.get("result") === "confirm" ? confirmationCode(hash) : null;
  const linkState = linkStateParam(params.get("link"));
  const app = code && id && linkState ? appLink(id, linkState, code) : null;
  return { id, code, linkState, app };
}

/**
 * The web branch: a browser signed in to Copilot sends the code itself, once. Returns how that
 * ended, while it has.
 */
function useWebConfirm(id: string | null, code: string | null, send: boolean) {
  const [ended, setEnded] = useState<SignInResult>();
  const sent = useRef(false);
  useEffect(() => {
    if (!code || !id || !send || sent.current) return;
    sent.current = true;
    confirmSignIn(id, code).then(
      () => setEnded("signed-in"),
      (error: unknown) =>
        setEnded(error instanceof ApiError && error.status === 404 ? "other-account" : "failed")
    );
  }, [code, id, send]);
  return ended;
}

/** What the page shows: the native branch, how the web branch's own confirmation ended, or the URL's result. */
function pageResult(
  app: string | null,
  ended: SignInResult | undefined,
  code: string | null,
  raw: string | null
): string | null {
  if (app) return "app";
  return ended ?? (code ? "confirm" : raw);
}

/** The server's page, asking for the code when the sign-in waits for it. */
function serverPage(id: string, result: string | null): string {
  return result === "confirm" ? `${link.toolServer(id)}?code` : link.toolServer(id);
}

/**
 * The native branch's one automatic try to open the app per sign-in: a reload or Back shows the
 * page without trying again.
 */
function useOpenApp(app: string | null, linkState: string | null) {
  useEffect(() => {
    if (app && linkState && firstOpen(linkState)) window.location.assign(app);
  }, [app, linkState]);
}

/**
 * `/oauth/done`: where a tool server sign-in sends the browser back (`?result=&server=`, and
 * `#<code>` when the sign-in came back and waits for its owner). It needs no session: in the
 * native apps it opens in the system browser, which is not signed in.
 *
 * - **Web**: a browser that is signed in to Copilot sends the code itself; the server takes it
 *   only from the account that started the sign-in. Without a session, the page shows the code.
 * - **Native** (`&link=<link state>`, a sign-in the Linux or Android app started): the page hands
 *   the code back to the app in `copilot://oauth/done?server=<id>&state=<link state>#<code>`,
 *   trying once by itself and offering Open Copilot, and always shows the code with a copy button
 *   for when the link cannot open the app. It never sends the code itself: the app does, with its
 *   owner's session.
 */
export default function SignInDonePage() {
  const [params] = useSearchParams();
  const { hash } = useLocation();
  const navigate = useNavigate();
  const token = useToken();
  const { id, code, linkState, app } = read(params, hash);
  const ended = useWebConfirm(id, code, token !== null && app === null);
  useOpenApp(app, linkState);
  const result = pageResult(app, ended, code, params.get("result"));
  const message = doneMessage(result === "confirm" && !code ? "failed" : result);
  const finishing = result === "confirm" && token !== null && id !== null;
  const shown = code !== null && (app !== null || (result === "confirm" && !finishing));

  return (
    <CenteredPage>
      <PageTitle page={message.title} />
      <h1 className="page-heading">{finishing ? "Finishing the sign-in" : message.title}</h1>
      {finishing ? null : <p className="mt-3 text-sm text-muted sm:text-base">{message.body}</p>}
      {app ? (
        <div className="mt-6 flex justify-center">
          <a className="button-link" href={app}>
            <LuExternalLink aria-hidden />
            Open Copilot
          </a>
        </div>
      ) : null}
      {shown ? <Code code={code} /> : null}
      {id && !app && result !== "other-account" ? (
        <div className="mt-6 flex justify-center">
          <Button onClick={() => navigate(serverPage(id, result))}>Open the tool server</Button>
        </div>
      ) : null}
    </CenteredPage>
  );
}
