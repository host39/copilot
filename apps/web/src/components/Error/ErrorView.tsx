import genericErrorIllustration from "@web/assets/images/generic-error.svg";
import Button from "@web/components/Button/Button";
import { CenteredPage } from "@web/components/Layout/CenteredPage";
import path from "@web/routes/path";
import type { FC, ReactNode } from "react";

type ErrorViewProps = {
  title?: string;
  description?: string;
  details?: ReactNode;
  onRetry?: () => void;
};

export const ErrorView: FC<ErrorViewProps> = ({
  title = "Something Went Wrong",
  description = "An unexpected error stopped this page.",
  details,
  onRetry,
}) => {
  return (
    <CenteredPage>
      <img src={genericErrorIllustration} alt="" className="mx-auto mb-6 h-48 w-auto" />
      <h1 className="page-heading">{title}</h1>
      <p className="mt-3 text-sm text-muted sm:text-base">{description}</p>
      {details ? (
        <div className="mt-3 text-xs text-muted" data-testid="error-details">
          {details}
        </div>
      ) : null}

      <div className="mt-6 flex flex-col gap-3 sm:flex-row sm:justify-center">
        {onRetry ? (
          <Button onClick={onRetry} variant="primary">
            Try Again
          </Button>
        ) : null}
        {/* A full load: moving to another page alone would keep this view open. */}
        <Button onClick={() => window.location.assign(path.home)} variant="secondary">
          Go Home
        </Button>
      </div>
    </CenteredPage>
  );
};
