import type { OAuthStartResponse, SignInState } from "@copilot/contracts";
import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { describeError } from "@web/api/errors";
import { keys } from "@web/api/routes/keys";
import type { Confirmed } from "@web/api/routes/sharing";
import { Badge } from "@web/components/Badge/Badge";
import Button from "@web/components/Button/Button";
import { FormAlert } from "@web/components/Form/FormAlert";
import { FormNotice } from "@web/components/Form/FormNotice";
import { TextField } from "@web/components/Form/TextField";
import { isNative, serverUrl } from "@web/config";
import { text } from "@web/forms";
import { useEncrypted } from "@web/hooks/useEncryption";
import { useSubmit } from "@web/hooks/useSubmit";
import {
  confirmOnce,
  type LinkedState,
  newLinkState,
  PENDING_MS,
  pendingUntil,
  rememberSignIn,
} from "@web/routes/settings/tool-server/app-link";
import { confirmSchema } from "@web/routes/settings/tool-server/forms";
import { openSignIn, SIGN_IN_POLL_MS, signInBadge } from "@web/routes/settings/tool-server/sign-in";
import { type ReactNode, useEffect, useState } from "react";
import { LuLogIn } from "react-icons/lu";
import { useLocation, useNavigate, useSearchParams } from "react-router-dom";

/** A sign-in started from this page: until when it may take, and how the server looked then. */
type Wait = { until: number; mark: string };

type SignInPanelProps<S extends Confirmed> = {
  /** The tool server's id. */
  id: string;
  state: SignInState;
  /** What the server's sign-in looks like now (`signInMark`), to tell when one has finished. */
  mark: string;
  /** Reads the server again while a sign-in started here is pending. */
  poll: { queryKey: readonly unknown[]; queryFn: (signal: AbortSignal) => Promise<unknown> };
  start: (linkState?: string) => Promise<OAuthStartResponse>;
  /** Sends a code, on the route of the caller's role. */
  confirm: (id: string, code: string) => Promise<S>;
  signOut: () => Promise<S>;
  /** Shows a saved server. */
  store: (saved: S) => void;
  intro: string;
  /** More controls under the sign-in (a manager's OAuth client). */
  children?: ReactNode;
};

/**
 * An OAuth server's sign-in: its state, Sign in (the authorization page opens in the browser;
 * a native app then waits for the sign-in in the system browser, which hands the code back in a
 * `copilot://` link, and asks for the code that page shows meanwhile: whichever comes first
 * finishes it), and Sign out. Sign in stays available while a sign-in is pending, so a refused or
 * abandoned one can be started again at once. Managers' own sign-in and a shared server's
 * per-user sign-in both use it, each with its own routes.
 *
 * The code field shows while the app waits for a sign-in it stored (`pendingUntil`, 20 minutes,
 * across an ended app or a page left and opened again), while this page waits for one, and when
 * the URL asks for it (`?code`). An encrypted account needs neither link nor code.
 */
export function SignInPanel<S extends Confirmed>({
  id,
  state,
  mark,
  poll,
  start: begin,
  confirm: send,
  signOut,
  store,
  intro,
  children,
}: SignInPanelProps<S>) {
  const [params] = useSearchParams();
  const route = useLocation();
  const navigate = useNavigate();
  const client = useQueryClient();
  // The browser comes back to this device itself, so there is no code (`packages/device`).
  const encrypted = useEncrypted();
  const [notice, setNotice] = useState<string>();
  const [problem, setProblem] = useState<string>();
  // A sign-in this app stored, read again whenever it may have changed.
  const [pending, setPending] = useState(() => pendingUntil(id, serverUrl()));
  const recheck = () => setPending(pendingUntil(id, serverUrl()));
  // A stored sign-in picks the wait up again: the page left, or the app ended, while it ran.
  const [wait, setWait] = useState<Wait | undefined>(() =>
    pending === undefined ? undefined : { until: pending, mark }
  );
  const waiting = wait !== undefined;
  useQuery({
    queryKey: poll.queryKey,
    queryFn: ({ signal }) => poll.queryFn(signal),
    enabled: waiting,
    refetchInterval: waiting ? SIGN_IN_POLL_MS : false,
  });
  useEffect(() => {
    if (wait === undefined) return;
    // Finished elsewhere (a browser signed in to Copilot sends the code itself).
    if (mark !== wait.mark) {
      setWait(undefined);
      // The poll reads this server only; the list shows its sign-in too.
      void client.invalidateQueries({ queryKey: keys.toolServers });
      if (state === "signed_in") setNotice("Signed in.");
      return;
    }
    const timer = window.setTimeout(() => setWait(undefined), wait.until - Date.now());
    return () => window.clearTimeout(timer);
  }, [wait, mark, state, client]);
  // The stored sign-in ends at its expiry; the field goes with it.
  // biome-ignore lint/correctness/useExhaustiveDependencies: recheck reads the same server
  useEffect(() => {
    if (pending === undefined) return;
    const timer = window.setTimeout(recheck, pending - Date.now());
    return () => window.clearTimeout(timer);
  }, [pending]);
  // A sign-in link the app received ended here (`useAppLinks`). The result is read once: the
  // history entry drops it, so a reload or Back does not show it again.
  // biome-ignore lint/correctness/useExhaustiveDependencies: runs once per navigation
  useEffect(() => {
    const linked = route.state as LinkedState | null;
    // The link used the stored sign-in up.
    if (linked) recheck();
    if (linked?.linked === "signed-in") {
      setWait(undefined);
      setProblem(undefined);
      setNotice("Signed in.");
    } else if (linked?.linked === "problem") {
      setProblem(linked.message);
    } else {
      return;
    }
    navigate(`${route.pathname}${route.search}`, { replace: true });
  }, [route.key]);
  const start = useMutation({
    mutationFn: async () => {
      // The app's own value for this sign-in: the browser hands the code back with it.
      const linkState = isNative() && !encrypted ? newLinkState() : undefined;
      return { started: await begin(linkState), linkState };
    },
    onMutate: () => {
      setNotice(undefined);
      setProblem(undefined);
    },
    onSuccess: ({ started, linkState }) => {
      const origin = serverUrl();
      if (linkState && origin !== undefined) {
        rememberSignIn({ server: id, state: linkState, origin });
        recheck();
      }
      if (isNative()) {
        setWait({ until: Date.now() + PENDING_MS, mark });
        setNotice(
          encrypted
            ? "Finish signing in in your browser, then come back here. Keep Copilot open meanwhile."
            : "Finish signing in in your browser. When you are done there, Copilot opens again and finishes by itself; if it does not, enter the code the browser shows."
        );
      }
      openSignIn(started.authorizationUrl);
    },
  });
  const confirm = useSubmit(
    confirmSchema,
    ({ code }) => confirmOnce(id, code, send),
    (saved) => {
      store(saved);
      setWait(undefined);
      // `confirmOnce` forgot the stored sign-in.
      recheck();
      setProblem(undefined);
      setNotice("Signed in.");
    }
  );
  const out = useMutation({
    mutationFn: signOut,
    onMutate: () => setNotice(undefined),
    onSuccess: (saved) => {
      store(saved);
      setNotice("Signed out.");
    },
  });
  const badge = signInBadge(state);
  const failure = start.error ?? out.error;

  return (
    <div className="space-y-4">
      <p className="flex flex-wrap items-center gap-2 text-sm text-muted">
        {intro}
        <Badge tone={badge.tone}>{badge.label}</Badge>
      </p>
      <FormAlert>{failure ? describeError(failure).message : null}</FormAlert>
      <FormNotice>{notice}</FormNotice>
      <div className="flex flex-wrap justify-end gap-2">
        {state === "needs_sign_in" ? null : (
          <Button variant="secondary" busy={out.isPending} onClick={() => out.mutate()}>
            Sign Out
          </Button>
        )}
        <Button busy={start.isPending} onClick={() => start.mutate()}>
          {start.isPending ? null : <LuLogIn aria-hidden />}
          {state === "signed_in" ? "Sign In Again" : "Sign In"}
        </Button>
      </div>
      {!encrypted && (waiting || pending !== undefined || params.has("code")) ? (
        <form
          noValidate
          className="space-y-4"
          onSubmit={(event) => {
            event.preventDefault();
            setNotice(undefined);
            setProblem(undefined);
            const data = new FormData(event.currentTarget);
            void confirm.submit({ code: text(data, "code") });
          }}
        >
          <FormAlert>{confirm.alert ?? problem}</FormAlert>
          <TextField
            label="Code From the Browser"
            name="code"
            autoComplete="one-time-code"
            autoCapitalize="characters"
            spellCheck={false}
            hint="The sign-in page in your browser shows it when you are done there, like ABCD-EFGH."
            error={confirm.errors.code}
          />
          <div className="flex justify-end">
            <Button type="submit" busy={confirm.busy} disabled={confirm.wait > 0}>
              Finish Sign-In
            </Button>
          </div>
        </form>
      ) : null}
      {children}
    </div>
  );
}
