import type { AppEncryption, UnlockWay } from "@copilot/contracts";
import { useMutation } from "@tanstack/react-query";
import { describeError } from "@web/api/errors";
import { RELEASES, removeWay, turnOff } from "@web/api/routes/encryption";
import { Badge } from "@web/components/Badge/Badge";
import Button from "@web/components/Button/Button";
import { ConfirmDialog } from "@web/components/Dialog/ConfirmDialog";
import { Modal } from "@web/components/Dialog/Modal";
import { FormAlert } from "@web/components/Form/FormAlert";
import { FormNotice } from "@web/components/Form/FormNotice";
import { QueryState } from "@web/components/Settings/QueryState";
import { Section } from "@web/components/Settings/Section";
import { SettingsPage } from "@web/components/Settings/SettingsPage";
import { isNative } from "@web/config";
import { useEncryption, useRefreshEncryption } from "@web/hooks/useEncryption";
import { Costs, KeyForm, RecoveryForm, SecretForm } from "@web/routes/settings/encryption/forms";
import { useState } from "react";
import { LuKeyRound } from "react-icons/lu";

type Sheet = "on" | "replace" | "recovery" | "password" | "passphrase";

const SHEET_TITLES: Record<Sheet, string> = {
  on: "Turn On Encryption",
  replace: "Replace the Key",
  recovery: "New Recovery Key",
  password: "Unlock With Your Password",
  passphrase: "Unlock With a Passphrase",
};

/** Settings, Encryption: end-to-end encryption of the whole account. */
export default function EncryptionPage() {
  const encryption = useEncryption();
  const refresh = useRefreshEncryption();
  const [sheet, setSheet] = useState<Sheet>();
  const [notice, setNotice] = useState<string>();
  const open = (next: Sheet) => {
    setNotice(undefined);
    setSheet(next);
  };
  const done = (message?: string) => {
    setSheet(undefined);
    setNotice(message);
    void refresh();
  };

  return (
    <SettingsPage
      title="Encryption"
      description="End-to-end encryption of everything in your account: only your own devices can read it."
    >
      <QueryState query={encryption}>
        <FormNotice>{notice}</FormNotice>
        {encryption.data?.state === "on" ? (
          <Encrypted encryption={encryption.data} onOpen={open} onDone={done} />
        ) : (
          <Plain onOpen={open} />
        )}
      </QueryState>
      <Modal
        open={sheet !== undefined}
        title={sheet ? SHEET_TITLES[sheet] : ""}
        onClose={() => setSheet(undefined)}
      >
        {sheet === "on" ? <KeyForm onDone={done} /> : null}
        {sheet === "replace" ? <KeyForm replacing onDone={done} /> : null}
        {sheet === "recovery" ? <RecoveryForm onDone={done} /> : null}
        {sheet === "password" || sheet === "passphrase" ? (
          <SecretForm kind={sheet} onDone={done} />
        ) : null}
      </Modal>
    </SettingsPage>
  );
}

function Plain({ onOpen }: { onOpen: (sheet: Sheet) => void }) {
  return (
    <Section title="Your Account Is Not Encrypted">
      <div className="space-y-4 text-sm">
        <p>
          Turned on, your devices encrypt everything before it leaves them: threads, files,
          assistants, agents, instructions, memories, schedules, plugins, tool servers, and
          settings. Whoever runs the server, or steals its database, sees only how many records you
          have, how large they are, and when they change.
        </p>
        <Costs />
        {isNative() ? (
          <Button onClick={() => onOpen("on")}>Turn On Encryption</Button>
        ) : (
          <p>
            You turn it on in{" "}
            <a href={RELEASES} target="_blank" rel="noreferrer" className="text-link">
              Copilot for Linux or Android
            </a>
            , which holds the key.
          </p>
        )}
      </div>
    </Section>
  );
}

function Encrypted({
  encryption,
  onOpen,
  onDone,
}: {
  encryption: AppEncryption;
  onOpen: (sheet: Sheet) => void;
  onDone: (message?: string) => void;
}) {
  const [removing, setRemoving] = useState<UnlockWay>();
  const [ending, setEnding] = useState(false);
  const remove = useMutation({
    mutationFn: (way: UnlockWay) => removeWay(way.id),
    onSuccess: () => {
      setRemoving(undefined);
      onDone("Way to unlock removed.");
    },
  });
  const end = useMutation({
    mutationFn: turnOff,
    onSuccess: () => {
      setEnding(false);
      onDone();
    },
  });
  const has = (kind: UnlockWay["kind"]) => encryption.ways.some((way) => way.kind === kind);

  return (
    <>
      <FormAlert>{encryption.problem}</FormAlert>
      <Section title="Your Account Is Encrypted">
        <p className="text-sm">
          {encryption.remembered
            ? "This device keeps the key in the secret store of the system."
            : "This device has no secret store, so you unlock your account at every start."}
        </p>
        {encryption.unsent > 0 ? (
          <p className="mt-2 text-sm text-muted">
            {`Changes that the server does not have yet: ${encryption.unsent.toLocaleString()}.`}
          </p>
        ) : null}
      </Section>
      <Section
        title="Ways to Unlock"
        description="A new device asks for one of these."
        actions={
          <>
            <Button variant="secondary" onClick={() => onOpen("password")}>
              {has("password") ? "Renew Password" : "Add Password"}
            </Button>
            <Button variant="secondary" onClick={() => onOpen("passphrase")}>
              {has("passphrase") ? "Change Passphrase" : "Add Passphrase"}
            </Button>
          </>
        }
      >
        <ul className="list-panel">
          {encryption.ways.map((way) => (
            <li key={way.id} className="flex items-center gap-3 px-3.5 py-2.5 text-sm">
              <LuKeyRound aria-hidden className="shrink-0 text-muted" />
              <span className="flex min-w-0 flex-1 flex-wrap items-center gap-2 font-medium">
                <span className="break-words">{way.label}</span>
                {way.stale ? <Badge tone="danger">Out of Date</Badge> : null}
              </span>
              {way.kind === "recovery_key" ? (
                <Button variant="secondary" onClick={() => onOpen("recovery")}>
                  Make New One
                </Button>
              ) : (
                <Button variant="ghost" onClick={() => setRemoving(way)}>
                  Remove
                </Button>
              )}
            </li>
          ))}
        </ul>
      </Section>
      <Section
        title="Replace the Key"
        description="Do this when somebody may have the old key. This device encrypts everything again."
      >
        <Button variant="secondary" onClick={() => onOpen("replace")}>
          Replace the Key
        </Button>
      </Section>
      <Section
        title="Turn Off Encryption"
        description="The server can then read your account again, and it opens on the web."
      >
        <Button variant="danger" onClick={() => setEnding(true)}>
          Turn Off Encryption
        </Button>
      </Section>
      <ConfirmDialog
        open={ending}
        title="Turn Off Encryption?"
        confirm="Turn Off"
        busy={end.isPending}
        error={end.error ? describeError(end.error).message : undefined}
        onConfirm={() => end.mutate()}
        onCancel={() => setEnding(false)}
      >
        <p>
          Whoever runs the server can read everything in your account again. Your own AI connections
          are deleted, and their threads need another model.
        </p>
        <p>
          What another device has not sent yet is lost, so open Copilot on your other devices first.
        </p>
      </ConfirmDialog>
      <ConfirmDialog
        open={removing !== undefined}
        title={`Remove ${removing?.label ?? ""}?`}
        confirm="Remove"
        busy={remove.isPending}
        error={remove.error ? describeError(remove.error).message : undefined}
        onConfirm={() => {
          if (removing) remove.mutate(removing);
        }}
        onCancel={() => setRemoving(undefined)}
      >
        <p>It no longer unlocks your account on a new device.</p>
      </ConfirmDialog>
    </>
  );
}
