import { isAdmin, useUser } from "@web/auth/session";
import { useEncrypted } from "@web/hooks/useEncryption";
import path from "@web/routes/path";
import { Link } from "react-router-dom";

/**
 * What stands where the models would be: connections come from the server's providers file, or
 * from the person when the account is encrypted.
 */
export function NoModels() {
  const admin = isAdmin(useUser());
  const encrypted = useEncrypted();
  if (encrypted) {
    return (
      <p className="text-sm text-muted">
        No models yet.{" "}
        <Link to={path.connectionNew} className="text-link">
          Add an AI Connection
        </Link>{" "}
        of your own to chat.
      </p>
    );
  }
  return (
    <p className="text-sm text-muted">
      {admin ? (
        <>
          No models yet. Connect a provider in the server's providers file, then check it in{" "}
          <Link to={path.providers} className="text-link">
            Settings
          </Link>
          .
        </>
      ) : (
        "No models yet. Ask your administrator for access to one."
      )}
    </p>
  );
}
