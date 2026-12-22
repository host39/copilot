import type { EnrollmentResponse } from "@copilot/contracts";
import { copyText } from "@web/clipboard";
import Button from "@web/components/Button/Button";
import { dateTime } from "@web/routes/settings/format";
import { enrollmentLink } from "@web/routes/settings/user/accounts";
import { useState } from "react";
import { LuCheck, LuCopy } from "react-icons/lu";

/** The link an account sets its password with, shown once to the administrator. */
export function PasswordLink({ enrollment }: { enrollment: EnrollmentResponse }) {
  const [copied, setCopied] = useState(false);
  const link = enrollmentLink(enrollment.enrollment);
  const { user } = enrollment;
  return (
    <div className="space-y-3">
      <p role="status" className="text-sm">
        {`Give this link to ${user.displayName} (@${user.username}) only. It sets their password once and works until ${dateTime(enrollment.expiresAt)}.`}
      </p>
      <p className="break-all rounded-md bg-surface px-3 py-2.5 font-mono text-sm select-all">
        {link}
      </p>
      <Button
        variant="secondary"
        onClick={async () => {
          setCopied(await copyText(link));
        }}
      >
        {copied ? <LuCheck aria-hidden /> : <LuCopy aria-hidden />}
        {copied ? "Copied" : "Copy Link"}
      </Button>
    </div>
  );
}
