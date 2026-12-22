import { useSignOut } from "@web/auth/session";
import Button from "@web/components/Button/Button";

/** Leaves a screen that stands in the way of the app. */
export function SignOutButton() {
  const signOut = useSignOut();
  return (
    <Button variant="secondary" className="w-full" onClick={() => void signOut()}>
      Sign Out
    </Button>
  );
}
