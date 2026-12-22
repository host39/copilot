import { isAdmin, useUser } from "@web/auth/session";
import path from "@web/routes/path";
import { Link } from "react-router-dom";

/** What stands where the models would be: connections come from the server's providers file. */
export function NoModels() {
  const admin = isAdmin(useUser());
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
