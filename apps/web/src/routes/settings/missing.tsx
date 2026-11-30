import { SettingsPage } from "@web/components/Settings/SettingsPage";
import path from "@web/routes/path";
import { Link } from "react-router-dom";

/** An address under Settings that names no screen. */
export default function MissingSection() {
  return (
    <SettingsPage title="Page Not Found">
      <p className="text-sm text-muted">
        This page does not exist.{" "}
        <Link to={path.account} className="text-link">
          Go to Account
        </Link>
      </p>
    </SettingsPage>
  );
}
