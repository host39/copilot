import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import Button from "@web/components/Button/Button";
import { Switch } from "@web/components/Form/Switch";
import { isAndroid } from "@web/config";
import { BACKGROUND_KEY, canStay, quit, stayOpen, staysOpen } from "@web/devices/background";
import { useEncrypted } from "@web/hooks/useEncryption";

/** When the schedules of an encrypted account run. The server runs those of any other account. */
export function DeviceRuns() {
  if (!useEncrypted()) return null;
  return (
    <div className="mt-3 space-y-3 rounded-md border border-line p-4 text-sm">
      <p>
        {
          "Your account is encrypted, so schedules run only while Copilot is open on one of your devices."
        }
        {isAndroid() ? " Android stops apps soon after you leave them." : null}
      </p>
      {canStay() ? <Background /> : null}
    </div>
  );
}

function Background() {
  const client = useQueryClient();
  const stays = useQuery({ queryKey: BACKGROUND_KEY, queryFn: staysOpen });
  const change = useMutation({
    mutationFn: stayOpen,
    onSuccess: (_, on) => client.setQueryData(BACKGROUND_KEY, on),
  });
  const on = change.isPending ? change.variables : (stays.data ?? false);
  return (
    <>
      <Switch
        label="Keep Running When the Window Is Closed"
        hint="Open Copilot again to get the window back. To end it, use Quit Copilot here or in the menu of its icon."
        checked={on}
        disabled={stays.isPending || change.isPending}
        onChange={(event) => change.mutate(event.target.checked)}
      />
      {stays.isError || change.isError ? (
        <p role="alert" className="field-error">
          This computer could not read or save the choice.
        </p>
      ) : null}
      {on ? (
        <Button variant="secondary" onClick={() => void quit()}>
          Quit Copilot
        </Button>
      ) : null}
    </>
  );
}
