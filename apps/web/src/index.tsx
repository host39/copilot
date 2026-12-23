import { QueryClientProvider } from "@tanstack/react-query";
import { queryClient } from "@web/api/query";
import { ErrorBoundary } from "@web/components/Error/ErrorBoundary";
import { DefaultLoading } from "@web/components/Suspense/DefaultLoading";
import { UpdateNotice } from "@web/components/UpdateNotice/UpdateNotice";
import { log } from "@web/logging";
import { startNative } from "@web/native";
import { startPwa } from "@web/pwa/release";
import { AppRouter } from "@web/routes";
import { applyTheme, readTheme } from "@web/theme";
import React, { Suspense } from "react";
import ReactDOM from "react-dom/client";
import { BrowserRouter } from "react-router-dom";

async function start(root: HTMLElement): Promise<void> {
  applyTheme(readTheme());
  try {
    await startNative();
  } catch (error) {
    log("error", "web.native.start.failed", { reason: String(error) });
  }
  ReactDOM.createRoot(root).render(
    <React.StrictMode>
      <QueryClientProvider client={queryClient}>
        <BrowserRouter>
          <ErrorBoundary>
            <Suspense fallback={<DefaultLoading />}>
              <AppRouter />
            </Suspense>
          </ErrorBoundary>
          <UpdateNotice />
        </BrowserRouter>
      </QueryClientProvider>
    </React.StrictMode>
  );
}

const root = document.getElementById("root");
if (root) void start(root);

startPwa();
