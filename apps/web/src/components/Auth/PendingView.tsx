import { useQueryClient } from "@tanstack/react-query";
import { useSignOut } from "@web/auth/session";
import { AuthCard } from "@web/components/Auth/AuthCard";
import Button from "@web/components/Button/Button";

/** What a new account sees until an administrator approves it. */
export function PendingView() {
  const client = useQueryClient();
  const signOut = useSignOut();
  return (
    <AuthCard
      title="Waiting for Approval"
      description="An administrator has to approve your account before you can use Copilot."
    >
      <div className="flex flex-col gap-2">
        <Button onClick={() => void client.invalidateQueries({ queryKey: ["auth", "me"] })}>
          Check Again
        </Button>
        <Button variant="secondary" onClick={() => void signOut()}>
          Sign Out
        </Button>
      </div>
    </AuthCard>
  );
}
